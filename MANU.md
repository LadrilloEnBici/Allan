# Allan (Vodka Manu)

Independent project evolved on top of `skuza-oss/vodka` v0.4.15 (commit `7c48fd8`). Original upstream authorship and GPL-3.0-or-later license retained.

## Experimental XeSS integration

Settings → Upscaling & Frame Gen adds XeSS Off / 2x / 3x / 4x through MFG Unlocker 1.7.3's XeMFG standalone provider. This is a launcher integration, not a new native XeFG backend in the VODKA engine. The initial target is the user's RTX 2060 SUPER. In-game compatibility and pacing require validation.

The bridge requires Streamline, MFG Unlocker and Intel's SDK 3.0.2 runtime pair (`libxess_fg.dll` 1.3.1.78 and `libxell.dll`) in `mfg/RTXMFG-XeSS/`. At launch it enables DLSS upscaling, the DLSS FG input at 2x and Reflex through process environment overrides. MFG Unlocker's control file selects the XeSS output multiplier. The saved engine settings remain available when XeSS is switched Off and the game is restarted.

Only XeMFG fields in `RTXMFG-Universal.json` are changed. Other fields are preserved, original files receive `.manu-backup` copies, and malformed JSON is refused rather than overwritten. The standalone switch is numeric 0/1, matching the MFG parser.

## VRAM Guard (8 GB)

Settings → Graphics adds **VRAM Guard (8 GB)** (`Off`, `8 GB Balanced`, `8 GB XeFG`). When enabled, the launcher caps the effective `--card-budget` (6700 MB for Balanced, 6400 MB for 8 GB XeFG — always respecting a lower manual card budget) and sets:

- `LARP_KEPT_MIPS_MB` (96 / 64), `LARP_TEX_BLOCK_MB=16`, and `LARP_BURY_LAG` (32 / 24).
- `LARP_AUTO_TEXTURE_DROP` (1 / 2): dynamic hysteresis mip clamping in `cardmem.rs` when VRAM stays at/above 90% (or 95% for level 2), automatically recovering once VRAM drops to 78% or below.
- `LARP_VRAM_PRESSURE_RELIEF=1`: emergency kept-mip purge (only when `used >= 92%` of budget), 1 s idle spare-heap release in `heaps.rs`, cold read-only `Shadow` demotion from VRAM back to system RAM (`L0`) after 15 s / 180 frames idle (up to 32 MiB/s) in `shadow.rs`, and `D3D12_RESIDENCY_PRIORITY_LOW` hints on remaining cold VRAM shadows.
- `LARP_VRAM_DEFRAG=1`: asynchronous, zero-stall D3D12MA texture-pool defragmentation (`d3d12ma/shim.cpp`, `texheap.rs`, `texevents.rs`, `host.rs`) triggered only under high VRAM pressure (`>= 90%`, 5 s cooldown), relocating up to 12 MiB / 16 read-only streamed textures per pass via GPU `CopyResource` + SRV remake and waiting on `host::finished()` before `EndPass` frees emptied D3D12 heaps back to Windows.

## RT Bypass (Fallback Hemisférico) & Calibración HDR

Settings → Graphics adds **RT Bypass** (`Off` / `Hemisférico (Máx FPS)`):

- When set to `Hemisférico`, shows two linear HDR calibration sliders/inputs persisted to `launcher-config.json` and `settings.ini`:
  - **Intensidad GI (Lineal):** `0.01` – `0.25` (default `0.06`, `LARP_RT_BYPASS_GI_INTENSITY`).
  - **Tope HDR / Soft-Clamp:** `0.05` – `0.50` (default `0.15`, `LARP_RT_BYPASS_HDR_CLAMP`).
