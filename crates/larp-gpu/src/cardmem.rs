//! The card's memory as one budget for the whole layer: what the system
//! allows, what the layer aims to stay under, and what each pool may be
//! asked to give up for it.
//!
//! The system accounts a budget of the card's own memory to the process and
//! does not refuse what goes past it: it moves the excess to the PC's
//! memory, the card then reads it from there, and frames take seconds until
//! the device is removed (two release runs on a card with a budget of
//! 7.1 GB, as a Series S: 11.8 and 13.6 GB in use at the removal). Nothing
//! of the title's sizes itself by the host's card (its budgets are constants
//! by console), so the bound is the layer's to keep. `crate::hostmem` is
//! the account of what each pool holds; this module is what is done with it.
//!
//! **The figures.** The system's budget and use ([`figures`]) are asked once
//! a frame and held: every reader in a frame goes by the same figures, and
//! a copy made on a title thread costs no call into the system. The launch
//! may name a lower budget (`larp run --card-budget`, [`ask`]): for a
//! card other programs share, and for a run on a large card that is to
//! behave as a small one.
//!
//! **The target** is the budget less a margin ([`Figures::target`]): the
//! system's budget moves by hundreds of MB while a title runs, and what no
//! pool names (the runtime's and the driver's own) grows with it. The layer
//! aims to keep the use at or under the target.
//!
//! **The classes.** A pool is of one class ([`Class`]), which says what is
//! done with it when the use nears the target, in this order:
//! - a cache is dropped (the kept mip textures, `crate::mips` `Store::trim`;
//!   free space of the layer's heaps);
//! - what can be placed in the PC's memory instead is placed there
//!   ([`may_place`], asked when a copy is made);
//! - the title's own demand is left to the title, which bounds it by its
//!   stream budget: that budget stepped down while the world ran had the
//!   title retry refused loads tens of thousands of times a frame and shed
//!   slowly, so nothing here moves it; the player can ask for coarser
//!   streamed textures (the texture detail, [`ask_texture_drop`]), which the
//!   title then streams by its own level choice;
//! - the rest is required and is never refused.
//!
//! What was given up is counted in every build and said with the account's
//! line ([`line`]).

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

use crate::hostmem::Pool;

pub(crate) mod placeline;

/// What may be done with a pool's memory when the use nears the target
/// (module comment), in the order it is done.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub(crate) enum Class {
    /// Held to save work, made again from what the title or the layer still
    /// has: dropped first.
    Cache = 0,
    /// On the card for speed, with a variant in the PC's memory.
    Placeable,
    /// What the title streams, bounded by its own stream budget.
    TitleDemand,
    /// What the title's frame cannot do without.
    Required,
}

/// Every class, in [`Class`]'s order, with its name in the line.
pub(crate) const CLASSES: [(Class, &str); 4] = [
    (Class::Cache, "cache"),
    (Class::Placeable, "placeable"),
    (Class::TitleDemand, "the title's streaming"),
    (Class::Required, "required"),
];

/// The class of `pool`'s memory on the card. The streamed textures are two
/// classes in one pool: the kept ones are a cache, counted apart by the
/// caller (`crate::mips::kept_bytes`).
pub(crate) fn class(pool: Pool) -> Class {
    match pool {
        Pool::Streamed | Pool::Geometry => Class::TitleDemand,
        Pool::Copies | Pool::Bind => Class::Placeable,
        Pool::Textures
        | Pool::FedHeap
        | Pool::RayTracing
        | Pool::FrameGen
        | Pool::Sharpen
        | Pool::RayReconstruction
        | Pool::Upload
        | Pool::ReadBack
        | Pool::Diagnostics
        | Pool::AliasPool => Class::Required,
    }
}

/// The budget the launch asked for, in bytes; 0: the system's.
static ASKED: AtomicU64 = AtomicU64::new(0);

/// The launch names a budget of the card's memory (`larp run
/// --card-budget`), in bytes: it takes the place of the system's where it
/// is lower. Call before the title runs.
pub fn ask(budget: Option<u64>) {
    ASKED.store(budget.unwrap_or(0), Relaxed);
    if let Some(b) = budget {
        tracing::info!("card memory: budget {} MB (--card-budget); the lower of it and the system's holds", b >> 20);
    }
}

/// The card's memory as the layer goes by it, in bytes.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Figures {
    /// The budget: the system's, or the launch's where that is lower.
    pub(crate) budget: u64,
    /// The system's own budget.
    pub(crate) system: u64,
    /// The card's own memory in use, by the system's count.
    pub(crate) used: u64,
}

impl Figures {
    /// A valid local-memory budget has actually been exceeded.
    pub(crate) fn over_budget(&self) -> bool {
        self.budget != 0 && self.used > self.budget
    }

    /// What the layer aims to stay under: the budget less a sixteenth of
    /// it, at least [`MARGIN_LEAST`].
    pub(crate) fn target(&self) -> u64 {
        self.budget.saturating_sub((self.budget / 16).max(MARGIN_LEAST))
    }

    /// The free space the streamed textures' heaps are held at while the
    /// use is near the target (`crate::mips` `Store::trim`): what the
    /// textures of the next frames take with no heap made. A sixteenth of
    /// the budget, between [`RESERVE_LEAST`] and [`RESERVE_MOST`].
    pub(crate) fn reserve(&self) -> u64 {
        (self.budget / 16).clamp(RESERVE_LEAST, RESERVE_MOST)
    }
}

