// The layer's use of D3D12 Memory Allocator (D3D12MemAlloc.h, D3D12MemAlloc.cpp: AMD's, v3.3.0, as
// released; LICENSE.txt, NOTICES.txt), as C functions for `larp_gpu::texheap`.
//
// A texture is placed in a piece of a heap in one of the allocator's pools. Render and depth
// targets have a separate pool for the lowest resource heap tier. The non-target pools are
// separated by size and alignment.
// The pools have a fixed heap size. That is what keeps the allocator's own budget rule out: in its
// default pools, and in a pool that sizes its heaps itself, an allocation made while the process is
// over the system's budget gets a heap of its own before the heaps there are looked at
// (`CalcAllocationParams`, `AllocateMemory`), so their free space is never taken again and every
// texture is a heap. A pool with a fixed heap size has no such path. Whether a pool may make a heap
// is the caller's word (`grow`).
//
// A small texture is placed on 4 KiB where the host allows it (`on_4k`): at the default alignment
// every texture takes a multiple of 64 KiB, and most streamed textures are smaller than that. The
// allocator asks for it only on its own `CreateResource` path, which would own the texture; here
// the caller's `AllocateMemory` is given the sizes the device answers. These textures have heaps of
// their own: tens of thousands of pieces of a few KiB, taken and given back among pieces of
// megabytes, leave free space in which no large texture fits, and a heap is then made for one with
// hundreds of megabytes free (a drive as a Series S: 12 heaps made so with 600 to 870 MB free).
//
// The piece is the texture's private data, so it goes back to the allocator when the host destroys
// the texture, whoever held it last.
#include "D3D12MemAlloc.h"
#include <algorithm>
#include <atomic>
#include <cstring>
#include <mutex>
#include <shared_mutex>
#include <unordered_map>
#include <vector>

// {5C2E8E1B-93F4-4B0C-A6D1-3E7F0B2A9C44}
static const GUID PIECE = { 0x5c2e8e1b, 0x93f4, 0x4b0c, { 0xa6, 0xd1, 0x3e, 0x7f, 0x0b, 0x2a, 0x9c, 0x44 } };

namespace D3D12MA {
// D3D12MemAlloc.cpp: the TLSF worst-case search narrowed to the lists that can hold the allocation.
extern std::atomic<bool> g_LarpTlsfNarrowSearch;
}

// `larp_d3d12ma_create`'s flags.
static const UINT32 LARP_D3D12MA_INFO_CACHE = 1;
static const UINT32 LARP_D3D12MA_NARROW_SEARCH = 2;

// A description as a key: every field, no padding.
struct InfoKey {
    UINT64 words[6];
    bool operator==(const InfoKey& other) const { return std::memcmp(words, other.words, sizeof words) == 0; }
};

struct InfoKeyHash {
    size_t operator()(const InfoKey& key) const {
        UINT64 h = 0xcbf29ce484222325ull;
        for (UINT64 w : key.words) {
            h ^= w;
            h *= 0x100000001b3ull;
            h ^= h >> 29;
        }
        return static_cast<size_t>(h);
    }
};

static InfoKey key_of(const D3D12_RESOURCE_DESC* d) {
    InfoKey k;
    k.words[0] = static_cast<UINT64>(d->Dimension) | static_cast<UINT64>(d->Layout) << 32;
    k.words[1] = d->Alignment;
    k.words[2] = d->Width;
    k.words[3] = static_cast<UINT64>(d->Height) | static_cast<UINT64>(d->DepthOrArraySize) << 32 |
                 static_cast<UINT64>(d->MipLevels) << 48;
    k.words[4] = static_cast<UINT64>(d->Format) | static_cast<UINT64>(d->Flags) << 32;
    k.words[5] = static_cast<UINT64>(d->SampleDesc.Count) | static_cast<UINT64>(d->SampleDesc.Quality) << 32;
    return k;
}

// The most descriptions kept; past it the cache starts again.
static const size_t INFO_KEPT = 16384;

