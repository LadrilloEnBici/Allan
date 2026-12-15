//! Frame pacing: the title sets a frame interval and waits for each frame
//! to begin. Ours is a clock started by the first interval set, ticking
//! once per interval; the token is the frame number. Each event kind
//! (origin, vblank, flip) happens once per tick, so two waits for the same
//! kind never end on the same tick: the title polls the origin
//! with "token on time-out" (starting its next frame at once) and is paced
//! by a blocking wait for the flip before each present.
//!
//! shortcut: event offsets are ignored (every event is at the tick); tie
//! the clock to presentation if a title paces by them.
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::sync::{Mutex, OnceLock};
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::object::{HRESULT, S_FALSE, S_OK, This};

/// What a wait returns when its time is up first.
const TIMEOUT: HRESULT = S_FALSE;
/// The frame-origin event: the one that starts frames and makes tokens.
const ORIGIN: u32 = 0;
/// Make the frame's token even if the wait times out (the title starts the
/// frame early).
const TOKEN_ON_TIMEOUT: u32 = 2;
const SIXTIETH: Duration = Duration::from_micros(16_667);
/// Final spin-wait margin before a frame-wait deadline (`1.5 ms`), absorbing
/// Windows `sleep()` timer overshoot (~0.5–1.5 ms) for smooth 30/40/60 FPS cap
/// frame pacing.
const SPIN_MARGIN: Duration = Duration::from_micros(1500);

/// Discrete frame-time steps used by Step Frame Pacing (`LARP_FRAME_PACING=stepped`):
/// 60 / 50 / 45 / 40 / 36 / 30 FPS in microseconds.
const STEP_TIERS_US: [u64; 6] = [16_667, 20_000, 22_222, 25_000, 27_778, 33_333];
const STEP_WINDOW: usize = 16;
const STEP_DOWN_FRAMES: u8 = 4;
const STEP_UP_FRAMES: u8 = 45;
const STEP_UP_HEADROOM_US: u64 = 1_500;
const STEP_OUTLIER_US: u64 = 250_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PacingMode {
    Off,
    Stepped,
}

#[derive(Clone, Copy, Debug)]
struct PacingConfig {
    mode: PacingMode,
    offset_us: u64,
}

static PACING_INIT: OnceLock<()> = OnceLock::new();
static PACING_MODE: AtomicU8 = AtomicU8::new(0);
static PACING_OFFSET_US: AtomicU64 = AtomicU64::new(1500);

fn ensure_pacing_init() {
    PACING_INIT.get_or_init(|| {
        let mode = match std::env::var("LARP_FRAME_PACING")
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase()
            .as_str()
        {
            "stepped" | "step" | "1" | "on" => PacingMode::Stepped,
            _ => PacingMode::Off,
        };
        let offset_ms = std::env::var("LARP_FRAME_PACING_OFFSET_MS")
            .ok()
            .and_then(|s| s.trim().parse::<f32>().ok())
            .filter(|v| v.is_finite())
            .unwrap_or(1.5)
            .clamp(0.0, 4.0);
        let offset_us = (offset_ms * 1000.0).round() as u64;
        PACING_MODE.store(u8::from(mode == PacingMode::Stepped), Ordering::Relaxed);
        PACING_OFFSET_US.store(offset_us, Ordering::Relaxed);
        if mode == PacingMode::Stepped {
            tracing::info!(
                offset_ms,
                "frame pacing: Stepped mode active (tiers 60/50/45/40/36/30 FPS)"
            );
        }
    });
}

fn pacing_config() -> PacingConfig {
    ensure_pacing_init();
    PacingConfig {
        mode: if PACING_MODE.load(Ordering::Relaxed) != 0 {
            PacingMode::Stepped
        } else {
            PacingMode::Off
        },
        offset_us: PACING_OFFSET_US.load(Ordering::Relaxed),
    }
}

/// Updates Step Frame Pacing mode live from the in-game settings menu.
pub fn ask_pacing(stepped: bool) {
    ensure_pacing_init();
    PACING_MODE.store(u8::from(stepped), Ordering::Relaxed);
}

