//! Host textures for the textures the title places, cut from heaps that
//! stay.
//!
//! A committed texture is an allocation of the graphics kernel's on
//! Microsoft's runtime, and the title places textures by the thousand a
//! second while it streams: a capture of a drive had 171,774 of them in
//! 150 s at 0.31 ms each on the title's render thread, 72% of the time of
//! its long frames. A texture placed in a heap that
//! is there already asks the kernel for nothing.
//!
//! The heaps and their pieces are D3D12 Memory Allocator's (`d3d12ma/`,
//! built by `build.rs`). The shim keeps separate pools by size and use,
//! and takes a piece back when the host destroys the texture placed in it
//! (the piece is the texture's private data).
//!
//! Whether a heap may be made for a texture is the budget's word
//! (`crate::cardmem::may_grow`): while the card's use with one more heap is
//! at or under the target, it may; from there a texture takes free space of
//! the heaps there are, which `crate::mips` holds free by dropping kept
//! textures. A texture that finds no room there has a heap made all the
//! same, counted: it is one the title shows. A texture larger than a heap
//! has a heap of its own, counted.
//!
//! A texture that takes 128 KiB or less at the default 64 KiB is placed
//! on 4 KiB instead where the host allows it and it then takes less
//! (`d3d12ma/shim.cpp` `on_4k`): the title streams tens of thousands of
//! textures smaller than 64 KiB, and at the default each takes that. They
//! have heaps of their own, so that their coming and going leaves the
//! larger textures' heaps whole spaces.
//! Counted with the budget's line (`crate::cardmem`).
//!
//! The layer lets a texture go only once the submissions that name
//! it have finished, so a piece is not taken again while the card may use
//! it. A piece holds what the texture before it held: the levels a
//! placement shows are uploaded before they are read
//! (`crate::texevents`).

use std::ffi::c_void;
use std::sync::{Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::{D3D12_RESOURCE_DESC, D3D12_RESOURCE_STATES, ID3D12Resource};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory2, DXGI_CREATE_FACTORY_FLAGS, IDXGIAdapter, IDXGIFactory4};
use windows::core::{HRESULT, Interface};

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct DefragCandidate {
    pub(crate) index: u32,
    pub(crate) _pad: u32,
    pub(crate) cookie: u64,
    pub(crate) bytes: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct DefragStats {
    pub(crate) bytes_moved: u64,
    pub(crate) bytes_freed: u64,
    pub(crate) heaps_freed: u32,
}

unsafe extern "C" {
    fn larp_d3d12ma_create(device: *mut c_void, adapter: *mut c_void, block: u64, flags: u32, heaps: *mut *mut c_void) -> HRESULT;
    fn larp_d3d12ma_texture(
        heaps: *mut c_void,
        device: *mut c_void,
        desc: *const D3D12_RESOURCE_DESC,
        state: i32,
        grow: i32,
        texture: *mut *mut c_void,
        bytes: *mut u64,
        how: *mut u32,
        saved: *mut u64,
        cookie: *mut u64,
    ) -> HRESULT;
    fn larp_d3d12ma_bytes(heaps: *mut c_void, all: *mut u64, taken: *mut u64);
    fn larp_d3d12ma_blocks(heaps: *mut c_void, count: *mut u64, bytes: *mut u64);
    fn larp_d3d12ma_pool_stats(
        heaps: *mut c_void,
        pool_idx: u32,
        block_size: *mut u64,
        block_count: *mut u64,
        block_bytes: *mut u64,
        alloc_bytes: *mut u64,
    );
    fn larp_d3d12ma_defrag_begin(
        heaps: *mut c_void,
        pool_idx: u32,
        max_bytes: u64,
        max_allocs: u32,
        out_pass: *mut *mut c_void,
        out_moves: *mut DefragCandidate,
        max_moves: u32,
        out_count: *mut u32,
    ) -> HRESULT;
    fn larp_d3d12ma_defrag_prepare(
        device: *mut c_void,
        dp: *mut c_void,
        move_idx: u32,
        old_res: *mut c_void,
        out_new_res: *mut *mut c_void,
    ) -> HRESULT;
    fn larp_d3d12ma_defrag_end(
        heaps: *mut c_void,
        dp: *mut c_void,
        abort_moves: i32,
        out_bytes_moved: *mut u64,
        out_bytes_freed: *mut u64,
        out_heaps_freed: *mut u32,
    );
    fn larp_d3d12ma_cookie(res: *mut c_void) -> u64;
    #[cfg(test)]
    #[allow(dead_code)]
    fn larp_d3d12ma_info_key_equal(a: *const D3D12_RESOURCE_DESC, b: *const D3D12_RESOURCE_DESC) -> i32;
}

/// `larp_d3d12ma_create`'s flags (`d3d12ma/shim.cpp`).
const INFO_CACHE: u32 = 1;
const NARROW_SEARCH: u32 = 2;

/// Whether the device's answers for a description are kept, and a
/// texture's bytes taken from its placing.
fn info_cache() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    crate::perf_flags::env_bool(&ON, "LARP_TEXTURE_ALLOC_INFO_CACHE", "placed textures' allocation info asked once")
}