struct Heaps {
    bool cache = false;
    std::shared_mutex infoLock;
    std::unordered_map<InfoKey, D3D12_RESOURCE_ALLOCATION_INFO, InfoKeyHash> infos;
    D3D12MA::Allocator* allocator;
    // Size-segregated pools to bound external fragmentation:
    // [0] medium non-RT (<= 1 MiB, 64 KiB aligned)       -> block / 2 (16 MiB on 8 GB, 32 MiB on 12+ GB)
    // [1] RT / DS targets (<= block)                      -> block     (32 MiB on 8 GB, 64 MiB on 12+ GB)
    // [2] tiny 4 KiB-aligned non-RT (<= 128 KiB)          -> block / 4 (8 MiB on 8 GB, 16 MiB on 12+ GB)
    // [3] large non-RT (1 MiB < size <= 4 MiB)            -> block / 2 (16 MiB on 8 GB, 32 MiB on 12+ GB)
    // [4] xlarge non-RT (> 4 MiB)                       -> block     (32 MiB on 8 GB, 64 MiB on 12+ GB)
    // In compact mode the xlarge pool still covers a full 4K BC7 mip chain (~21 MiB).
    // With larger blocks, non-RT textures above 16 MiB use dedicated heaps.
    D3D12MA::Pool* pools[5];
    UINT64 pool_block_sizes[5];
    UINT64 block;
    std::atomic<UINT64> next_cookie;
    std::mutex defrag_mu;
    std::atomic<bool> defrag_active;
    int defrag_pool;
    std::vector<D3D12MA::Allocation*> deferred_frees;
};

// Ref-counted COM wrapper attached to placed textures via `PIECE` private data.
// Defers `D3D12MA::Allocation::Release()` for allocations belonging to a pool
// currently inside a `BeginPass`..`EndPass` defragmentation window.
class PieceObj final : public IUnknown {
public:
    Heaps* heaps;
    D3D12MA::Allocation* alloc;
    UINT32 pool_idx;
    UINT64 cookie;

    PieceObj(Heaps* h, D3D12MA::Allocation* a, UINT32 p, UINT64 c)
        : heaps(h), alloc(a), pool_idx(p), cookie(c), refs(1) {}

    HRESULT STDMETHODCALLTYPE QueryInterface(REFIID riid, void** ppv) override {
        if (!ppv) return E_POINTER;
        if (riid == __uuidof(IUnknown)) {
            AddRef();
            *ppv = static_cast<IUnknown*>(this);
            return S_OK;
        }
        *ppv = nullptr;
        return E_NOINTERFACE;
    }

    ULONG STDMETHODCALLTYPE AddRef() override {
        return refs.fetch_add(1, std::memory_order_relaxed) + 1;
    }

    ULONG STDMETHODCALLTYPE Release() override {
        const ULONG left = refs.fetch_sub(1, std::memory_order_acq_rel) - 1;
        if (left == 0) {
            bool deferred = false;
            if (pool_idx < 5 && heaps->defrag_active.load(std::memory_order_acquire)) {
                std::lock_guard<std::mutex> lock(heaps->defrag_mu);
                if (heaps->defrag_pool == static_cast<int>(pool_idx)) {
                    heaps->deferred_frees.push_back(alloc);
                    deferred = true;
                }
            }
            if (!deferred) {
                alloc->Release();
            }
            delete this;
        }
        return left;
    }

private:
    std::atomic<ULONG> refs;
};

static const UINT64 MEDIUM_MOST = 1ULL << 20;   // 1 MiB
static const UINT64 LARGE_MOST  = 4ULL << 20;   // 4 MiB
static const UINT64 XLARGE_MOST = 16ULL << 20;  // 16 MiB

static D3D12_HEAP_FLAGS holds(int target) {
    return target ? D3D12_HEAP_FLAG_ALLOW_ONLY_RT_DS_TEXTURES : D3D12_HEAP_FLAG_ALLOW_ONLY_NON_RT_DS_TEXTURES;
}