- Reads editable target shader hashes from `rt_bypass_hashes.json` beside the launcher (populated from PIX captures without recompiling), injects `#define GI_INTENSITY` and `#define MAX_GI` into the hemispheric HLSL template (sky + ground bounce + interior floor + HDR soft-clamp), compiles to `.dxil` with DXC when available, and deploys to `shader-replace/` using `.manu-backup` preservation.
- Returning to `Off` restores any `.manu-backup` files or deletes the generated files cleanly.
- Optional **Skip RT BVH Build** (`LARP_SKIP_RT_BUILD=1`): skips per-frame `BuildRaytracingAccelerationStructure` / rehydrate / copy work and shrinks the RT positions pool to 1 MiB using a valid empty TLAS (~300–600 MB VRAM + GPU/CPU savings when using full RT Bypass).
- **Screen-Space Radiance Cascades 2.5D (`LARP_RT_BYPASS=radiance_cascades`):** Native 4-pass D3D12 compute pipeline (`crates/larp-gpu/src/radiance_cascades.rs`) running right before DLSS/FSR upscaling over the live linear HDR color, depth, and G-Buffer (`albedo` + `oct24` world normals via `rr::gather_for_rc`). Merges 4 half-res `RGBA16F` cascades top-down (`C3 → C2 → C1 → C0`) with depth-aware bilateral upsampling, hemispheric sky/ground fallback, `GI_INTENSITY`, and Reinhard `MAX_GI` soft-clamp (~5 MB VRAM, zero stochastic noise, works out-of-the-box without manual PIX hashes).
- **RTGI & Denoiser Scanner (`vodka scan-rtgi` / `LARP_SCAN_RTGI=1`):** Catalogs all 14 known GTA VI ray-tracing and denoiser hashes (`f22a76fcb967ee59` ScreenProbes, `b58eb3ca6ee46427` IrradianceCache, `0ea6fac38d096770` DenoiseShadowMaskLDSPacked, etc.) and optionally captures 120 gameplay frames of live compute dispatches + binding counts into `rtgi_scan_report.json`.

## Variable Rate Shading (VRS) & Cold Asset L0 Offload

- **Hardware VRS (`LARP_VRS_MODE=off|1x2|2x2`):** Checks `D3D12_OPTIONS6.VariableShadingRateTier` at startup (Turing RTX 20-series supports Tier 2) and injects `RSSetShadingRate` on eligible 3D depth-tested raster passes (1–2 RTs: volumetrics, particles, smoke, water, transparents) while automatically forcing `1×1` on UI/HUD/post-FX (no depth), shadow/depth-only passes, and multi-RT G-Buffer geometry. Configurable per pixel-shader hash via `shader-replace/vrs_hashes.toml`.
- **Cold Asset L0 Offload (`LARP_OFFLOAD_COLD_L0=1`):** Extends VRAM Guard by demoting cold read-only static `Shadow` buffers to system RAM (`L0`) starting at 85% VRAM and hinting cold non-RT / non-G-Buffer streamed textures with `D3D12_RESIDENCY_PRIORITY_MINIMUM` (restoring `NORMAL` below 75% VRAM) so Windows WDDM pages cold textures before active Render Targets or Frame Generation surfaces.
- **Step Frame Pacing (`LARP_FRAME_PACING=stepped`, `LARP_FRAME_PACING_OFFSET_MS=0.0..4.0`):** Smooths frame times by stepping dynamically across `60 / 50 / 45 / 40 / 36 / 30 FPS` tiers using `p85 + offset` with `4`-frame step-down and `45`-frame step-up hysteresis.
- **Upstream `clancy-larp` / `larpcity/larp` 8 GB VRAM & CPU ports (`v0.4.13-allan.4`):**
  - Small host-copy packing (`LARP_PACK_COPIES`, auto-enabled on `< 10 GiB` GPUs, `larp #3169`): packs ≤ 192 KiB copies 4-per-256 KiB heap to cut D3D12 committed-resource overhead and VRAM fragmentation.
  - CPU fence-wait `WaitOnAddress` hook (`LARP_OPT_FENCE_WAIT`, default on, `larp #4477`): replaces title busy-spin at `+0x4FB0AD0` with 64-iter spin + `WaitOnAddress` woken from `fence::set`.
  - Immediate stale `Shadow` release on span invalidation (`larp #4726`), DirectStorage 4-class Realtime priority preservation (`larp #4014`), and decaying `console_insn` page-readable cache (`larp #4362`).