/// Whether the allocator's search of a heap looks only where a texture could fit.
fn narrow_search() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    crate::perf_flags::env_bool(&ON, "LARP_TEXHEAP_FAST_SEARCH", "placed textures' heap search narrowed")
}

fn allocator_flags() -> u32 {
    u32::from(info_cache()) * INFO_CACHE | u32::from(narrow_search()) * NARROW_SEARCH
}

/// Top-tier block sizes. Keep the branch's compact mode below a 10 GiB local budget.
const BLOCK: u64 = 64 << 20;
const BLOCK_COMPACT: u64 = 32 << 20;

fn select_block_size(override_mb: Option<&str>, tight_budget: bool) -> u64 {
    if let Some(raw) = override_mb
        && let Ok(mb) = raw.trim().parse::<u64>()
        && (8..=256).contains(&mb)
    {
        return mb << 20;
    }
    if tight_budget { BLOCK_COMPACT } else { BLOCK }
}

/// The allocator and its pools (the shim's `Heaps`), kept for the run.
struct Allocator {
    raw: *mut c_void,
    block: u64,
}
// SAFETY: D3D12 Memory Allocator's allocator is made for use from any
// thread (its own locks).
unsafe impl Send for Allocator {}
// SAFETY: as above.
unsafe impl Sync for Allocator {}

// LarpCity #4950: only cache a successfully constructed allocator so a transient
// creation failure is retried instead of permanently disabling placed textures.
static ALLOCATOR: OnceLock<Allocator> = OnceLock::new();
static ALLOCATOR_INIT: Mutex<()> = Mutex::new(());

fn allocator(host: &crate::host::Host) -> Option<&'static Allocator> {
    if let Some(a) = ALLOCATOR.get() {
        return Some(a);
    }
    // Query budget before taking the init lock to avoid any re-entrancy
    // through `cardmem::look() -> texheap::bytes()`.
    let override_mb = std::env::var("LARP_TEX_BLOCK_MB").ok();
    let block = select_block_size(override_mb.as_deref(), crate::cardmem::tight_budget());
    let _guard = ALLOCATOR_INIT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(a) = ALLOCATOR.get() {
        return Some(a);
    }
    // SAFETY: plain queries and object creation; the allocator holds the device
    // and the adapter it is given.
    let made = unsafe {
        (|| -> windows::core::Result<Allocator> {
            let adapter: IDXGIAdapter = CreateDXGIFactory2::<IDXGIFactory4>(DXGI_CREATE_FACTORY_FLAGS(0))?
                .EnumAdapterByLuid(host.device.GetAdapterLuid())?;
            let mut allocator = std::ptr::null_mut();
            larp_d3d12ma_create(host.device.as_raw(), adapter.as_raw(), block, allocator_flags(), &mut allocator).ok()?;
            Ok(Allocator { raw: allocator, block })
        })()
    };
    match made {
        Ok(allocator) => {
            tracing::info!(
                "placed textures: host textures cut from D3D12 Memory Allocator's size-segregated pools \
                 (top block {} MiB)",
                block >> 20
            );
            let _ = ALLOCATOR.set(allocator);
            ALLOCATOR.get()
        }
        Err(e) => {
            tracing::error!(error = %e, "placed textures: allocator creation failed (will retry on next texture)");
            None
        }
    }
}