// The allocator and its size-segregated pools of heaps.
extern "C" HRESULT larp_d3d12ma_create(ID3D12Device* device, IDXGIAdapter* adapter, UINT64 block, UINT32 flags, Heaps** heaps) {
    *heaps = nullptr;
    D3D12MA::ALLOCATOR_DESC desc = {};
    desc.pDevice = device;
    desc.pAdapter = adapter;
    // A heap is not zeroed at its making: a piece holds what the texture before it held anyway.
    desc.Flags = D3D12MA::ALLOCATOR_FLAG_DEFAULT_POOLS_NOT_ZEROED;
    Heaps* made = new Heaps();
    made->allocator = nullptr;
    for (int i = 0; i < 5; ++i) {
        made->pools[i] = nullptr;
        made->pool_block_sizes[i] = 0;
    }
    made->block = block;
    made->cache = (flags & LARP_D3D12MA_INFO_CACHE) != 0;
    D3D12MA::g_LarpTlsfNarrowSearch.store((flags & LARP_D3D12MA_NARROW_SEARCH) != 0, std::memory_order_relaxed);
    made->next_cookie.store(1, std::memory_order_relaxed);
    made->defrag_active.store(false, std::memory_order_relaxed);
    made->defrag_pool = -1;
    const UINT64 tiny_block = block >= (16ULL << 20) ? (block / 4) : block;
    const UINT64 med_block  = block >= (16ULL << 20) ? (block / 2) : block;
    const UINT64 block_sizes[5] = { med_block, block, tiny_block, med_block, block };
    HRESULT hr = D3D12MA::CreateAllocator(&desc, &made->allocator);
    for (int i = 0; SUCCEEDED(hr) && i < 5; ++i) {
        D3D12MA::POOL_DESC pool = {};
        pool.Flags = D3D12MA_RECOMMENDED_POOL_FLAGS;
        pool.HeapProperties.Type = D3D12_HEAP_TYPE_DEFAULT;
        pool.HeapFlags = holds(i == 1) | D3D12MA_RECOMMENDED_HEAP_FLAGS;
        pool.BlockSize = block_sizes[i];
        made->pool_block_sizes[i] = block_sizes[i];
        hr = made->allocator->CreatePool(&pool, &made->pools[i]);
    }
    if (FAILED(hr)) {
        for (D3D12MA::Pool* pool : made->pools)
            if (pool) pool->Release();
        if (made->allocator) made->allocator->Release();
        delete made;
        return hr;
    }
    *heaps = made;
    return S_OK;
}

// The most a texture takes at the default alignment for the small alignment to be asked for it.
// The host allows 4 KiB for a texture whose most detailed level is 64 KiB at most, and such a
// texture with all its levels takes under 128 KiB; the device says whether one asked is allowed.
static const UINT64 SMALL_MOST = 128 << 10;

// DirectX-Headers exposes the COM return buffer explicitly on Windows GNU.
static D3D12_RESOURCE_ALLOCATION_INFO ask_device(ID3D12Device* device, const D3D12_RESOURCE_DESC* desc) {
#if defined(_MSC_VER) || !defined(_WIN32)
    return device->GetResourceAllocationInfo(0, 1, desc);
#else
    D3D12_RESOURCE_ALLOCATION_INFO info;
    return *device->GetResourceAllocationInfo(&info, 0, 1, desc);
#endif
}

// What `desc` takes, cached by description when `heaps->cache` is on.
static D3D12_RESOURCE_ALLOCATION_INFO allocation_info(Heaps* heaps, ID3D12Device* device,
                                                      const D3D12_RESOURCE_DESC* desc) {
    if (!heaps->cache) return ask_device(device, desc);
    const InfoKey key = key_of(desc);
    {
        std::shared_lock<std::shared_mutex> read(heaps->infoLock);
        auto found = heaps->infos.find(key);
        if (found != heaps->infos.end()) return found->second;
    }
    const D3D12_RESOURCE_ALLOCATION_INFO info = ask_device(device, desc);
    if (info.SizeInBytes == UINT64_MAX) return info;
    try {
        std::unique_lock<std::shared_mutex> write(heaps->infoLock);
        if (heaps->infos.size() >= INFO_KEPT) heaps->infos.clear();
        heaps->infos.emplace(key, info);
    } catch (...) {
        // Not kept: asked again next time.
    }
    return info;
}

// The cache's answer for `desc` against the device's: for the layer's tests.
extern "C" int larp_d3d12ma_info_key_equal(const D3D12_RESOURCE_DESC* a, const D3D12_RESOURCE_DESC* b) {
    return key_of(a) == key_of(b) ? 1 : 0;
}

