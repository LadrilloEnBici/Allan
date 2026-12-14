//! Virtual-ReBAR: software GDDR6 shadow engine for GPUs without hardware
//! Resizable BAR (`D3D12_OPTIONS16::GPUUploadHeapSupported == false`, such as
//! NVIDIA Turing RTX 20-series / GTX 16-series and non-ReBAR PCs).
//!
//! Without ReBAR, `Host::card_mapped_buffer` returns `None`, causing Allan's
//! hottest GPU-read tables (`SLOT_TABLES` in list scratch chunks, `SLOT_SHIFTS`
//! `t253`, `SLOT_STRIDES` `t255`, `memory::directory`, and RT `LIVE_SLAB`) to
//! fall back to `D3D12_HEAP_TYPE_UPLOAD` (system RAM over PCIe ~12 GB/s,
//! ~400 ns L2-miss latency instead of 448+ GB/s GDDR6).
//!
//! Virtual-ReBAR pairs each table's CPU-writable `UPLOAD` staging buffer with a
//! `DEFAULT`-heap GDDR6 mirror and a lock-free 4 KiB dirty-page bitmap (only
//! 256 bytes per 8 MiB table). Before command lists run, only the coalesced
//! dirty 4 KiB spans are DMA-copied into GDDR6, while shaders read 100% from
//! device-local VRAM with zero visual change and zero shader recompilation.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};

use windows::Win32::Graphics::Direct3D12::ID3D12Resource;

use crate::host::{Host, name};
use crate::hostmem::Pool;

/// Dirty tracking granularity (4 KiB = 1024 dwords).
pub(crate) const PAGE_SHIFT: usize = 12;
pub(crate) const PAGE_BYTES: u64 = 1 << PAGE_SHIFT;

/// Whether Virtual-ReBAR GDDR6 shadowing is enabled on `host`.
///
/// Active automatically when the host GPU lacks `GPU_UPLOAD_HEAP` (no ReBAR).
/// Set `LARP_VIRTUAL_REBAR=0|off|false|no` to disable, or `force` to enable
/// even on ReBAR GPUs (for testing/comparison).
pub(crate) fn enabled(host: &Host) -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let env = std::env::var("LARP_VIRTUAL_REBAR").ok();
        let on = parse_enabled(env.as_deref(), host.card_mapped_supported());
        if on {
            tracing::info!(
                native_rebar = host.card_mapped_supported(),
                "host device: Virtual-ReBAR GDDR6 shadow engine active (LARP_VIRTUAL_REBAR=0 disables)"
            );
        }
        on
    })
}

fn parse_enabled(raw: Option<&str>, native_rebar: bool) -> bool {
    match raw.map(str::trim) {
        Some(v)
            if v.eq_ignore_ascii_case("0")
                || v.eq_ignore_ascii_case("off")
                || v.eq_ignore_ascii_case("false")
                || v.eq_ignore_ascii_case("no") =>
        {
            false
        }
        Some(v) if v.eq_ignore_ascii_case("force") || v.eq_ignore_ascii_case("always") => true,
        _ => !native_rebar,
    }
}

/// Cap on total live Virtual-ReBAR scratch-chunk GDDR6 mirror bytes
/// (`LARP_VBAR_SCRATCH_MB`, default 48 MiB on <10 GiB GPUs, 96 MiB on larger).
pub(crate) fn scratch_vram_cap() -> u64 {
    static CAP: OnceLock<u64> = OnceLock::new();
    *CAP.get_or_init(|| {
        let default_mb = if crate::cardmem::figures().is_some_and(|f| f.system < (10 << 30)) {
            48
        } else {
            96
        };
        let mb = std::env::var("LARP_VBAR_SCRATCH_MB")
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
            .filter(|&m| (4..=512).contains(&m))
            .unwrap_or(default_mb);
        mb << 20
    })
}

/// Cap on idle spare Virtual-ReBAR scratch-chunk GDDR6 mirror bytes.
pub(crate) fn scratch_spare_cap() -> u64 {
    (scratch_vram_cap() / 2).max(16 << 20)
}

/// Global fast-path flag: true if ANY registered [`DirtyTable`] has uncopied pages.
static ANY_TABLE_DIRTY: AtomicBool = AtomicBool::new(false);

/// Registry of all live [`DirtyTable`] instances synced before GPU execution.
static TABLES: Mutex<Vec<Weak<DirtyTable>>> = Mutex::new(Vec::new());

/// Diagnostic/telemetry counters: `[sync_batches, spans_copied, bytes_copied]`.
static STATS: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