/// Updates Step Frame Pacing latency offset in milliseconds (`0.0..=4.0`) live.
pub fn ask_pacing_offset_ms(offset_ms: f32) {
    ensure_pacing_init();
    let clamped = if offset_ms.is_finite() { offset_ms.clamp(0.0, 4.0) } else { 1.5 };
    PACING_OFFSET_US.store((clamped * 1000.0).round() as u64, Ordering::Relaxed);
}

struct StepPacer {
    samples_us: [u64; STEP_WINDOW],
    len: usize,
    cursor: usize,
    tier_idx: usize,
    down_streak: u8,
    up_streak: u8,
    last_flip: Option<Instant>,
}

impl StepPacer {
    const fn new() -> Self {
        Self {
            samples_us: [0; STEP_WINDOW],
            len: 0,
            cursor: 0,
            tier_idx: 0,
            down_streak: 0,
            up_streak: 0,
            last_flip: None,
        }
    }

    fn p85_us(&self) -> u64 {
        if self.len == 0 {
            return STEP_TIERS_US[0];
        }
        let mut sorted = [0u64; STEP_WINDOW];
        sorted[..self.len].copy_from_slice(&self.samples_us[..self.len]);
        sorted[..self.len].sort_unstable();
        let idx = ((self.len - 1) * 85 + 50) / 100;
        sorted[idx.min(self.len - 1)]
    }

    /// Feeds one unpaced frame work time (`work_us`) and returns the target
    /// stepped frame interval in microseconds.
    fn update(&mut self, work_us: u64, base_us: u64, offset_us: u64) -> u64 {
        if work_us == 0 || work_us > STEP_OUTLIER_US {
            self.down_streak = 0;
            self.up_streak = 0;
            return STEP_TIERS_US[self.tier_idx].max(base_us);
        }
        self.samples_us[self.cursor] = work_us;
        self.cursor = (self.cursor + 1) % STEP_WINDOW;
        if self.len < STEP_WINDOW {
            self.len += 1;
        }

        let effective = self.p85_us().saturating_add(offset_us).max(base_us);
        let desired = STEP_TIERS_US
            .iter()
            .position(|&t| t >= effective)
            .unwrap_or(STEP_TIERS_US.len() - 1);

        if desired > self.tier_idx {
            self.up_streak = 0;
            self.down_streak = self.down_streak.saturating_add(1);
            if self.down_streak >= STEP_DOWN_FRAMES {
                let prev = self.tier_idx;
                self.tier_idx = desired;
                self.down_streak = 0;
                tracing::debug!(
                    from_us = STEP_TIERS_US[prev],
                    to_us = STEP_TIERS_US[self.tier_idx],
                    p85_us = self.p85_us(),
                    offset_us,
                    "step frame pacing: stepped down tier"
                );
            }
        } else if self.tier_idx > 0 {
            self.down_streak = 0;
            let faster_tier = STEP_TIERS_US[self.tier_idx - 1];
            if effective.saturating_add(STEP_UP_HEADROOM_US) <= faster_tier {
                self.up_streak = self.up_streak.saturating_add(1);
                if self.up_streak >= STEP_UP_FRAMES {
                    let prev = self.tier_idx;
                    self.tier_idx -= 1;
                    self.up_streak = 0;
                    tracing::debug!(
                        from_us = STEP_TIERS_US[prev],
                        to_us = STEP_TIERS_US[self.tier_idx],
                        p85_us = self.p85_us(),
                        offset_us,
                        "step frame pacing: recovered up tier"
                    );
                }
            } else {
                self.up_streak = 0;
            }
        } else {
            self.down_streak = 0;
            self.up_streak = 0;
        }

        STEP_TIERS_US[self.tier_idx].max(base_us)
    }

    fn compute_wait(&mut self, now: Instant, base: Duration, offset_us: u64) -> Duration {
        let base_us = base.as_micros() as u64;
        let Some(prev) = self.last_flip else {
            return Duration::ZERO;
        };
        let work = now.saturating_duration_since(prev);
        let work_us = work.as_micros() as u64;
        let target_us = self.update(work_us, base_us, offset_us);
        Duration::from_micros(target_us).saturating_sub(work)
    }

    fn mark_flipped(&mut self, now: Instant) {
        self.last_flip = Some(now);
    }
}

static STEP_PACER: Mutex<StepPacer> = Mutex::new(StepPacer::new());

