# Allan

**Allan** is an independent Windows x64 compatibility layer (`allan.exe`) and Tauri v2 launcher (`Allan Launcher`) for running Xbox Series titles natively via Direct3D 12 — built on the [**VODKA** (`skuza-oss/vodka` v0.5.0)](https://github.com/skuza-oss/vodka) and **`larp`** ([larpcity/larp](https://github.com/larpcity/larp)) foundation, and engineered specifically for **8 GB VRAM survival**, **lower shader register (VGPR) pressure**, **ultrawide DLSS/XeSS scaling**, and a **clean high-contrast launcher UX**.

**[Latest Release (`allan_win64.zip`)](https://github.com/LadrilloEnBici/Allan/releases/latest)** · **[Changelog](CHANGELOG.md)** · **[Issues & Feedback](https://github.com/LadrilloEnBici/Allan/issues)**

> **Legal & Hygiene Notice:** This repository and its releases contain **no original game files, game code, game assets, saves, caches, or proprietary SDK binaries** (NVIDIA DLSS/Streamline, AMD FSR, Intel XeSS, MFG-Unlocker). Supply your own copy of the Xbox Series title and install external runtimes on demand (SHA-256 verified) under their respective license terms. Allan is independent of the game's developer and publisher.

---

## Highlights & Features

### Performance, CPU Scheduling & Shader Compiler
- **City CPU Overhaul (Upstream `v0.5.0` Waves 1–8 & Phases 1–4):** Multi-threaded deferred command lists, batch-stealing & priority-promoted `thin::submitted`, lock-free `HostHeap::make_from` / `resource::hosted` / `DONE_WAITERS`, `WaitOnAddress` fence waits, zero-copy standing descriptor tables, `byte_views` SRV cache (~2,500 SRVs/frame), `HostList` MRU/dirty-mask tracking, minimal-span `SetRoot32BitConstants`, sharded barrier-aware heap-feed coalescing, O(1) wave-batched `mips_send`, 128-byte unrolled AVX2 `safecopy`, 6-core scheduler pack (title thread priority cap on ≤12T CPUs, ToolHelp32 D3D background compiler throttling, 4-class DirectStorage priority), and `NtQuery` overlay telemetry.
- **Lower Shader VGPR / Register Pressure (`larp-shader`):**
  - **Pure Code Sinking (`sink_pure_to_use`):** Sinks pure single-lane ALU/address ops down the dominator tree to the lowest common dominator of their uses — strictly loop-safe and register-pressure-guarded (keeps `Op::Extract` next to wide 4-VGPR loads and never forces 2+ dead operands live-out).
  - **Register-Aware Loop Hoisting (`hoist_loop_invariant`):** Stops hoisting zero-cost / hardware-folded ops (`Bitcast`, `Extract`, immediate-constant integer offsets/masks/shifts) out of loops unless they feed a non-trivial hoisted op.
  - Combined with upstream `fold_simple_diamonds`, 4-lane descriptor loads, CFG simplification (`#3758`), RTX 50 white cutscenes fix (`narrow_raw_loads` PR `#142`), and comment-insensitive shader cache hashing.
- **Faster Shader & PSO Compilation:** Uses `logical_cores - 1` startup compile workers (dynamically throttled on low Windows commit headroom via `#129`, override via `LARP_PIPELINE_WORKERS`), plus per-driver Windows PSO cache folders (`blobs-win-<vendor>-<device>-<umd>`).
- **World & Performance Live Sliders:** Adjust **Draw Distance**, **Crowd Density**, and **Traffic Density** live under **Settings → Graphics** to reduce city CPU load without restarting.
- **Bandaid CPU (S) Profile:** Optional Series S profile with SMT primary-core CPU-set placement, topology-sized worker counts, no dynamic wake-boost preemption, used-only pipeline warm-up & preload, 256 MB arena retention, and 80 ms audio lead.

### Multi-Engine Upscaling & Frame Generation
- **Native Intel XeSS 3.0.2 (SR & FG 2×–4×):** Full native XeSS Super Resolution and XeSS Frame Generation (works on NVIDIA GPUs as well as Intel/AMD) with 1-click SHA-256 verified **Install XeSS** in Play, Settings, and Runtimes.
- **NVIDIA DLSS Super Resolution & Streamline Frame Generation (2×–4×):** 4-buffer Streamline swap chain (`LARP_SL_BUFFERS=4`), proxied direct queue + DXGI factory, `VALID_UNTIL_PRESENT` tagging, validated camera/projection constants, Alt-Tab / map auto re-arm, **NVIDIA Reflex**, and built-in [MFG-Unlocker v1.7.3](https://github.com/dashdogy/MFG-Unlocker) for RTX 20/30/40 GPUs.
- **AMD FSR (SR & FG)** + optional experimental bridges (**Apex ANR FG Beta**, **DLSS INT8**) neatly tucked into a collapsible card with automatic anti-conflict guards.
- **Upscaler Modes:** `Native / DLAA` (Series X), `Ultra Quality`, `Quality`, `Balanced`, `Performance`, `Ultra Performance`, plus configurable **DLSS Render Preset** (default `K`) and **RCAS / CAS** sharpening.

### 8 GB VRAM & System RAM Stability
- **VRAM Guard (`Off` / `8 GB Balanced` / `8 GB Aggressive`):** Caps `--card-budget` (6,700 / 6,400 MB), tunes kept mips & texture blocks, adds hysteresis-guarded **Dynamic Auto-Mip Clamping**, emergency kept-mip purge, and fence-safe **Async D3D12MA Defragmentation**.
- **Cold L0 Buffer Offload (`LARP_OFFLOAD_COLD_L0=1`):** Demotes cold read-only static buffers from VRAM back to system RAM (`L0`) at ≥85% VRAM while respecting D3D12 placed-resource rules (no illegal `SetResidencyPriority` on placed mip/streamed textures, eliminating `0x887A0001` crashes on Alt-Tab / 85% VRAM).
- **Prioritize RAM Over Page File (`LARP_RAM_PRIORITY=1`, default On):** Sets explicit `ProcessMemoryPriority = MEMORY_PRIORITY_NORMAL (5)` and raises a safe, non-hard-locked **soft** working-set floor via `SetProcessWorkingSetSizeEx(..., flags = 0)` scaled to free physical RAM (always leaves ≥4 GiB free for Windows/DWM/drivers; no admin rights required, no OOM risk), and keeps system-RAM shadow caches warm for 30 s when ≥8 GiB RAM is free.
- **Safe 8 GB Default Profile:** Fresh installs seed a tested, flicker/flare-free Series S 8 GB baseline (`upscaler = dlss`, `upscaler_mode = quality`, `dlss_preset = K`, `ray_reconstruction = off`, `frame_generation = 3x`, `reflex = on`, `texture_detail = 2 levels down`, `vram_guard = balanced`, `offload_cold_l0 = on`, `prioritize_ram = on`, all experimental GPU overrides off) without overwriting existing user configs.

### Ultrawide, Custom Loading Screens & Launcher UX
- **DLSS-Scaled 21:9 & 32:9 Ultrawide Resolutions:** Built-in [VI-Ultrawide](https://github.com/outcome/VI-Ultrawide) with native `21:9` (`3440×1440`, `2560×1080`, `2224×936`, `1920×816`, `1712×720`) and `32:9` (`5120×1440`, `3840×1080`, `2560×720`) presets, DPI-aware `auto_res`, automatic `LARP_ULTRAWIDE=1`, and live internal DLSS/FSR/XeSS render resolution readouts.
- **Custom Loading Screens Slideshow (`loading/`):** Drop `.png`, `.jpg`, `.jpeg`, `.bmp`, `.gif`, or `.tif` images into a `loading/` folder beside `allan.exe` (or pick any folder in **Settings → Game & Paths → Custom Loading Screens Folder**) to loop cover-fitted artwork during startup across 16:9 / 21:9 / 32:9 SDR & HDR screens — instantly freed with zero overhead the moment the 3D world renders.
- **Elevated Vice City + Allan Launcher UI (`Allan Launcher v14.exe`):**
  - High-contrast Vice City + Allan palette synced live to the in-game `F9`/`F10` overlays, **Press Start 2P** 8-bit section headers, and **Barlow** body typography.
  - **Play Active Profile Summary Strip** (clickable Profile, Output → Render scaling, Upscaling & FG, VRAM Guard chips), **Global Settings Search (`Ctrl+K`)**, tab modified counters, semantic badges (`EXPERIMENTAL` / `LOCKED` / `N MODIFIED`), collapsible Experimental cards, **Allow Tearing** toggle, **20 FPS Cap**, **Smart Shader Cache Folder** auto-discovery, **PC Setup** diagnostics, **DualSense** adaptive triggers/haptics/lightbar, native **1:1 PC M&K** controls, and **GitHub Releases auto-updater** (`LadrilloEnBici/Allan`).
- **Experimental GPU Lab (Off by Default):** Optional **RT Bypass** (`Hemispheric` / native 4-level D3D12 **Radiance Cascades 2.5D**), **Hardware VRS** (`1×2` / `2×2`), **Step Frame Pacing**, **Temporal RT Trace Rate**, and **SM 6.10 `dx::linalg` INT8 Neural Denoiser** (`Agility SDK 1.621.0`).

---

## Performance & Benchmarks

### Real-World Gameplay (`v0.5.0-allan.14`)

Measured on an **8 GB mid-range RTX 20-series ultrawide setup**:

| Parameter | Configuration / Result |
| --- | --- |
| **Hardware** | AMD Ryzen 5 5600XT (6C/12T) · NVIDIA GeForce RTX 2060 SUPER **8 GB** · 32 GB RAM · 2560×1080 @ 75 Hz FreeSync |
| **Preset** | Xbox Series S · **2560×1080 (21:9 Ultrawide)** · **DLSS Quality** (Preset K, `1712×720` internal) · Hardware RT **On** · Native (FG Off) |
| **Free Roam** | **`24 FPS` average** (`14 FPS` dips in heavy city streaming spots) |

> With Frame Generation enabled (2×–3× DLSS FG or native Intel XeSS 3.0.2 FG) and **World & Performance** sliders tuned for 6-core CPUs, frame delivery scales smoothly toward 60–75 Hz FreeSync displays.

### Synthetic Engine & Shader Microbenchmarks (`v0.5.0-allan.14`, `--release`)

Reproducible release microbenchmarks measured on **AMD Ryzen 5 5600XT (6C/12T), Windows 11 x64**:

#### DXIL Shader Translator (`larp-shader`)
```powershell
cargo test --release -p larp-shader --lib benchmark_ -- --ignored --nocapture
```

| Benchmark | Workload | Result | Notes |
| --- | --- | ---: | --- |
| **`gfx10::decode + ir::build`** | 200 × 2,000-inst console shaders | **`481.82 ms`** | `2.41 ms / shader` |
| **`bitcode opt + usage + DXIL write`** | 2,000 complex modules (`2.93 MB` DXIL) | **`1,074.20 ms`** | `0.54 ms / module` (includes VGPR Sinking + Register-Aware LICM) |
| **`Large shader full pipeline`** | 200 large shaders (`op + opt + write + MD5`, `1.08 MB`) | **`857.92 ms`** | `4.29 ms / shader` |
| **`DXIL container MD5 hash`** | 100 × 512 KiB containers | **`127.49 ms`** | **`8.90×`** faster than baseline (`1,134.78 ms`) |
| **`halves` register analysis** | `read_only_as_halves` / `computed_with` (`2,040 × 256`) | **`0.13 ms` / `0.03 ms`** | **`11.1×`** / **`30.6×`** faster than baseline |

#### GPU Compatibility Layer CPU Hot Paths (`larp-gpu`)
```powershell
cargo test --release -p larp-gpu --lib benchmark_ -- --ignored --nocapture
```

| Benchmark | Workload | Baseline | **Allan `v0.5.0-allan.14`** | Speedup |
| --- | --- | ---: | ---: | ---: |
| **`rt::indexed_table`** (sorted cursor) | 4,096 jobs / 2,048 tables | `14.21 ms` | **`0.02 ms`** | **`700.2×`** |
| **`slotfree`** deferred descriptor release | 2,800 defers + 8,400 queued / frame | `6.921 ms` | **`0.049 ms`** | **`139.8×`** |
| **`regions::owned`** early-out seqlock | 8 threads × 1,000,000 probes | `385.38 ms` | **`8.23 ms`** | **`46.8×`** |
| **`finals`** per-class seqlock probe | 8 threads × 1,000,000 probes | `313.40 ms` | **`17.98 ms`** | **`17.4×`** |
| **`heapfeed::outside`** range filter | 2,000,000 upload announcements | `196.44 ms` | **`81.60 ms`** | **`2.41×`** |

---

## Requirements

- **GPU:** NVIDIA GeForce RTX (DX12 Shader Model 6.6, Resource Binding Tier 3, Wave32, DXR for hardware ray tracing; 8 GB+ VRAM recommended with Series S + VRAM Guard).
- **OS & CPU:** Windows 10 or 11 x64, x86-64-v3 CPU (AVX2), 16 GB+ RAM (32 GB recommended; ensure RAM + pagefile ≥ 40 GB total).
- **Runtimes:** Microsoft Direct3D 12 Agility SDK 1.621.0 + optional DLSS, Streamline, MFG-Unlocker, Intel XeSS 3.0.2, AMD FSR, and SDL3 (all 1-click downloadable with pinned SHA-256 verification inside the launcher or `scripts\get-runtimes.ps1`).
- **Launcher:** Microsoft Edge WebView2 (pre-installed on Windows 11).

---

## Quick Start

1. Download `allan_win64.zip` and `SHA256SUMS.txt` from [GitHub Releases](https://github.com/LadrilloEnBici/Allan/releases/latest) and verify the hash (`Get-FileHash -Algorithm SHA256 .\allan_win64.zip`).
2. Extract to a writable folder outside your game directory.
3. Open **`Allan Launcher v14.exe`** beside **`allan.exe`**:
   - Point **Game Folder** to your title directory (and optionally point **Shader Cache Folder** to an existing cache or **Custom Loading Screens Folder** to your `loading/` images).
   - Install verified runtimes in **Runtimes** (D3D12 Agility SDK, DLSS, Streamline, MFG-Unlocker, Intel XeSS 3.0.2, SDL3).
   - Run **PC Setup** once for recommended Windows/NVIDIA checks.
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
- **Hotkeys:** `F5` Force On-Foot · `F6` cursor lock/unlock · `F7` First-Person View · `F8` cycle vehicle camera auto-center · `[` / `]` live Aim Sensitivity · `F9` performance overlay (`Off → Simple → Full`) · `F10` Allan live settings & Controls · `F11` MFG-Unlocker menu · `Alt+Enter` borderless fullscreen toggle.
- **Mods:** Drop `.dll` / `.asi` mods in a `mods\` folder beside `allan.exe` (`LARP_NO_MODS=1` disables).

---

## Build from Source

Requires Rust (`rust-toolchain.toml`), Visual Studio Build Tools (C++ x64 workload + Windows SDK), x64 `dxc.exe`, and Node.js / pnpm (for the Tauri v2 launcher).

```powershell
.\scripts\build-release.ps1
```

This compiles `allan.exe` with **Fat LTO** (`codegen-units = 1`, `-C target-cpu=x86-64-v3`), compiles replacement shaders, builds `Allan Launcher v14.exe`, verifies embedded build IDs, and outputs `dist\allan_win64.zip` + `dist\SHA256SUMS.txt`. See [MANU.md](MANU.md) for additional technical notes.

---

## License & Credits

**Allan** is licensed under **GPL-3.0-or-later** (see [LICENSE](LICENSE)). All upstream notices and attributions are preserved:

- **[VODKA](https://github.com/skuza-oss/vodka)** (`skuza-oss/vodka` `v0.5.0`, GPL-3.0-or-later) — direct upstream base including the Waves 1–8 / Phases 1–4 CPU performance pack, native Intel XeSS 3.0.2 integration, Streamline 4-buffer overhaul, World & Performance sliders, DualSense support, Tauri v2 launcher architecture, and visual/stability fixes.
- **[larpcity/larp](https://github.com/larpcity/larp)**, **[CNF-larp-GTA-6](https://github.com/roystonfernz21/CNF-larp-GTA-6)**, **[gamingwithhomie/larp](https://github.com/gamingwithhomie/larp)**, and **[ka1qux/clancy-larp](https://github.com/ka1qux/clancy-larp)** (GPL-3.0-or-later) — core Xbox Series translation layer and dozens of ported CPU/GPU/shader/correctness fixes.
- **[dasidk/bandaid](https://github.com/dasidk/bandaid)** (GPL-3.0-or-later) — opt-in CPU topology sizing, SMT primary-core placement, no-boost, and used-only pipeline warm-up ported into Allan's `Bandaid CPU (S)` profile.
- **[VI-Ultrawide](https://github.com/outcome/VI-Ultrawide)** by outcome — built-in ultrawide / custom resolution & HUD scaling (`crates/larp-ultrawide`).
- **[Universal MFG-Unlocker](https://github.com/dashdogy/MFG-Unlocker)** & **[Intel XeSS SDK 3.0.2](https://github.com/intel/xess/releases/tag/v3.0.2)** — optional external runtimes downloaded on demand with pinned SHA-256 verification (never bundled).
- **[VIctory](https://github.com/Marvisak/VIctory)**, **[XCL](https://github.com/ivall/xcl)**, **Darner**, **OceanDrive**, **GIMZZY**, **DropItLikeItsHot**, **MiniXS**, and **Boxon** — foundational Xbox Series HLE/D3D12/audio/M&K/post-FX work upstreamed across the ecosystem.
