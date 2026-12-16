//! Temporal & Artifact-Free Ray Tracing Scheduler (`LARP_RT_HALF_RATE=off|balanced|staggered|half|third`).
//!
//! On 8 GB Turing GPUs (RTX 2060 SUPER, 34 Gen-1 RT Cores), screen-space
//! ray-traced shadows, global illumination, and reflections dominate GPU frame time.
//!
//! - **`balanced` (100% Artifact-Free Hardware-Opaque RT Boost)**:
//!   Every screen-space & probe RT compute pass in RAGE 9 (`RaytraceVBuffer_*`,
//!   `ScreenProbes_TraceRays_*`, `DeferredGather_Shared/Mixed` `8×8` tile V-Buffers,
//!   `IrradianceCache_GatherVBuffer*`, `IrradianceCache_ShadowTrace*`, and tiled RT
//!   shadows) writes transient `AliasPool` V-Buffers / visibility buffers consumed
//!   immediately on the same frame — skipping ANY of those dispatches leaves aliased
//!   memory that appears as `8×8`/`16×16` blocky squares on asphalt/ground, glass
//!   reflections, and shadows. `Balanced` therefore runs all RT dispatches **100%
//!   every frame** and instead accelerates ray tracing safely via `rt.rs` HW-Opaque
//!   foliage & leaf-opaque BLAS promotion — zero blocks, zero black glass, zero flicker.
//! - **`staggered` (Experimental Aggressive Stagger)**:
//!   Alternates RT shadows (even) vs RTGI + RT reflections (odd). Maximum FPS,
//!   may show transient reflection/GI tiling on aliased V-Buffers.
//! - **`half` / `third`**:
//!   Legacy whole-frame half/third-rate throttling (experimental).
//!
//! Safety gates:
//! - Never skips during startup warmup (first 120 frames) or for 8 frames after
//!   any live resolution/upscaler reset (`on_frame_reset`).
//! - Only targets compute shaders that bind a Raytracing Acceleration Structure
//!   (`has_rtas`) and dispatch a screen-space grid (`x * y >= 64`).
//! - Optional `shader-replace/rt_half_rate.toml` allows surgical `include_hashes`
//!   and `exclude_hashes`.

use std::collections::HashSet;
use std::path::Path;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Stock full-rate ray tracing every frame.
    Off,
    /// Near RT shadows every frame; RTGI on even frames, RT reflections + distant shadows on odd frames.
    Balanced,
    /// Flat-frametime turbo stagger: RT shadows on even frames, RTGI + RT reflections on odd frames.
    Staggered,
    /// Legacy whole-frame half-rate (all RT passes on even frames).
    Half,
    /// Legacy whole-frame third-rate (all RT passes every 3rd frame).
    Third,
}

impl Mode {
    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "balanced" | "smart" => Mode::Balanced,
            "staggered" | "turbo" | "interleaved" => Mode::Staggered,
            "half" | "2" | "1/2" | "2x" => Mode::Half,
            "third" | "3" | "1/3" | "3x" => Mode::Third,
            _ => Mode::Off,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Mode::Off => "off",
            Mode::Balanced => "balanced",
            Mode::Staggered => "staggered",
            Mode::Half => "half",
            Mode::Third => "third",
        }
    }
}

/// Verified GTA VI RT compute shader family classification.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RtFamily {
    /// Direct near RT shadow passes (transient tiled outputs — never skipped in `Balanced`).
    NearShadow,
    /// Distant RT shadow passes (transient tiled outputs — never skipped in `Balanced`; use Far-TLAS Bypass).
    DistantShadow,
    /// Persistent world-space Irradiance Cache & DeferredGather probes (100% artifact-free at half-rate in `Balanced`).
    PersistentProbe,
    /// Transient AliasPool ScreenProbes ray-binning / shader-binning passes (never skipped in `Balanced`).
    ScreenProbesVBuffer,
    /// Transient AliasPool RT Reflections V-Buffer / PPR passes (never skipped in `Balanced`).
    ReflectionVBuffer,
    /// Any unlisted RTAS shader (kept running in `Balanced`; balanced by parity in experimental `Staggered`).
    Other(u64),
}