/// Splits a wait duration into `(coarse_sleep, spin_tail)`: sleeps up to
/// [`SPIN_MARGIN`] before the deadline and spins the remaining tail.
fn sleep_spin_split(wait: Duration) -> (Duration, Duration) {
    if wait.is_zero() {
        return (Duration::ZERO, Duration::ZERO);
    }
    if wait > SPIN_MARGIN {
        (wait - SPIN_MARGIN, SPIN_MARGIN)
    } else {
        (Duration::ZERO, wait)
    }
}

/// Hybrid sleep + `SPIN_MARGIN` spin tail wait; returns immediately when
/// `wait` is zero.
fn sleep_then_spin(wait: Duration) {
    if wait.is_zero() {
        return;
    }
    let Some(deadline) = Instant::now().checked_add(wait) else {
        return;
    };
    let (coarse, _) = sleep_spin_split(wait);
    if !coarse.is_zero() {
        std::thread::sleep(coarse);
    }
    while Instant::now() < deadline {
        std::hint::spin_loop();
    }
}

struct Clock {
    start: Instant,
    interval: Duration,
    /// The tick number at `start` (ticks go on across interval changes).
    first: u64,
}

static CLOCK: Mutex<Option<Clock>> = Mutex::new(None);
static FRAME: AtomicU64 = AtomicU64::new(0);
/// Live `frame_rate` override from F10 (`larp_hle::settings::asking`, issue #219):
/// `(interval_us, until_frame)`. When the title commits a live `frame_rate` change,
/// its `frame_settings_apply_display_q` reads the previous value and calls
/// `SetFrameIntervalX` with the stale interval right before committing the new
/// block. Applying the new interval immediately and correcting any stale
/// `SetFrameIntervalX` during that commit window eliminates the 1-change lag.
static LIVE_OVERRIDE_US: AtomicU64 = AtomicU64::new(0);
static LIVE_OVERRIDE_UNTIL: AtomicU64 = AtomicU64::new(0);

/// Applies a live `frame_rate` cap from the layer's F10 settings menu immediately
/// and shields the clock against the title's stale `SetFrameIntervalX` calls
/// emitted during the same settings commit (#219).
pub fn apply_live_fps(fps: Option<u32>) {
    let Some(fps) = fps.filter(|&f| f > 0) else {
        LIVE_OVERRIDE_US.store(0, Ordering::Relaxed);
        LIVE_OVERRIDE_UNTIL.store(0, Ordering::Relaxed);
        return;
    };
    let us = (1_000_000u64 + u64::from(fps) / 2) / u64::from(fps);
    let until = FRAME.load(Ordering::Relaxed).saturating_add(4);
    LIVE_OVERRIDE_US.store(us, Ordering::Relaxed);
    LIVE_OVERRIDE_UNTIL.store(until, Ordering::Release);
    let interval = Duration::from_micros(us);
    tracing::info!(fps, ?interval, "frame interval: applied live frame_rate setting");
    set_clock_interval(interval);
}

fn set_clock_interval(interval: Duration) {
    // A new interval starts from now, after the last tick handed out.
    let first = LAST
        .iter()
        .map(|t| t.load(Ordering::Relaxed))
        .max()
        .unwrap_or(0);
    *clock() = Some(Clock {
        start: Instant::now(),
        interval,
        first,
    });
}

fn effective_interval_us(asked_us: u32) -> Duration {
    let override_us = LIVE_OVERRIDE_US.load(Ordering::Relaxed);
    if override_us != 0 && FRAME.load(Ordering::Relaxed) <= LIVE_OVERRIDE_UNTIL.load(Ordering::Acquire) {
        return Duration::from_micros(override_us);
    }
    if override_us != 0 {
        LIVE_OVERRIDE_US.store(0, Ordering::Relaxed);
    }
    match asked_us {
        0 => SIXTIETH,
        us => Duration::from_micros(u64::from(us)),
    }
}

fn clock() -> std::sync::MutexGuard<'static, Option<Clock>> {
    CLOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// Device method: a frame every `length` microseconds. The period is how
/// many intervals a frame may take to reach the display (pipeline depth),
/// not part of the rate.
pub(crate) extern "system" fn set_interval(
    _: This,
    _output: This,
    length: u32,
    _period: u32,
    _flags: u32,
) -> HRESULT {
    let interval = effective_interval_us(length);
    tracing::info!(?interval, asked_us = length, "frame interval: asked by the title");
    set_clock_interval(interval);
    S_OK
}