/// The least margin between the budget and the target.
const MARGIN_LEAST: u64 = 256 << 20;
/// The bounds of [`Figures::reserve`].
const RESERVE_LEAST: u64 = 256 << 20;
const RESERVE_MOST: u64 = 1 << 30;

/// How long figures are held when no frame begins (a load).
const HELD: Duration = Duration::from_millis(50);

/// The last look at the system: the frame and the time of it, what it
/// gave, and the bytes of the streamed textures' heaps then.
struct Look {
    frame: u64,
    at: Option<Instant>,
    figures: Option<Figures>,
    heaps: u64,
    placed: u64,
    auto_drop: AutoDropState,
}

static LOOK: Mutex<Look> = Mutex::new(Look {
    frame: 0,
    at: None,
    figures: None,
    heaps: 0,
    placed: 0,
    auto_drop: AutoDropState::new(),
});

/// The figures of this frame and the streamed textures' heaps' bytes at the
/// look that gave them; the system is asked at the first call of a frame
/// (and after [`HELD`] where none begins). `None`: the system reports none.
fn look() -> (Option<Figures>, u64) {
    let mut l = LOOK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    refresh_look(&mut l);
    (l.figures, l.heaps)
}

fn refresh_look(l: &mut Look) {
    let frame = crate::frame::current();
    if l.at.is_some_and(|at| l.frame == frame && at.elapsed() < HELD) {
        return;
    }
    l.figures = fresh_figures();
    l.heaps = crate::texheap::bytes().map_or(0, |[heaps, _]| heaps);
    l.placed = 0;
    let now = Instant::now();
    (l.frame, l.at) = (frame, Some(now));
    add(LOOKS, 1);
    if let Some(f) = l.figures {
        if f.used > f.target() {
            add(LOOKS_OVER, 1);
        }
        let max_drop = auto_texture_drop_max();
        if max_drop > 0 {
            let prev = l.auto_drop.level;
            let next = l.auto_drop.update(now, f, max_drop);
            if next != prev {
                AUTO_TEXTURE_DROP.store(u64::from(next), Relaxed);
                tracing::info!(
                    used_mb = f.used >> 20,
                    budget_mb = f.budget >> 20,
                    target_mb = f.target() >> 20,
                    "card memory: auto texture drop {prev} -> {next} (effective {})",
                    texture_drop()
                );
            }
        }
        check_wddm_spill_guard(f);
    }
}

/// WDDM spill guard (after larp-more-better v0.6.x): watches 7–17 GiB GPUs for sustained
/// over-budget VRAM usage (`used > system`) and triggers a cooldown-gated non-required cache trim.
const SPILL_GUARD_MIN_DEDICATED: u64 = 7 << 30;
const SPILL_GUARD_MAX_DEDICATED: u64 = 17 << 30;
const SPILL_SUSTAINED_LOOKS: u32 = 12;
const SPILL_TRIM_COOLDOWN_LOOKS: u32 = 30;