/// A CPU-writable `UPLOAD` staging buffer paired with a `DEFAULT`-heap GDDR6
/// mirror and a lock-free 4 KiB dirty-page bitmap.
pub(crate) struct DirtyTable {
    upload: ID3D12Resource,
    vram: ID3D12Resource,
    data: *mut u8,
    vram_gpu: u64,
    bytes: u64,
    dirty: Box<[AtomicU64]>,
    any_dirty: AtomicBool,
}

// SAFETY: D3D12 resources are free-threaded; `data` is a persistent upload
// mapping owned by `upload` for the lifetime of `DirtyTable`.
unsafe impl Send for DirtyTable {}
// SAFETY: as above; dirty bitmap updates use atomic operations.
unsafe impl Sync for DirtyTable {}

impl DirtyTable {
    /// Allocates a zero-initialized `bytes`-wide `UPLOAD` + `DEFAULT` GDDR6 pair
    /// and registers it for pre-submission dirty-page syncing.
    pub(crate) fn new(host: &Host, pool: Pool, bytes: u64, label: &'static str) -> Option<Arc<Self>> {
        let bytes = bytes.max(16);
        let (upload, data) = host.upload_buffer(pool, bytes)?;
        let vram = host.card_readonly_buffer(pool, bytes)?;
        // SAFETY: `data` maps `bytes` of `upload`; `vram` is a live DEFAULT buffer
        // (WDDM guarantees zero-initialized committed DEFAULT allocations).
        let vram_gpu = unsafe {
            std::ptr::write_bytes(data, 0, bytes as usize);
            vram.GetGPUVirtualAddress()
        };
        name(&upload, || format!("vbar staging: {label}"));
        name(&vram, || format!("vbar GDDR6: {label}"));

        let pages = (bytes as usize).div_ceil(PAGE_BYTES as usize);
        let words = pages.div_ceil(64);
        let dirty = (0..words).map(|_| AtomicU64::new(0)).collect();

        let table = Arc::new(Self {
            upload,
            vram,
            data,
            vram_gpu,
            bytes,
            dirty,
            any_dirty: AtomicBool::new(false),
        });
        TABLES
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(Arc::downgrade(&table));
        Some(table)
    }

    #[inline]
    pub(crate) fn vram(&self) -> &ID3D12Resource {
        &self.vram
    }

    #[inline]
    pub(crate) fn upload(&self) -> &ID3D12Resource {
        &self.upload
    }

    #[inline]
    pub(crate) fn vram_gpu(&self) -> u64 {
        self.vram_gpu
    }

    #[inline]
    pub(crate) fn data(&self) -> *mut u8 {
        self.data
    }

    /// Marks the 4 KiB page containing dword `index` (`index * 4`) dirty.
    /// Must be called AFTER writing to `self.data` so the atomic `Release`
    /// (`LOCK OR` on x86-64) flushes the CPU write-combining store buffer.
    #[inline]
    pub(crate) fn mark_dword(&self, index: u32) {
        self.mark_range(index as usize * 4, 4);
    }

    /// Marks every 4 KiB page overlapping `[offset, offset + len)` dirty.
    #[inline]
    pub(crate) fn mark_range(&self, offset: usize, len: usize) {
        if len == 0 || offset as u64 >= self.bytes {
            return;
        }
        let end = ((offset as u64).saturating_add(len as u64)).min(self.bytes) as usize;
        let first_page = offset >> PAGE_SHIFT;
        let last_page = (end - 1) >> PAGE_SHIFT;
        for page in first_page..=last_page {
            let word = page >> 6;
            if let Some(slot) = self.dirty.get(word) {
                let bit = 1u64 << (page & 63);
                // Always issue the atomic RMW (`LOCK OR` on x86-64) so the WC
                // store buffer is flushed before the dirty bit is visible.
                slot.fetch_or(bit, Ordering::Release);
            }
        }
        self.any_dirty.store(true, Ordering::Release);
        ANY_TABLE_DIRTY.store(true, Ordering::Release);
    }

    /// Atomically drains all dirty 4 KiB pages into coalesced `(byte_offset, byte_len)` spans.
    fn take_dirty_spans(&self, out: &mut Vec<(u64, u64)>) {
        if !self.any_dirty.swap(false, Ordering::AcqRel) {
            return;
        }
        drain_dirty_words(&self.dirty, self.bytes, out);
    }
}

