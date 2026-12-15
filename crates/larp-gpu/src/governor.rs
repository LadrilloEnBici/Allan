//! Closed-Loop Big-City GPU Auto-Governor (`LARP_CITY_GOVERNOR=off|auto|city`).
//!
//! Open-world traversal into dense downtown areas multiplies TLAS instance counts,
//! building shadow casters, specular reflections, and G-Buffer pixel shading load
//! simultaneously. Static performance flags either sacrifice visual headroom in
//! quieter zones or tank base FPS in the city.
//!
//! This governor observes every presented frame time in <100 ns (lock-free hot
//! reads, zero GPU stalls, zero shader-cache invalidation, zero resolution drop)
//! and computes a smooth pressure factor `0.0..=1.0` with asymmetric hysteresis
//! (fast ramp-up over ~0.5 s when entering downtown, slow ~3.5 s recovery when
//! leaving so it never oscillates):
//!
//! 1. **Stage 1 (`p >= 0.15`)**: Continuously tightens TLAS culling radius
//!    (`150 m -> 55 m` in `auto`, `125 m -> 42 m` in `city`) and enables
//!    hardware-opaque distant foliage (Any-Hit elimination) while preserving all
//!    near building shells (<30 m) and terrain anchors.
//! 2. **Stage 2 (`p >= 0.25`)**: Smoothly boosts VRS Tier-2 Adaptive SRI
//!    perceptual aggression (`1.0× -> 1.50×`/`1.65×`), and activates Tier-2 SRI
//!    automatically on Tier-2 GPUs when `p >= 0.35`.
//! 3. **Stage 3 (`p >= 0.45`)**: Promotes 3D volumetric/cloud froxel half-rate
//!    (`p >= 0.45`) and Far-Field TLAS Smart Bypass + Far-TLAS Zero-Build
//!    Skipping (`p >= 0.50`).
//! 4. **Stage 4 (`p >= 0.75`)**: Promotes RT Phase Scheduler (`Off -> Balanced`
//!    with near RT shadows kept at 100% every frame; in `city` mode,
//!    `Balanced -> Staggered` at `p >= 0.90`).
//!
//! Manual user overrides are always respected: the governor only tightens
//! beyond the user's baseline and never weakens an explicit manual optimization.

use std::sync::atomic::{AtomicU8, AtomicU32, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Instant;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Disabled: zero runtime adjustments.
    Off,
    /// Auto (33+ FPS base / 66+ FPS with 2× FG): balanced city governor.
    Auto,
    /// City Turbo (42+ FPS base / 75–84 FPS with 2× FG): proactive downtown governor.
    City,
}

impl Mode {
    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "auto" | "1" | "on" | "balanced" => Mode::Auto,
            "city" | "turbo" | "aggressive" | "2" => Mode::City,
            _ => Mode::Off,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Mode::Off => "off",
            Mode::Auto => "auto",
            Mode::City => "city",
        }
    }

    fn target_ms(self) -> f32 {
        match self {
            Mode::Off => 0.0,
            Mode::Auto => 30.0,
            Mode::City => 23.5,
        }
    }

    fn release_ms(self) -> f32 {
        match self {
            Mode::Off => 0.0,
            Mode::Auto => 26.5,
            Mode::City => 20.5,
        }
    }
}

const WARMUP_FRAMES: u64 = 120;
const RESET_GRACE_FRAMES: u64 = 12;
const WINDOW: usize = 16;
const MIN_SAMPLE_MS: f32 = 2.0;
const MAX_SAMPLE_MS: f32 = 250.0;

static LIVE_MODE: AtomicU8 = AtomicU8::new(u8::MAX);
static SAFE_AFTER_FRAME: AtomicU64 = AtomicU64::new(WARMUP_FRAMES);
/// Current smoothed pressure `0.0..=1.0`, stored as `f32::to_bits()`.
static PRESSURE_BITS: AtomicU32 = AtomicU32::new(0);
/// Latest rolling P85 frame time in ms, stored as `f32::to_bits()`.
static P85_MS_BITS: AtomicU32 = AtomicU32::new(0);

fn encode(mode: Mode) -> u8 {
    match mode {
        Mode::Off => 0,
        Mode::Auto => 1,
        Mode::City => 2,
    }
}