#[inline]
const fn spill_guard_eligible(dedicated: u64) -> bool {
    dedicated >= SPILL_GUARD_MIN_DEDICATED && dedicated <= SPILL_GUARD_MAX_DEDICATED
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct WddmSpillAction {
    warn: bool,
    trim: bool,
    sustained: u32,
}

#[derive(Default)]
struct WddmSpillGuard {
    over_streak: u32,
    cooldown: u32,
    warned: bool,
}

impl WddmSpillGuard {
    const fn new() -> Self {
        Self { over_streak: 0, cooldown: 0, warned: false }
    }

    fn observe(&mut self, dedicated: u64, figures: Figures) -> WddmSpillAction {
        if !spill_guard_eligible(dedicated) {
            self.over_streak = 0;
            return WddmSpillAction::default();
        }
        if figures.system > 0 && figures.used > figures.system {
            self.over_streak = self.over_streak.saturating_add(1);
            if self.over_streak >= SPILL_SUSTAINED_LOOKS {
                let warn = !self.warned;
                self.warned = true;
                let trim = self.cooldown == 0;
                if trim {
                    self.cooldown = SPILL_TRIM_COOLDOWN_LOOKS;
                } else {
                    self.cooldown -= 1;
                }
                return WddmSpillAction { warn, trim, sustained: self.over_streak };
            }
        } else {
            self.over_streak = 0;
            self.cooldown = self.cooldown.saturating_sub(1);
        }
        WddmSpillAction { warn: false, trim: false, sustained: self.over_streak }
    }
}

static WDDM_SPILL_GUARD: Mutex<WddmSpillGuard> = Mutex::new(WddmSpillGuard::new());
static SPILL_TRIM_ASKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static SPILL_TRIM_RUNNING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn check_wddm_spill_guard(figures: Figures) {
    let dedicated = crate::host::host().map_or(0, |h| h.adapter_memory());
    if !spill_guard_eligible(dedicated) {
        return;
    }
    let action = WDDM_SPILL_GUARD
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .observe(dedicated, figures);
    if action.warn {
        tracing::warn!(
            used_mb = figures.used >> 20,
            budget_mb = figures.system >> 20,
            dedicated_mb = dedicated >> 20,
            sustained_looks = action.sustained,
            "WDDM VRAM budget exceeded; trimming non-required caches"
        );
    }
    if action.trim {
        SPILL_TRIM_ASKED.store(true, std::sync::atomic::Ordering::Release);
    }
}

/// Runs a requested WDDM spill cache trim outside the `MIPS` lock (`crate::mips::submission`).
pub(crate) fn trim_spill() {
    if !SPILL_TRIM_ASKED.load(Relaxed)
        || !SPILL_TRIM_ASKED.swap(false, std::sync::atomic::Ordering::AcqRel)
    {
        return;
    }
    trim_spill_caches();
}

fn trim_spill_caches() {
    // Only trim non-required caches; never evict live or required title resources.
    crate::mips::trim_kept_for_spill();
    crate::heaps::trim_idle_card_spare();
    crate::heaps::second();
}

struct SpillTrimRunning;

impl Drop for SpillTrimRunning {
    fn drop(&mut self) {
        SPILL_TRIM_RUNNING.store(false, std::sync::atomic::Ordering::Release);
    }
}

/// Immediately trims non-required VRAM/upload caches on a helper thread when a GPU submission
/// stalls >= 5 s (breaks WDDM paging storms without blocking the waiting thread).
pub(crate) fn trim_spill_now() {
    if SPILL_TRIM_RUNNING.swap(true, std::sync::atomic::Ordering::AcqRel) {
        return;
    }
    let running = SpillTrimRunning;
    let spawned = std::thread::Builder::new().name("larp-spill-trim".into()).spawn(move || {
        let _running = running;
        let started = Instant::now();
        trim_spill_caches();
        tracing::info!(
            "card memory: stalled-submission WDDM spill trim took {} ms",
            started.elapsed().as_millis()
        );
    });
    if let Err(e) = spawned {
        tracing::warn!(error = %e, "card memory: no thread for stalled-submission spill trim");
    }
}

/// Sample live VRAM figures without resetting this frame's placement accounting (VODKA v0.7.0).
pub(crate) fn fresh_figures() -> Option<Figures> {
    let asked = ASKED.load(Relaxed);
    crate::host::host().and_then(|h| h.video_memory()).map(|[system, used, ..]| Figures {
        budget: if asked == 0 { system } else { system.min(asked) },
        system,
        used,
    })
}

/// The card's memory as the layer goes by it this frame; `None`: the
/// system reports no figures.
pub(crate) fn figures() -> Option<Figures> {
    look().0
}

/// The texture detail the player asked for (`larp_game` `settings.rs`
/// `Target::TextureDetail`): how many levels below the title's choice every
/// streamed texture is asked for, 0 to 2. The title's own band choice is
/// replaced whole by one that takes this many bands off its answer
/// (`apps/larp` `hooks.rs` `stream_band`); the title then drops the
/// levels through its own jobs and sets its own views. Textures loaded
/// whole with their resource have no bands and keep every level.
static TEXTURE_DROP: AtomicU64 = AtomicU64::new(0);

/// Dynamic mip drop levels driven by VRAM pressure (`LARP_AUTO_TEXTURE_DROP`).
static AUTO_TEXTURE_DROP: AtomicU64 = AtomicU64::new(0);

/// Whether the title's band choice is the layer's (`stream_band` placed).
static TEXTURE_DROP_PLACED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Maximum automatic texture drop levels (`LARP_AUTO_TEXTURE_DROP=1|2|off`, default off).
fn auto_texture_drop_max() -> u32 {
    static MAX: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *MAX.get_or_init(|| parse_auto_texture_drop(std::env::var("LARP_AUTO_TEXTURE_DROP").ok().as_deref()))
}

fn parse_auto_texture_drop(raw: Option<&str>) -> u32 {
    match raw.map(str::trim).map(str::to_ascii_lowercase).as_deref() {
        Some("1" | "on" | "true" | "balanced") => 1,
        Some("2" | "aggressive" | "max") => MOST_TEXTURE_DROP,
        _ => 0,
    }
}

/// Whether active 8 GB VRAM pressure relief (aggressive mip purge, fast spare heap
/// release, cold shadow demotion to system RAM, and LOW residency hints) is enabled.
/// Controlled by `LARP_VRAM_PRESSURE_RELIEF=1` (default off).
pub(crate) fn pressure_relief() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        std::env::var("LARP_VRAM_PRESSURE_RELIEF")
            .ok()
            .is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true"))
    })
}

/// Whether asynchronous D3D12MA texture-heap defragmentation is enabled
/// (`LARP_VRAM_DEFRAG=1`, default off).
pub(crate) fn defrag_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        std::env::var("LARP_VRAM_DEFRAG")
            .ok()
            .is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true"))
    })
}

static OFFLOAD_COLD_L0: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(u8::MAX);

/// Whether cold asset offloading to system RAM (`L0`) / `RESIDENCY_PRIORITY_MINIMUM`
/// hinting for cold non-RT streamed textures & static buffers is enabled
/// (`LARP_OFFLOAD_COLD_L0=1`, live-updatable via `ask_offload_cold_l0`). Active Render
/// Targets, G-Buffer, depth buffers, and foreground surfaces are strictly excluded.
pub(crate) fn offload_cold_l0() -> bool {
    use std::sync::atomic::Ordering;
    let raw = OFFLOAD_COLD_L0.load(Ordering::Relaxed);
    if raw != u8::MAX {
        return raw != 0;
    }
    let init = std::env::var("LARP_OFFLOAD_COLD_L0")
        .ok()
        .is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true"));
    let _ = OFFLOAD_COLD_L0.compare_exchange(u8::MAX, u8::from(init), Ordering::AcqRel, Ordering::Acquire);
    OFFLOAD_COLD_L0.load(Ordering::Relaxed) != 0
}

