//! Multi-frame grace for non-lasting graphics pipelines still being compiled by
//! background workers (`VIKING_PIPELINE_DROP_MS`, default 3000 ms, 8 distinct
//! title frames, 10x ceiling).
//!
//! Ported from `larp-more-better` v0.6.0 (`crates/larp-gpu/src/viking_drop.rs`,
//! GPL-3.0-or-later). Keeps unseen non-lasting graphics draws out of the render
//! thread for up to the grace window while background workers finish compiling,
//! while lasting pipelines (compute & bake draws) and `cullfirst` shaders still
//! wait in full.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// The switch (`0` restores single-frame drop / default wait).
pub(crate) const SWITCH: &str = "VIKING_PIPELINE_DROP_MS";

/// Pipelines remembered at once; past it the oldest knowledge is dropped.
const MOST: usize = 4096;

/// Default grace window when the switch is unset.
const GRACE_MS: u64 = 3000;

fn parse(raw: Option<&str>) -> Option<Duration> {
    let ms = raw.and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(GRACE_MS);
    (ms > 0).then(|| Duration::from_millis(ms))
}

fn grace() -> Option<Duration> {
    static GRACE: OnceLock<Option<Duration>> = OnceLock::new();
    *GRACE.get_or_init(|| {
        let grace = parse(std::env::var(SWITCH).ok().as_deref());
        if let Some(grace) = grace {
            tracing::info!(
                switch = SWITCH,
                ms = grace.as_millis() as u64,
                "pipelines: non-lasting draws wait asynchronously up to grace window while compiling"
            );
        }
        grace
    })
}

/// Distinct title frames a pipeline's draw must have been left out in before its grace can be
/// used up (with the time passed as well).
const FRAMES: u32 = 8;

/// The grace times this, in time alone, ends a pipeline's grace whatever the frames.
const CEILING: u32 = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Lost {
    first: Instant,
    frame: u64,
    frames: u32,
}

impl Lost {
    fn new(now: Instant, frame: u64) -> Self {
        Self { first: now, frame, frames: 1 }
    }

    fn note(&mut self, frame: u64) {
        if frame != self.frame {
            self.frame = frame;
            self.frames = self.frames.saturating_add(1);
        }
    }
}

fn used_up(lost: &Lost, now: Instant, grace: Duration) -> bool {
    let passed = now.saturating_duration_since(lost.first);
    (passed >= grace && lost.frames >= FRAMES) || passed >= grace.saturating_mul(CEILING)
}

static FIRST: Mutex<Option<HashMap<usize, Lost>>> = Mutex::new(None);

/// A pipeline, known by `key`, has just lost a draw to background compilation:
/// returns `true` once its grace is over so the next ask waits in full.
pub(crate) fn over(key: usize) -> bool {
    let Some(grace) = grace() else { return true };
    let now = Instant::now();
    let frame = crate::frame::current();
    let mut held = FIRST.lock().unwrap_or_else(|e| e.into_inner());
    let first = held.get_or_insert_with(HashMap::new);
    if first.len() >= MOST && !first.contains_key(&key) {
        first.clear();
    }
    let lost = first.entry(key).or_insert_with(|| Lost::new(now, frame));
    lost.note(frame);
    if used_up(lost, now, grace) {
        first.remove(&key);
        true
    } else {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_grace_is_on_unless_the_switch_is_zero() {
        let default = Some(Duration::from_millis(GRACE_MS));
        assert_eq!(parse(None), default);
        assert_eq!(parse(Some("")), default);
        assert_eq!(parse(Some("on")), default);
        assert_eq!(parse(Some("0")), None);
        assert_eq!(parse(Some(" 0 ")), None);
        assert_eq!(parse(Some(" 1500 ")), Some(Duration::from_millis(1500)));
    }

    fn lost(first: Instant, frames: u32) -> Lost {
        Lost { first, frame: u64::from(frames), frames }
    }

    #[test]
    fn the_grace_runs_from_the_first_lost_draw() {
        let first = Instant::now();
        let grace = Duration::from_millis(3000);
        let enough = lost(first, FRAMES);
        assert!(!used_up(&enough, first, grace));
        assert!(!used_up(&enough, first + Duration::from_millis(2999), grace));
        assert!(used_up(&enough, first + Duration::from_millis(3000), grace));
    }

    #[test]
    fn the_ceiling_ends_the_grace_whatever_the_frames() {
        let first = Instant::now();
        let grace = Duration::from_millis(3000);
        let ceiling = Duration::from_millis(3000 * u64::from(CEILING));
        assert!(!used_up(&lost(first, 1), first + ceiling - Duration::from_millis(1), grace));
        assert!(used_up(&lost(first, 1), first + ceiling, grace));
    }

    #[test]
    fn a_frame_is_counted_once_however_many_draws_it_loses() {
        let first = Instant::now();
        let mut l = Lost::new(first, 10);
        assert_eq!(l.frames, 1);
        l.note(10);
        l.note(10);
        assert_eq!(l.frames, 1);
        l.note(11);
        l.note(13);
        assert_eq!(l.frames, 3);
    }
}