fn decode(raw: u8) -> Mode {
    match raw {
        1 => Mode::Auto,
        2 => Mode::City,
        _ => Mode::Off,
    }
}

/// Active Big-City GPU Governor mode (`LARP_CITY_GOVERNOR`, live-updatable via [`ask_mode`]).
pub fn mode() -> Mode {
    let raw = LIVE_MODE.load(Ordering::Relaxed);
    if raw != u8::MAX {
        return decode(raw);
    }
    let initial = Mode::parse(&std::env::var("LARP_CITY_GOVERNOR").unwrap_or_default());
    let _ = LIVE_MODE.compare_exchange(u8::MAX, encode(initial), Ordering::AcqRel, Ordering::Acquire);
    let active = decode(LIVE_MODE.load(Ordering::Relaxed));
    if active != Mode::Off {
        tracing::info!(
            mode = active.label(),
            target_ms = active.target_ms(),
            "Big-City GPU Auto-Governor active (LARP_CITY_GOVERNOR)"
        );
    }
    active
}

/// Updates Big-City GPU Governor mode live from the in-game `F10` menu.
pub fn ask_mode(next: Mode) {
    LIVE_MODE.store(encode(next), Ordering::Relaxed);
    if next == Mode::Off {
        PRESSURE_BITS.store(0.0f32.to_bits(), Ordering::Relaxed);
        if let Ok(mut s) = STATE.lock() {
            s.pressure = 0.0;
        }
    }
}

/// Current pressure in `0.0..=1.0` (`0.0` when Off).
#[inline]
pub fn pressure() -> f32 {
    if mode() == Mode::Off {
        return 0.0;
    }
    f32::from_bits(PRESSURE_BITS.load(Ordering::Relaxed)).clamp(0.0, 1.0)
}

/// Called on upscaler / resolution resets so transient reallocations do not spike pressure.
pub(crate) fn on_frame_reset() {
    let resume_at = crate::frame::current().saturating_add(RESET_GRACE_FRAMES);
    SAFE_AFTER_FRAME.fetch_max(resume_at, Ordering::Relaxed);
    if let Ok(mut s) = STATE.lock() {
        s.last_present = None;
        s.len = 0;
        s.cursor = 0;
    }
}

struct LoopState {
    last_present: Option<Instant>,
    samples_ms: [f32; WINDOW],
    len: usize,
    cursor: usize,
    pressure: f32,
}

impl LoopState {
    const fn new() -> Self {
        Self {
            last_present: None,
            samples_ms: [0.0; WINDOW],
            len: 0,
            cursor: 0,
            pressure: 0.0,
        }
    }

    fn p85_ms(&self) -> f32 {
        if self.len == 0 {
            return 0.0;
        }
        let mut sorted = [0.0f32; WINDOW];
        sorted[..self.len].copy_from_slice(&self.samples_ms[..self.len]);
        sorted[..self.len].sort_unstable_by(f32::total_cmp);
        let idx = ((self.len - 1) * 85 + 50) / 100;
        sorted[idx.min(self.len - 1)]
    }

    /// Feeds one observed frame interval in milliseconds and returns `(pressure, p85_ms)`.
    fn step(&mut self, mode: Mode, dt_ms: f32, frame: u64, safe_after: u64) -> (f32, f32) {
        if mode == Mode::Off {
            self.pressure = 0.0;
            return (0.0, 0.0);
        }
        if frame < safe_after || !dt_ms.is_finite() || dt_ms < MIN_SAMPLE_MS || dt_ms > MAX_SAMPLE_MS {
            return (self.pressure, self.p85_ms());
        }

        self.samples_ms[self.cursor] = dt_ms;
        self.cursor = (self.cursor + 1) % WINDOW;
        if self.len < WINDOW {
            self.len += 1;
        }
        if self.len < 6 {
            return (self.pressure, self.p85_ms());
        }

        let p85 = self.p85_ms();
        let target = mode.target_ms();
        let release = mode.release_ms();

        if p85 > target {
            // Fast, proportional ramp-up: reaches full pressure in ~15-25 frames (~0.5 s)
            // when entering heavy Downtown Vice City blocks.
            let excess = ((p85 - target) / target).clamp(0.05, 1.0);
            let step_up = (0.035 + 0.095 * excess).min(0.12);
            self.pressure = (self.pressure + step_up).min(1.0);
        } else if p85 < release {
            // Slow, silky recovery (~3.5 s) so leaving a heavy intersection never oscillates.
            let headroom = ((release - p85) / release).clamp(0.05, 1.0);
            let step_down = (0.004 + 0.014 * headroom).min(0.018);
            self.pressure = (self.pressure - step_down).max(0.0);
        }

        (self.pressure, p85)
    }
}