/// Toggles Cold L0 RAM offloading live from the in-game settings menu.
pub fn ask_offload_cold_l0(on: bool) {
    OFFLOAD_COLD_L0.store(u8::from(on), std::sync::atomic::Ordering::Relaxed);
}

const AUTO_DROP_RAISE_DWELL: Duration = Duration::from_secs(3);
const AUTO_DROP_SEVERE_DWELL: Duration = Duration::from_secs(4);
const AUTO_DROP_LOWER_DWELL: Duration = Duration::from_secs(8);

#[derive(Debug, Clone, Copy)]
struct AutoDropState {
    level: u32,
    high_since: Option<Instant>,
    low_since: Option<Instant>,
}

impl AutoDropState {
    const fn new() -> Self {
        Self { level: 0, high_since: None, low_since: None }
    }

    fn update(&mut self, now: Instant, f: Figures, max_drop: u32) -> u32 {
        let cap = max_drop.min(MOST_TEXTURE_DROP);
        if cap == 0 || f.budget == 0 {
            self.level = 0;
            self.high_since = None;
            self.low_since = None;
            return 0;
        }
        if self.level > cap {
            self.level = cap;
        }
        let high_pct = if self.level == 0 { 90 } else { 95 };
        let high_mark = if self.level == 0 {
            f.target().min(f.budget / 100 * high_pct)
        } else {
            f.budget / 100 * high_pct
        };
        let low_mark = f.budget / 100 * 78;

        if self.level < cap && f.used >= high_mark {
            self.low_since = None;
            let since = *self.high_since.get_or_insert(now);
            let dwell = if self.level == 0 { AUTO_DROP_RAISE_DWELL } else { AUTO_DROP_SEVERE_DWELL };
            if now.saturating_duration_since(since) >= dwell {
                self.level += 1;
                self.high_since = None;
            }
        } else if self.level > 0 && f.used <= low_mark {
            self.high_since = None;
            let since = *self.low_since.get_or_insert(now);
            if now.saturating_duration_since(since) >= AUTO_DROP_LOWER_DWELL {
                self.level -= 1;
                self.low_since = None;
            }
        } else {
            self.high_since = None;
            self.low_since = None;
        }
        self.level
    }
}

/// The player's texture detail: `levels` below the title's choice.
pub fn ask_texture_drop(levels: u32) {
    let levels = levels.min(MOST_TEXTURE_DROP);
    if TEXTURE_DROP.swap(u64::from(levels), Relaxed) != u64::from(levels) {
        tracing::info!("card memory: streamed textures {levels} levels below the title's choice");
    }
}

/// The most levels [`ask_texture_drop`] takes: the bands are four, and the
/// coarsest stays.
const MOST_TEXTURE_DROP: u32 = 2;

/// The effective levels below the title's choice (higher of manual setting and
/// dynamic VRAM-pressure drop); read at every band the title chooses.
pub fn texture_drop() -> u32 {
    (TEXTURE_DROP.load(Relaxed).max(AUTO_TEXTURE_DROP.load(Relaxed)) as u32).min(MOST_TEXTURE_DROP)
}

/// Effective levels dropped for a streamed texture in distance `band` (3 = nearest,
/// 0 = farthest). Combines manual/auto texture drop with Legend's band-aware
/// streaming pressure so far textures thin first while near detail stays sharp.
pub fn band_drop(band: u32) -> u32 {
    BAND_CALLS.fetch_add(1, Relaxed);
    texture_drop().max(adaptive_drop(PRESSURE_LEVEL.load(Relaxed) as u32, band))
}

static BAND_CALLS: AtomicU64 = AtomicU64::new(0);

/// Levels the streaming pressure `level` takes off a texture in `band`:
/// farthest bands first, nearest last.
pub(crate) fn adaptive_drop(level: u32, band: u32) -> u32 {
    let far = band <= 1;
    match level {
        0 => 0,
        1 => u32::from(far),
        2 => u32::from(band <= 2),
        3 => 1 + u32::from(far),
        _ => MOST_TEXTURE_DROP,
    }
}

/// Band-aware streaming pressure state machine (ported from Legend v0.3.0):
/// distinguishes automatic pool budget pressure from real arena exhaustion and
/// protects near-band (band 3) texture detail while the card has trim reserve.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Pressure {
    pub(crate) level: u32,
    hot: u32,
    calm: u32,
    bounces: u32,
    since_lower: u32,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Sample {
    pub(crate) refused: u64,
    pub(crate) pool_milli: u64,
    pub(crate) card_over: bool,
    pub(crate) protect_near: bool,
}

fn protect_near(automatic: bool, room_refusals: u64, card: Option<Figures>) -> bool {
    automatic
        && room_refusals == 0
        && card.is_some_and(|f| f.used.saturating_add(f.reserve()) <= f.target())
}

pub(crate) const MOST_PRESSURE: u32 = 4;
const CARD_OVER_MOST: u32 = 2;
const RAISE_FRAMES: u32 = 8;
const LOWER_FRAMES: u32 = 450;
/// Window after lowering within which a re-raise counts as an oscillation bounce
/// and doubles the subsequent calm hold time (`LOWER_FRAMES << bounces`, up to 3600 frames).
const BOUNCE_FRAMES: u32 = 600;
const MOST_BOUNCES: u32 = 3;

impl Default for Pressure {
    fn default() -> Self {
        Self::NEW
    }
}

