# Vodka Manu

Personal launcher based on skuza-oss/vodka 0.4.7, commit 4cfce857a424d3b28f400f40bdc81bf755816762. Original authorship and GPL license retained.

## Experimental XeSS integration

Settings → Upscaling & Frame Gen adds XeSS Off / 2x / 3x / 4x through MFG Unlocker 1.7.3's XeMFG standalone provider. This is a launcher integration, not a new native XeFG backend in the VODKA engine. The initial target is the user's RTX 2060 SUPER. In-game compatibility and pacing require validation.

The bridge requires Streamline, MFG Unlocker and Intel's SDK 3.0.2 runtime pair (`libxess_fg.dll` 1.3.1.78 and `libxell.dll`) in `mfg/RTXMFG-XeSS/`. At launch it enables DLSS upscaling, the DLSS FG input at 2x and Reflex through process environment overrides. MFG Unlocker's control file selects the XeSS output multiplier. The saved engine settings remain available when XeSS is switched Off and the game is restarted.

Only XeMFG fields in `RTXMFG-Universal.json` are changed. Other fields are preserved, original files receive `.manu-backup` copies, and malformed JSON is refused rather than overwritten. The standalone switch is numeric 0/1, matching the MFG parser.

## VRAM Guard (8 GB)

Settings → Graphics adds **VRAM Guard (8 GB)** (`Off`, `8 GB Balanced`, `8 GB XeFG`). When enabled, the launcher caps the effective `--card-budget` (6400 MB for Balanced, 6000 MB for 8 GB XeFG — always respecting a lower manual card budget) and sets:

- `LARP_KEPT_MIPS_MB` (64 / 32), `LARP_TEX_BLOCK_MB=16`, and `LARP_BURY_LAG` (24 / 16).
- `LARP_AUTO_TEXTURE_DROP` (1 / 2): dynamic hysteresis mip clamping in `cardmem.rs` when VRAM stays at/above 90% (or 95% for level 2), automatically recovering once VRAM drops to 78% or below.
- `LARP_VRAM_PRESSURE_RELIEF=1`: aggressive kept-mip purge under pressure, 1 s idle spare-heap release in `heaps.rs`, cold read-only `Shadow` demotion from VRAM back to system RAM (`L0`) up to 64 MiB/s in `shadow.rs`, and `D3D12_RESIDENCY_PRIORITY_LOW` hints on remaining cold VRAM shadows.
- `LARP_VRAM_DEFRAG=1`: asynchronous, zero-stall D3D12MA texture-pool defragmentation (`d3d12ma/shim.cpp`, `texheap.rs`, `texevents.rs`, `host.rs`) relocating up to 16 MiB / 24 read-only streamed textures per pass via GPU `CopyResource` + SRV remake and waiting on `host::finished()` before `EndPass` frees emptied D3D12 heaps back to Windows.

## Menu

The shortcut defaults to Insert. Backspace, F11 and Keep existing are also available. Changes apply on next launch. The local package requests automatic menu opening on its first foreground launch. This is a workaround for missing hotkey input, not a verified input-hook fix.

## Shared cache

The portable launcher configuration points to the original cache and shader-replace directories. Neither is copied or cleared. The prepared package reuses the unchanged original `vodka.exe`. Missing cache entries may still compile normally. The original data directory and bindings are retained too.

## Build

In `launcher`, install locked pnpm dependencies, run `node node_modules/typescript/bin/tsc --noEmit` and `node node_modules/vite/bin/vite.js build`.
In `launcher/src-tauri`, run `cargo test --locked` and `cargo build --release --locked`.
Copy `target/release/larp-launcher.exe` to the portable package as `vodka-launcher.exe`.
Upstream auto-updates are disabled to preserve the custom build.

## References

- https://github.com/skuza-oss/vodka
- https://github.com/dashdogy/MFG-Unlocker/blob/main/docs/xemfg.md
- https://github.com/dashdogy/MFG-Unlocker/blob/main/docs/menu.md
- https://github.com/intel/xess/releases/tag/v3.0.2

Intel's license accompanies its runtime pair. Game files, caches, saves and user-specific configuration must not be included in a source fork.