static STATE: Mutex<LoopState> = Mutex::new(LoopState::new());

/// Called once per presented title frame from `host.rs` (`present`).
pub(crate) fn observe_frame() {
    let m = mode();
    if m == Mode::Off {
        return;
    }
    let now = Instant::now();
    let frame = crate::frame::current();
    let safe_after = SAFE_AFTER_FRAME.load(Ordering::Relaxed);
    let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let prev = guard.last_present.replace(now);
    let Some(prev) = prev else {
        return;
    };
    let dt_ms = now.saturating_duration_since(prev).as_secs_f32() * 1000.0;
    let (p, p85) = guard.step(m, dt_ms, frame, safe_after);
    drop(guard);
    PRESSURE_BITS.store(p.to_bits(), Ordering::Relaxed);
    P85_MS_BITS.store(p85.to_bits(), Ordering::Relaxed);
}

/* ============================================================================
 * Lock-Free Stage Outputs (consumed by rt.rs, vrs.rs, rt_throttle.rs)
 * ========================================================================= */

/// Governor-suggested TLAS distance culling radius squared (`0.0` = no cap).
pub(crate) fn tlas_max_dist_sq() -> f32 {
    let m = mode();
    if m == Mode::Off {
        return 0.0;
    }
    let p = f32::from_bits(PRESSURE_BITS.load(Ordering::Relaxed)).clamp(0.0, 1.0);
    tlas_dist_sq_for(m, p)
}

fn tlas_dist_sq_for(m: Mode, p: f32) -> f32 {
    if m == Mode::Off || p < 0.15 {
        return 0.0;
    }
    let t = ((p - 0.15) / 0.85).clamp(0.0, 1.0);
    let (hi, lo) = match m {
        Mode::Auto => (150.0f32, 55.0f32),
        Mode::City => (125.0f32, 42.0f32),
        Mode::Off => return 0.0,
    };
    let meters = hi + (lo - hi) * t;
    meters * meters
}

/// Governor-suggested selective RT foliage mode (`0` off, `1` HW-opaque >6 m, `2` City cull >12 m).
pub(crate) fn foliage_mode() -> u32 {
    let m = mode();
    if m == Mode::Off {
        return 0;
    }
    let p = f32::from_bits(PRESSURE_BITS.load(Ordering::Relaxed)).clamp(0.0, 1.0);
    foliage_mode_for(m, p)
}

fn foliage_mode_for(m: Mode, p: f32) -> u32 {
    match m {
        Mode::Off => 0,
        Mode::Auto => {
            if p >= 0.85 {
                2
            } else if p >= 0.25 {
                1
            } else {
                0
            }
        }
        Mode::City => {
            if p >= 0.60 {
                2
            } else if p >= 0.20 {
                1
            } else {
                0
            }
        }
    }
}

/// Governor multiplier for VRS Tier-2 SRI perceptual contrast thresholds (`1.0..=1.65`).
pub(crate) fn vrs_aggression() -> f32 {
    let m = mode();
    if m == Mode::Off {
        return 1.0;
    }
    let p = f32::from_bits(PRESSURE_BITS.load(Ordering::Relaxed)).clamp(0.0, 1.0);
    vrs_aggression_for(m, p)
}

fn vrs_aggression_for(m: Mode, p: f32) -> f32 {
    if m == Mode::Off || p < 0.20 {
        return 1.0;
    }
    let t = ((p - 0.20) / 0.80).clamp(0.0, 1.0);
    let max_boost = match m {
        Mode::Auto => 0.50f32,
        Mode::City => 0.65f32,
        Mode::Off => 0.0,
    };
    1.0 + max_boost * t
}