impl Pressure {
    const NEW: Pressure = Pressure {
        level: 0,
        hot: 0,
        calm: 0,
        bounces: 0,
        since_lower: u32::MAX,
    };

    pub(crate) fn step(&mut self, s: Sample) -> Option<u32> {
        self.since_lower = self.since_lower.saturating_add(1);
        let card_pressed = s.card_over && self.level < CARD_OVER_MOST;
        let can_thin = self.level < CARD_OVER_MOST || !s.protect_near;
        if card_pressed || (s.refused > 0 && can_thin) {
            self.calm = 0;
            self.hot += 1;
            if self.hot >= RAISE_FRAMES && self.level < MOST_PRESSURE {
                self.hot = 0;
                if self.since_lower <= BOUNCE_FRAMES {
                    self.bounces = (self.bounces + 1).min(MOST_BOUNCES);
                }
                self.level += 1;
                return Some(self.level);
            }
            return None;
        }
        self.hot = 0;
        let recovering_near = s.protect_near && self.level > CARD_OVER_MOST;
        let hold_card = s.card_over && self.level <= CARD_OVER_MOST;
        if !recovering_near && (s.refused > 0 || s.pool_milli >= 900 || hold_card) {
            self.calm = 0;
            return None;
        }
        self.calm += 1;
        if self.level > 0 && self.calm >= LOWER_FRAMES << self.bounces {
            self.calm = 0;
            self.level -= 1;
            self.since_lower = 0;
            if self.level == 0 {
                self.bounces = self.bounces.saturating_sub(1);
            }
            return Some(self.level);
        }
        None
    }
}

static PRESSURE_LEVEL: AtomicU64 = AtomicU64::new(0);
static PRESSURE_FRAME: AtomicU64 = AtomicU64::new(u64::MAX);
static PRESSURE: Mutex<Pressure> = Mutex::new(Pressure::NEW);

/// Steps the band-aware streaming pressure once per title frame (`crate::frame`).
pub(crate) fn pressure_tick(frame: u64) {
    let last = PRESSURE_FRAME.load(Relaxed);
    if last == frame || PRESSURE_FRAME.compare_exchange(last, frame, Relaxed, Relaxed).is_err() {
        return;
    }
    let Ok(mut p) = PRESSURE.try_lock() else { return };
    let Some(pool) = crate::pager::pressure_sample() else { return };
    let (used, budget, room_refusals) = (pool.used, pool.budget, pool.room_refusals);
    let refused = pool.budget_refusals.saturating_add(room_refusals);
    let card = figures();
    let card_over = card.is_some_and(|f| f.used > f.target());
    let protect_near = protect_near(pool.automatic, room_refusals, card);
    let pool_milli = if budget == 0 { 0 } else { (u128::from(used) * 1000 / u128::from(budget)) as u64 };
    if frame % 600 == 0 {
        tracing::debug!(
            level = p.level,
            pool_mb = used >> 20,
            budget_mb = budget >> 20,
            refused,
            room_refusals,
            card_over,
            protect_near,
            bands = BAND_CALLS.load(Relaxed),
            "streaming pressure"
        );
    }
    if let Some(level) = p.step(Sample { refused, pool_milli, card_over, protect_near }) {
        PRESSURE_LEVEL.store(u64::from(level), Relaxed);
        tracing::info!(
            level,
            pool_mb = used >> 20,
            budget_mb = budget >> 20,
            refused,
            room_refusals,
            card_over,
            protect_near,
            "streaming pressure: far streamed textures thinned to level {level} of {MOST_PRESSURE} (0: as the title \
             chooses); the nearest keep their detail longest"
        );
    }
}

/// Current streaming pressure level (0..=4).
#[allow(dead_code)]
pub fn pressure_level() -> u32 {
    PRESSURE_LEVEL.load(Relaxed) as u32
}

/// The title's band choice is the layer's: [`ask_texture_drop`] reaches it.
pub fn texture_drop_placed() {
    TEXTURE_DROP_PLACED.store(true, Relaxed);
}

/// The texture detail's line for the menu: empty when it takes effect.
pub fn texture_drop_status() -> String {
    if TEXTURE_DROP_PLACED.load(Relaxed) {
        String::new()
    } else {
        "not in effect: the title's band choice is not the layer's on this build".to_owned()
    }
}

/// Whether the streamed textures' heaps may grow by `bytes`: the use, with
/// what those heaps grew by since the frame's look, stays at or under the
/// target. With no figures, they may.
pub(crate) fn may_grow(bytes: u64) -> bool {
    let (Some(f), at_look) = look() else { return true };
    let grown = crate::texheap::bytes().map_or(0, |[heaps, _]| heaps.saturating_sub(at_look));
    f.used + grown + bytes <= f.target()
}

/// Whether a copy of title memory of `bytes` may be made in the card's
/// memory instead of the PC's (`crate::shadow`): with it the use stays
/// under four fifths of the budget ([`placement_cap`]). Copies are made as
/// the world loads, before its textures and targets are on the card: the
/// fifth is theirs.
/// With no figures, it may. What was allowed since the frame's look is
/// counted with the use: a load makes many copies between two looks.
pub(crate) fn may_place(bytes: u64) -> bool {
    let mut look = LOOK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    refresh_look(&mut look);
    let Some(f) = look.figures else { return true };
    if bytes > placement_room_since(f, look.placed, upscaler_on()) {
        return false;
    }
    look.placed += bytes;
    true
}

