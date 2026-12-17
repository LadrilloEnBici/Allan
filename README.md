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
2. Extract the archive to a writable folder outside your game directory. Open **Allan Launcher v61.exe** beside `allan.exe`.
3. Set **Game Folder** to your game directory. In **Runtimes**, install the required SDK and any optional components you use.
4. Run **PC Setup** to check Windows and NVIDIA settings. Use **Auto-Config** to choose **Balanced** or **High FPS**.
5. Select **Prepare Shaders**, then **Play**. Choose **Pause → Settings → Controls → Classic** in game so keyboard prompts match your bindings.

Use the launcher’s built-in updater to keep your settings, saves, caches and runtimes when upgrading.

**Native RT / GI (Selective)** (Allan + LMB v0.6.3) is enabled by default in Advanced Graphics. It prefers native ray queries for seven supported programs when their translated structure bindings match, retaining compatible fallback shaders and the other custom replacements. Turn it off and restart for A/B testing (`LARP_NATIVE_RT_GI=0` for direct engine launches). The two obsolete radix-sort overrides stay retired in both modes. Do not delete the entire `shader-replace` folder: Allan uses it for other features. Performance gains need GPU validation.

**Experimental VRAM / streaming (v63)** — GPU copy slabs also pack small uploaded buffers; size/producer bins activate on tight memory budgets. Idle heaps are reclaimed under pressure. DirectStorage avoids redundant initialization of intermediate decompression buffers. Optional `LARP_COPY_SLAB_REUSE=1` enables range recycling for manual testing; leave it unset for normal use. Set `LARP_SHADOW_SLABS=0` to disable the new uploaded-buffer slab path. Experimental archives are manual installs, not launcher updates.

## Features

### Unique to Allan

- **Allan Hybrid Zero-RT 2.0 (`hybrid_zero_rt` / `hybrid_rt_shadows`) & Bestia 1 / 2 / 3 Profiles** — Native 5-pass D3D12 compute GI + reflections pipeline combining 4-level Radiance Cascades 2.5D v2 (with live scene-adaptive sky/night dome sampling), half-resolution Glossy Screen-Space Reflections (matte early-exit, edge-aware view normals, 8-step march + binary refinement, Schlick Fresnel), and 6-step Screen-Space Contact Shadows (~1.3 ms total, reclaiming ~18–22 ms on Gen-1 RT GPUs). Available alongside `Series S`, `1660`, `Bandaid CPU`, and `Series X` via three dedicated **Bestia** profiles: **Bestia 1** (Hardware RT + DLSS Ray Reconstruction + IR spatial denoiser bypass), **Bestia 2** (Hybrid Zero-RT 2.0 + SSR sweet spot), and **Bestia 3** (Max FPS Downtown Overdrive with 32-bit HDR + Half-Rate Volumetrics).
- **Allan Native-FG (`upscaler = native`) & Series S Near-Native (`92%`) / Ultra+ (`85%`)** — Decouples Frame Generation (DLSS-G 2×–4×, FSR-FG, XeSS-FG) and NVIDIA Reflex from AI upscalers completely: zero camera jitter, zero temporal ghosting, ~150–250 MB lower VRAM, and a single ~0.12 ms HDR compute pass (perceptual FXAA 3.11 Edge AA at 1:1 native or 16-tap Catmull-Rom Anti-Ringing at Near-Native/Ultra+), plus `Near-Native (92%)` and `Ultra+ (85%)` render scales unlocked even on Series S.
- **Allan Clarity Engine (`upscaler_sharpener = clarity`, live in `F10`)** — Depth-protected HDR RCAS + perceptual local micro-contrast running inside the existing single post-upscale compute pass: 0% noise amplification or edge halos on skies, clouds, and distant fog while lifting surface relief on characters, cars, roads, and buildings.
- **Close-Range Foliage Adaptive Mip Bias & 7-Tap Cross Voxel Occlusion** — Cuts close-up tree and palm tree texture bandwidth up to 4×–16× (`+0.45..+1.15` albedo, `+1.0..+2.25` normal/spec within 3–21 m) and streamlines canopy voxel occlusion from 27 taps down to a 7-tap 3D cross (`3.85×` faster) with warp-uniform early dither exit — leaving roads, buildings, vehicles, and characters at full sharpness.
- **Big-City GPU Auto-Governor & Lossless Edge-Locked VRS Tier 2** — Closed-loop Downtown performance controller paired with `Edge-Locked`, `Adaptive`, and `City SRI` Tier-2 Variable Rate Shading (built-in `1×1` protection for Multi-RT G-Buffer, alpha-tested foliage, PostFX, and HUD), Far-TLAS zero-build bypass, dynamic sampler anisotropy cap, and staggered dynamic BLAS refit throttling (hero LOD0 characters and vehicles stay full-rate every frame).
- **RT-DXIL Super-Optimizer, Leaf-Opaque BLAS Promotion, Early-Z Recovery & Zero-Stall GPU Scatter Upload** — Super-optimized ray tracing, foliage, GI, shadow, and PostFX shaders (wave-uniform `WaveReadLaneFirst` hoisting, hardware `FFMA`, vectorized loads, deduplicated shadow-commit kernels, bounded non-opaque `Proceed()` traversal, hardware FP16 conversion, trimmed LDS), automatic console leaf-level `GEOMETRY_FLAG_OPAQUE` BLAS promotion, DXIL `ForceEarlyDepthStencil` recovery for opaque pixel shaders, GPU compute scatter upload enabled by default (eliminating multi-millisecond Copy Queue stalls), resource-scoped RT UAV barriers, and intra-list global barrier elision.
- **Virtual-ReBAR, Native 1080p UI Plane & 8 GB VRAM Guard** — Keeps frequently used graphics data in video memory on GPUs without Resizable BAR, reclaims ~200–350 MB VRAM with single-plane 1080p UI under Aggressive VRAM Guard, and pairs smart memory offloading with over-budget mip draining.
- **Material Design 3 Launcher (`Simple | Advanced`, `!` help popovers & GPU FAQ)** — Compact 80 px M3 Navigation Rail (`Play`, `Graphics`, `Controls`, `System`, `FAQ`), global `Simple | Advanced` complexity switch, single-line scannable setting rows with left-side `!` floating help overlays (*What it does / How it helps / Recommended for*), a searchable hardware FAQ from GTX 1060 6 GB to RTX 5090, `Ctrl+K` global search across all settings, live green/red GPU/CPU/VRAM/RAM impact badges, post-session FPS / 1% Low / VRAM / hitch stats, 1-session D3D12 GPU pass profiler (`LARP_CARD_TIMES`), 1-click sanitized `.zip` diagnostic bundles, External FG (Lossless Scaling / iGPU offload), and a Mods manager.
- **Gamma, Shadow Lift, portable `.allansave` profiles & loading screens** — Adjust brightness and shadow detail live (including with Frame Generation active), switch between three save profiles with automatic backups and SHA-256-verified `.allansave` export/import, and pick a custom loading slideshow folder (dismiss with `Esc` or `F8`).