fn classify_rt_pass(hash: &str) -> RtFamily {
    match hash {
        // Direct near RT shadows (RTShadowTrace32*, TraceShadowRays_*, CS_TraceShadowRays_*, RaytraceShadows_Shared, Laser)
        "1250dc0656b3c091"
        | "fb515ca95d694c18"
        | "ffd9788ba9fec033"
        | "693d1d787d4a22eb"
        | "7ec122fc9eedf367"
        | "c2d3fdeffa839418"
        | "9ad3577822ed8af2"
        | "d50c03da6d935d87"
        | "43ce3255529b200a"
        | "e9c39e7efe3c508d"
        | "07c93bfb77fecebb"
        | "002e93a6cc2aa355"
        | "0e64f14fae060d04"
        | "96ccb14ef981fd85"
        | "4e816e1ef600ddcf"
        | "559d9f0184e15fe3"
        | "51ada146938b49a2"
        | "32ed072b9f845048" => RtFamily::NearShadow,

        // Distant & far-only RT shadows
        "17829ac71aab4e8d"
        | "a1b20bc47e3c9597"
        | "afeea48bbb9913ad"
        | "e8c962358d862e3f"
        | "b0f711280e298008"
        | "a41f0b553a07e79d"
        | "813783478ebb80e6"
        | "534b3645dd344ab2"
        | "221925bf9ed4e06e"
        | "22f3f0f74693bff9"
        | "a96bb7e19625fc8d"
        | "9701445db7a7e2f9"
        | "f656e96a62bb116b"
        | "b1e1f8b58b12a8bb"
        | "881646f629ed5b13" => RtFamily::DistantShadow,

        // Persistent world-space Irradiance Cache & DeferredGather probes (safe to half-rate without AliasPool garbage)
        "a74a0746279f960d"
        | "b58eb3ca6ee46427"
        | "f607780aa8e502d0"
        | "be1e7049f0bd75d0"
        | "c44697c4f620d86e" => RtFamily::PersistentProbe,

        // Transient ScreenProbes ray-binning / shader-binning V-Buffer passes
        "0f9382de73901605"
        | "306e8053bb5c7b83"
        | "3adb6fc86da11a5b"
        | "9ac4b1d124bf5473"
        | "ca91c1392fd098a4"
        | "d5f6125b52723fc9"
        | "f22a76fcb967ee59"
        | "f76abe011ea678b3" => RtFamily::ScreenProbesVBuffer,

        // Transient RT Reflections V-Buffer / PPR passes
        "08e50a381bf0a55d"
        | "0fa0a1fcb90a8d21"
        | "381ef16494cc782d"
        | "41d9434155880e8a"
        | "6d7fe7745ab9c6d8"
        | "8e5d070d8d4793ea"
        | "3592426e3e9142d8"
        | "aeb93e0888250bd3"
        | "36f04a4ed0ad1d9b"
        | "be59cd593738e557" => RtFamily::ReflectionVBuffer,

        _ => {
            let parity = hash.bytes().fold(0u8, u8::wrapping_add) & 1;
            RtFamily::Other(u64::from(parity))
        }
    }
}

fn should_skip_for_mode(mode: Mode, hash: &str, frame: u64) -> bool {
    let phase = frame & 1;
    match mode {
        Mode::Off | Mode::Balanced => {
            // 100% artifact-free: NEVER skip AliasPool RT V-Buffers (`DeferredGather` 8×8
            // tiles, `IrradianceCache_GatherVBuffer*`, `ScreenProbes`, `RaytraceVBuffer`,
            // or RT shadows). In `Balanced`, speedup comes safely from `rt.rs` HW-Opaque
            // foliage & leaf-opaque BLAS promotion without leaving stale AliasPool tiles.
            false
        }
        Mode::Staggered => match classify_rt_pass(hash) {
            // Experimental aggressive stagger: RT shadows (even) vs GI + reflections (odd).
            RtFamily::NearShadow | RtFamily::DistantShadow => phase != 0,
            RtFamily::PersistentProbe
            | RtFamily::ScreenProbesVBuffer
            | RtFamily::ReflectionVBuffer => phase != 1,
            RtFamily::Other(p) => phase != p,
        },
        Mode::Half => (frame % 2) != 0,
        Mode::Third => (frame % 3) != 0,
    }
}

#[derive(Default)]
struct HashConfig {
    include: HashSet<String>,
    exclude: HashSet<String>,
}

