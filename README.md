# Allan

**Allan** is an independent Windows x64 compatibility layer (`allan.exe`) and Material Design 3 Tauri v2 launcher (`Allan Launcher`) for running Xbox Series titles natively via Direct3D 12 — built on the [**VODKA**](https://github.com/skuza-oss/vodka) and [**`larp`**](https://github.com/larpcity/larp) foundation, and engineered with exclusive low-level GPU, shader-compiler, VRAM, and UI innovations tailored for **8 GB & non-ReBAR GPUs**, **high-efficiency DXIL execution**, and a **clean modern desktop & in-game experience**.

**[Latest Release (`allan_win64.zip`)](https://github.com/LadrilloEnBici/Allan/releases/latest)** · **[Changelog](CHANGELOG.md)** · **[Technical Notes](MANU.md)** · **[Issues & Feedback](https://github.com/LadrilloEnBici/Allan/issues)**

> **Legal & Hygiene Notice:** This repository and its releases contain **no original game files, game code, game assets, saves, caches, or proprietary SDK binaries** (NVIDIA DLSS/Streamline, AMD FSR, Intel XeSS, MFG-Unlocker). Supply your own copy of the Xbox Series title and install external runtimes on demand (SHA-256 verified) under their respective license terms. Allan is independent of the game's developer and publisher.

---

## Allan Exclusive Features

### Low-Level GPU & Memory Architecture
- **Virtual-ReBAR GDDR6 Shadow Engine (`vbar.rs`):** Brings Resizeable-BAR-class GDDR6 bandwidth to non-ReBAR GPUs (such as RTX 20 and GTX 16 cards) via two mechanisms:
  - Dual-backed `UPLOAD` + `DEFAULT` GDDR6 list scratch chunks (capped via `LARP_VBAR_SCRATCH_MB`) enabling GPU-side `fill_late` directly from VRAM instead of stalling over PCIe.
  - Lock-free 4 KiB dirty-page GDDR6 shadow buffers for `t253`, `t254`, `t255`, and `LIVE_SLAB` so hot descriptor and indirection reads stay in local VRAM.
- **Zero-Indirection Descriptor Tables (Inline 2-Bit `shift` Tagging in `t252`):** Packs raw-view byte-alignment shifts (`0 / 4 / 8 / 12`) directly into unused bits `29..=30` of `SLOT_TABLES` (`t252`). Table-only translated shaders eliminate per-buffer `rawBufferLoad(t253)` indirections and shrink their root signatures, while automatically preserving `t253` compatibility for external `shader-replace` `.dxil` packs.
- **Turing / Ampere / Ada Uniform Datapath Unlock:** Promotes `t253`, `t254`, and `t255` root SRVs to `D3D12_ROOT_DESCRIPTOR_FLAG_DATA_STATIC_WHILE_SET_AT_EXECUTE` when backed by Virtual-ReBAR, allowing NVIDIA's hardware uniform datapath (`ULDG` / `UR0..UR63`) to hoist scalar metadata out of VGPRs.
- **Asynchronous World BLAS Compaction:** Compacts static rehydrated world BLASes asynchronously in `SLABS` (`PREFER_FAST_TRACE` + `ALLOW_COMPACTION` + `FORCE_OPAQUE`), trimming RT VRAM usage and improving BVH traversal throughput without blocking the render thread.
- **TLAS Rear-Cone & Distance Culling:** Filters small off-camera props behind the view cone and distant geometry beyond configurable RT radius limits (`rt_max_dist`) before TLAS submission.

### DXIL Shader Compiler (`larp-shader`)
- **Native SM 6.2 `half` (`f16`) DXIL Pipeline:** Emits native 16-bit IEEE half-precision instructions (`HFMA2` double-rate throughput on Turing/Ampere/Ada/RDNA) alongside branchless, unpoisoned `RayQuery` `fast-math` lowering.
- **Generalized Wave64 → Wave32 `Alike` & Automatic Barrier Fusion:** Automatically proves single-wave uniformity (`group <= 64`, `LARP_WAVE32_ALIKE`) with VOP2 FP16/dot in-place accumulator safety, and fuses adjacent `v_readlane_b32` cross-lane reads into batched LDS transfers (`LARP_WAVE32_BATCH_READS`, bounded by a 1 KiB LDS cap) to cut shader barriers.
- **VGPR / Register Pressure Reduction:**
  - **Pure Code Sinking (`sink_pure_to_use`):** Sinks pure single-lane ALU/address computations down the dominator tree to the lowest common dominator of their uses with strict loop and register-pressure guards.
  - **Register-Aware Loop Hoisting (`hoist_loop_invariant`):** Avoids hoisting zero-cost / hardware-folded ops (`Bitcast`, `Extract`, immediate offsets/masks/shifts) out of loops unless they feed a non-trivial hoisted expression.

### Material Design 3 Desktop Launcher & TrueType SDF In-Game Overlay
- **Material Design 3 Dark Tonal Launcher (`Allan Launcher v44.exe`):** Single-layer M3 Dark Tonal architecture with crisp typography using offline-bundled SIL OFL **Plus Jakarta Sans** and **JetBrains Mono**, preserving Allan's signature coral, sky-blue, Vice-magenta, and plum-violet visual identity.
- **Embedded TrueType + SDF In-Game Overlay (`F9` / `F10`):** Renders crisp 65-level anti-aliased TrueType glyphs via Windows GDI (`GetGlyphOutlineW(GGO_GRAY8_BITMAP)`) with zero per-frame GPU atlas cost, SDF anti-aliased rounded active row pills, rounded tonal `F10` tab pills, `LIVE` / `RESTART` status chips, pill choice editors, M3 progress meters, and rounded-top `F9` frametime graphs.
- **Real-Time GPU Gamma & Shadow Lift (with FG Parity):** Adjust dark shadow visibility and gamma live on the 3D scene plane — mirrored identically onto Streamline Frame Generation hudless planes without washing out menus or HUD elements.
- **Hardware Auto-Config & Tailored Series S Profiles:** One-click **`Balanced`** and **`High FPS`** auto-configuration tuned to your detected GPU, VRAM, and CPU cores, alongside dedicated **`1660 RT On (S)`** (default baseline) and **`1660 No-RT (S)`** presets.
- **Console Mode, Savegame Profiles & Custom Loading Screens:**
  - **Launcher Console Mode** releases WebView2 VRAM/RAM while the game is running.
  - **Savegame Profiles (`default`, `profile-2`, `profile-3`)** with automatic save backups.
  - **Immediate Dismissible Loading Screens (`loading/`):** Cover-fitted `.png`/`.jpg`/`.bmp`/`.gif`/`.tif` slideshow across 16:9, 21:9, and 32:9 SDR/HDR displays (dismissible with `Esc` / `F8`) and instantly freed when the 3D world renders.

---

## Core Engine, Upscaling & Stability Features

### 8 GB VRAM & System RAM Engineering
- **VRAM Guard (`Off` / `8 GB Balanced` / `8 GB Aggressive`):** Caps `--card-budget`, tunes retained mips and texture blocks, applies hysteresis-guarded Dynamic Auto-Mip Clamping, and runs emergency kept-mip purges.
- **Anti-Thrash D3D12MA Defragmentation:** Cooldown and 1 MiB minimum-move threshold eliminate gratuitous GPU queue syncs during normal play, paired with O(1) full-heap rejection and immediate staged-view release.
- **Lazy 256 MiB RT `positions` Pool (`LARP_RT_POSITIONS=auto`):** Keeps RT scratch footprint lean on `<9 GiB` GPUs and avoids allocating RT pools when RT is disabled.
- **Cold L0 Buffer Offload (`LARP_OFFLOAD_COLD_L0=1`):** Demotes cold read-only static buffers to system RAM (`L0`) at ≥85% VRAM while respecting D3D12 placed-resource rules (preventing `0x887A0001` crashes on Alt-Tab).
- **Soft RAM Priority (`LARP_RAM_PRIORITY=1`):** Sets `MEMORY_PRIORITY_NORMAL` and raises a safe non-hard-locked soft working-set floor (always keeping ≥4 GiB free for Windows/drivers; no admin rights required).
- **RT-ON Sparse Buffer Stability & Off-Thread COM Reaper:** Disables deferred sparse unmap hazards under RT (`LARP_RT_DEFER_UNMAP=never`) and retires D3D12 COM objects off the render critical path.

### Multi-Engine Upscaling, Frame Generation & Visual Fidelity
- **NVIDIA DLSS SR / RR & 4-Buffer Streamline FG (2×–4×):** Proxied direct queue + DXGI factory (`LARP_SL_BUFFERS=4`), `VALID_UNTIL_PRESENT` tagging, validated camera/projection constants, Alt-Tab auto re-arm, **NVIDIA Reflex**, configurable **DLSS Preset** (default `K`), and optional [MFG-Unlocker](https://github.com/dashdogy/MFG-Unlocker) for RTX 20/30/40 GPUs.
- **Native Intel XeSS 3.0.2 (SR & FG 2×–4×):** Works on NVIDIA, Intel, and AMD GPUs with 1-click SHA-256 verified installation and an optional 30 FPS console-cap bridge toggle.
- **AMD FSR (SR & FG)** + collapsible experimental bridges (**Apex ANR FG Beta**, **DLSS INT8**) with automatic anti-conflict guards, plus **RCAS / CAS** sharpening.
- **Sharp Textures & Clean Rendering:** Restored signed 1.4 secondary `MipLODBias` & sampler sanitization for crisp roads/signs under DLSS/FSR/XeSS, NVIDIA pink/purple & GI indirect shadow flicker fixes, shoreline/water halo/mirror-makeup/red-smoke/RR-moire fixes, scoped card copy & narrowed depth-twin barriers, plus optional **Half-Rate 3D Volumetrics** and **Half-Res UI** opt-in.

### CPU Scheduling, Ultrawide, Controls & GPU Lab
- **High-Throughput CPU Pipeline:** Multi-threaded deferred command lists, sharded `WaitOnAddress` waits, upload drain cursor, bitmask vertex buffers, 64 KiB upload pools, AVX2 `MOVNTDQA` streaming mip reads, 3-part `sendprep` early GPU dispatch on 12-thread CPUs, EcoQoS/1 ms timer precision, `async_compute`, optional **AURA Even Frame Pacing**, and **Bandaid CPU (S)** SMT primary-core scheduling.
- **Built-in Ultrawide (`21:9` & `32:9`):** Powered by [VI-Ultrawide](https://github.com/outcome/VI-Ultrawide) with native `21:9` (`3440×1440`, `2560×1080`, `2224×936`, `1920×816`, `1712×720`) and `32:9` (`5120×1440`, `3840×1080`, `2560×720`) presets, DPI-aware `auto_res`, and live internal upscaler resolution readouts.
- **Controls & Live Tuning:** Native **1:1 PC Mouse & Keyboard**, **DualSense** haptics/adaptive triggers/lightbar, live **FOV**, **Draw Distance**, **Crowd Density**, **Traffic Density**, **Global Settings Search (`Ctrl+K`)**, **PC Setup** diagnostics, and **GitHub Releases auto-updater**.
- **Experimental GPU Lab (Off by Default):** Optional **RT Bypass** (`Hemispheric` / native 4-level D3D12 **Radiance Cascades 2.5D**), **Hardware VRS** (`1×2` / `2×2`), **Temporal RT Trace Rate**, and **SM 6.10 `dx::linalg` INT8 Neural Denoiser** (`Agility SDK 1.621.0`).

---

## Requirements

- **GPU:** Direct3D 12 GPU with Shader Model 6.6+, Resource Binding Tier 3, Wave32, and DXR for hardware ray tracing (NVIDIA GeForce RTX / GTX 16 with `1660 No-RT` profile; 8 GB+ VRAM recommended with Series S + VRAM Guard).
- **OS & CPU:** Windows 10 or 11 x64, x86-64-v3 CPU (AVX2), 16 GB+ RAM (32 GB recommended; ensure RAM + pagefile ≥ 40 GB total).
- **Runtimes:** Microsoft Direct3D 12 Agility SDK 1.621.0 + optional DLSS, Streamline, MFG-Unlocker, Intel XeSS 3.0.2, AMD FSR, and SDL3 — all 1-click downloadable with pinned SHA-256 verification inside the launcher or `scripts\get-runtimes.ps1`.
- **Launcher:** Microsoft Edge WebView2 (pre-installed on Windows 11).

---

## Quick Start

1. Download `allan_win64.zip` and `SHA256SUMS.txt` from [GitHub Releases](https://github.com/LadrilloEnBici/Allan/releases/latest) and verify the hash (`Get-FileHash -Algorithm SHA256 .\allan_win64.zip`).
2. Extract to a writable folder outside your game directory.
3. Open **`Allan Launcher v44.exe`** beside **`allan.exe`**:
   - Point **Game Folder** to your title directory (and optionally select a shared **Shader Cache Folder** or **Custom Loading Screens Folder**).
   - Install verified runtimes in **Runtimes** (D3D12 Agility SDK, DLSS, Streamline, MFG-Unlocker, Intel XeSS 3.0.2, SDL3).
   - Run **PC Setup** once for recommended Windows/NVIDIA checks, or click **Auto-Config** (`Balanced` / `High FPS`) to tune settings for your hardware.
   - Click **Prepare Shaders** to pre-warm the shader cache, then click **Play**.

### Command Line Example

```powershell
.\scripts\get-runtimes.ps1 -Components D3D12,DLSS,Streamline,MFG,FSR,XeSS,SDL3
$env:LARP_DLSS_PATH = Join-Path $PWD.Path 'dlss'
$env:LARP_STREAMLINE_DIR = Join-Path $PWD.Path 'streamline'
$env:LARP_MFG_UNLOCKER = Join-Path $PWD.Path 'mfg\MFGUnlocker.dll'
$env:LARP_FSR_PATH = Join-Path $PWD.Path 'fsr'
$env:LARP_RESOLUTION = '2560x1080'
$env:LARP_ULTRAWIDE = '1'
.\allan.exe run 'F:\Games\Xbox Series Title\game_scarlett_master.exe' --execute --console series-s
```

Offline shader pre-warming:
```powershell
.\allan.exe prepare-shaders 'F:\Games\Xbox Series Title' --pipelines
```

### In-Game Hotkeys & Controls
- Set the in-game controller scheme (**Pause → Settings → Controls**) to **`Classic`** so PC key-cap prompts and bindings match out of the box.
- **Hotkeys:** `F5` Force On-Foot · `F6` cursor lock/unlock · `F7` First-Person View · `F8` cycle vehicle camera auto-center / dismiss loading screen · `[` / `]` live Aim Sensitivity · `F9` performance overlay (`Off → Simple → Full`) · `F10` Allan live settings & Controls · `F11` MFG-Unlocker menu · `Alt+Enter` borderless fullscreen toggle.
- **Mods:** Drop `.dll` / `.asi` mods in a `mods\` folder beside `allan.exe` (`LARP_NO_MODS=1` disables).

---

## Build from Source

Requires Rust (`rust-toolchain.toml`), Visual Studio Build Tools (C++ x64 workload + Windows SDK), x64 `dxc.exe`, and Node.js / pnpm (for the Tauri v2 launcher).

```powershell
.\scripts\build-release.ps1
```

This compiles `allan.exe` with **Fat LTO** (`codegen-units = 1`, `-C target-cpu=x86-64-v3`), compiles replacement shaders, builds `Allan Launcher v44.exe`, verifies embedded build IDs, and outputs `dist\allan_win64.zip` + `dist\SHA256SUMS.txt`. See [MANU.md](MANU.md) for additional technical notes.

---

## License & Credits

**Allan** is licensed under **GPL-3.0-or-later** (see [LICENSE](LICENSE)). All upstream notices, forks, and open-source attributions are preserved with gratitude:

- **[VODKA](https://github.com/skuza-oss/vodka)** (`skuza-oss/vodka` `v0.5.0`–`v0.6.3`, GPL-3.0-or-later) — direct upstream base including the City CPU performance overhaul, native Intel XeSS 3.0.2 integration, Streamline 4-buffer FG overhaul, NVIDIA pink/purple & GI shadow flicker fixes (`#729` / `#1123`), shoreline/residency/streaming fixes, DualSense support, warm pipeline manifest, and Tauri v2 launcher architecture.
- **[larpcity/larp](https://github.com/larpcity/larp)**, **[CNF-larp-GTA-6](https://github.com/roystonfernz21/CNF-larp-GTA-6)**, and **[gamingwithhomie/larp](https://github.com/gamingwithhomie/larp)** (GPL-3.0-or-later) — core Xbox Series translation layer, AVX2 `MOVNTDQA` mip reads (`#6555`), sampler sanitization (`#6531`), mirror makeup fix (`#3260` / `#3261`), live FOV controls, and foundational shader/runtime work.
- **[Legend](https://github.com/fixafail/Legend)** (`fixafail/Legend` `v0.2.1`–`v0.3.1`, GPL-3.0-or-later) — CPU hot-path upgrades (sharded `WaitOnAddress`, upload drain cursor, bitmask vertex buffers, 64 KiB upload pools), band-aware 8 GB VRAM streaming pressure & lock-free counter sampling, 80/80 `CS_InterpolateStrands` root-SRV hair pipeline preservation, cold-burst mip buffer priming, sparse geometry tile ordering (`LARP_TILES_AFTER_COPIES`), signed 1.4 secondary `MipLODBias` & `1x ANISO_POINT` sampling, 3D cloud/fog mip-tail ABI-17, cube-map `MinLOD` ABI-39, RT shadow shader fixes, and Enhanced Barrier compute/undefined sync fixes.
- **[Clancy](https://github.com/ka1qux/clancy-larp)** (`ka1qux/clancy-larp` `v1.7.1`–`v1.8.4`, GPL-3.0-or-later) — 8 GB alias-pool initialization fix, immediate staged-view release, O(1) D3D12MA full-heap rejection, and NVIDIA shader/RT/stability fixes.
- **[AURA](https://github.com/nogueiraaaabb/aura)**, **Darner**, **Tequila**, **Whiskey**, **SHADDER**, and **MiniXS / JLVI** — even frame pacing, low-commit HUD & warm-manifest preservation, streaming/hitch fixes, half-res UI opt-in, `<9 GiB` 256 MiB RT pool sizing, and RT-ON sparse buffer stability (`LARP_RT_DEFER_UNMAP=never`).
- **[Bandaid](https://github.com/dasidk/bandaid)** (`dasidk/bandaid`, GPL-3.0-or-later) — opt-in CPU topology sizing, SMT primary-core placement, no-boost preemption avoidance, and used-only pipeline warm-up ported into Allan's `Bandaid CPU (S)` profile.
- **[VI-Ultrawide](https://github.com/outcome/VI-Ultrawide)** by outcome — built-in `21:9` / `32:9` ultrawide resolution & HUD scaling (`crates/larp-ultrawide`).
- **[Universal MFG-Unlocker](https://github.com/dashdogy/MFG-Unlocker)**, **[Intel XeSS SDK 3.0.2](https://github.com/intel/xess/releases/tag/v3.0.2)**, and **Apex ANR** — optional external runtimes downloaded on demand with pinned SHA-256 verification (never bundled).
- **[VIctory](https://github.com/Marvisak/VIctory)**, **[XCL](https://github.com/ivall/xcl)**, **OceanDrive**, **GIMZZY**, **DropItLikeItsHot**, and **Boxon** — foundational Xbox Series HLE, D3D12, audio, M&K, and post-FX work across the ecosystem.
- **Typography (SIL Open Font License 1.1):** **[Plus Jakarta Sans](https://github.com/tokotype/PlusJakartaSans)** (Tokotype) and **[JetBrains Mono](https://github.com/JetBrains/JetBrainsMono)** (JetBrains), bundled offline for the Material Design 3 launcher and TrueType in-game overlay.
