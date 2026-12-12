//! Small host copies of `crate::shadow` packed into shared 256 KiB heaps
//! (ported from `larp #3169` / `ka1qux/clancy-larp`, GPL-3.0-or-later).
//!
//! Copies of up to 192 KiB are placed four-per-256 KiB heap on cards with a
//! VRAM budget under 10 GiB (or when `LARP_PACK_COPIES=1`), curbing alignment
//! waste and kernel allocation overhead.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D12::{ID3D12Heap, ID3D12Resource};

use crate::hostmem::Pool;

pub(crate) const SLAB: u64 = 256 << 10;
pub(crate) const MOST: u64 = SLAB - STEP;
const STEP: u64 = 64 << 10;

#[derive(Debug, Default)]
struct Cutter {
    used: u64,
}

impl Cutter {
    fn cut(&mut self, size: u64) -> Option<u64> {
        let size = size.max(1).next_multiple_of(STEP);
        let at = self.used;
        if size > MOST || at + size > SLAB {
            return None;
        }
        self.used = at + size;
        Some(at)
    }
}

fn packed(size: u64) -> bool {
    size.max(1).next_multiple_of(STEP) <= MOST
}

struct Filling {
    heap: ID3D12Heap,
    cutter: Cutter,
}

static FILLING: Mutex<Option<Filling>> = Mutex::new(None);
static PLACED: AtomicU64 = AtomicU64::new(0);
static HEAPS: AtomicU64 = AtomicU64::new(0);
static REFUSED: AtomicU64 = AtomicU64::new(0);

fn place(size: u64) -> Option<(ID3D12Heap, u64)> {
    let mut filling = FILLING.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(f) = filling.as_mut()
        && let Some(offset) = f.cutter.cut(size)
    {
        return Some((f.heap.clone(), offset));
    }
    let heap = crate::host::host()?.buffer_heap(Pool::Copies, SLAB)?;
    crate::host::name(&heap, || "small host copies, a heap of them".to_owned());
    if HEAPS.fetch_add(1, Relaxed) == 0 {
        tracing::info!(
            slab = SLAB,
            most = MOST,
            "host copies: packing copies up to {} KiB into shared {} KiB heaps (<10 GB VRAM or LARP_PACK_COPIES=1)",
            MOST >> 10,
            SLAB >> 10
        );
    }
    let mut cutter = Cutter::default();
    let offset = cutter.cut(size)?;
    *filling = Some(Filling { heap: heap.clone(), cutter });
    Some((heap, offset))
}

pub(crate) fn buffer(
    size: u64,
    make: impl FnOnce(&ID3D12Heap, u64) -> Option<ID3D12Resource>,
) -> Option<ID3D12Resource> {
    if !packed(size) || !crate::cardmem::pack_copies() {
        return None;
    }
    let placed = place(size).and_then(|(heap, offset)| make(&heap, offset).filter(|b| hold(b, &heap)));
    match placed {
        Some(_) => PLACED.fetch_add(1, Relaxed),
        None => REFUSED.fetch_add(1, Relaxed),
    };
    placed
}

#[cfg_attr(not(feature = "diagnostics"), allow(dead_code))]
pub(crate) fn counts() -> [u64; 3] {
    [PLACED.load(Relaxed), HEAPS.load(Relaxed), REFUSED.load(Relaxed)]
}

fn hold(buffer: &ID3D12Resource, heap: &ID3D12Heap) -> bool {
    // {3C7B1E52-9A40-4F0D-8B6E-2D5A91C0F7A3}
    const KEY: windows::core::GUID = windows::core::GUID::from_u128(0x3c7b1e52_9a40_4f0d_8b6e_2d5a91c0f7a3);
    // SAFETY: plain COM private data interface call on live objects.
    match unsafe { buffer.SetPrivateDataInterface(&KEY, heap) } {
        Ok(()) => true,
        Err(e) => {
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| {
                tracing::warn!(error = %e, "host copies: could not pin shared heap on packed copy; falling back to committed");
            });
            false
        }
    }
}

// Uploads of a single 64 KiB page can arrive by the dozen on a recording thread.
// The channel holds only new committed buffers, each handed out once, never
// a resource retired from GPU use. At most 4 MiB including the producer.
const FRESH_PAGES: usize = 64;

fn fresh_pages<T: Send + 'static>(
    mut make: impl FnMut() -> Option<T> + Send + 'static,
) -> Option<Mutex<std::sync::mpsc::Receiver<T>>> {
    let (tx, rx) = std::sync::mpsc::sync_channel(FRESH_PAGES - 1);
    std::thread::Builder::new()
        .name("larp-copy-pages".into())
        .spawn(move || {
            while let Some(page) = make() {
                if tx.send(page).is_err() {
                    break;
                }
            }
        })
        .ok()?;
    Some(Mutex::new(rx))
}

/// A ready 64 KiB page for an uploaded copy on native NVIDIA. The ordinary
/// committed allocation remains the fallback for a miss, contention or a stopped producer.
pub(crate) fn fresh_upload(size: u64) -> Option<ID3D12Resource> {
    if size != STEP {
        return None;
    }
    static PAGES: std::sync::OnceLock<Option<Mutex<std::sync::mpsc::Receiver<ID3D12Resource>>>> =
        std::sync::OnceLock::new();
    let pages = PAGES.get_or_init(|| {
        let host = crate::host::host()?;
        if crate::host::on_wine() || crate::cardmem::pack_copies() {
            return None;
        }
        fresh_pages(move || {
            if crate::cardmem::figures().is_some_and(|f| f.used.saturating_add(FRESH_PAGES as u64 * STEP) > f.budget) {
                return None;
            }
            host.uav_buffer(Pool::Copies, STEP)
        })
    });
    pages.as_ref()?.try_lock().ok()?.try_recv().ok()
}

#[cfg(test)]
mod tests {
    use super::{Cutter, MOST, SLAB, packed};

    const K64: u64 = 64 << 10;

    #[test]
    fn fresh_pages_are_single_use_and_a_failed_factory_stops() {
        let (go, begin) = std::sync::mpsc::channel();
        let mut ids = 0..3;
        let pages = super::fresh_pages(move || {
            begin.recv().ok()?;
            ids.next()
        })
        .unwrap();
        let rx = pages.lock().unwrap();
        assert!(matches!(rx.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty)));
        for _ in 0..4 {
            go.send(()).unwrap();
        }
        assert_eq!(rx.iter().collect::<Vec<_>>(), [0, 1, 2]);
        assert!(matches!(rx.try_recv(), Err(std::sync::mpsc::TryRecvError::Disconnected)));
        assert!(super::fresh_upload(2 * K64).is_none());
    }

    #[test]
    fn four_copies_of_64_kib_fill_a_heap_and_a_fifth_needs_another() {
        let mut c = Cutter::default();
        assert_eq!(c.cut(K64), Some(0));
        assert_eq!(c.cut(K64), Some(K64));
        assert_eq!(c.cut(K64), Some(2 * K64));
        assert_eq!(c.cut(K64), Some(3 * K64));
        assert_eq!(c.cut(K64), None);
    }

    #[test]
    fn only_copies_smaller_than_a_heap_are_packed() {
        assert!(packed(0));
        assert!(packed(K64));
        assert!(packed(MOST));
        assert!(!packed(MOST + 1));
        assert!(!packed(SLAB));
        assert_eq!(Cutter::default().cut(SLAB), None);
    }
}