/// A host texture of `desc` (the host's layout) in `state`, placed in a
/// piece of a heap of the allocator's (module comment: whether one may be
/// made for it). `None`, said once, if the allocator or the host refuses
/// it.
#[track_caller]
pub(crate) fn texture(
    host: &crate::host::Host,
    desc: *const D3D12_RESOURCE_DESC,
    state: D3D12_RESOURCE_STATES,
) -> Option<(ID3D12Resource, u64)> {
    if crate::host::lost() {
        return None;
    }
    let allocator = allocator(host)?;
    let mut texture = std::ptr::null_mut();
    let (mut bytes, mut how, mut saved, mut cookie) = (0u64, 0u32, 0u64, 0u64);
    let grow = crate::cardmem::may_grow(allocator.block);
    // SAFETY: the allocator and the device are live; `desc` is a whole
    // description the caller holds; the out pointers are ours.
    let made = unsafe {
        larp_d3d12ma_texture(
            allocator.raw,
            host.device.as_raw(),
            desc,
            state.0,
            grow.into(),
            &mut texture,
            &mut bytes,
            &mut how,
            &mut saved,
            &mut cookie,
        )
    };
    if made.is_err() || texture.is_null() {
        if made.is_err() && crate::host::creation_lost(&made.into(), "a placed texture's creation") {
            return None;
        }
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            tracing::error!(
                error = %windows::core::Error::from(made),
                bytes,
                "placed textures: a host texture could not be placed in a heap: none is made (said once)"
            );
        });
        return None;
    }
    match how & 3 {
        1 => crate::cardmem::add(crate::cardmem::PAST_TARGET, 1),
        2 => crate::cardmem::add(crate::cardmem::OWN_HEAP, 1),
        _ => {}
    }
    crate::cardmem::add(crate::cardmem::PLACED, 1);
    if how & 4 != 0 {
        crate::cardmem::add(crate::cardmem::PLACED_SMALL, 1);
        crate::cardmem::add(crate::cardmem::PLACED_SMALL_SAVED, saved);
    }
    crate::made::at("texture placed in a heap", bytes);
    // SAFETY: a reference the call gave us.
    Some((unsafe { ID3D12Resource::from_raw(texture) }, bytes))
}

/// The bytes of the heaps on the card and, of them, those in pieces taken
/// (the allocator's own counts); `None` before the first texture. A piece
/// given back is free space of its heap, for the next texture: the heap
/// itself goes back to the system only when it is empty, so letting
/// textures go lowers the second figure and, as a rule, not the card's
/// memory in use.
pub(crate) fn bytes() -> Option<[u64; 2]> {
    let allocator = ALLOCATOR.get()?;
    let (mut heaps, mut taken) = (0u64, 0u64);
    // SAFETY: the allocator is live for the run; the out pointers are ours.
    unsafe { larp_d3d12ma_bytes(allocator.raw, &mut heaps, &mut taken) };
    Some([heaps, taken])
}

/// The pools' heaps, their count and bytes, and the bytes of all the
/// allocator's heaps (the rest are heaps of one texture); `None` before
/// the first texture. A pass over the heaps: for a line, not a frame.
pub(crate) fn blocks() -> Option<[u64; 3]> {
    let allocator = ALLOCATOR.get()?;
    let (mut count, mut pooled, mut all, mut taken) = (0u64, 0u64, 0u64, 0u64);
    // SAFETY: the allocator is live for the run; the out pointers are ours.
    unsafe {
        larp_d3d12ma_blocks(allocator.raw, &mut count, &mut pooled);
        larp_d3d12ma_bytes(allocator.raw, &mut all, &mut taken);
    }
    Some([count, pooled, all])
}

/// Unique D3D12MA defragmentation cookie of a placed non-RT texture, or `0` if
/// it is committed or in the RT/DS pool.
pub(crate) fn cookie_of(resource: &ID3D12Resource) -> u64 {
    // SAFETY: plain private-data query on a live COM resource.
    unsafe { larp_d3d12ma_cookie(resource.as_raw()) }
}

/// Active D3D12MA defragmentation pass handle (owned until [`defrag_end`]).
pub(crate) struct DefragPass {
    raw: *mut c_void,
    pub(crate) pool_idx: u32,
}

// SAFETY: `DefragPass` is only accessed under the host submission lock.
unsafe impl Send for DefragPass {}

/// Non-RT texture pool indices eligible for defragmentation (never pool 1, which
/// holds render/depth targets).
const DEFRAG_POOLS: [u32; 4] = [4, 3, 0, 2];

fn select_fragmented_pool(stats: &[(u32, u64, u64, u64, u64)]) -> Option<(u32, u64)> {
    stats
        .iter()
        .filter_map(|&(pool_idx, block_size, block_count, block_bytes, alloc_bytes)| {
            if block_size == 0 || block_count < 2 {
                return None;
            }
            let slack = block_bytes.saturating_sub(alloc_bytes);
            // Require at least one full block of slack so compaction can free a heap.
            (slack >= block_size).then_some((pool_idx, slack))
        })
        .max_by_key(|&(_, slack)| slack)
}

/// Picks the most fragmented non-RT D3D12MA texture pool with at least one full
/// block of reclaimable slack.
pub(crate) fn pick_fragmented_pool() -> Option<(u32, u64)> {
    let allocator = ALLOCATOR.get()?;
    let mut stats = [(0u32, 0u64, 0u64, 0u64, 0u64); DEFRAG_POOLS.len()];
    for (slot, &pool_idx) in stats.iter_mut().zip(&DEFRAG_POOLS) {
        let (mut block_size, mut block_count, mut block_bytes, mut alloc_bytes) = (0, 0, 0, 0);
        // SAFETY: allocator is live for the run; out pointers are ours.
        unsafe {
            larp_d3d12ma_pool_stats(
                allocator.raw,
                pool_idx,
                &mut block_size,
                &mut block_count,
                &mut block_bytes,
                &mut alloc_bytes,
            );
        }
        *slot = (pool_idx, block_size, block_count, block_bytes, alloc_bytes);
    }
    select_fragmented_pool(&stats)
}