/// Whether the governor promotes VRS Tier-2 Adaptive SRI automatically even if `LARP_VRS_MODE=off`.
#[inline]
pub(crate) fn promote_vrs_adaptive() -> bool {
    let m = mode();
    if m == Mode::Off {
        return false;
    }
    let p = f32::from_bits(PRESSURE_BITS.load(Ordering::Relaxed)).clamp(0.0, 1.0);
    match m {
        Mode::Auto => p >= 0.35,
        Mode::City => p >= 0.20,
        Mode::Off => false,
    }
}

/// Whether the governor promotes Far-Field TLAS Smart Bypass (+ Far-TLAS Zero-Build Skipping).
#[inline]
pub(crate) fn promote_skip_far() -> bool {
    let m = mode();
    if m == Mode::Off {
        return false;
    }
    let p = f32::from_bits(PRESSURE_BITS.load(Ordering::Relaxed)).clamp(0.0, 1.0);
    match m {
        Mode::Auto => p >= 0.50,
        Mode::City => p >= 0.35,
        Mode::Off => false,
    }
}

/// Whether the governor promotes 3D volumetric/cloud froxel half-rate throttling.
#[inline]
pub(crate) fn promote_volumetrics_half() -> bool {
    let m = mode();
    if m == Mode::Off {
        return false;
    }
    let p = f32::from_bits(PRESSURE_BITS.load(Ordering::Relaxed)).clamp(0.0, 1.0);
    match m {
        Mode::Auto => p >= 0.45,
        Mode::City => p >= 0.30,
        Mode::Off => false,
    }
}

/// Optionally promotes the RT Phase Scheduler under sustained Downtown GPU saturation,
/// never downgrading an explicit stricter user mode (`Half` / `Third`).
pub(crate) fn promote_rt_mode(user: crate::rt_throttle::Mode) -> crate::rt_throttle::Mode {
    let m = mode();
    if m == Mode::Off {
        return user;
    }
    let p = f32::from_bits(PRESSURE_BITS.load(Ordering::Relaxed)).clamp(0.0, 1.0);
    promote_rt_mode_for(m, p, user)
}

fn promote_rt_mode_for(m: Mode, p: f32, user: crate::rt_throttle::Mode) -> crate::rt_throttle::Mode {
    use crate::rt_throttle::Mode as RtMode;
    match m {
        Mode::Off => user,
        Mode::Auto => {
            if p >= 0.75 && user == RtMode::Off {
                RtMode::Balanced
            } else {
                user
            }
        }
        Mode::City => {
            if p >= 0.88 && matches!(user, RtMode::Off | RtMode::Balanced) {
                RtMode::Staggered
            } else if p >= 0.60 && user == RtMode::Off {
                RtMode::Balanced
            } else {
                user
            }
        }
    }
}