- **Allan Vice City UI Redesign & Settings Cleanup (`v0.4.13-allan.5`):**
  - High-contrast Vice City + Allan (Smiling Friends) palette locked across the launcher and in-game `F9`/`F10` HUD (midnight violet `#0b0714`/`#140d24`, Allan coral-red `#e64840`, Allan tie sky-blue `#4ec5f1`, Vice neon magenta `#ff3ea5`, sunset gold `#ffb648`). Theme picker and Palette Studio removed.
  - Bundled **Press Start 2P** (DaFont 8-bit bitmap font, SIL OFL 1.1) for section/page/card titles and **Barlow** (SIL OFL 1.1) for crisp body typography.
  - Cleaned obsolete/invalid UI settings: constrained `subrenderWorkers` to engine-supported `5..=8`, removed legacy `rt` and developer-only `lazyPipelines` switches from Advanced, fixed contextual dimming (`dlssInt8`/`useMfgUnlocker`/`mfgMenuKey`/`scaling_mode`/motion blur), and removed legacy `VODKA` UI strings.

## DirectX 12 SM 6.10, `dx::linalg` INT8 & Neural Denoiser

- **Agility SDK 1.621.0 + DXC 1.10.2611.19:** `vodka.exe` exports `D3D12SDKVersion = 621`, `scripts/get-runtimes.ps1` and the launcher Runtimes tab fetch verified Agility SDK `1.621.0` and optional `DXC 1.10.2611.19`.
- **Hardware detection (`crates/larp-gpu/src/linalg.rs` + `vodka gpu-caps`):** Probes `D3D_SHADER_MODEL_6_10`, `D3D12_FEATURE_LINEAR_ALGEBRA_SUPPORT` (Tier 1.0), and INT8 Cooperative Vector / Wave MMA matrix operations via `CheckFeatureSupport`. Logged on startup and displayed in **PC Setup**. If unsupported, `LARP_NEURAL_DENOISER=1` auto-disables and falls back cleanly to stock SM 6.6.
- **Neural Denoiser INT8 (`LARP_NEURAL_DENOISER=1`):** Controlled from Settings → Graphics and configured via `shader-replace/neural_denoiser.toml` (`entry_hash`, `skip_hashes`, `weights`). Replaces `entry_hash` with the 3-layer 16×16 INT8 MLP `cs_6_10` shader (`shaders/replace/neural_denoiser_int8.cs610.hlsl`, loading INT8 weights once per threadgroup in `groupshared` memory, shipped with `neural_denoiser_weights_dummy.bin`), skips `skip_hashes` with Enhanced Barrier UAV/SRV reconciliation, and supports `LARP_DUMP_DENOISER=1` to dump training captures to `dumps/denoiser/` for PyTorch INT8 quantization.

## Menu

The shortcut defaults to Insert. Backspace, F11 and Keep existing are also available. Changes apply on next launch. The local package requests automatic menu opening on its first foreground launch. This is a workaround for missing hotkey input, not a verified input-hook fix.

## Shared cache

The portable launcher configuration points to the original cache and shader-replace directories. Neither is copied or cleared. The prepared package reuses the unchanged original `vodka.exe`. Missing cache entries may still compile normally. The original data directory and bindings are retained too.

## Build

In `launcher`, install locked pnpm dependencies, run `node node_modules/typescript/bin/tsc --noEmit` and `node node_modules/vite/bin/vite.js build`.
In `launcher/src-tauri`, run `cargo test --locked` and `cargo build --release --locked`.
Copy `target/release/larp-launcher.exe` to the portable package as `vodka-launcher.exe`.
Built-in auto-updates check and install SHA-256 verified `allan_win64.zip` releases directly from `https://github.com/LadrilloEnBici/Allan`.

## References

- https://github.com/skuza-oss/vodka
- https://github.com/ka1qux/clancy-larp
- https://github.com/larpcity/larp
- https://github.com/dashdogy/MFG-Unlocker/blob/main/docs/xemfg.md
- https://github.com/dashdogy/MFG-Unlocker/blob/main/docs/menu.md
- https://github.com/intel/xess/releases/tag/v3.0.2

Intel's license accompanies its runtime pair. Game files, caches, saves and user-specific configuration must not be included in a source fork.