/// The clock's interval now (a sixtieth before the title set one).
fn clock_interval() -> Duration {
    clock().as_ref().map_or(SIXTIETH, |c| c.interval)
}

/// Device method: events are scheduled at every tick.
pub(crate) extern "system" fn schedule(
    _: This,
    _kind: u32,
    _offset: u32,
    _list: *const u8,
    _flags: u32,
) -> HRESULT {
    S_OK
}

/// Frames begun so far (frame waits that ended).
pub fn current() -> u64 {
    FRAME.load(Ordering::Relaxed)
}

/// Per event kind (origin, vblank, flip and later kinds): the last tick a
/// wait for it ended on.
static LAST: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

fn last(kind: u32) -> &'static AtomicU64 {
    &LAST[(kind as usize).min(LAST.len() - 1)]
}

/// The next tick after now and after the last one a wait for `kind` ended
/// on (an event happens once per tick: a wait woken a little early must not
/// let the next one end on the same tick), and how long until it.
fn next_tick(kind: u32) -> (u64, Duration) {
    let mut clock = clock();
    let c = clock.get_or_insert_with(|| Clock {
        start: Instant::now(),
        interval: SIXTIETH,
        first: 0,
    });
    let elapsed = c.start.elapsed().as_nanos();
    let interval = c.interval.as_nanos().max(1);
    let tick =
        (c.first + (elapsed / interval + 1) as u64).max(last(kind).load(Ordering::Relaxed) + 1);
    let at = u128::from(tick - c.first) * interval;
    (
        tick,
        Duration::from_nanos(at.saturating_sub(elapsed) as u64),
    )
}

/// Optional adaptive even frame pacing (`LARP_EVEN_PACE=1`; off by default so
/// it does not interfere with XeSS/DLSS frame generation). Adapted from AURA `69daa8b`.
const PACE_FRAMES: usize = 32;
const PACE_MOST: Duration = Duration::from_micros(66_667);

struct EvenPace {
    last: Option<Instant>,
    lengths: [u32; PACE_FRAMES],
    n: usize,
    at: usize,
}

static EVEN_PACE: Mutex<EvenPace> =
    Mutex::new(EvenPace { last: None, lengths: [0; PACE_FRAMES], n: 0, at: 0 });

fn even_pace_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        std::env::var("LARP_EVEN_PACE")
            .ok()
            .is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes"))
    })
}

/// The steady length of `lengths` (microseconds): its 45th percentile, a little under the
/// median, so the rate stays near what the card makes while short frames are evened.
fn steady_length(lengths: &[u32]) -> u32 {
    let mut sorted = lengths.to_vec();
    sorted.sort_unstable();
    sorted[(sorted.len() * 45 / 100).min(sorted.len() - 1)]
}

fn even_hold(interval: Duration) -> Duration {
    if !even_pace_on() {
        return Duration::ZERO;
    }
    let pace = EVEN_PACE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(last) = pace.last else { return Duration::ZERO };
    if pace.n < PACE_FRAMES / 2 {
        return Duration::ZERO;
    }
    let steady = Duration::from_micros(u64::from(steady_length(&pace.lengths[..pace.n])));
    let target = steady.clamp(interval, PACE_MOST.max(interval));
    target.saturating_sub(last.elapsed())
}

fn frame_began() {
    if !even_pace_on() {
        return;
    }
    let now = Instant::now();
    let mut pace = EVEN_PACE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(last) = pace.last {
        let us = now.duration_since(last).as_micros().min(u128::from(u32::MAX)) as u32;
        if us < 1_000_000 {
            let at = pace.at;
            pace.lengths[at] = us;
            pace.at = (at + 1) % PACE_FRAMES;
            pace.n = (pace.n + 1).min(PACE_FRAMES);
        }
    }
    pace.last = Some(now);
}