// What `desc` takes placed on 4 KiB, where that is allowed and is less than `whole` (what it takes
// at the default alignment): `desc` then names that alignment, as the placed texture's description
// must. Not for a target (the host allows those only the default) nor a texture of several samples.
// A host that cannot place on 4 KiB answers with the default alignment, with a size made larger so
// that it can align the texture itself (vkd3d-proton, where the driver wants more), or with no
// size: each leaves `desc` as it was.
static bool on_4k(Heaps* heaps, ID3D12Device* device, D3D12_RESOURCE_DESC* desc, D3D12_RESOURCE_ALLOCATION_INFO* whole) {
    if (whole->SizeInBytes > SMALL_MOST || desc->Alignment != 0 || desc->SampleDesc.Count != 1 ||
        desc->Layout != D3D12_TEXTURE_LAYOUT_UNKNOWN || desc->Dimension == D3D12_RESOURCE_DIMENSION_BUFFER ||
        (desc->Flags & (D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET | D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL)))
        return false;
    desc->Alignment = D3D12_SMALL_RESOURCE_PLACEMENT_ALIGNMENT;
    const D3D12_RESOURCE_ALLOCATION_INFO on = allocation_info(heaps, device, desc);
    if (on.SizeInBytes != UINT64_MAX && on.Alignment == D3D12_SMALL_RESOURCE_PLACEMENT_ALIGNMENT &&
        on.SizeInBytes < whole->SizeInBytes) {
        *whole = on;
        return true;
    }
    desc->Alignment = 0;
    return false;
}

// A texture of `desc` in `state`, placed in a piece of `info`'s size and alignment (what the device
// answered for `desc`) of a heap, of the pool of the textures on 4 KiB with `on_small`; `how` as
// `larp_d3d12ma_texture`'s, without the 4.
static HRESULT place(Heaps* heaps, ID3D12Device* device, const D3D12_RESOURCE_DESC* desc,
                     const D3D12_RESOURCE_ALLOCATION_INFO* info, bool on_small, D3D12_RESOURCE_STATES state, BOOL grow,
                     ID3D12Resource** texture, UINT32* how, UINT64* out_cookie) {
    *texture = nullptr;
    *how = 0;
    if (out_cookie) *out_cookie = 0;
    const int target = (desc->Flags & (D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET | D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL)) != 0;
    D3D12MA::Allocation* piece = nullptr;
    HRESULT hr;
    UINT32 chosen_pool = UINT32_MAX;
    const UINT64 compact_block = 32ULL << 20;
    const UINT64 committed_over = target || heaps->block <= compact_block ? heaps->block : XLARGE_MOST;
    if (info->SizeInBytes > committed_over || desc->SampleDesc.Count > 1) {
        D3D12MA::ALLOCATION_DESC own = {};
        own.HeapType = D3D12_HEAP_TYPE_DEFAULT;
        own.ExtraHeapFlags = holds(target);
        own.Flags = D3D12MA::ALLOCATION_FLAG_COMMITTED;
        hr = heaps->allocator->AllocateMemory(&own, info, &piece);
        *how = 2;
    } else {
        int pool_idx;
        if (target) {
            pool_idx = 1;
        } else if (on_small) {
            pool_idx = 2;
        } else if (info->SizeInBytes <= MEDIUM_MOST) {
            pool_idx = 0;
        } else if (info->SizeInBytes <= LARGE_MOST) {
            pool_idx = 3;
        } else {
            pool_idx = 4;
        }
        chosen_pool = static_cast<UINT32>(pool_idx);
        D3D12MA::ALLOCATION_DESC in = {};
        in.CustomPool = heaps->pools[pool_idx];
        in.Flags = D3D12MA::ALLOCATION_FLAG_STRATEGY_MIN_MEMORY |
                   (grow ? D3D12MA::ALLOCATION_FLAG_NONE : D3D12MA::ALLOCATION_FLAG_NEVER_ALLOCATE);
        hr = heaps->allocator->AllocateMemory(&in, info, &piece);
        if (FAILED(hr) && !grow) {
            in.Flags = D3D12MA::ALLOCATION_FLAG_STRATEGY_MIN_MEMORY;
            hr = heaps->allocator->AllocateMemory(&in, info, &piece);
            *how = 1;
        }
    }
    if (FAILED(hr)) return hr;
    UINT64 cookie = 0;
    if (chosen_pool < 5 && chosen_pool != 1) {
        cookie = heaps->next_cookie.fetch_add(1, std::memory_order_relaxed);
        piece->SetPrivateData(reinterpret_cast<void*>(static_cast<uintptr_t>(cookie)));
    }
    hr = device->CreatePlacedResource(piece->GetHeap(), piece->GetOffset(), desc, state, nullptr, IID_PPV_ARGS(texture));
    if (SUCCEEDED(hr)) {
        PieceObj* obj = new PieceObj(heaps, piece, chosen_pool, cookie);
        hr = (*texture)->SetPrivateDataInterface(PIECE, obj);
        // The texture holds `obj` now (which owns `piece`); on failure `obj->Release()` frees `piece`.
        obj->Release();
    } else {
        piece->Release();
    }
    if (FAILED(hr) && *texture) {
        (*texture)->Release();
        *texture = nullptr;
        cookie = 0;
    }
    if (out_cookie) *out_cookie = cookie;
    return hr;
}