### Graphics and controls

- **VODKA · NVIDIA and Intel** — Use DLSS Super Resolution, Ray Reconstruction and Reflex, or XeSS 3.0.2 on NVIDIA, Intel and AMD GPUs. Both paths offer 2×–4× Frame Generation on compatible setups.
- **Allan · AMD, Apex ANR and MFG-Unlocker** — Choose FSR upscaling and Frame Generation, try experimental Apex ANR or use MFG-Unlocker on RTX 20/30/40 cards.
- **VI-Ultrawide by outcome** — Choose 21:9 or 32:9 resolutions with automatic HUD scaling.
- **VODKA and LarpCity** — Use mouse and keyboard or DualSense adaptive triggers and haptics. Adjust field of view, draw distance, crowds and traffic while playing.
- **Legend and LarpCity** — Improved texture filtering keeps roads and signs sharper when upscaling.
- **VODKA** — Fixes neon and shadow flicker, shoreline halos and discolored smoke.

### Performance and stability

- **Allan and SHADDER** — VRAM Guard, Virtual-ReBAR, and cold L0 memory offloading help on 8 GB cards. SHADDER’s smaller ray tracing buffer reduces memory use below 9 GiB.
- **larp-more-better (LMB), Victory-Bogdy & VictoryX** — Exact `dx.viewIdState` / `PSV0` inter-stage attribute pruning, IR-level DLSS Ray Reconstruction spatial denoiser bypass & temporal cap (`LARP_RR_RT_BLEND`), verified `SOUND_LEGACY_MULS` HDR guard list unlocking native hardware `fmul` across ~1,450+ non-HDR shaders, `LOOPS_OPEN` on all 10 tiled shadow shaders, RTAS prebuild info memoization, precise per-barrier UAV fences (`LARP_BARRIER_FENCE=precise`, `#5513`), streaming yield-burst hitch reduction (`#6659`), multi-frame background pipeline compile grace (`viking_drop`), anti-shimmer Near-Native/DLAA mip-bias safety cap, and HLSL 6.6 volumetric froxel march replacements.
- **Clancy and MiniXS/JLVI** — Improved stability during startup, texture streaming, mod loading, and ray tracing.
- **Legend, Tequila and LarpCity** — Reduced CPU overhead and stutter when loading textures.
- **Darner and Whiskey** — Darner adds low-memory warnings and bilinear upscaler fallback. Whiskey’s optional 1080p interface saves VRAM.
- **Bandaid and AURA** — Try **Bandaid CPU (S)** for automatic CPU tuning or AURA’s optional frame pacing for steadier frame times.