/// Device method: blocks until the next tick (or the time-out); an origin
/// wait then hands out the new frame's token. Other events keep the token
/// the title passes. Ticks are absolute (start plus whole intervals), so
/// lateness never accumulates.
pub(crate) extern "system" fn wait(
    _: This,
    kind: u32,
    timeout_ms: u32,
    _list: *const u8,
    flags: u32,
    token: *mut u64,
) -> HRESULT {
    larp_tracy::title_thread_name("title: waits for frame events");
    let _zones = crate::submitzones::enter(crate::submitzones::Place::FrameWait);
    let origin = kind == ORIGIN;
    let (mut tick, mut wait) = next_tick(kind);
    let limit = Duration::from_millis(u64::from(timeout_ms));
    // A poll: its time is up before the clock's next tick can come.
    let _timed = crate::framewaits::call(if limit < clock_interval() {
        crate::framewaits::Call::EventPoll
    } else {
        crate::framewaits::Call::EventWait
    });
    // A blocking wait for an event that has happened since the last wait
    // for it ended (a frame took longer than a tick) ends at once, on the
    // tick that passed: sleeping on to the next one cost 17 ms of every
    // 730 ms frame (one run: "2.0 frame waits sleeping 16.8 ms"). Polls (a
    // time-out shorter than a tick) answer as before.
    if limit >= wait
        && tick > last(kind).load(Ordering::Relaxed) + 1
    {
        tick -= 1;
        wait = Duration::ZERO;
    }
    let pacing = pacing_config();
    let step_active = pacing.mode == PacingMode::Stepped && !origin && limit >= clock_interval();
    if step_active {
        let paced = STEP_PACER
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .compute_wait(Instant::now(), clock_interval(), pacing.offset_us);
        if paced > wait {
            wait = paced;
        }
    }
    if origin && limit >= clock_interval() {
        wait = wait.max(even_hold(clock_interval()));
    }
    crate::framewaits::slept(wait.min(limit).as_micros() as u64);
    let hr = if wait > limit {
        sleep_then_spin(limit);
        TIMEOUT
    } else {
        sleep_then_spin(wait);
        last(kind).fetch_max(tick, Ordering::Relaxed);
        S_OK
    };
    if step_active && hr == S_OK {
        STEP_PACER
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .mark_flipped(Instant::now());
    }
    #[cfg(feature = "diagnostics")]
    {
        use crate::copystat::{C, add};
        add(C::PaceWaits, 1);
        add(C::PaceUs, wait.min(limit).as_micros() as u64);
    }
    // A frame begun on a time-out takes no tick: its flip still does.
    if origin && (hr == S_OK || flags & TOKEN_ON_TIMEOUT != 0) {
        if hr == S_OK {
            frame_began();
        }
        // Tokens count frames (consecutive), not ticks.
        let frame = FRAME.fetch_add(1, Ordering::Relaxed) + 1;
        // The title's frame as it begins one: the origin event's new token.
        larp_tracy::frame_mark_named!("title frame (origin event)");
        crate::host::tick();
        crate::cardmem::pressure_tick(frame);
        crate::stall::start();
        crate::reflex::submit_begin();
        if !token.is_null() {
            // SAFETY: checked non-null; the title passes its token.
            unsafe { token.write(frame) };
        }
    }
    #[cfg(feature = "diagnostics")]
    tracing::trace!(
        kind,
        timeout_ms,
        flags,
        hr,
        tick,
        wait_us = wait.as_micros() as u64,
        frame = current(),
        "frame wait: returned"
    );
    hr
}

/// Device method: no statistics are kept, so none are returned.
pub(crate) extern "system" fn statistics(
    _: This,
    _token: u64,
    _kinds: u32,
    count: *mut u32,
    _out: *mut u8,
) -> HRESULT {
    if !count.is_null() {
        // SAFETY: checked non-null.
        unsafe { count.write(0) };
    }
    S_OK
}