// A texture of `asked` in `state`, placed in a piece of a heap; `bytes` is the piece's size. With
// `grow` its pool may make a heap for it; without, it is placed in the heaps there are, and only
// where none has room is a heap made all the same (`how` 1: the texture is needed). A texture
// larger than a heap gets a heap of its own (`how` 2). `how` has 4 added for a texture placed on
// 4 KiB, and `saved` is what that took less than the default alignment would have. A texture the
// device said it places on 4 KiB and then does not is placed at the default alignment.
extern "C" HRESULT larp_d3d12ma_texture(Heaps* heaps, ID3D12Device* device, const D3D12_RESOURCE_DESC* asked,
                                           D3D12_RESOURCE_STATES state, BOOL grow, ID3D12Resource** texture,
                                           UINT64* bytes, UINT32* how, UINT64* saved, UINT64* cookie) {
    *texture = nullptr;
    *how = 0;
    *saved = 0;
    if (cookie) *cookie = 0;
    D3D12_RESOURCE_DESC desc = *asked;
    const D3D12_RESOURCE_ALLOCATION_INFO whole = allocation_info(heaps, device, &desc);
    if (whole.SizeInBytes == UINT64_MAX) return E_INVALIDARG;
    D3D12_RESOURCE_ALLOCATION_INFO info = whole;
    if (on_4k(heaps, device, &desc, &info)) {
        *bytes = info.SizeInBytes;
        if (SUCCEEDED(place(heaps, device, &desc, &info, true, state, grow, texture, how, cookie))) {
            *how += 4;
            *saved = whole.SizeInBytes - info.SizeInBytes;
            return S_OK;
        }
        desc.Alignment = 0;
    }
    *bytes = whole.SizeInBytes;
    return place(heaps, device, &desc, &whole, false, state, grow, texture, how, cookie);
}

// The bytes of the allocator's heaps of the card's own memory, and those of them in pieces taken (the
// allocator's own counts; no pass over its heaps).
extern "C" void larp_d3d12ma_bytes(Heaps* heaps, UINT64* all, UINT64* taken) {
    D3D12MA::Budget own = {};
    heaps->allocator->GetBudget(&own, nullptr);
    *all = own.Stats.BlockBytes;
    *taken = own.Stats.AllocationBytes;
}

// The pools' heaps: their count and bytes (a pass over them, for a line said now and then). What
// `larp_d3d12ma_bytes` counts beyond these bytes is in heaps of one texture.
extern "C" void larp_d3d12ma_blocks(Heaps* heaps, UINT64* count, UINT64* bytes) {
    *count = 0;
    *bytes = 0;
    for (D3D12MA::Pool* pool : heaps->pools) {
        D3D12MA::Statistics s = {};
        pool->GetStatistics(&s);
        *count += s.BlockCount;
        *bytes += s.BlockBytes;
    }
}