### Experimental graphics

**Allan** keeps GPU Lab options off by default. Try Hemispheric, Radiance Cascades 2.5D, or Hybrid Zero-RT 2.0 under RT Bypass, toggle the opt-in **Neural Radiance Cache** (SM 6.10 `dx::linalg` FP16 Tensor Cores with automatic compute fallback), adjust the ray tracing update rate, or enable hardware Variable Rate Shading. Retail SM 6.10 `dx::linalg` FP16/INT8 Tensor Core acceleration requires Agility SDK 1.621.0 and an SM 6.10 GPU driver (RTX 20–50, RX 9000, Intel Arc B).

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

- **[VODKA](https://github.com/skuza-oss/vodka)** (`skuza-oss/vodka` `v0.5.0`–`v0.7.6`, GPL-3.0-or-later) — direct upstream base including the City CPU performance overhaul, GPU compute scatter upload (`heapfeed`), scoped Enhanced Buffer Barriers (`card_copy_before` / `card_copy_after`), immediate over-budget kept-mip drain (`#1905` / `#1377`), startup NVIDIA DXCache warm-mapping, idle DLSS SR release under Ray Reconstruction on `<=10 GiB` GPUs, native Intel XeSS 3.0.2 integration, Streamline 4-buffer FG overhaul, NVIDIA pink/purple & GI shadow flicker fixes (`#729` / `#1123`), shoreline/residency/streaming fixes, DualSense support, warm pipeline manifest, and Tauri v2 launcher architecture.
- **[larp-more-better (LMB)](https://github.com/larp-more-better/larp-more-better)** (`v0.6.0`–`v0.6.3`, GPL-3.0-or-later) — native `CS_SortRayTiles` / radix-sort compiler fixes (LDS-backed post-divergent-loop scans, natural loop-limit exit folding, console-accurate group-indexed LDS bounds clamping), WDDM spill guard & stalled-submission cache trimming, exact `dx.viewIdState` + `PSV0` inter-stage dependency pruning (`exact_view_id_state`), IR-level DLSS Ray Reconstruction spatial filter bypass & temporal blend cap (`LARP_RR_RT_BLEND`), `SOUND_LEGACY_MULS` HDR guard table, 10th tiled shadow `LOOPS_OPEN` entry, RTAS prebuild memoization, multi-frame background pipeline compilation grace (`viking_drop`), and DLAA / Near-Native / ultrawide anti-shimmer mip-bias safety cap (`#46`).
- **[Victory-Bogdy](https://git.gtahub.st/hombagay/victory-bogdy)** (`V2.4.0`, GPL-3.0-or-later) & upstream contributors (`MrEikka/jaxe` `#5513`, `RussianSanta12` `#6659`) — precise per-barrier UAV fence reachability analysis (`LARP_BARRIER_FENCE=precise`) and streaming yield-burst hitch reduction.
- **[VictoryX / Project ReVIve](https://github.com/VictoryX-dev/VictoryX)** (GPL-3.0-or-later) — HLSL 6.6 volumetric froxel march replacement shaders (`volumetric_froxel_march.hlsli`), Early-Z recovery design, and shader optimization insights.
- **[larpcity/larp](https://github.com/larpcity/larp)**, **[CNF-larp-GTA-6](https://github.com/roystonfernz21/CNF-larp-GTA-6)**, and **[gamingwithhomie/larp](https://github.com/gamingwithhomie/larp)** (GPL-3.0-or-later) — core Xbox Series translation layer, AVX2 `MOVNTDQA` mip reads (`#6555`), sampler sanitization (`#6531`), mirror makeup fix (`#3260` / `#3261`), live FOV controls, and foundational shader/runtime work.
- **[Legend](https://github.com/fixafail/Legend)** (`fixafail/Legend` `v0.2.1`–`v0.3.1`, GPL-3.0-or-later) — CPU hot-path upgrades (sharded `WaitOnAddress`, upload drain cursor, bitmask vertex buffers, 64 KiB upload pools), band-aware 8 GB VRAM streaming pressure & lock-free counter sampling, 80/80 `CS_InterpolateStrands` root-SRV hair pipeline preservation, cold-burst mip buffer priming, sparse geometry tile ordering (`LARP_TILES_AFTER_COPIES`), signed 1.4 secondary `MipLODBias` & `1x ANISO_POINT` sampling, 3D cloud/fog mip-tail ABI-17, cube-map `MinLOD` ABI-39, RT shadow shader fixes, and Enhanced Barrier compute/undefined sync fixes.
- **[Clancy](https://github.com/ka1qux/clancy-larp)** (`ka1qux/clancy-larp` `v1.7.1`–`v1.9.5`, GPL-3.0-or-later) — DLSS reactive mask barrier transition/restore (`#1558`), NGX render size clamping, Reflex pre-tick sleep guard, full 30-shader + 4-replacement `R32_UINT` tiled shadow fix (`#916`), `LARP_SHADOW_WAIT`, 64-lane local shadow tile cross-wave & `WaveReadLaneAt` fixes, `WaveMatch` ray binning, VRAM RT pass counters (`LARP_RT_COUNTS`), `COPY_WAIT` UAV-to-copy barriers, pixel helper-lane wave reductions & `v_readlane_b32`, uncompressed float UAV `image_store` NaN/Inf scrubbing, empty 48-byte heap-event pool guard (`larp#6419`), save-file commit retries, immediate removed-device termination (`#1035`), GI Ultra preset repair, 8 GB alias-pool initialization fix, immediate staged-view release, O(1) D3D12MA full-heap rejection, streaming anti-oscillation tuning, and mod loading inspiration.
- **[Kelvaroq](https://github.com/fablinoo/kelvaroq)** (`fablinoo/kelvaroq` `v0.3.1-test.46`, GPL-3.0-or-later) — inspiration for console-accurate FP16 color export clamping (`±65504.0`), RT BLAS compaction inheritance across dynamic updates, and enclosure-aware Zero-RT interior lighting rescue.
- **[AURA](https://github.com/nogueiraaaabb/aura)**, **Darner**, **[Tequila](https://github.com/recompdev/tequila)** (`v0.1.0`–`v0.3.0`), **Whiskey**, **SHADDER**, and **MiniXS / JLVI** — even frame pacing, Reflex FG marker pacing fix, buffer sequence isolation (`LARP_BUFFER_SEQ_ISOLATE`), low-commit HUD, bilinear upscaler fallback & warm-manifest preservation, streaming/hitch fixes, half-res UI opt-in, `<9 GiB` 256 MiB RT pool sizing, and RT-ON sparse buffer stability (`LARP_RT_DEFER_UNMAP=never`).
- **[Bandaid](https://github.com/dasidk/bandaid)** (`dasidk/bandaid`, GPL-3.0-or-later) — opt-in CPU topology sizing, SMT primary-core placement, no-boost preemption avoidance, and used-only pipeline warm-up ported into Allan's `Bandaid CPU (S)` profile.
- **[VI-Ultrawide](https://github.com/outcome/VI-Ultrawide)** by outcome — built-in `21:9` / `32:9` ultrawide resolution & HUD scaling (`crates/larp-ultrawide`).
- **[D3D12MemoryAllocator](https://github.com/GPUOpen-LibrariesAndSDKs/D3D12MemoryAllocator)** (AMD GPUOpen, MIT) — Direct3D 12 memory allocation and defragmentation library.
- **[Universal MFG-Unlocker](https://github.com/dashdogy/MFG-Unlocker)**, **[Intel XeSS SDK 3.0.2](https://github.com/intel/xess/releases/tag/v3.0.2)**, and **Apex ANR** — optional external runtimes downloaded on demand with pinned SHA-256 verification (never bundled).
- **[VIctory](https://github.com/Marvisak/VIctory)**, **[XCL](https://github.com/ivall/xcl)**, **OceanDrive**, **GIMZZY**, **DropItLikeItsHot**, and **Boxon** — foundational Xbox Series HLE, D3D12, audio, M&K, and post-FX work across the ecosystem.
- **Typography (SIL Open Font License 1.1):** **[Plus Jakarta Sans](https://github.com/tokotype/PlusJakartaSans)** (Tokotype) and **[JetBrains Mono](https://github.com/JetBrains/JetBrainsMono)** (JetBrains), bundled offline for the Material Design 3 launcher and TrueType in-game overlay.
