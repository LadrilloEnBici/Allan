# Allan

**Allan** is an independent Windows x64 compatibility layer and launcher evolved from the [**VODKA** (`skuza-oss/vodka` v0.4.15, commit `7c48fd8`)](https://github.com/skuza-oss/vodka) and **`larp`** ([larpcity/larp](https://github.com/larpcity/larp) / [CNF-larp-GTA-6](https://github.com/roystonfernz21/CNF-larp-GTA-6)) foundation — focused on real-world stability, 8 GB VRAM survival, modern UI/UX, and multi-engine Frame Generation on NVIDIA RTX GPUs.

**[Latest Release (`allan_win64.zip`)](https://github.com/LadrilloEnBici/Allan/releases/latest)** · **[Issues & Feedback](https://github.com/LadrilloEnBici/Allan/issues)**

Retaining full GPL-3.0-or-later licensing and upstream attribution, **Allan** expands independently with:
- **Multi-Engine Frame Generation (`DLSS FG` / `Intel XeSS FG 2×–4×` / `Apex ANR FG Beta`)**:
  - **Intel XeSS Frame Generation (XeMFG 2×–4×)** in `vodka-launcher` via [MFG-Unlocker v1.7.3](https://github.com/dashdogy/MFG-Unlocker) + [Intel XeSS SDK 3.0.2](https://github.com/intel/xess/releases/tag/v3.0.2) (`libxess_fg.dll`, `libxell.dll`), with automatic `LARP_DLSS_INT8` conflict suppression.
  - **Apex ANR Frame Generation (Beta `V.B20`)** (`Off` / `2×` / `3×` / `4×`) with 1-click SHA-256 verified runtime installer (`anr-fg`), `.allan-anr-managed` staging, `.manu-backup` preservation, and WebView2 lock-safe cleanup.
- **Faster Shader & PSO Compilation + Per-Driver Windows Blob Cache**:
  - Scales pipeline compile workers to `logical_cores - 1` (up to 24, override via `LARP_PIPELINE_WORKERS`) for ~22% faster bulk pipeline builds.
  - Per-driver Windows PSO cache folder (`blobs-win-<vendor>-<device>-<umd>`, opt-out `LARP_BLOB_CACHE_PER_DRIVER=0`) with O(1) one-time migration and fast bailout on `DRIVER_VERSION_MISMATCH` / `ADAPTER_NOT_FOUND` streaks.
- **Tested 8 GB Default Profile (`settings.ini` + Launcher Defaults)**:
  - Fresh installs automatically seed Allan's tested Series S 8 GB baseline (`frame_rate = 30`, `upscaler = dlss`, `upscaler_mode = performance`, `dlssPreset = L`, `dlssInt8 = auto-precision`, `frame_generation = 3x`, `vram_guard = balanced`, `offload_cold_l0 = on`, `frame_pacing = stepped` @ `2.00 ms`, `reflex = boost`, zero `[untested]` pool overrides) without ever overwriting existing user configs.
- **VRAM Guard (8 GB)** (`Off` / `8 GB Balanced` / `8 GB XeFG`) across both launcher and engine (`vodka.exe`):
  - Caps `--card-budget` (6700 MB / 6400 MB) and tunes `LARP_KEPT_MIPS_MB` (96 / 64), `LARP_TEX_BLOCK_MB=16`, and `LARP_BURY_LAG` (32 / 24).
  - **Dynamic Auto-Mip Clamping (`LARP_AUTO_TEXTURE_DROP=1|2`)** with hysteresis (`>=90%` for 3 s steps mip drop up; `<=78%` for 8 s restores full detail, always preserving the player's manual `texture_detail` floor).
  - **Active VRAM Pressure Relief (`LARP_VRAM_PRESSURE_RELIEF=1`)**: emergency kept-mip purge (`>=92%` budget), 1 s idle spare-heap release, cold read-only `Shadow` demotion from VRAM back to system RAM (`L0`, 15 s / 180 frames idle, up to 32 MiB/s), and `D3D12_RESIDENCY_PRIORITY_LOW` hints on remaining cold VRAM shadows.
  - **Async D3D12MA VRAM Defragmentation (`LARP_VRAM_DEFRAG=1`)**: incrementally compacts fragmented non-RT texture pools under high pressure (`>=90%`, 5 s cooldown, up to 12 MiB / 16 textures per pass) via GPU `CopyResource` + live SRV remake (`descriptor::remake`) with fence-synchronized `EndPass` and deferred-free safety gate, returning emptied 16 MiB heaps to Windows without GPU stalls.
- **RT Bypass (`Off` / `Hemispheric` / `Radiance Cascades 2.5D`) + HDR Calibration + Skip RT BVH Build**: includes both the `shader-replace/` hemispheric fallback template and a native 4-level D3D12 **Screen-Space Radiance Cascades 2.5D** compute pipeline (`LARP_RT_BYPASS=radiance_cascades`) reading live HDR color, depth, and G-Buffer (`albedo` + `oct24` normals) before DLSS/FSR with zero stochastic noise, linear `GI_INTENSITY` (`0.01–0.25`), `MAX_GI` HDR soft-clamp (`0.05–0.50`), optional `LARP_SKIP_RT_BUILD=1` (~300–600 MB VRAM saved), plus a built-in **RTGI & Denoiser Scanner** (`vodka scan-rtgi` / `LARP_SCAN_RTGI=1`).
- **Hardware Variable Rate Shading (`LARP_VRS_MODE=off|1x2|2x2`)**: probes `D3D12_OPTIONS6.VariableShadingRateTier` (Tier 2 on RTX 20+) and applies `RSSetShadingRate` to heavy 3D depth-tested passes while keeping UI, post-FX, shadows, and G-Buffer at `1×1` (editable `shader-replace/vrs_hashes.toml`).
- **Cold Asset L0 Offload (`LARP_OFFLOAD_COLD_L0=1`)**: demotes cold read-only static buffers to system RAM (`L0`) at >=85% VRAM and hints cold non-RT streamed textures with `D3D12_RESIDENCY_PRIORITY_MINIMUM` so WDDM pages them before active Render Targets.
- **Step Frame Pacing (`LARP_FRAME_PACING=stepped`, `LARP_FRAME_PACING_OFFSET_MS=0.0–4.0`)**: smooths frame-time spikes with discrete `60/50/45/40/36/30 FPS` tiers, configurable latency offset (default `1.5 ms`), and step-down / step-up hysteresis.
- **8 GB VRAM & CPU Efficiency Ports (`v0.4.13-allan.4`)**: small host-copy heap packing (`LARP_PACK_COPIES`, auto-on `< 10 GiB` GPUs), `WaitOnAddress` CPU fence-wait hook (`LARP_OPT_FENCE_WAIT`), immediate stale `Shadow` release on draw span invalidation, DirectStorage Realtime priority class preservation, and decaying `console_insn` readable-page cache.
- **High-Contrast Vice City + Allan UI (`v0.4.13-allan.5`)**: custom high-contrast Allan + Vice City palette synced to the in-game `F9`/`F10` HUD, **Press Start 2P** (8-bit, SIL OFL 1.1) section titles + **Barlow** (SIL OFL 1.1) body font, theme-picker removal, and obsolete/invalid UI switch cleanup (`subrenderWorkers` constrained to `5..=8`, legacy `rt`/`lazyPipelines` removed, contextual dimming fixed).
- **DirectX 12 SM 6.10 + `dx::linalg` INT8 Neural Denoiser (`LARP_NEURAL_DENOISER=1`)**:
  - Upgraded to **Direct3D 12 Agility SDK 1.621.0** (`D3D12SDKVersion = 621`) and **DXC 1.10.2611.19** (`cs_6_10`).
  - Probes hardware/driver SM 6.10 and LinAlg INT8 support (`vodka gpu-caps`, surfaced in **PC Setup**), automatically falling back to stock SM 6.6 if unsupported.
  - Ships a 3-layer 16×16 INT8 MLP `cs_6_10` compute shader (`shaders/replace/neural_denoiser_int8.cs610.hlsl`, `groupshared` weights, dummy INT8 weights binary), `neural_denoiser.toml` (`entry_hash` + `skip_hashes` with Enhanced Barrier UAV/SRV reconciliation), and optional `LARP_DUMP_DENOISER=1` training-pair dumper.
- Configurable MFG Unlocker overlay menu hotkey (`Insert`, `Backspace`, `F11`, or `Keep existing`) with `.manu-backup` preservation.
- Built-in auto-updater synced directly with GitHub Releases (`LadrilloEnBici/Allan`, `allan_win64.zip` + `SHA256SUMS.txt`), preserving user configs, saves, caches, and runtimes.

See [MANU.md](MANU.md) for Allan's build steps and technical notes.

**This repository and its releases contain no original game files, game code, game assets, saves, caches, or proprietary SDK binaries (NVIDIA DLSS/Streamline, AMD FSR, Intel XeSS, MFG-Unlocker).** Supply your own copy of the Xbox Series title and external runtimes under their respective license terms. The project is independent of the game's developer and publisher. The layer uses replacement HLSL written by hand or adapted from the layer's own shader translation output. See `shaders/replace/README.md` in the source tree.

## Project & Releases

- Source code & changelog: [LadrilloEnBici/Allan](https://github.com/LadrilloEnBici/Allan)
- Portable Windows x64 releases (`allan_win64.zip` + `SHA256SUMS.txt`): [GitHub Releases](https://github.com/LadrilloEnBici/Allan/releases)
- Bug reports & feature requests: [GitHub Issues](https://github.com/LadrilloEnBici/Allan/issues)

## Requirements

- **An NVIDIA GeForce RTX card.** VODKA is built and tested on NVIDIA only. AMD and Intel cards are not supported: AMD cards often crash in the driver's shader compiler. On AMD, use [LarpCity's AMD build](https://github.com/larpcity/larp/releases).
- Windows 10 or 11 x64 and an x86-64-v3 CPU with AVX2.
- A Direct3D 12 GPU and driver with Shader Model 6.6, Resource Binding Tier 3 for direct descriptor indexing, and support for 32-lane waves. Hardware ray tracing requires DXR. The benchmark below used an RTX 3070 and the Series S preset. Other GPUs, drivers, and the Series X preset may behave differently. [Direct3D 12 descriptor indexing requirements](https://microsoft.github.io/DirectX-Specs/d3d/HLSL_SM_6_6_DynamicResources.html#device-capability).
- Microsoft Direct3D 12 Agility SDK 1.621.0 beside the executable. The downloader also offers DXC 1.10 (SM 6.10 / LinAlg), DLSS, FidelityFX, Streamline, and SDL3 for the features you use.

## Quick start

Download `allan_win64.zip` and `SHA256SUMS.txt` from the same release. Compare the listed hash with the output of `Get-FileHash -Algorithm SHA256 .\allan_win64.zip`, then extract the ZIP to a writable folder outside your game directory.

### GUI launcher

Keep `vodka-launcher.exe` beside `vodka.exe` and open it. Point it to your game folder, install the verified runtimes (including NVIDIA Streamline and built-in **MFG-Unlocker** for RTX 20/30/40 DLSS Frame Generation), customize your theme in **Settings → Game & Paths** (synced live to the in-game `F9` performance HUD, `F10` menu, and Compiling Pipelines banner via `LARP_OVERLAY_THEME`), remap controls in **Settings → Keybinds**, adjust your quick graphics settings on the Play screen, and hit **Play**. Settings auto-save directly to `settings.ini` and the launcher config, and the launcher automatically checks GitHub Releases for SHA-256-verified updates. The launcher uses Microsoft Edge WebView2.

### Command line

Open PowerShell in the extracted folder. This example downloads the Direct3D runtime, DLSS, Streamline, MFG-Unlocker (for RTX 20/30/40 DLSS Frame Generation), FidelityFX, and SDL3. Use `-Components D3D12` for the Direct3D runtime alone. The downloader verifies pinned SHA-256 digests and saves upstream license terms beside them.

```powershell
.\scripts\get-runtimes.ps1 -Components D3D12,DLSS,Streamline,MFG,FSR,SDL3
$env:LARP_DLSS_PATH = Join-Path $PWD.Path 'dlss'
$env:LARP_STREAMLINE_DIR = Join-Path $PWD.Path 'streamline'
$env:LARP_MFG_UNLOCKER = Join-Path $PWD.Path 'mfg\MFGUnlocker.dll'
$env:LARP_FSR_PATH = Join-Path $PWD.Path 'fsr'
$env:LARP_RESOLUTION = '1920x1080'
$env:LARP_FRAME_RATE = '60'
.\vodka.exe run 'F:\Games\Xbox Series Title\game_scarlett_master.exe' --execute --console series-s
```

Run `.\vodka.exe config` to see the active data and cache paths. On Windows they default to `%LOCALAPPDATA%\larp\data` and `%LOCALAPPDATA%\larp\cache`. Set `LARP_DATA_DIR` and `LARP_CACHE_DIR` to use other locations outside the source checkout.

### Native DLSS Frame Generation on RTX 20/30/40/50 (Built-in MFG-Unlocker)

On NVIDIA RTX GPUs (including RTX 20/30/40 series), the launcher integrates [Universal MFG-Unlocker v1.7.3](https://github.com/dashdogy/MFG-Unlocker) directly alongside NVIDIA Streamline so you get **native DLSS Frame Generation (2×–4×) + NVIDIA Reflex** with much higher visual quality than FSR Frame Generation:

```ini
upscaler = dlss
upscaler_mode = quality
frame_generator = dlss
frame_generation = 2x
reflex = on
```

`upscaler_mode` takes `native` (DLAA: full resolution, Series X only), `ultra quality`, `quality`, `balanced`, `performance` or `ultra performance`.

FSR is also available for both upscaler and frame generator (`frame_generator = fsr`, `frame_generation = 2x`). The benchmark figures below count native rendered frames with frame generation disabled.

### PC Setup

The launcher's **PC Setup** page (opened once on first start) checks the usual causes of crashes and low frame rates: pagefile, NVIDIA shader cache profile, which GPU runs `vodka.exe` on PCs with two GPUs, hardware-accelerated GPU scheduling, driver version, game files, controller remappers, overlays, RAM and disk space, plus settings for your card's VRAM. **Apply all recommended** fixes them in one go (pagefile and GPU scheduling ask for administrator approval and a restart). Coming from LarpCity? The same page finds your LarpCity saves and imports them, backing up VODKA's own saves first.

### Mods

`.dll` and `.asi` mods in a `mods` folder beside `vodka.exe` load before the game starts (ported from LarpCity). `.asi` files beside ViceHook (`vicehook.dll`) are left to it. `LARP_MODS_DIR` adds another folder, `LARP_NO_MODS=1` turns loading off. Mods run with full access to your PC: only use ones you trust.

### Ultrawide (built-in VI-Ultrawide)

Turn on **Ultrawide** in the launcher's Graphics page (or set `LARP_ULTRAWIDE=1`) to play at your monitor's own resolution: 21:9, 32:9 or any other shape, with the HUD and menus laid out for it and the loading art fitted. It is [VI-Ultrawide](https://github.com/outcome/VI-Ultrawide) by **outcome**, built into `vodka.exe` (no `dxgi.dll` needed). Its options (a fixed `res_x`/`res_y` instead of the monitor's, `fov_scale`, `hud_scale`, `disable_upscaling`, ...) are in `ultrawide\uw-options.ini` beside `vodka.exe`, created on the first start with it on. Off by default; 16:9 players need nothing.

### Native PC Keyboard & Mouse Controls

VODKA ships with native 1:1 raw mouse aiming, context-aware per-seat driving/boat/aircraft controls, surgical native RAGE actions (`H` headlights, `G` quick throw/detonate, `X` swap camera shoulder, `Ctrl` underwater dive, `RMB` drive-by aim without braking, scroll-wheel weapon switching, 0 ms minigame right-stick detection), PC keyboard key-cap / PlayStation button prompts, and a live in-game **`F10 → Controls`** editor (ported from `CNF-Mouse-Keyboard`, `Night6767/NativeKeyboardandMouse`, `Darner`, and `larpcity/larp`, GPL-3.0-or-later).

> **In-game preset:** Set GTA VI's in-game controller scheme (**Pause → Settings → Controls**) to **`Classic`** (the game's stock default on fresh saves) so `Shift` = Sprint, `Ctrl` = Crouch, `Space` = Jump/Handbrake, `R` = Reload, `Q` = Cover, and PC key-cap prompts match out of the box.

- **Live hotkeys:** `F5` Force On-Foot toggle · `F6` cursor lock/unlock · `F7` First-Person View · `F8` cycle vehicle camera auto-center (`auto` 1.5 s / `off` / `on`) · `[` / `]` live AimSensitivity · `F9` performance HUD · `F10` settings & live Controls · `Alt+Enter` borderless fullscreen toggle.

### Post-Processing & Screen Effects

In **Settings → Graphics → Post-Processing & Screen Effects** (also in `settings.ini` and the in-game `F10` menu), you can toggle:

- **Motion Blur** (`motion_blur`) — camera and object motion blur.
- **Depth of Field** (`depth_of_field` / `LARP_DEPTH_OF_FIELD=0`) — *experimental*; disables depth-of-field blur so everything stays in focus.
- **Vignette** (`vignette` / `LARP_VIGNETTE=0`) — *experimental*; disables final-pass corner darkening (re-translates only the ~13 composite shaders on next launch).
- **Aim & Speed Vignette** (`aim_vignette` / `LARP_AIM_VIGNETTE=0`) — *experimental, build 1.0.2.1*; disables the extra dark vignette and exposure shift while aiming or driving fast.
- **Dark Screen Edges** (`dark_edges` / `LARP_DARK_EDGES=0`) — *experimental, partial*; disables the dark top/bottom/side screen gradients in both the composite and local-exposure grid.
- **Heat Haze** (`heat_haze` / `LARP_HEAT_HAZE=0`) — *experimental*; takes the built-in zero-heat-haze skip path in `PS_EarlyComposite_HeatHaze_*` and `CS_*ApplyDiffusionInScattering_HeatHaze`, removing heat shimmer distortion while keeping sky and atmospheric scattering intact.

All five shader/hook toggles default to **On** (leaving the title's look and full shader cache untouched until toggled off).

## Performance

Measured on an **RTX 3070 8 GB** + **Ryzen 5 7600 (6C/12T)**, Xbox Series S preset, **1920×1080**, **DLSS Quality (Preset K)**, **Hardware Ray Tracing ON**, **Native / Frame Generation OFF**, 8 subrender workers, warm caches:

### VODKA v0.4.0 vs LarpCity `v1.2.6-rc.2` (Back-to-Back Warm Runs, `-NoCardTimes`)

| Benchmark | **VODKA v0.4.0** | LarpCity `v1.2.6-rc.2` (`06c7b857`) | Gain |
| --- | ---: | ---: | ---: |
| **City — Median (120 s open world)** | **`30.4 fps`** (`33.0 ms`) | `25.4 fps` (`39.4 ms`) | **+19.7%** (`+5.0 fps` / `-6.4 ms`) |
| **City — Matched Draws (`8.4k–9.1k`)** | **`29.8 fps`** | `26.0 fps` | **+14.6%** (`+3.8 fps`) |
| **City — 1% Low (p99 frametime)** | **`23.4 fps`** (`42.8 ms`) | `20.4 fps` (`49.1 ms`) | **+14.7%** (`+3.0 fps`) |
| **City — CPU Frame Prep** | **`3.9 ms`** | `6.3 ms` | **-38.1%** (`-2.4 ms`) |
| **Prologue — Median (best of 2 `rc.2`)** | **`47.0 fps`** | `43.2 fps` | **+8.8%** (`+3.8 fps`) |
| **Prologue — 1% Low (p99 frametime)** | **`36.2 fps`** | `33.0 fps` | **+9.7%** (`+3.2 fps`) |
| **Prologue — Peak VRAM** | **`6,122 MB`** | `6,414 MB` | **-292 MB** |

### Deterministic Prologue Cutscene (Historical Progression, `-NoCardTimes`)

| Metric / Draw Band | Original `cnf` v2 (`ce75e9b`) | **VODKA v0.2.2** | **VODKA v0.3.0 (Fat LTO + PGO)** | Gain vs `cnf` v2 |
| --- | --- | --- | --- | --- |
| **Overall Median FPS** | `40.20 fps` (`25.60 ms`) | `49.70 fps` (`20.10 ms`) | **`49.70 fps`** (`20.10 ms`) | **+23.6%** (`-5.50 ms`) |
| **Overall Mean FPS** | `36.34 fps` | `45.59 fps` | **`47.11 fps`** | **+29.6%** |
| **500–2000 draws** (interior / close-ups) | `43.80 fps` (`23.90 ms`) | `52.50 fps` (`19.10 ms`) | **`55.20 fps`** (`18.10 ms`) | **+26.0%** (`-5.80 ms`) |
| **3000–4500 draws** (heavy outdoor / water) | `27.60 fps` (`36.20 ms`) | `35.90 fps` (`27.80 ms`) | **`38.60 fps`** | **+39.9%** |
| **4500–7000 draws** (peak complexity) | `31.50 fps` (`31.70 ms`) | `35.90 fps` (`27.80 ms`) | **`36.90 fps`** | **+17.1%** |
| **Time to World Entry** | `60.5 s` | `52.4 s` | **`42.4 s`** | **-29.9%** (`-18.1 s`) |
| **Peak VRAM** | `7511 MB` | `7428 MB` | **`6415 MB`** | **-1096 MB** |

### Apples-to-Apples Same-Path `v0.2.2` → `v0.3.0` Progression (`LARP_CARD_TIMES=1`, `-Fast`)

| Build (same binary path & warm cache) | Overall Median | Mean | 1% Low | CPU Prep Median | `500–2000` draws | `3000–4500` draws |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| **VODKA v0.2.2** baseline | `38.70 fps` (`26.00 ms`) | `39.67 fps` | `25.40 fps` | `6.20 ms` | `49.50 fps` (`22.00 ms`) | `30.20 fps` |
| **VODKA v0.3.0 (Fat LTO + PGO)** | **`50.00 fps`** (`20.00 ms`) | **`47.14 fps`** | **`33.40 fps`** | **`3.00 ms`** | **`55.70 fps`** (`18.40 ms`) | **`37.60 fps`** |
| **Net `v0.3.0` Gain vs `v0.2.2`** | **+11.30 FPS (+29.2%)** | **+7.47 FPS** | **+8.00 FPS (+31.5%)** | **-3.20 ms (>2×)** | **+6.20 FPS (-3.60 ms)** | **+7.40 FPS (+24.5%)** |

### Open-World City Stress Test (`v0.3.0`, 15 s warmup + 120 s measurement, `-NoCardTimes`, 7000+ draws)

- **Overall:** **`33.00 fps` median** (`30.30 ms`), **`32.96 fps` mean**, **`48.4 s` world entry**, **`5867 MB` peak VRAM** (with NVIDIA DXCache trimmer reclaiming up to **~3.0 GB** of system RAM working set and `sendprep` gaining up to **1.29 ms/frame** of CPU/GPU overlap).
- **By draw band:** `3000–4500`: **`37.70 fps`** · `4500–7000`: **`33.10 fps`** · `7000+`: **`32.00 fps`** (`31.30 ms`).

In addition to Sprints 1–8 (which cut D3D12 command-list submissions from **152.5 to 78 lists/frame** and stripped >28,000 static DXIL instructions while keeping bit-exact unfused `SV_Position` invariance), `v0.3.0` adds Fat LTO + Prologue/City PGO (`x86-64-v3`), `RaytraceVBuffer` release-counter removal & `RAY_FLAG_SKIP_PROCEDURAL_PRIMITIVES` across 81 compute RT shaders, VRAM `LiveSlab` + `PREFER_FAST_TRACE` DXR acceleration, lock-free descriptor & region hot paths, 8 GB VRAM size-segregated heaps + `ownedslab` + `placeline`, split `sendprep` submissions, the complete **Gimzzy v3.0.0** audio-crackling and RAM/VRAM leak fix pack, and `larp-shader` exact mesh output counts & native f16/interp fixes. See the [changelog](CHANGELOG.md) for full details.

### Offline shader prewarming

To pre-translate shaders into the active `LARP_CACHE_DIR\shaders` cache before launching (also integrated into the GUI launcher):

```powershell
.\vodka.exe prepare-shaders 'F:\Games\Xbox Series Title' --pipelines
```

## Build from source

Install Rust via rustup, Visual Studio Build Tools with the C++ x64 workload and Windows SDK, and an x64 DirectX Shader Compiler. This checkout specifies its Rust toolchain in `rust-toolchain.toml`. The packaging script looks for DXC in `DXC`, the Windows Kits, the Vulkan SDK under `C:\VulkanSDK`, and PATH, in that order. Set `DXC` explicitly if you need a specific compiler version.

```powershell
.\scripts\build-release.ps1
```

The script builds `vodka.exe` with `-C target-cpu=x86-64-v3`, compiles the replacement shaders through Cargo, and writes `dist\vodka-win64`, its ZIP, and `dist\SHA256SUMS.txt`. Use `-TargetDir` to choose the Cargo output location or `-SkipBuild` to repackage an existing compatible release build. To run a source build, extract the resulting ZIP outside the checkout and follow the quick start.

For a launcher build, install Node.js, pnpm, and WebView2. In `launcher\`, run `pnpm install` and `pnpm tauri build`. The packager bundles the launcher as `vodka-launcher.exe` when available.

## License and credits

**Allan** and upstream **VODKA** are licensed under **GPL-3.0-or-later**. Third-party source retains its upstream notices. Publish each binary release alongside equivalent access to the complete corresponding source for that exact build at no additional charge, including its build scripts, shader sources, and launcher sources when applicable. See [LICENSE](LICENSE) and [GPLv3 section 6](https://www.gnu.org/licenses/gpl-3.0.html#section6).

- **VODKA**, by **skuza** and contributors (GPL-3.0-or-later), provides the direct upstream base (`v0.4.15`, commit `7c48fd8`), including the Tauri v2 launcher, build-ID release guard, City CPU Pack (8-shard heapfeed, pager backoff, `libdeflate 1.27`, `libopus 1.5.2`, XMA O(1) VLC, MT row-band detile, Intel `CLZERO` patching), DualSense adaptive triggers/haptics, Simple F9 overlay, DLAA/Ultra Quality modes, PC Setup & mods loader, VI-Ultrawide integration, D3D12 optimizations, replacement shaders, and PGO/LTO performance work. [skuza-oss/vodka](https://github.com/skuza-oss/vodka).
- **Intel XeSS SDK** (`intel/xess`, v3.0.2) provides the optional external XeSS Frame Generation runtime pair (`libxess_fg.dll` and `libxell.dll`), supplied separately by the user under Intel's license terms and never bundled in this repository. [intel/xess](https://github.com/intel/xess/releases/tag/v3.0.2).

- **VIctory**, by Marvisak and contributors, provides the original Xbox Series compatibility layer. [VIctory](https://github.com/Marvisak/VIctory).
- **XCL**, by ivall and contributors, served as a reference for title behavior. The resulting fixes were written in VIctory's code. [XCL](https://github.com/ivall/xcl).
- **Darner**, by TrustNo1 and contributors, provided mouse and keyboard bindings, 1:1 mouse look, map and menu hooks, and post-processing shader/hook strips (`depth_of_field`, `vignette`, `aim_vignette`, `dark_edges`, originally by way of VIda and ZiZc3's VI-Patch) ported from `v2026.12.04.01`. Darner also provided the benchmark baseline. [Darner](https://git.gtahub.st/TrustNo1/Darner).
- **larp (CNF build)** and its contributors provided the direct source base for this fork. [CNF-larp-GTA-6](https://github.com/roystonfernz21/CNF-larp-GTA-6).
- **Community Enhanced larp** (`gamingwithhomie/larp`) and its contributors provided several ported correctness, stability, performance, and screen-effect toggles (save recovery, indirect-record validation, BC7 dictionary decoding, GPU buffer sync/readback, `Wait32BitValueX` mask, Chapter 1 hang fix, upload deduplication, VRAM/RT/query optimizations, and PR #591 screen-effect wiring). [gamingwithhomie/larp](https://github.com/gamingwithhomie/larp).
- **VI-Ultrawide**, by outcome, provides ultrawide and any-resolution support with a scaled HUD (v0.1.9, built in as `crates/larp-ultrawide`). [outcome/VI-Ultrawide](https://github.com/outcome/VI-Ultrawide).
- **Universal MFG-Unlocker** (`dashdogy/MFG-Unlocker`), downloaded on demand with pinned SHA-256 verification by the launcher and `scripts/get-runtimes.ps1`, unlocks native Streamline DLSS Frame Generation on RTX 20/30/40 GPUs. [dashdogy/MFG-Unlocker](https://github.com/dashdogy/MFG-Unlocker).
- **OceanDrive**, by SpaYco and contributors (GPL-3.0), provided async depth-tested geometry / depth-only / shadow / quad-mask PSO compilation, slow PSO stall diagnostics, Series S native TAAU upscaler fallback, and automatic NVIDIA shader-heap profile setup. [OceanDrive](https://oceanport.site/SpaYco/OceanDrive).
- **Upstream `larpcity/larp`** contributors (GPL-3.0-or-later) and **[`ka1qux/clancy-larp`](https://github.com/ka1qux/clancy-larp)** (GPL-3.0-or-later) provided dozens of ported CPU/GPU/DXR/shader/correctness improvements integrated across `v0.3.0`–`v0.4.13-allan.4` (including `#930`, `#1017`, `#1092`, `#1127`, `#1140`, `#1400`, `#1403`, `#1418`, `#1432`, `#1436`, `#1437`, `#1444`, `#1447`, `#1459`, `#1465`, `#1477`, `#1526`, `#1549`, `#1585`, `#1640`, `#1679`, `#1684`, `#1700`, `#1712`, `#1713`, `#1716`, `#1717`, `#1719`, `#1735`, `#1755`, `#1769`, `#1774`, `#1818`, `#1820`, `#1837`, `#1860`, `#1864`, `#1874`, `#1965`, `#2458`, `#3096`, `#3121`, `#3145`, `#3169`, `#3251`, `#3531`, `#4014`, `#4362`, `#4477`, `#4726`). [larpcity/larp](https://github.com/larpcity/larp).
- **GIMZZY** (`GimzzyLarpSrcV3.0.0`, GPL-3.0-or-later) provided the audio crackling fix suite (MMCSS `"Pro Audio"` + `THREAD_PRIORITY_TIME_CRITICAL`, x86_64 MXCSR FTZ+DAZ denormal flushing, 60 ms XMA decoded-ahead lead buffer, pooled XMA/Opus buffers, non-blocking refill, 50 ms dry-hold), RAM/VRAM leak & settle-hitch cures (`drivercache` NVIDIA DXCache working-set trimmer, `sweepfree`, `cardwait`, placed-view shape ring & descriptor normalization), GPU overlap/RT improvements (`sendprep`, `placeline`, `cullfirst`, `LARP_RT_FAST_TRACE`), and `larp-shader` passes (`meshexact`, `interphigh`, `f16native`).
- **DropItLikeItsHot** (`RicerBoy/DropItLikeItsHot`, GPL-3.0-or-later), **MiniXS** (`Androtim/MiniXS`, GPL-3.0-or-later), and **Boxon** (`CaullenOmdahl/Boxon`, GPL-3.0-or-later) provided `LARP_FILLED_LEVELS` (`#764`), the `descriptor::remake` / `with_host_or_pending` fixes (`#469`/`#471`), 64-way address-striped `watch.rs` + 4 KiB dirty tracking + 2 MiB `cold_skip` + hybrid `frame.rs` spin-sleep + dynamic MMCSS `"Games"` worker boost (`MiniXS #482`).