extern "C" void larp_d3d12ma_pool_stats(Heaps* heaps, UINT32 pool_idx, UINT64* block_size,
                                        UINT64* block_count, UINT64* block_bytes, UINT64* alloc_bytes) {
    *block_size = 0;
    *block_count = 0;
    *block_bytes = 0;
    *alloc_bytes = 0;
    if (!heaps || pool_idx >= 5 || !heaps->pools[pool_idx]) return;
    D3D12MA::Statistics s = {};
    heaps->pools[pool_idx]->GetStatistics(&s);
    *block_size = heaps->pool_block_sizes[pool_idx];
    *block_count = s.BlockCount;
    *block_bytes = s.BlockBytes;
    *alloc_bytes = s.AllocationBytes;
}

struct DefragPass {
    D3D12MA::DefragmentationContext* ctx;
    D3D12MA::DEFRAGMENTATION_PASS_MOVE_INFO pass;
    int pool_idx;
};

struct DefragCandidate {
    UINT32 index;
    UINT32 pad;
    UINT64 cookie;
    UINT64 bytes;
};

extern "C" HRESULT larp_d3d12ma_defrag_begin(Heaps* heaps, UINT32 pool_idx, UINT64 max_bytes, UINT32 max_allocs,
                                             DefragPass** out_pass, DefragCandidate* out_moves, UINT32 max_moves,
                                             UINT32* out_count) {
    *out_pass = nullptr;
    *out_count = 0;
    if (!heaps || pool_idx >= 5 || pool_idx == 1 || !heaps->pools[pool_idx]) return E_INVALIDARG;
    {
        std::lock_guard<std::mutex> lock(heaps->defrag_mu);
        if (heaps->defrag_pool >= 0) return E_FAIL;
        heaps->defrag_pool = static_cast<int>(pool_idx);
        heaps->defrag_active.store(true, std::memory_order_release);
    }

    D3D12MA::DEFRAGMENTATION_DESC desc = {};
    desc.Flags = D3D12MA::DEFRAGMENTATION_FLAG_ALGORITHM_FAST;
    desc.MaxBytesPerPass = max_bytes;
    desc.MaxAllocationsPerPass = max_allocs;

    D3D12MA::DefragmentationContext* ctx = nullptr;
    heaps->pools[pool_idx]->BeginDefragmentation(&desc, &ctx);
    D3D12MA::DEFRAGMENTATION_PASS_MOVE_INFO pass = {};
    HRESULT hr = ctx ? ctx->BeginPass(&pass) : E_FAIL;
    if (hr != S_FALSE || pass.MoveCount == 0) {
        if (ctx) ctx->Release();
        std::vector<D3D12MA::Allocation*> to_free;
        {
            std::lock_guard<std::mutex> lock(heaps->defrag_mu);
            heaps->defrag_pool = -1;
            heaps->defrag_active.store(false, std::memory_order_release);
            to_free.swap(heaps->deferred_frees);
        }
        for (D3D12MA::Allocation* a : to_free) a->Release();
        return SUCCEEDED(hr) ? S_OK : hr;
    }

    UINT32 written = 0;
    for (UINT32 i = 0; i < pass.MoveCount; ++i) {
        // Safe by default: only moves explicitly prepared by Rust become COPY.
        pass.pMoves[i].Operation = D3D12MA::DEFRAGMENTATION_MOVE_OPERATION_IGNORE;
        const UINT64 cookie = static_cast<UINT64>(reinterpret_cast<uintptr_t>(pass.pMoves[i].pSrcAllocation->GetPrivateData()));
        if (cookie != 0 && written < max_moves) {
            out_moves[written].index = i;
            out_moves[written].pad = 0;
            out_moves[written].cookie = cookie;
            out_moves[written].bytes = pass.pMoves[i].pSrcAllocation->GetSize();
            ++written;
        }
    }
    *out_count = written;
    *out_pass = new DefragPass{ ctx, pass, static_cast<int>(pool_idx) };
    return S_FALSE;
}