fn placement_room_since(f: Figures, placed: u64, upscaler: bool) -> u64 {
    placement_cap(f.budget, upscaler).saturating_sub(f.used.saturating_add(placed))
}

/// What the copies leave on a card under [`SHARE_UNDER`] for Ray
/// Reconstruction or frame generation, past the fifth: their own targets
/// and input copies, and what NGX and Streamline make for themselves, which
/// no pool names. An estimate, not a measurement: at a 1440p render the
/// guides are about 100 MB and frame generation's input copies 30 to 45 MB
/// a frame held, and the runtimes' own share is not reported.
const UPSCALER_ROOM: u64 = 512 << 20;

/// The use the copies placed on the card may bring the card's to: four
/// fifths of the budget, less [`UPSCALER_ROOM`] on a card under
/// [`SHARE_UNDER`] with Ray Reconstruction or frame generation on. A copy
/// past it is placed in the PC's memory, which costs reads over the bus;
/// past the budget the system pages and the device is removed.
fn placement_cap(budget: u64, upscaler: bool) -> u64 {
    let cap = budget / 10 * 8;
    if upscaler && budget < SHARE_UNDER { cap.saturating_sub(UPSCALER_ROOM) } else { cap }
}

/// Whether Ray Reconstruction or frame generation is on, so takes card
/// memory of its own ([`placement_cap`]).
fn upscaler_on() -> bool {
    crate::rr::ready() || crate::dlssfg::generated_each() > 0
}

fn placement_room() -> u64 {
    let mut look = LOOK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    refresh_look(&mut look);
    look.figures.map_or(0, |f| placement_room_since(f, look.placed, upscaler_on()))
}

/// Whether the host copies of the title's alias pool share memory as the
/// title's resources share pages (`crate::poolheap`): on a card whose
/// budget is under [`SHARE_UNDER`]. Sharing saves memory and nothing else,
/// so a card with room keeps a host copy of its own for each resource.
/// `LARP_ALIAS_SHARE=1` or `0` says it for the run, whatever the card.
pub(crate) fn share_pool() -> bool {
    static ASKED: std::sync::LazyLock<Option<bool>> =
        std::sync::LazyLock::new(|| match std::env::var("LARP_ALIAS_SHARE").as_deref() {
            Ok("1") => Some(true),
            Ok("0") => Some(false),
            _ => None,
        });
    // By the first figures there are, and then for the run: the budget
    // moves while the title runs, and a pool laid out is not taken apart.
    static BY_BUDGET: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    ASKED.unwrap_or_else(|| match BY_BUDGET.get() {
        Some(&share) => share,
        None => figures().is_some_and(|f| *BY_BUDGET.get_or_init(|| f.budget < SHARE_UNDER)),
    })
}

/// Whether the card's budget is under [`SHARE_UNDER`] (e.g. 8 GB GPUs),
/// independent of `LARP_ALIAS_SHARE`: used to pick smaller streamed-texture
/// pool blocks to curb heap slack and WDDM paging near the VRAM budget.
pub(crate) fn tight_budget() -> bool {
    static TIGHT: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    match TIGHT.get() {
        Some(&tight) => tight,
        None => figures().is_some_and(|f| *TIGHT.get_or_init(|| f.budget < SHARE_UNDER)),
    }
}

/// Whether small host copies (<=192 KiB) are packed into shared 256 KiB heaps
/// (`crate::copyheaps`, ported from `larp #3169`): on automatically for cards
/// under 10 GiB VRAM (`SHARE_UNDER`), overrideable via `LARP_PACK_COPIES=0|1`.
pub(crate) fn pack_copies() -> bool {
    static ASKED: std::sync::LazyLock<Option<bool>> =
        std::sync::LazyLock::new(|| match std::env::var("LARP_PACK_COPIES").as_deref() {
            Ok("1") => Some(true),
            Ok("0") => Some(false),
            _ => None,
        });
    static BY_CARD: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    ASKED.unwrap_or_else(|| match BY_CARD.get() {
        Some(&pack) => pack,
        None => figures().is_some_and(|f| *BY_CARD.get_or_init(|| f.budget < SHARE_UNDER)),
    })
}

/// The budget under which the alias pool's host copies share memory
/// ([`share_pool`]): as a Series S, with a host copy each, the layer held
/// 9.4 to 9.7 GB on the card. (The system's budget is under the card's
/// size: a card of 10 GB has about 9.)
const SHARE_UNDER: u64 = 10 << 30;

// What was given up and what went past the target, since the last line.
const LOOKS: usize = 0;
const LOOKS_OVER: usize = 1;
/// Kept textures dropped for the target, and their bytes.
pub(crate) const KEPT_DROPPED: usize = 2;
pub(crate) const KEPT_DROPPED_BYTES: usize = 3;
/// Textures placed in a heap made past the target (no room in the heaps
/// there were), and textures larger than a heap, given one of their own.
pub(crate) const PAST_TARGET: usize = 4;
pub(crate) const OWN_HEAP: usize = 5;
/// Streamed textures placed; those of them placed on 4 KiB, and the bytes
/// that took less than the default alignment would have
/// (`crate::texheap`).
pub(crate) const PLACED: usize = 6;
pub(crate) const PLACED_SMALL: usize = 7;
pub(crate) const PLACED_SMALL_SAVED: usize = 8;
const COUNTS: usize = 9;

static COUNT: [AtomicU64; COUNTS] = [const { AtomicU64::new(0) }; COUNTS];