/// Coalesces set bits in `words` (1 bit = 4 KiB page) into contiguous `(offset, len)`
/// byte ranges clamped to `total_bytes`, atomically clearing each word.
pub(crate) fn drain_dirty_words(words: &[AtomicU64], total_bytes: u64, out: &mut Vec<(u64, u64)>) {
    let mut run_start: Option<u64> = None;
    let mut run_end: u64 = 0;
    for (wi, word) in words.iter().enumerate() {
        let mut bits = word.swap(0, Ordering::AcqRel);
        if bits == 0 {
            if let Some(start) = run_start.take() {
                let end = run_end.min(total_bytes);
                if end > start {
                    out.push((start, end - start));
                }
            }
            continue;
        }
        while bits != 0 {
            let tz = bits.trailing_zeros() as usize;
            let page = (wi << 6) + tz;
            let start = (page as u64) << PAGE_SHIFT;
            let end = start + PAGE_BYTES;
            match run_start {
                Some(_) if start == run_end => run_end = end,
                Some(prev_start) => {
                    let prev_end = run_end.min(total_bytes);
                    if prev_end > prev_start {
                        out.push((prev_start, prev_end - prev_start));
                    }
                    run_start = Some(start);
                    run_end = end;
                }
                None => {
                    run_start = Some(start);
                    run_end = end;
                }
            }
            bits &= bits - 1;
        }
    }
    if let Some(start) = run_start {
        let end = run_end.min(total_bytes);
        if end > start {
            out.push((start, end - start));
        }
    }
}

/// Lock-free ~1 ns check for whether any Virtual-ReBAR table has dirty pages.
#[inline]
pub(crate) fn has_dirty_tables() -> bool {
    ANY_TABLE_DIRTY.load(Ordering::Acquire)
}

/// Collects every live [`DirtyTable`] with pending dirty spans to copy into GDDR6.
pub(crate) fn take_table_copies() -> Vec<(Arc<DirtyTable>, Vec<(u64, u64)>)> {
    if !ANY_TABLE_DIRTY.swap(false, Ordering::AcqRel) {
        return Vec::new();
    }
    let live: Vec<Arc<DirtyTable>> = {
        let mut reg = TABLES.lock().unwrap_or_else(|e| e.into_inner());
        let mut out = Vec::with_capacity(reg.len());
        reg.retain(|weak| match weak.upgrade() {
            Some(t) => {
                out.push(t);
                true
            }
            None => false,
        });
        out
    };
    let mut copies = Vec::new();
    for table in live {
        let mut spans = Vec::new();
        table.take_dirty_spans(&mut spans);
        if !spans.is_empty() {
            copies.push((table, spans));
        }
    }
    copies
}

/// Records synced Virtual-ReBAR table stats (for telemetry).
pub(crate) fn note_table_sync(spans: u64, bytes: u64) {
    STATS[0].fetch_add(1, Ordering::Relaxed);
    STATS[1].fetch_add(spans, Ordering::Relaxed);
    STATS[2].fetch_add(bytes, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enabled_defaults_to_non_rebar_and_respects_overrides() {
        assert!(parse_enabled(None, false));
        assert!(!parse_enabled(None, true));
        assert!(!parse_enabled(Some("0"), false));
        assert!(!parse_enabled(Some("off"), false));
        assert!(!parse_enabled(Some("false"), false));
        assert!(parse_enabled(Some("force"), true));
        assert!(parse_enabled(Some("always"), true));
    }

    #[test]
    fn drain_dirty_words_coalesces_adjacent_pages_across_word_boundaries() {
        let words: Vec<AtomicU64> = (0..3).map(|_| AtomicU64::new(0)).collect();
        // Mark pages 0, 1, 2 (contiguous), page 5 (isolated), and pages 63, 64, 65 (crossing word 0 -> word 1).
        words[0].store((1 << 0) | (1 << 1) | (1 << 2) | (1 << 5) | (1 << 63), Ordering::Relaxed);
        words[1].store((1 << 0) | (1 << 1), Ordering::Relaxed);
        // Mark last page (128) when total_bytes stops mid-page (128 * 4096 + 512).
        words[2].store(1 << 0, Ordering::Relaxed);

        let total_bytes = 128 * PAGE_BYTES + 512;
        let mut spans = Vec::new();
        drain_dirty_words(&words, total_bytes, &mut spans);

        assert_eq!(
            spans,
            vec![
                (0, 3 * PAGE_BYTES),
                (5 * PAGE_BYTES, PAGE_BYTES),
                (63 * PAGE_BYTES, 3 * PAGE_BYTES),
                (128 * PAGE_BYTES, 512),
            ]
        );
        // All dirty words must be cleared atomically after drain.
        assert!(words.iter().all(|w| w.load(Ordering::Relaxed) == 0));

        // Second drain yields nothing.
        spans.clear();
        drain_dirty_words(&words, total_bytes, &mut spans);
        assert!(spans.is_empty());
    }
}