extern "C" HRESULT larp_d3d12ma_defrag_prepare(ID3D12Device* device, DefragPass* dp, UINT32 move_idx,
                                               ID3D12Resource* old_res, ID3D12Resource** out_new_res) {
    *out_new_res = nullptr;
    if (!device || !dp || !old_res || move_idx >= dp->pass.MoveCount) return E_INVALIDARG;
    D3D12MA::DEFRAGMENTATION_MOVE& move = dp->pass.pMoves[move_idx];

    IUnknown* unk = nullptr;
    UINT sz = sizeof(unk);
    HRESULT hr = old_res->GetPrivateData(PIECE, &sz, &unk);
    if (FAILED(hr) || !unk) {
        if (unk) unk->Release();
        return E_FAIL;
    }
    PieceObj* piece = static_cast<PieceObj*>(unk);
    if (piece->alloc != move.pSrcAllocation) {
        unk->Release();
        return E_FAIL;
    }

    const D3D12_RESOURCE_DESC desc = old_res->GetDesc();
    hr = device->CreatePlacedResource(
        move.pDstTmpAllocation->GetHeap(),
        move.pDstTmpAllocation->GetOffset(),
        &desc,
        D3D12_RESOURCE_STATE_COPY_DEST,
        nullptr,
        IID_PPV_ARGS(out_new_res));
    if (SUCCEEDED(hr)) {
        hr = (*out_new_res)->SetPrivateDataInterface(PIECE, piece);
        if (SUCCEEDED(hr)) {
            move.Operation = D3D12MA::DEFRAGMENTATION_MOVE_OPERATION_COPY;
        } else {
            (*out_new_res)->Release();
            *out_new_res = nullptr;
        }
    }
    unk->Release();
    return hr;
}

extern "C" void larp_d3d12ma_defrag_end(Heaps* heaps, DefragPass* dp, BOOL abort_moves, UINT64* out_bytes_moved,
                                        UINT64* out_bytes_freed, UINT32* out_heaps_freed) {
    if (out_bytes_moved) *out_bytes_moved = 0;
    if (out_bytes_freed) *out_bytes_freed = 0;
    if (out_heaps_freed) *out_heaps_freed = 0;
    if (!heaps || !dp) return;

    std::vector<D3D12MA::Allocation*> remaining;
    {
        std::lock_guard<std::mutex> lock(heaps->defrag_mu);
        for (UINT32 i = 0; i < dp->pass.MoveCount; ++i) {
            if (abort_moves) {
                dp->pass.pMoves[i].Operation = D3D12MA::DEFRAGMENTATION_MOVE_OPERATION_IGNORE;
            }
            D3D12MA::Allocation* src = dp->pass.pMoves[i].pSrcAllocation;
            auto it = std::find(heaps->deferred_frees.begin(), heaps->deferred_frees.end(), src);
            if (it != heaps->deferred_frees.end()) {
                dp->pass.pMoves[i].Operation = D3D12MA::DEFRAGMENTATION_MOVE_OPERATION_DESTROY;
                heaps->deferred_frees.erase(it);
            }
        }
        (void)dp->ctx->EndPass(&dp->pass);
        D3D12MA::DEFRAGMENTATION_STATS stats = {};
        dp->ctx->GetStats(&stats);
        if (out_bytes_moved) *out_bytes_moved = stats.BytesMoved;
        if (out_bytes_freed) *out_bytes_freed = stats.BytesFreed;
        if (out_heaps_freed) *out_heaps_freed = stats.HeapsFreed;
        dp->ctx->Release();
        delete dp;
        heaps->defrag_pool = -1;
        heaps->defrag_active.store(false, std::memory_order_release);
        remaining.swap(heaps->deferred_frees);
    }
    for (D3D12MA::Allocation* a : remaining) {
        a->Release();
    }
}

extern "C" UINT64 larp_d3d12ma_cookie(ID3D12Resource* res) {
    if (!res) return 0;
    IUnknown* unk = nullptr;
    UINT sz = sizeof(unk);
    if (FAILED(res->GetPrivateData(PIECE, &sz, &unk)) || !unk) {
        if (unk) unk->Release();
        return 0;
    }
    const UINT64 cookie = static_cast<PieceObj*>(unk)->cookie;
    unk->Release();
    return cookie;
}