/// Counts `n` of `what` (one of the constants above).
pub(crate) fn add(what: usize, n: u64) {
    COUNT[what].fetch_add(n, Relaxed);
}

/// The budget's part of the account's line (`crate::hostmem` `line`), with
/// `kept` bytes of kept textures and the account `a`; the counts are since
/// the last call.
pub(crate) fn line(a: &crate::hostmem::Account, kept: u64) -> String {
    let c: [u64; COUNTS] = std::array::from_fn(|i| COUNT[i].swap(0, Relaxed));
    let mb = |b: u64| b >> 20;
    let Some(f) = figures() else {
        return "; the card's budget: the system reports no figures, so nothing is bounded".to_owned();
    };
    let mut by = [0u64; CLASSES.len()];
    for (pool, bytes) in a.largest(crate::hostmem::Place::Card) {
        by[class(pool) as usize] += bytes;
    }
    // The kept textures are the streamed pool's cache; the heaps' free
    // space is nobody's.
    let kept = kept.min(by[Class::TitleDemand as usize]);
    by[Class::TitleDemand as usize] -= kept;
    by[Class::Cache as usize] += kept + a.free[crate::hostmem::Place::Card as usize];
    let named: u64 = by.iter().sum();
    by[Class::Required as usize] += f.used.saturating_sub(named);
    let classes = CLASSES.iter().map(|&(class, name)| format!("{name} {}", mb(by[class as usize]))).collect::<Vec<_>>().join(", ");
    let heaps = crate::texheap::blocks().map_or(String::new(), |[blocks, pooled, all]| {
        format!(
            "; the streamed textures' heaps: {blocks} blocks ({} MB pooled), {} MB in heaps of one texture",
            mb(pooled),
            mb(all.saturating_sub(pooled))
        )
    });
    format!(
        "; the card's budget: target {} of a budget of {}{}, the use {} it by {}; by class: {classes} (what no pool names \
         is with the required){heaps}; since the last line: {} of {} looks over the target, {} kept textures dropped for \
         it ({} MB), {} textures placed in a heap made past it, {} given a heap of their own; of {} streamed textures \
         placed {} on 4 KiB, {} MB less than at 64 KiB",
        mb(f.target()),
        mb(f.budget),
        if f.budget < f.system { " (--card-budget)" } else { "" },
        if f.used > f.target() { "over" } else { "under" },
        mb(f.used.abs_diff(f.target())),
        c[LOOKS_OVER],
        c[LOOKS],
        c[KEPT_DROPPED],
        mb(c[KEPT_DROPPED_BYTES]),
        c[PAST_TARGET],
        c[OWN_HEAP],
        c[PLACED],
        c[PLACED_SMALL],
        mb(c[PLACED_SMALL_SAVED]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn figs(budget_mb: u64, used_mb: u64) -> Figures {
        Figures { budget: budget_mb << 20, system: budget_mb << 20, used: used_mb << 20 }
    }

    #[test]
    fn parse_auto_texture_drop_modes() {
        assert_eq!(parse_auto_texture_drop(None), 0);
        assert_eq!(parse_auto_texture_drop(Some("0")), 0);
        assert_eq!(parse_auto_texture_drop(Some("off")), 0);
        assert_eq!(parse_auto_texture_drop(Some("1")), 1);
        assert_eq!(parse_auto_texture_drop(Some("balanced")), 1);
        assert_eq!(parse_auto_texture_drop(Some("2")), 2);
        assert_eq!(parse_auto_texture_drop(Some("aggressive")), 2);
    }

    #[test]
    fn auto_drop_hysteresis_steps_up_and_recovers_cleanly() {
        let mut s = AutoDropState::new();
        let t0 = Instant::now();
        // Brief spike under 3s does not trigger drop.
        assert_eq!(s.update(t0, figs(6000, 5600), 2), 0);
        assert_eq!(s.update(t0 + Duration::from_secs(2), figs(6000, 5600), 2), 0);
        // Dropping into mid band resets dwell timer.
        assert_eq!(s.update(t0 + Duration::from_secs(3), figs(6000, 5000), 2), 0);
        // Sustained >=90% for 3s steps 0 -> 1.
        let t1 = t0 + Duration::from_secs(4);
        assert_eq!(s.update(t1, figs(6000, 5500), 2), 0);
        assert_eq!(s.update(t1 + Duration::from_secs(3), figs(6000, 5500), 2), 1);
        // Sustained >=95% for 4s steps 1 -> 2 when max_drop == 2.
        let t2 = t1 + Duration::from_secs(4);
        assert_eq!(s.update(t2, figs(6000, 5750), 2), 1);
        assert_eq!(s.update(t2 + Duration::from_secs(3), figs(6000, 5750), 2), 1);
        assert_eq!(s.update(t2 + Duration::from_secs(4), figs(6000, 5750), 2), 2);
        // Recovery requires <=78% sustained for 8s per step.
        let t3 = t2 + Duration::from_secs(5);
        assert_eq!(s.update(t3, figs(6000, 4600), 2), 2);
        assert_eq!(s.update(t3 + Duration::from_secs(7), figs(6000, 4600), 2), 2);
        assert_eq!(s.update(t3 + Duration::from_secs(8), figs(6000, 4600), 2), 1);
        let t4 = t3 + Duration::from_secs(9);
        assert_eq!(s.update(t4, figs(6000, 4500), 2), 1);
        assert_eq!(s.update(t4 + Duration::from_secs(8), figs(6000, 4500), 2), 0);
    }

    const GIB: u64 = 1 << 30;
    /// A Series S-like budget: what the system gives an 8 GB card.
    const EIGHT_GB_BUDGET: u64 = 71 * GIB / 10;

    #[test]
    fn an_eight_gb_card_keeps_room_for_the_upscaler_and_frame_generation() {
        let plain = placement_cap(EIGHT_GB_BUDGET, false);
        let upscaled = placement_cap(EIGHT_GB_BUDGET, true);
        assert_eq!(plain, EIGHT_GB_BUDGET / 10 * 8, "with neither on, as before");
        assert_eq!(plain - upscaled, UPSCALER_ROOM);
        let f = Figures { budget: EIGHT_GB_BUDGET, system: EIGHT_GB_BUDGET, used: 4 * GIB };
        assert_eq!(placement_room_since(f, 0, true), upscaled - 4 * GIB);
        assert_eq!(placement_room_since(f, 0, false), plain - 4 * GIB);
        // A placement that fits under four fifths but eats the upscaler's room is refused.
        let f = Figures { used: upscaled, ..f };
        assert_eq!(placement_room_since(f, 0, true), 0);
        assert!(placement_room_since(f, 0, false) >= UPSCALER_ROOM);
    }

    #[test]
    fn cards_with_room_place_as_before_with_the_upscaler_on() {
        for budget in [SHARE_UNDER, 15 * GIB, 16 * GIB, 22 * GIB, 24 * GIB] {
            assert_eq!(placement_cap(budget, true), budget / 10 * 8, "budget {} MB", budget >> 20);
            assert_eq!(placement_cap(budget, false), budget / 10 * 8);
        }
    }

    #[test]
    fn the_target_is_unchanged_by_the_upscaler_room() {
        let f = Figures { budget: EIGHT_GB_BUDGET, system: EIGHT_GB_BUDGET, used: 0 };
        assert_eq!(f.target(), EIGHT_GB_BUDGET - EIGHT_GB_BUDGET / 16);
    }

    const CALM: Sample = Sample { refused: 0, pool_milli: 700, card_over: false, protect_near: false };
    const PRESSED: Sample = Sample { refused: 1000, pool_milli: 1000, ..CALM };

    fn run_pressure(p: &mut Pressure, s: Sample, frames: u32) -> Vec<u32> {
        (0..frames).filter_map(|_| p.step(s)).collect()
    }

    #[test]
    fn only_automatic_limits_with_a_full_card_reserve_can_protect_near_detail() {
        let budget = 7256 << 20;
        let mut f = Figures { budget, system: budget, used: 5087 << 20 };
        assert!(protect_near(true, 0, Some(f)));
        assert!(!protect_near(false, 0, Some(f)));
        assert!(!protect_near(true, 1, Some(f)));
        assert!(!protect_near(true, 0, None));
        f.used = f.target() - f.reserve();
        assert!(protect_near(true, 0, Some(f)));
        f.used += 1;
        assert!(!protect_near(true, 0, Some(f)));
        f.used = u64::MAX;
        assert!(!protect_near(true, 0, Some(f)));
    }

    #[test]
    fn automatic_limit_rechecks_reserve_after_bursts_and_budget_changes() {
        for mib in [5226u64, 7256] {
            let budget = mib << 20;
            let mut card = Figures { budget, system: budget, used: 0 };
            card.used = card.target() - card.reserve();
            let sample = |f: Figures, room| Sample {
                protect_near: protect_near(true, room, Some(f)),
                card_over: f.used > f.target(),
                ..PRESSED
            };
            let mut p = Pressure::default();
            let full = sample(card, 0);
            assert_eq!(run_pressure(&mut p, full, 100), [1, 2]);
            for _ in 0..20 {
                assert!(run_pressure(&mut p, sample(card, 1), RAISE_FRAMES - 1).is_empty());
                assert_eq!(p.step(full), None);
            }
            let tight = sample(Figures { budget: budget / 2, ..card }, 0);
            assert_eq!(run_pressure(&mut p, tight, 2 * RAISE_FRAMES), [3, 4]);
            assert!(run_pressure(&mut p, full, LOWER_FRAMES - 1).is_empty());
            assert_eq!(p.step(sample(card, 1)), None);
            assert_eq!(run_pressure(&mut p, full, 2 * LOWER_FRAMES), [3, 2]);
            assert_eq!(run_pressure(&mut p, sample(card, 1), 2 * RAISE_FRAMES), [3, 4]);
        }
    }

    #[test]
    fn automatic_budget_retries_thin_far_bands_without_latching_near_detail_low() {
        let mut p = Pressure::default();
        let retries = Sample { protect_near: true, ..PRESSED };
        assert_eq!(run_pressure(&mut p, retries, 10_000), [1, 2]);
        assert_eq!(adaptive_drop(p.level, 3), 0);
        assert!(run_pressure(&mut p, PRESSED, RAISE_FRAMES - 1).is_empty());
        assert_eq!(run_pressure(&mut p, PRESSED, 1 + RAISE_FRAMES), [3, 4]);
        assert!(run_pressure(&mut p, retries, LOWER_FRAMES - 1).is_empty());
        assert_eq!(run_pressure(&mut p, retries, 1 + LOWER_FRAMES), [3, 2]);
        assert!(run_pressure(&mut p, Sample { pool_milli: 800, ..retries }, 10_000).is_empty());
        assert_eq!(run_pressure(&mut p, CALM, 2 * LOWER_FRAMES), [1, 0]);
    }
}