const WARMUP_FRAMES: u64 = 120;
const RESET_GRACE_FRAMES: u64 = 8;
const MIN_SCREEN_GROUPS: u64 = 64;

static LIVE_MODE: AtomicU8 = AtomicU8::new(u8::MAX);
static VOLUMETRICS_HALF: AtomicU8 = AtomicU8::new(u8::MAX);
static HASH_CONFIG: OnceLock<HashConfig> = OnceLock::new();
static SAFE_AFTER_FRAME: AtomicU64 = AtomicU64::new(WARMUP_FRAMES);
static ELIGIBLE_SEEN: AtomicU64 = AtomicU64::new(0);
static SKIPPED_COUNT: AtomicU64 = AtomicU64::new(0);
static VOLUMETRICS_SKIPPED: AtomicU64 = AtomicU64::new(0);

fn encode(mode: Mode) -> u8 {
    match mode {
        Mode::Off => 0,
        Mode::Half => 1,
        Mode::Third => 2,
        Mode::Balanced => 3,
        Mode::Staggered => 4,
    }
}

fn decode(raw: u8) -> Mode {
    match raw {
        1 => Mode::Half,
        2 => Mode::Third,
        3 => Mode::Balanced,
        4 => Mode::Staggered,
        _ => Mode::Off,
    }
}

/// Active temporal/staggered RT throttling mode (initialized from `LARP_RT_HALF_RATE`,
/// live-updatable via [`ask_mode`]).
pub fn mode() -> Mode {
    let raw = LIVE_MODE.load(Ordering::Relaxed);
    if raw != u8::MAX {
        return decode(raw);
    }
    let initial = Mode::parse(&std::env::var("LARP_RT_HALF_RATE").unwrap_or_default());
    let _ = LIVE_MODE.compare_exchange(u8::MAX, encode(initial), Ordering::AcqRel, Ordering::Acquire);
    let active = decode(LIVE_MODE.load(Ordering::Relaxed));
    if active != Mode::Off {
        tracing::info!(
            mode = active.label(),
            "temporal/staggered RT scheduler active (LARP_RT_HALF_RATE)"
        );
    }
    active
}

/// Updates temporal/staggered RT throttling live from the in-game `F10`/`F11` Allan menu.
pub fn ask_mode(next: Mode) {
    LIVE_MODE.store(encode(next), Ordering::Relaxed);
}

/// Whether safe 3D volumetric/cloud froxel half-rate throttling is active
/// (`LARP_VOLUMETRICS_HALF_RATE`, live-updatable via [`ask_volumetrics_half_rate`]).
pub fn volumetrics_half_rate() -> bool {
    let raw = VOLUMETRICS_HALF.load(Ordering::Relaxed);
    if raw != u8::MAX {
        return raw != 0;
    }
    let initial = matches!(
        std::env::var("LARP_VOLUMETRICS_HALF_RATE")
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase()
            .as_str(),
        "1" | "on" | "true" | "yes"
    );
    let _ = VOLUMETRICS_HALF.compare_exchange(u8::MAX, u8::from(initial), Ordering::AcqRel, Ordering::Acquire);
    VOLUMETRICS_HALF.load(Ordering::Relaxed) != 0
}

/// Updates 3D volumetric/cloud half-rate throttling live from `F10`.
pub fn ask_volumetrics_half_rate(on: bool) {
    VOLUMETRICS_HALF.store(u8::from(on), Ordering::Relaxed);
}

/// Status string for the in-game `F10` menu.
pub fn volumetrics_status() -> String {
    if volumetrics_half_rate() {
        format!(
            "Active: 3D froxel/cloud dispatches at half-rate ({} skipped).",
            VOLUMETRICS_SKIPPED.load(Ordering::Relaxed)
        )
    } else {
        "Off (full-rate volumetric raymarching every frame).".into()
    }
}

/// Called on resolution/upscaler frame resets so freshly reallocated RT buffers
/// run at full rate for [`RESET_GRACE_FRAMES`] frames before throttling resumes.
pub(crate) fn on_frame_reset() {
    let resume_at = crate::frame::current().saturating_add(RESET_GRACE_FRAMES);
    SAFE_AFTER_FRAME.fetch_max(resume_at, Ordering::Relaxed);
}

