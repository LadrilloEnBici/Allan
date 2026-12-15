# Allan

Allan runs Xbox Series games on Windows x64 using Direct3D 12. This [VODKA](https://github.com/skuza-oss/vodka) fork builds on [LarpCity’s larp](https://github.com/larpcity/larp) and adds Virtual-ReBAR, hardware profiles and an in-game settings menu.

**[Latest Release (`allan_win64.zip`)](https://github.com/LadrilloEnBici/Allan/releases/latest)** · **[Changelog](CHANGELOG.md)** · **[Technical Notes](MANU.md)** · **[Issues & Feedback](https://github.com/LadrilloEnBici/Allan/issues)**

> **Before you start** — This repository and its releases contain **no original game files, game code, game assets, saves, caches, or proprietary SDK binaries** (NVIDIA DLSS/Streamline, AMD FSR, Intel XeSS, MFG-Unlocker). Supply your own copy of the Xbox Series title and install external runtimes on demand (SHA-256 verified) under their respective license terms. Allan is independent of the game's developer and publisher.

## Requirements

- **Windows** — Windows 10 or 11 x64 with Microsoft Edge WebView2.
- **CPU and memory** — x86-64-v3 with AVX2 and at least 16 GB RAM (32 GB recommended). Keep RAM and the Windows page file at 40 GB combined or higher.
- **Graphics** — Direct3D 12, Shader Model 6.6+, Resource Binding Tier 3 and Wave32. For Series S with VRAM Guard, 8 GB or more of VRAM is recommended.
- **Ray tracing** — Hardware ray tracing requires DXR. On GTX 16-series cards, select **1660 No-RT (S)** instead of the default **1660 RT On (S)**.
- **Runtimes** — Install Direct3D 12 Agility SDK 1.621.0 in the launcher. Optional downloads include DLSS, Streamline, MFG-Unlocker, XeSS 3.0.2, FSR and SDL3.

## Quick Start

1. Download `allan_win64.zip` and `SHA256SUMS.txt` from [GitHub Releases](https://github.com/LadrilloEnBici/Allan/releases/latest) and verify the ZIP against the checksum (`Get-FileHash -Algorithm SHA256 .\allan_win64.zip`).
2. Extract the archive to a writable folder outside your game directory. Open **Allan Launcher v50.exe** beside `allan.exe`.
3. Set **Game Folder** to your game directory. In **Runtimes**, install the required SDK and any optional components you use.
4. Run **PC Setup** to check Windows and NVIDIA settings. Use **Auto-Config** to choose **Balanced** or **High FPS**.
5. Select **Prepare Shaders**, then **Play**. Choose **Pause → Settings → Controls → Classic** in game so keyboard prompts match your bindings.

Use the launcher’s built-in updater to keep your settings, saves, caches and runtimes when upgrading.

## Features

### Unique to Allan

- **Virtual-ReBAR** — Keeps frequently used graphics data in video memory on GPUs without Resizable BAR.
- **Big-City GPU Auto-Governor & Adaptive VRS Tier 2** — Closed-loop Downtown performance tuner that dynamically balances TLAS radius, ultrawide-aware Tier-2 VRS, Far-TLAS zero-build bypass, sampler anisotropy cap, and RT phase scheduling with zero resolution drop or shader rebuild.
- **RT-DXIL Super-Optimizer, Leaf-Opaque BLAS Promotion & Barrier Elision** — Super-optimized ray tracing and compute replacement shaders (hardware `FFMA`, vectorized loads, deduplicated shadow-commit kernels, hardware FP16 conversion, trimmed LDS), automatic console leaf-level `GEOMETRY_FLAG_OPAQUE` BLAS promotion, resource-scoped RT UAV barriers, and intra-list global barrier elision.
- **Hardware profiles** — Auto-Config tunes settings for your GPU, video memory and CPU. Console Mode frees launcher memory while you play.
- **Launcher, hardware impact badges & diagnostics** — Search settings with Ctrl+K, see live green/red GPU, CPU, VRAM and RAM impact badges on every setting, review post-session FPS / 1% Low / VRAM / hitch stats, arm a 1-session D3D12 GPU pass profiler (`LARP_CARD_TIMES`), export sanitized `.zip` diagnostic logs in one click, and use matching Material Design 3 menus in game. Fonts by Tokotype and JetBrains.
- **Gamma and Shadow Lift** — Adjust brightness and shadow detail live, including when Frame Generation is on.
- **Portable saves (`.allansave`) and loading screens** — Switch between three save profiles with automatic backups, export/import SHA-256-verified `.allansave` archives, choose a custom slideshow folder, and press Esc or F8 to dismiss it.

### Graphics and controls

- **VODKA · NVIDIA and Intel** — Use DLSS Super Resolution, Ray Reconstruction and Reflex, or XeSS 3.0.2 on NVIDIA, Intel and AMD GPUs. Both paths offer 2×–4× Frame Generation on compatible setups.
- **Allan · AMD, Apex ANR and MFG-Unlocker** — Choose FSR upscaling and Frame Generation, try experimental Apex ANR or use MFG-Unlocker on RTX 20/30/40 cards.
- **VI-Ultrawide by outcome** — Choose 21:9 or 32:9 resolutions with automatic HUD scaling.
- **VODKA and LarpCity** — Use mouse and keyboard or DualSense adaptive triggers and haptics. Adjust field of view, draw distance, crowds and traffic while playing.
- **Legend and LarpCity** — Improved texture filtering keeps roads and signs sharper when upscaling.
- **VODKA** — Fixes neon and shadow flicker, shoreline halos and discolored smoke.

### Performance and stability

- **Allan and SHADDER** — VRAM Guard and memory offloading help on 8 GB cards. SHADDER’s smaller ray tracing buffer reduces memory use below 9 GiB.
- **Clancy and MiniXS/JLVI** — Improved stability during startup, texture streaming and ray tracing.
- **Legend, Tequila and LarpCity** — Reduced CPU overhead and stutter when loading textures.
- **Darner and Whiskey** — Darner adds low-memory warnings. Whiskey’s optional 1080p interface saves VRAM.
- **Bandaid and AURA** — Try **Bandaid CPU (S)** for automatic CPU tuning or AURA’s optional frame pacing for steadier frame times.

### Experimental graphics

**Allan** keeps GPU Lab options off by default. Try Hemispheric or Radiance Cascades 2.5D under RT Bypass, adjust the ray tracing update rate or enable hardware Variable Rate Shading. The INT8 neural denoiser requires Shader Model 6.10 and Agility SDK 1.621.0.

## In-Game Hotkeys & Controls

| Key | Action |
| --- | --- |
| F5 | Force on-foot controls |
| F6 | Lock or unlock the cursor |
| F7 | Switch to first-person view |
| F8 | Cycle vehicle camera auto-centering or dismiss the loading screen |
| [ / ] | Adjust aim sensitivity |
| F9 | Cycle between Off, Simple and Full performance displays |
| F10 | Open Allan settings and controls |
| F11 | Open the MFG-Unlocker menu when assigned |
| Alt+Enter | Toggle borderless fullscreen |

**Mods** — Drop `.dll` / `.asi` mods in a `mods\` folder beside `allan.exe` (`LARP_NO_MODS=1` disables).

## Command Line Example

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

To prepare shaders offline, run the following command.

```powershell
.\allan.exe prepare-shaders 'F:\Games\Xbox Series Title' --pipelines
```

## Build from Source

Requires Rust (`rust-toolchain.toml`), Visual Studio Build Tools (C++ x64 workload + Windows SDK), x64 `dxc.exe`, and Node.js / pnpm (for the Tauri v2 launcher).

```powershell
.\scripts\build-release.ps1
```

The build creates `dist\allan_win64.zip` and `dist\SHA256SUMS.txt`. See [Technical Notes](MANU.md) for details.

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