/// Zero-overhead hitch profiler (inspired by `recompdev/tequila`): logs a
/// structured breakdown only when an in-world frame exceeds `LARP_HITCH_MS`
/// (default 120 ms; `0` disables). Normal frames pay only one `Instant::now()`.
pub(crate) fn note_hitch(frame: u64) {
    static THRESHOLD_MS: OnceLock<u64> = OnceLock::new();
    let threshold_ms = *THRESHOLD_MS.get_or_init(|| {
        std::env::var("LARP_HITCH_MS")
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
            .unwrap_or(120)
    });
    if threshold_ms == 0 {
        return;
    }
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    let now = Instant::now();
    let prev = LAST.lock().unwrap_or_else(|e| e.into_inner()).replace(now);
    let Some(prev) = prev else { return };
    if frame <= 60 {
        return;
    }
    let dt_us = now.saturating_duration_since(prev).as_micros() as u64;
    if dt_us >= threshold_ms * 1000 && dt_us < 5_000_000 {
        let (vram_used_mb, vram_budget_mb) = crate::cardmem::figures()
            .map_or((0, 0), |f| (f.used >> 20, f.budget >> 20));
        tracing::warn!(
            frame,
            frame_ms = format_args!("{:.1}", dt_us as f64 / 1000.0),
            vram_used_mb,
            vram_budget_mb,
            dlss_fg_x = crate::dlssfg::generated_each() + 1,
            xefg = crate::xefg::presents(),
            "hitch: slow frame exceeded LARP_HITCH_MS"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sleep_spin_split_keeps_zero_overhead_and_caps_spin_tail_at_1500us() {
        assert_eq!(sleep_spin_split(Duration::ZERO), (Duration::ZERO, Duration::ZERO));
        assert_eq!(
            sleep_spin_split(Duration::from_micros(500)),
            (Duration::ZERO, Duration::from_micros(500))
        );
        assert_eq!(
            sleep_spin_split(Duration::from_micros(1500)),
            (Duration::ZERO, Duration::from_micros(1500))
        );
        assert_eq!(
            sleep_spin_split(Duration::from_micros(1501)),
            (Duration::from_micros(1), Duration::from_micros(1500))
        );
        assert_eq!(
            sleep_spin_split(SIXTIETH),
            (Duration::from_micros(16_667 - 1500), Duration::from_micros(1500))
        );

        let t0 = Instant::now();
        sleep_then_spin(Duration::ZERO);
        assert!(t0.elapsed() < Duration::from_millis(5));

        sleep_then_spin(Duration::MAX);
    }

    #[test]
    fn step_pacer_flattens_sustained_load_and_recovers_with_hysteresis() {
        let mut pacer = StepPacer::new();
        let base_us = SIXTIETH.as_micros() as u64;
        let offset_us = 1_500;

        // 3 frames of 21 ms work + 1.5 ms offset = 22.5 ms (> 22.222 ms tier):
        // must not step down before STEP_DOWN_FRAMES (4).
        for _ in 0..(STEP_DOWN_FRAMES - 1) {
            assert_eq!(pacer.update(21_000, base_us, offset_us), STEP_TIERS_US[0]);
        }
        // 4th consecutive frame steps down cleanly to 40 FPS (25_000 us).
        assert_eq!(pacer.update(21_000, base_us, offset_us), 25_000);

        // Single huge loading-screen spike (>250 ms) is ignored without stepping further down.
        assert_eq!(pacer.update(400_000, base_us, offset_us), 25_000);

        // Work drops back to 14 ms (14 + 1.5 + 1.5 headroom = 17.0 ms <= 22_222 us tier).
        // Must hold steady until STEP_UP_FRAMES (45) after window clears.
        for _ in 0..STEP_WINDOW {
            let _ = pacer.update(14_000, base_us, offset_us);
        }
        let mut recovered = false;
        for _ in 0..STEP_UP_FRAMES {
            if pacer.update(14_000, base_us, offset_us) < 25_000 {
                recovered = true;
                break;
            }
        }
        assert!(recovered, "pacer must step back up after sustained headroom");
    }

    #[test]
    fn live_fps_override_absorbs_stale_title_set_interval_during_commit() {
        let saved_frame = FRAME.load(Ordering::Relaxed);
        FRAME.store(100, Ordering::Relaxed);

        // Live 30 -> 60 change: stale 33.333ms from the title during commit is overridden to 16.667ms.
        apply_live_fps(Some(60));
        assert_eq!(effective_interval_us(33_333), Duration::from_micros(16_667));
        // Live 60 -> 30 change: stale 16.667ms is overridden to 33.333ms.
        apply_live_fps(Some(30));
        assert_eq!(effective_interval_us(16_667), Duration::from_micros(33_333));
        // Once the commit window passes, the title's own SetFrameIntervalX takes effect normally.
        FRAME.store(105, Ordering::Relaxed);
        assert_eq!(effective_interval_us(25_000), Duration::from_micros(25_000));

        apply_live_fps(None);
        FRAME.store(saved_frame, Ordering::Relaxed);
    }
}
