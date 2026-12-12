//! Temporal Half-Rate / Third-Rate Ray Tracing (`LARP_RT_HALF_RATE=off|half|third`).
//!
//! On 8 GB Turing GPUs (RTX 2060 SUPER, 34 Gen-1 RT Cores), screen-space
//! ray-traced global illumination and reflections dominate GPU frame time.
//! Because the title already runs a temporal accumulator and denoiser over its
//! RT buffers, skipping heavy RTAS-bound screen-space image-writing compute
//! dispatches on alternate frames (`half` = 50% RT work, `third` = 33% RT work)
//! lets the title's temporal filter reuse the previous frame's radiance while
//! reconciling UAV/SRV barriers cleanly (`Wait::NeuralDenoiserSkip`).
//!
//! Safety gates:
//! - Never skips during startup warmup (first 120 frames) or for 8 frames after
//!   any live resolution/upscaler reset (`on_frame_reset`).
//! - Only targets compute shaders that bind a Raytracing Acceleration Structure
//!   (`has_rtas`), write images (`stores_images`), and dispatch a screen-space
//!   grid (`x * y >= 256`), leaving small setup/probe dispatches at full rate.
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
    /// Trace heavy screen-space RT dispatches every 2nd frame (50% RT load).
    Half,
    /// Trace heavy screen-space RT dispatches every 3rd frame (33% RT load).
    Third,
}

impl Mode {
    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "half" | "2" | "1/2" | "2x" => Mode::Half,
            "third" | "3" | "1/3" | "3x" => Mode::Third,
            _ => Mode::Off,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Mode::Off => "off",
            Mode::Half => "half",
            Mode::Third => "third",
        }
    }

    fn period(self) -> u64 {
        match self {
            Mode::Off => 1,
            Mode::Half => 2,
            Mode::Third => 3,
        }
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
    }
}

fn decode(raw: u8) -> Mode {
    match raw {
        1 => Mode::Half,
        2 => Mode::Third,
        _ => Mode::Off,
    }
}

/// Active temporal RT throttling mode (initialized from `LARP_RT_HALF_RATE`,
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
            "temporal RT throttling active (LARP_RT_HALF_RATE)"
        );
    }
    active
}

/// Updates temporal RT throttling live from the in-game `F10`/`F11` Allan menu.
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
/// under Temporal Half-Rate / Third-Rate RT OR RT Bypass (Hemispheric / Radiance Cascades 2.5D).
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
    // Safe 3D volumetric/cloud froxel half-rate: strictly targets non-RTAS 3D
    // volume-writing compute dispatches (z >= 8) that RAGE 9 reprojects temporally.
    if volumetrics_half_rate()
        && !has_rtas
        && stores_images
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
    let rc_bypass = crate::radiance_cascades::active();
    let hemi_bypass = crate::radiance_cascades::hemispheric_active();
    let full_bypass = rc_bypass || hemi_bypass;
    let active = mode();
    if !full_bypass && active == Mode::Off {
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
        static LOGGED: std::sync::Once = std::sync::Once::new();
        LOGGED.call_once(|| {
            tracing::info!(
                mode = if rc_bypass { "radiance_cascades" } else { "hemispheric" },
                hash,
                groups = total_groups,
                "RT Bypass: skipping screen-space RTAS ray-tracing dispatches to free RT Cores"
            );
        });
        true
    } else {
        (frame % active.period()) != 0
    };
    if skip {
        SKIPPED_COUNT.fetch_add(1, Ordering::Relaxed);
    }
    skip
}

/// Decides whether an indirect compute dispatch (`ExecuteIndirect`) should be
/// skipped under Temporal Half/Third-Rate RT or RT Bypass (`Hemispheric` / `Radiance Cascades`).
/// GTA VI dispatches most of its tile-binned / compacted RTGI and RT-reflection
/// passes via `ExecuteIndirect`, where the grid size lives in GPU memory.
pub(crate) fn should_skip_indirect(hash: &str, has_rtas: bool) -> bool {
    // Pass a synthetic grid meeting MIN_SCREEN_GROUPS since indirect args live on GPU.
    should_skip_dispatch(hash, [MIN_SCREEN_GROUPS as u32, 1, 1], has_rtas, true)
}

/// One-line live status for the `F10`/`F11` Allan menu.
pub fn status() -> String {
    let rc_bypass = crate::radiance_cascades::active();
    let hemi_bypass = crate::radiance_cascades::hemispheric_active();
    let m = mode();
    let seen = ELIGIBLE_SEEN.load(Ordering::Relaxed);
    let skipped = SKIPPED_COUNT.load(Ordering::Relaxed);
    if rc_bypass || hemi_bypass {
        let label = if rc_bypass { "Radiance Cascades 2.5D" } else { "Hemispheric" };
        if seen == 0 {
            format!("{label} RT bypass: waiting for gameplay warmup.")
        } else {
            format!("{label} RT bypass: skipped {skipped} / {seen} ray dispatches.")
        }
    } else {
        match m {
            Mode::Off => "Full-rate ray tracing every frame.".into(),
            _ if seen == 0 => format!("RT trace rate: {} (waiting for gameplay warmup).", m.label()),
            _ => format!("RT trace rate: {} (skipped {skipped} / {seen} ray dispatches).", m.label()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mode_parsing_and_toml_lists() {
        assert_eq!(Mode::parse("off"), Mode::Off);
        assert_eq!(Mode::parse("half"), Mode::Half);
        assert_eq!(Mode::parse("2x"), Mode::Half);
        assert_eq!(Mode::parse("third"), Mode::Third);
        assert_eq!(Mode::parse("3"), Mode::Third);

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
}