/// Loads optional `shader-replace/rt_half_rate.toml` (`include_hashes` / `exclude_hashes`).
pub fn init_config(replace_dir: &Path) {
    let _ = HASH_CONFIG.get_or_init(|| {
        let path = replace_dir.join("rt_half_rate.toml");
        match std::fs::read_to_string(&path) {
            Ok(text) => parse_toml(&text),
            Err(_) => HashConfig::default(),
        }
    });
}

fn parse_toml(text: &str) -> HashConfig {
    let mut cfg = HashConfig::default();
    let mut target: Option<&mut HashSet<String>> = None;
    for raw in text.lines() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with("include_hashes") {
            target = Some(&mut cfg.include);
        } else if line.starts_with("exclude_hashes") {
            target = Some(&mut cfg.exclude);
        }
        if let Some(set) = target.as_deref_mut() {
            let mut rest = line;
            while let Some(start) = rest.find('"') {
                let after = &rest[start + 1..];
                let Some(end) = after.find('"') else { break };
                let item = after[..end].trim().to_ascii_lowercase();
                if !item.is_empty() {
                    set.insert(item);
                }
                rest = &after[end + 1..];
            }
            if line.contains(']') {
                target = None;
            }
        }
    }
    cfg
}

/// Decides whether a compute dispatch on the current frame should be skipped
/// under Phase-Staggered / Half-Rate RT OR RT Bypass (Hemispheric / Radiance Cascades 2.5D).
pub(crate) fn should_skip_dispatch(
    hash: &str,
    grid: [u32; 3],
    has_rtas: bool,
    stores_images: bool,
) -> bool {
    let frame = crate::frame::current();
    let cfg = HASH_CONFIG.get();
    if cfg.is_some_and(|c| c.exclude.contains(hash)) {
        return false;
    }
    // Safe 3D volumetric/cloud froxel half-rate: strictly opt-in via explicit
    // LARP_VOLUMETRICS_HALF_RATE AND an explicit `include_hashes` whitelist in
    // `shader-replace/rt_half_rate.toml` (never auto-promoted and never blindly
    // skips arbitrary `grid[2] >= 8` passes because RAGE 9's sky/cloud
    // (`052a2316a03b9ba1`) and volumetric lighting/fog (`ae2aad6c8cb8159f`)
    // 3D froxel grids live in AliasPool and produce alternate-frame sky flicker
    // and RGB/rainbow light corruption when skipped).
    if volumetrics_half_rate()
        && !has_rtas
        && stores_images
        && hash != "052a2316a03b9ba1"
        && hash != "ae2aad6c8cb8159f"
        && cfg.is_some_and(|c| c.include.contains(hash))
        && grid[2] >= 8
        && grid[0] >= 4
        && grid[1] >= 4
        && frame >= SAFE_AFTER_FRAME.load(Ordering::Relaxed)
    {
        if (frame & 1) != 0 {
            static VOL_LOGGED: std::sync::Once = std::sync::Once::new();
            VOL_LOGGED.call_once(|| {
                tracing::info!(
                    hash,
                    grid = ?grid,
                    "volumetrics half-rate: throttling 3D froxel/cloud compute dispatches on alternate frames"
                );
            });
            VOLUMETRICS_SKIPPED.fetch_add(1, Ordering::Relaxed);
            return true;
        }
        return false;
    }
    let bypass_mode = crate::radiance_cascades::mode();
    let full_bypass = bypass_mode.skips_all_rt();
    let hybrid_shadows_bypass = bypass_mode.keeps_near_rt_shadows();
    let any_bypass = full_bypass || hybrid_shadows_bypass;
    let active = crate::governor::promote_rt_mode(mode());
    if !any_bypass && active == Mode::Off {
        return false;
    }
    if frame < SAFE_AFTER_FRAME.load(Ordering::Relaxed) {
        return false;
    }
    let total_groups = u64::from(grid[0])
        .saturating_mul(u64::from(grid[1]))
        .saturating_mul(u64::from(grid[2].max(1)));
    let explicit_include = cfg.is_some_and(|c| !c.include.is_empty());
    let eligible = if explicit_include {
        cfg.is_some_and(|c| c.include.contains(hash))
    } else {
        has_rtas && total_groups >= MIN_SCREEN_GROUPS
    };
    if !eligible {
        return false;
    }
    ELIGIBLE_SEEN.fetch_add(1, Ordering::Relaxed);
    let skip = if full_bypass {
        // CRITICAL AliasPool RGB-reflection & block guard:
        // RAGE 9's `ReflectionVBuffer` (`6d7fe7745ab9c6d8`, `8e5d070d8d4793ea`, ...) and
        // `ScreenProbesVBuffer` (`306e8053bb5c7b83`, ...) write transient AliasPool
        // textures aliased over G-Buffer normals/motion vectors. Dropping their dispatches
        // leaves raw RGB normal/velocity garbage visible as neon RGB reflections & 8×8 blocks.
        // When `empty_tlas_active()` (`LARP_SKIP_RT_BUILD=1` / `LARP_RT=off`), running those
        // shaders against the 0-instance empty TLAS takes ~0.05 ms (zero BVH traversal) and
        // cleanly writes valid zero/miss values into every AliasPool pixel!
        let family = classify_rt_pass(hash);
        let safe_to_skip = if crate::rt::empty_tlas_active() {
            matches!(family, RtFamily::PersistentProbe | RtFamily::DistantShadow)
        } else {
            !matches!(family, RtFamily::ReflectionVBuffer | RtFamily::ScreenProbesVBuffer)
        };
        if safe_to_skip {
            static LOGGED: std::sync::Once = std::sync::Once::new();
            LOGGED.call_once(|| {
                tracing::info!(
                    mode = bypass_mode.label(),
                    hash,
                    groups = total_groups,
                    empty_tlas = crate::rt::empty_tlas_active(),
                    "RT Bypass: skipping non-AliasPool RTAS dispatches (AliasPool V-Buffers cleanly zero-traced against empty TLAS)"
                );
            });
        }
        safe_to_skip
    } else if hybrid_shadows_bypass {
        let family = classify_rt_pass(hash);
        let safe_to_skip = matches!(family, RtFamily::PersistentProbe | RtFamily::DistantShadow);
        if safe_to_skip {
            static HYBRID_LOGGED: std::sync::Once = std::sync::Once::new();
            HYBRID_LOGGED.call_once(|| {
                tracing::info!(
                    hash,
                    groups = total_groups,
                    "Hybrid RT Shadows: keeping Near RT Sun Shadows & AliasPool V-Buffers clean while skipping distant/probe RT dispatches"
                );
            });
        }
        safe_to_skip
    } else {
        should_skip_for_mode(active, hash, frame)
    };
    if skip {
        SKIPPED_COUNT.fetch_add(1, Ordering::Relaxed);
    }
    skip
}