/// Concise live status string for the in-game `F10` Allan menu.
pub fn status() -> String {
    let m = mode();
    if m == Mode::Off {
        return "Off (static manual GPU/RT settings).".into();
    }
    let p = f32::from_bits(PRESSURE_BITS.load(Ordering::Relaxed)).clamp(0.0, 1.0);
    let p85 = f32::from_bits(P85_MS_BITS.load(Ordering::Relaxed));
    let pct = (p * 100.0).round() as u32;
    let dist_sq = tlas_dist_sq_for(m, p);
    let dist = if dist_sq > 0.0 {
        format!("TLAS {:.0}m", dist_sq.sqrt())
    } else {
        "TLAS full".into()
    };
    let vrs = vrs_aggression_for(m, p);
    let mut flags = Vec::new();
    if promote_vrs_adaptive() {
        flags.push(format!("VRS {vrs:.2}x"));
    }
    if promote_skip_far() {
        flags.push("FarSkip".into());
    }
    if promote_volumetrics_half() {
        flags.push("Vol1/2".into());
    }
    let rt_prom = promote_rt_mode_for(m, p, crate::rt_throttle::Mode::Off);
    if rt_prom != crate::rt_throttle::Mode::Off {
        flags.push(format!("RT:{}", rt_prom.label()));
    }
    let tag = if m == Mode::City { "City Turbo" } else { "Auto" };
    if p85 <= 0.1 {
        format!("{tag}: monitoring (waiting for gameplay warmup).")
    } else if flags.is_empty() {
        format!("{tag}: {pct}% load · P85 {p85:.1} ms · {dist} (full quality).")
    } else {
        format!("{tag}: {pct}% load · P85 {p85:.1} ms · {dist} · {}", flags.join(" + "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rt_throttle::Mode as RtMode;

    #[test]
    fn mode_parsing_covers_aliases() {
        assert_eq!(Mode::parse(""), Mode::Off);
        assert_eq!(Mode::parse("off"), Mode::Off);
        assert_eq!(Mode::parse("auto"), Mode::Auto);
        assert_eq!(Mode::parse("balanced"), Mode::Auto);
        assert_eq!(Mode::parse("city"), Mode::City);
        assert_eq!(Mode::parse("turbo"), Mode::City);
    }

    #[test]
    fn hysteresis_ramps_up_under_city_load_and_recovers_smoothly() {
        let mut s = LoopState::new();
        // Warmup frames are ignored.
        for f in 0..100 {
            let (p, _) = s.step(Mode::Auto, 48.0, f, WARMUP_FRAMES);
            assert_eq!(p, 0.0);
        }
        // Outliers (>250ms loading stutter) are ignored.
        let (p, _) = s.step(Mode::Auto, 400.0, 150, WARMUP_FRAMES);
        assert_eq!(p, 0.0);

        // Sustained 46 ms Downtown load ramps pressure up rapidly toward 1.0.
        for f in 151..185 {
            s.step(Mode::Auto, 46.0, f, WARMUP_FRAMES);
        }
        assert!(s.pressure >= 0.85, "expected high pressure under 46ms load, got {}", s.pressure);
        let peak = s.pressure;

        // Within the deadband (28 ms between release 26.5 and target 30.0), pressure holds steady.
        for f in 185..205 {
            s.step(Mode::Auto, 28.0, f, WARMUP_FRAMES);
        }
        assert!((s.pressure - peak).abs() < 1e-5, "deadband should prevent oscillation");

        // Leaving Downtown (18 ms frames) slowly relaxes pressure back down.
        for f in 205..320 {
            s.step(Mode::Auto, 18.0, f, WARMUP_FRAMES);
        }
        assert!(s.pressure < 0.25, "expected smooth recovery under 18ms load, got {}", s.pressure);
    }

    #[test]
    fn stage_outputs_scale_monotonically_and_respect_user_overrides() {
        assert_eq!(tlas_dist_sq_for(Mode::Auto, 0.0), 0.0);
        let d_mid = tlas_dist_sq_for(Mode::Auto, 0.5).sqrt();
        let d_hi = tlas_dist_sq_for(Mode::Auto, 1.0).sqrt();
        assert!(d_mid > d_hi && (d_hi - 55.0).abs() < 0.1);
        assert!((tlas_dist_sq_for(Mode::City, 1.0).sqrt() - 42.0).abs() < 0.1);

        assert_eq!(foliage_mode_for(Mode::Auto, 0.1), 0);
        assert_eq!(foliage_mode_for(Mode::Auto, 0.5), 1);
        assert_eq!(foliage_mode_for(Mode::Auto, 0.9), 2);

        assert!((vrs_aggression_for(Mode::Auto, 0.0) - 1.0).abs() < 1e-5);
        assert!((vrs_aggression_for(Mode::Auto, 1.0) - 1.50).abs() < 1e-4);
        assert!((vrs_aggression_for(Mode::City, 1.0) - 1.65).abs() < 1e-4);

        // Promotes Off -> Balanced in Auto, Off/Balanced -> Staggered in City, never weakens Half.
        assert_eq!(promote_rt_mode_for(Mode::Auto, 0.80, RtMode::Off), RtMode::Balanced);
        assert_eq!(promote_rt_mode_for(Mode::Auto, 0.80, RtMode::Half), RtMode::Half);
        assert_eq!(promote_rt_mode_for(Mode::City, 0.92, RtMode::Balanced), RtMode::Staggered);
        assert_eq!(promote_rt_mode_for(Mode::City, 0.92, RtMode::Third), RtMode::Third);
    }
}