/// Begins a bounded D3D12MA defragmentation pass on `pool_idx`, returning the
/// active pass handle and candidate moves (all defaulted to `IGNORE`).
pub(crate) fn defrag_begin(pool_idx: u32, max_bytes: u64, max_allocs: u32) -> Option<(DefragPass, Vec<DefragCandidate>)> {
    let allocator = ALLOCATOR.get()?;
    let cap = max_allocs.clamp(1, 64) as usize;
    let mut moves = vec![DefragCandidate::default(); cap];
    let mut pass_raw = std::ptr::null_mut();
    let mut count = 0u32;
    // SAFETY: allocator is live; `moves` has length `cap`; out pointers are ours.
    let hr = unsafe {
        larp_d3d12ma_defrag_begin(
            allocator.raw,
            pool_idx,
            max_bytes,
            max_allocs,
            &mut pass_raw,
            moves.as_mut_ptr(),
            cap as u32,
            &mut count,
        )
    };
    if pass_raw.is_null() || hr.is_err() {
        return None;
    }
    moves.truncate(count as usize);
    Some((DefragPass { raw: pass_raw, pool_idx }, moves))
}

/// Creates a placed destination texture for `move_idx` in `D3D12_RESOURCE_STATE_COPY_DEST`
/// and marks the move `COPY` in D3D12MA.
pub(crate) fn defrag_prepare(
    host: &crate::host::Host,
    pass: &mut DefragPass,
    move_idx: u32,
    old_res: &ID3D12Resource,
) -> Option<ID3D12Resource> {
    let mut new_raw = std::ptr::null_mut();
    // SAFETY: live device, active pass, and live source resource.
    let hr = unsafe { larp_d3d12ma_defrag_prepare(host.device.as_raw(), pass.raw, move_idx, old_res.as_raw(), &mut new_raw) };
    if hr.is_err() || new_raw.is_null() {
        return None;
    }
    // SAFETY: fresh COM reference returned by `CreatePlacedResource`.
    Some(unsafe { ID3D12Resource::from_raw(new_raw) })
}

/// Finishes a defragmentation pass after the GPU has finished reading all old
/// source resources and Rust has dropped them, freeing emptied D3D12 heaps back
/// to Windows.
pub(crate) fn defrag_end(pass: DefragPass) -> DefragStats {
    defrag_finish(pass, false)
}

/// Cancels all prepared moves in a defragmentation pass (leaving source
/// allocations untouched) and releases the pass context safely.
pub(crate) fn defrag_abort(pass: DefragPass) {
    let _ = defrag_finish(pass, true);
}

fn defrag_finish(pass: DefragPass, abort: bool) -> DefragStats {
    let Some(allocator) = ALLOCATOR.get() else {
        return DefragStats::default();
    };
    let mut stats = DefragStats::default();
    // SAFETY: allocator is live and `pass.raw` is consumed once here.
    unsafe {
        larp_d3d12ma_defrag_end(
            allocator.raw,
            pass.raw,
            abort.into(),
            &mut stats.bytes_moved,
            &mut stats.bytes_freed,
            &mut stats.heaps_freed,
        );
    }
    stats
}

#[cfg(test)]
mod tests {
    use super::{BLOCK, BLOCK_COMPACT, select_block_size, select_fragmented_pool};

    #[test]
    fn heap_block_override_is_bounded() {
        assert_eq!(select_block_size(None, true), BLOCK_COMPACT);
        assert_eq!(select_block_size(None, false), BLOCK);
        assert_eq!(select_block_size(Some(" 8 "), false), 8 << 20);
        assert_eq!(select_block_size(Some("256"), true), 256 << 20);
        assert_eq!(select_block_size(Some("7"), true), BLOCK_COMPACT);
        assert_eq!(select_block_size(Some("257"), false), BLOCK);
    }

    #[test]
    fn selects_most_fragmented_pool_with_full_block_of_slack() {
        let mb = 1u64 << 20;
        let stats = [
            (4, 16 * mb, 1, 16 * mb, 2 * mb),  // only 1 block -> cannot free a heap
            (3, 16 * mb, 4, 64 * mb, 50 * mb), // 14 MiB slack < 16 MiB block
            (0, 8 * mb, 5, 40 * mb, 20 * mb),  // 20 MiB slack >= 8 MiB block
            (2, 4 * mb, 6, 24 * mb, 10 * mb),  // 14 MiB slack >= 4 MiB block
        ];
        assert_eq!(select_fragmented_pool(&stats), Some((0, 20 * mb)));
    }
}