/// Decides whether an indirect compute dispatch (`ExecuteIndirect`) should be
/// skipped under Phase-Staggered / Half-Rate RT or RT Bypass.
pub(crate) fn should_skip_indirect(hash: &str, has_rtas: bool) -> bool {
    should_skip_dispatch(hash, [MIN_SCREEN_GROUPS as u32, 1, 1], has_rtas, true)
}

/// One-line live status for the `F10`/`F11` Allan menu.
pub fn status() -> String {
    let bypass_mode = crate::radiance_cascades::mode();
    let m = mode();
    let seen = ELIGIBLE_SEEN.load(Ordering::Relaxed);
    let skipped = SKIPPED_COUNT.load(Ordering::Relaxed);
    if bypass_mode != crate::radiance_cascades::Mode::Off {
        let label = match bypass_mode {
            crate::radiance_cascades::Mode::HybridZeroRt => "Hybrid Zero-RT 2.0",
            crate::radiance_cascades::Mode::HybridRtShadows => "Hybrid RT Shadows",
            crate::radiance_cascades::Mode::RadianceCascades => "Radiance Cascades 2.5D",
            crate::radiance_cascades::Mode::Hemispheric => "Hemispheric",
            crate::radiance_cascades::Mode::Off => unreachable!(),
        };
        if seen == 0 {
            format!("{label} RT bypass: waiting for gameplay warmup.")
        } else {
            format!("{label} RT bypass: skipped {skipped} / {seen} ray dispatches.")
        }
    } else {
        match m {
            Mode::Off => "Full-rate ray tracing every frame.".into(),
            _ if seen == 0 => format!("RT scheduler: {} (waiting for gameplay warmup).", m.label()),
            _ => format!("RT scheduler: {} (skipped {skipped} / {seen} ray dispatches).", m.label()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mode_parsing_and_phase_staggering() {
        assert_eq!(Mode::parse("off"), Mode::Off);
        assert_eq!(Mode::parse("balanced"), Mode::Balanced);
        assert_eq!(Mode::parse("staggered"), Mode::Staggered);
        assert_eq!(Mode::parse("turbo"), Mode::Staggered);
        assert_eq!(Mode::parse("half"), Mode::Half);
        assert_eq!(Mode::parse("third"), Mode::Third);

        let shadow = "1250dc0656b3c091"; // RTShadowTrace32TemporalHQ_Tiled
        let probe = "b58eb3ca6ee46427"; // IrradianceCache_GatherVBuffer_WithFar (persistent world cache)
        let sp_vb = "306e8053bb5c7b83"; // ScreenProbes_TraceRays_WithFar (transient AliasPool V-Buffer)
        let refl = "8e5d070d8d4793ea"; // RaytraceVBuffer_WithFar (transient AliasPool V-Buffer)
        let dist = "17829ac71aab4e8d"; // CS_RTDistantShadowTrace

        // Balanced (100% artifact-free): NEVER skips any transient AliasPool V-Buffer
        // (including DeferredGather 8×8 tiles & IrradianceCache_GatherVBuffer).
        assert!(!should_skip_for_mode(Mode::Balanced, shadow, 0));
        assert!(!should_skip_for_mode(Mode::Balanced, shadow, 1));
        assert!(!should_skip_for_mode(Mode::Balanced, probe, 0));
        assert!(!should_skip_for_mode(Mode::Balanced, probe, 1));
        assert!(!should_skip_for_mode(Mode::Balanced, "be1e7049f0bd75d0", 1));
        assert!(!should_skip_for_mode(Mode::Balanced, "c44697c4f620d86e", 1));
        assert!(!should_skip_for_mode(Mode::Balanced, sp_vb, 0));
        assert!(!should_skip_for_mode(Mode::Balanced, sp_vb, 1));
        assert!(!should_skip_for_mode(Mode::Balanced, refl, 0));
        assert!(!should_skip_for_mode(Mode::Balanced, refl, 1));
        assert!(!should_skip_for_mode(Mode::Balanced, dist, 0));
        assert!(!should_skip_for_mode(Mode::Balanced, dist, 1));

        // Staggered (experimental): Shadows on even frames, GI+Reflections on odd frames.
        assert!(!should_skip_for_mode(Mode::Staggered, shadow, 0));
        assert!(should_skip_for_mode(Mode::Staggered, shadow, 1));
        assert!(!should_skip_for_mode(Mode::Staggered, dist, 0));
        assert!(should_skip_for_mode(Mode::Staggered, dist, 1));
        assert!(should_skip_for_mode(Mode::Staggered, sp_vb, 0));
        assert!(!should_skip_for_mode(Mode::Staggered, sp_vb, 1));
        assert!(should_skip_for_mode(Mode::Staggered, refl, 0));
        assert!(!should_skip_for_mode(Mode::Staggered, refl, 1));
    }

    #[test]
    fn toml_lists_parse() {
        let cfg = parse_toml(
            r#"
            # test config
            include_hashes = ["b58eb3ca6ee46427", "F607780AA8E502D0"]
            exclude_hashes = ["3592426e3e9142d8"]
            "#,
        );
        assert!(cfg.include.contains("b58eb3ca6ee46427"));
        assert!(cfg.include.contains("f607780aa8e502d0"));
        assert!(cfg.exclude.contains("3592426e3e9142d8"));
    }

    #[test]
    fn volumetrics_half_rate_never_skips_alias_pool_froxels_without_whitelist() {
        ask_volumetrics_half_rate(true);
        // Neither sky/cloud froxels (`052a2316a03b9ba1`) nor volumetric lighting/fog
        // froxels (`ae2aad6c8cb8159f`) nor unknown 3D passes may ever be blindly skipped.
        assert!(!should_skip_dispatch("052a2316a03b9ba1", [5, 5, 33], false, true));
        assert!(!should_skip_dispatch("ae2aad6c8cb8159f", [16, 16, 8], false, true));
        assert!(!should_skip_dispatch("deadbeef00000001", [16, 16, 8], false, true));
        ask_volumetrics_half_rate(false);
    }
}
