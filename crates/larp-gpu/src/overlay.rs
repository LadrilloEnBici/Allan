//! Panels of text the layer draws over the frame it presents: the settings
//! menu (`larp_hle::settings`) in the middle, the performance panel
//! ([`perf`]) in the top left corner, and the pipelines' progress
//! (`crate::pipeline`) in the middle of the top, each shown and hidden on
//! its own.
//! Drawn on the host side, at the output size, after the title's frame is
//! copied into the swap chain's buffer.
//!
//! A panel is opaque. It is drawn into pixels on the processor once per
//! change of its content, into an upload buffer of its own, and each
//! present while it shows copies that buffer into the back buffer
//! (`CopyTextureRegion`), on either path a picture reaches the swap chain
//! by (`Host::present`, and frame generation's own presents). With none
//! shown, the present reads one flag and nothing else is done; nothing runs
//! on the recording threads. The performance panel is rasterized and
//! uploaded by its own worker, so a present only records the copy.

mod font;
pub mod perf;

use std::sync::{Mutex, OnceLock};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// The colour of a span of text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Heading,
    Text,
    Dim,
    /// A value as it stands.
    Value,
    /// A value fixed elsewhere (by the environment).
    Fixed,
    /// "Takes effect at once".
    Now,
    /// "Takes effect at the next start".
    Later,
    /// A colour of its own (the performance panel's memory pools).
    Rgb([u8; 3]),
}

/// What a row is, which sets its height and its background.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Band {
    Plain,
    /// The panel's title row.
    Title,
    /// Modern elevated footer bar for keycap hints.
    Footer,
    /// The row the cursor is on.
    Selected,
    /// A thin row with a line across.
    Rule,
    /// A bar graph across the row, oldest bar first, the newest against
    /// the right margin: each bar's height (255 the row's) and colour.
    /// Its spans are not drawn.
    Bars(Vec<(u8, Tone)>),
    /// A row of two lines' height whose first span is drawn at twice the
    /// size (each of its characters takes two columns); the other spans
    /// stand on its baseline.
    Head,
    /// A thin bar across the row, `thick` pixels high before scaling, a
    /// pixel below the row's top: a dim track, the parts laid on it from
    /// the left (each's length in 65,535ths of the track, and its colour),
    /// and a light mark across the row's height at `mark` (the same
    /// scale). The row is three pixels higher than the bar. Its spans are
    /// not drawn.
    Meter { parts: Vec<(u16, [u8; 3])>, mark: Option<u16>, thick: u8 },
}

/// Text at a column of the panel's grid.
#[derive(Debug, Clone, PartialEq)]
pub struct Span {
    pub column: u16,
    pub text: String,
    pub tone: Tone,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub band: Band,
    pub spans: Vec<Span>,
}

/// A panel: rows of spans on a grid `columns` characters wide (what is
/// past the edge is cut).
#[derive(Debug, Clone, PartialEq)]
pub struct Panel {
    pub columns: u16,
    pub rows: Vec<Row>,
}

/// A place a panel is drawn at, each with a panel of its own: the middle
/// of the output (the menu's, [`show`]), its top left corner
/// ([`show_in_corner`]) and the middle of its top ([`show_at_top`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    Middle = 0,
    Corner = 1,
    Top = 2,
}

const PLACES: [Place; 3] = [Place::Middle, Place::Corner, Place::Top];

/// A place's panel: whether it shows, and the panel with its number (one
/// more at each show, over all places).
struct Slot {
    shown: AtomicBool,
    panel: Mutex<Option<(u64, Panel)>>,
}

static SLOTS: [Slot; 3] = [const { Slot { shown: AtomicBool::new(false), panel: Mutex::new(None) } }; 3];
/// Whether any panel shows: the one thing the present reads while none does.
static SHOWN: AtomicBool = AtomicBool::new(false);
/// Held while a place's flag and [`SHOWN`] change together, so that one
/// place hiding does not clear [`SHOWN`] while the other is being shown.
static CHANGING: Mutex<()> = Mutex::new(());
static NUMBER: AtomicU64 = AtomicU64::new(0);

fn put(place: Place, panel: Panel) -> u64 {
    let slot = &SLOTS[place as usize];
    let number = NUMBER.fetch_add(1, Ordering::Relaxed) + 1;
    *slot.panel.lock().unwrap_or_else(|e| e.into_inner()) = Some((number, panel));
    mark_shown(place);
    number
}

fn mark_shown(place: Place) {
    let slot = &SLOTS[place as usize];
    let _changing = CHANGING.lock().unwrap_or_else(|e| e.into_inner());
    slot.shown.store(true, Ordering::Release);
    SHOWN.store(true, Ordering::Release);
}

fn take_away(place: Place) {
    let _changing = CHANGING.lock().unwrap_or_else(|e| e.into_inner());
    SLOTS[place as usize].shown.store(false, Ordering::Release);
    SHOWN.store(SLOTS.iter().any(|s| s.shown.load(Ordering::Acquire)), Ordering::Release);
}

/// Shows `panel` in the middle from the next present on, in place of the
/// one shown there.
pub fn show(panel: Panel) {
    let _ = put(Place::Middle, panel);
}

/// Shows no panel in the middle from the next present on.
pub fn hide() {
    take_away(Place::Middle);
}

/// Shows `panel` in the top left corner from the next present on, in place
/// of the one shown there.
pub(crate) fn show_in_corner(panel: Panel) {
    let _ = put(Place::Corner, panel);
}

/// Shows no panel in the corner from the next present on.
pub(crate) fn hide_corner() {
    take_away(Place::Corner);
}

/// Shows `panel` in the middle of the top from the next present on, in
/// place of the one shown there.
pub(crate) fn show_at_top(panel: Panel) {
    let _ = put(Place::Top, panel);
}

/// Shows no panel at the top from the next present on.
pub(crate) fn hide_top() {
    take_away(Place::Top);
}

/// Checks Windows system commit headroom every 5 seconds and shows a one-time
/// 30-second top warning banner when free commit drops below `LARP_LOW_COMMIT_MB`
/// (default 2048 MB; `0` disables it). Ported from Darner (`625e10f`, GPL-3.0-or-later).
pub(crate) fn tick_low_commit() {
    low_commit::tick();
}

mod low_commit {
    use std::sync::atomic::Ordering;
    use std::sync::{Mutex, OnceLock};
    use std::time::{Duration, Instant};

    use super::{Band, Panel, Place, Row, SLOTS, Span, Tone, put, take_away};

    const EVERY: Duration = Duration::from_secs(5);
    const SHOW_FOR: Duration = Duration::from_secs(30);
    pub(super) const FLOOR_MB: u64 = 2048;
    const COLUMNS: u16 = 50;

    struct State {
        last_read: Option<Instant>,
        shown_at: Option<(Instant, u64)>,
        done: bool,
    }

    static STATE: Mutex<State> = Mutex::new(State {
        last_read: None,
        shown_at: None,
        done: false,
    });

    fn floor() -> u64 {
        static FLOOR: OnceLock<u64> = OnceLock::new();
        *FLOOR.get_or_init(|| floor_of(std::env::var("LARP_LOW_COMMIT_MB").ok().as_deref()))
    }

    pub(super) fn floor_of(mb: Option<&str>) -> u64 {
        mb.and_then(|v| v.trim().parse::<u64>().ok())
            .unwrap_or(FLOOR_MB)
            .saturating_mul(1 << 20)
    }

    pub(super) fn is_low(free_commit: u64, floor: u64) -> bool {
        floor > 0 && free_commit < floor
    }

    fn avail_commit_and_phys() -> Option<(u64, u64)> {
        use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
        let mut mem = MEMORYSTATUSEX {
            dwLength: size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        // SAFETY: `dwLength` initialized to struct size for `GlobalMemoryStatusEx`.
        let ok = unsafe { GlobalMemoryStatusEx(&mut mem) };
        (ok != 0).then_some((mem.ullAvailPageFile, mem.ullAvailPhys))
    }

    pub(super) fn warning_panel(free_commit_mb: u64) -> Panel {
        let line1 = format!("Free commit: {free_commit_mb} MB - game or menus may crash");
        Panel {
            columns: COLUMNS,
            rows: vec![
                Row {
                    band: Band::Title,
                    spans: vec![Span {
                        column: 0,
                        text: "LOW WINDOWS MEMORY (COMMIT)".into(),
                        tone: Tone::Heading,
                    }],
                },
                Row {
                    band: Band::Plain,
                    spans: vec![Span { column: 0, text: line1, tone: Tone::Later }],
                },
                Row {
                    band: Band::Plain,
                    spans: vec![Span {
                        column: 0,
                        text: "Increase Windows page file (48-64 GB) or lower".into(),
                        tone: Tone::Text,
                    }],
                },
                Row {
                    band: Band::Plain,
                    spans: vec![Span {
                        column: 0,
                        text: "Texture Quality in F10 (LARP_LOW_COMMIT_MB=0 off)".into(),
                        tone: Tone::Dim,
                    }],
                },
            ],
        }
    }

    pub(super) fn tick() {
        let mut st = STATE.lock().unwrap_or_else(|e| e.into_inner());
        if st.done {
            return;
        }
        let now = Instant::now();
        if let Some((since, panel_num)) = st.shown_at {
            if now.duration_since(since) >= SHOW_FOR {
                let still_ours = SLOTS[Place::Top as usize]
                    .panel
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .as_ref()
                    .is_some_and(|(n, _)| *n == panel_num);
                if still_ours {
                    take_away(Place::Top);
                }
                st.done = true;
            }
            return;
        }
        if st.last_read.is_some_and(|t| now.duration_since(t) < EVERY) {
            return;
        }
        st.last_read = Some(now);
        let floor = floor();
        if floor == 0 {
            st.done = true;
            return;
        }
        if SLOTS[Place::Top as usize].shown.load(Ordering::Acquire) {
            return;
        }
        if let Some((free_commit, free_phys)) = avail_commit_and_phys()
            && is_low(free_commit, floor)
        {
            let free_mb = free_commit >> 20;
            tracing::warn!(
                free_commit_mb = free_mb,
                free_physical_mb = free_phys >> 20,
                floor_mb = floor >> 20,
                "Windows is almost out of commit: allocations may fail; expand page file or lower Texture Quality (LARP_LOW_COMMIT_MB=0 off)"
            );
            let num = put(Place::Top, warning_panel(free_mb));
            st.shown_at = Some((now, num));
        }
    }

    #[cfg(test)]
    mod tests {
        use super::{COLUMNS, FLOOR_MB, floor_of, is_low, warning_panel};

        #[test]
        fn floor_parses_env_or_defaults() {
            assert_eq!(floor_of(None), FLOOR_MB << 20);
            assert_eq!(floor_of(Some(" 4096 ")), 4096 << 20);
            assert_eq!(floor_of(Some("invalid")), FLOOR_MB << 20);
            assert_eq!(floor_of(Some("0")), 0);
        }

        #[test]
        fn low_commit_threshold_and_disable() {
            assert!(is_low(1 << 30, 2 << 30));
            assert!(!is_low(3 << 30, 2 << 30));
            assert!(!is_low(0, 0));
        }

        #[test]
        fn warning_panel_lines_fit_columns() {
            let panel = warning_panel(1536);
            assert_eq!(panel.columns, COLUMNS);
            for row in &panel.rows {
                for span in &row.spans {
                    assert!(
                        usize::from(span.column) + span.text.chars().count() <= usize::from(COLUMNS),
                        "line exceeds {COLUMNS} columns: {}",
                        span.text
                    );
                }
            }
        }
    }
}

/// Whether a panel is to be drawn.
pub(crate) fn shown() -> bool {
    SHOWN.load(Ordering::Acquire)
}

/// A cell of the grid before scaling: generous M3 layout metrics sized so
/// the 80-column F10 menu fits comfortably even on 1920x816 ultrawide at 1x
/// and scales cleanly to 2x on 4K.
const CELL_W: u32 = 12;
const GLYPH_H: u32 = 18;
/// Rows' heights before scaling, and the panel's margin.
const ROW_H: u32 = 26;
const TITLE_H: u32 = 38;
const FOOTER_H: u32 = 30;
const RULE_H: u32 = 10;
const MARGIN: u32 = 18;

/// How a panel is drawn: the scale of its pixels, and its spacing before
/// scaling.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Look {
    /// Pixels of the picture for one before scaling; need not be whole.
    scale: f32,
    /// Around the rows, and between the panel's sides and its text.
    margin: u32,
    /// A plain row's height.
    row: u32,
    /// A line around the panel.
    border: bool,
}

impl Look {
    /// The settings menu's, at a whole scale.
    fn menu(scale: u32) -> Look {
        Look { scale: scale as f32, margin: MARGIN, row: ROW_H, border: true }
    }

    /// The corner and top banner panels: closer set, with a crisp launcher card border.
    fn corner(scale: f32) -> Look {
        Look { scale, margin: 12, row: 22, border: true }
    }

    /// A length before scaling, in the picture's pixels.
    fn px(&self, v: u32) -> u32 {
        (v as f32 * self.scale).round() as u32
    }
}

/// Theme palette for all in-game overlays (F9 performance HUD, F10 settings
/// menu, and pipeline compilation banner). Mirrors the VODKA launcher's CSS
/// design tokens (`launcher/src/theme.css`), defaulting to **Ember** (dark
/// volcanic charcoal & orange) and overridable via `LARP_OVERLAY_THEME`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct OverlayPalette {
    bg: [u8; 3],
    bg_elevated: [u8; 3],
    surface: [u8; 3],
    surface_hover: [u8; 3],
    border: [u8; 3],
    border_strong: [u8; 3],
    fg: [u8; 3],
    fg_muted: [u8; 3],
    fg_subtle: [u8; 3],
    accent: [u8; 3],
    ok: [u8; 3],
    warn: [u8; 3],
    danger: [u8; 3],
}

fn blend(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    std::array::from_fn(|i| (f32::from(a[i]) + (f32::from(b[i]) - f32::from(a[i])) * t).round().clamp(0.0, 255.0) as u8)
}

fn parse_hex_rgb(value: &str) -> Option<[u8; 3]> {
    let hex = value.trim().strip_prefix('#').unwrap_or(value.trim());
    if hex.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
    let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
    let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
    Some([r, g, b])
}

impl OverlayPalette {
    const ALLAN: Self = Self {
        bg: [0x13, 0x0e, 0x1e],
        bg_elevated: [0x1b, 0x14, 0x29],
        surface: [0x24, 0x1b, 0x36],
        surface_hover: [0x2f, 0x24, 0x45],
        border: [0x31, 0x26, 0x47],
        border_strong: [0x5a, 0x4c, 0x73],
        fg: [0xf5, 0xef, 0xfb],
        fg_muted: [0xc6, 0xba, 0xd9],
        fg_subtle: [0x96, 0x89, 0xad],
        accent: [0xff, 0x6e, 0x66],
        ok: [0x4e, 0xe6, 0xab],
        warn: [0xff, 0xc1, 0x5e],
        danger: [0xff, 0x6b, 0x81],
    };

    const EMBER: Self = Self {
        bg: [0x0c, 0x0b, 0x0a],
        bg_elevated: [0x14, 0x12, 0x10],
        surface: [0x1c, 0x19, 0x17],
        surface_hover: [0x26, 0x22, 0x1f],
        border: [0x2a, 0x25, 0x22],
        border_strong: [0x43, 0x3b, 0x35],
        fg: [0xf5, 0xf2, 0xee],
        fg_muted: [0xa8, 0x9f, 0x96],
        fg_subtle: [0x73, 0x6a, 0x62],
        accent: [0xf9, 0x73, 0x16],
        ok: [0x4a, 0xde, 0x80],
        warn: [0xfb, 0xbf, 0x24],
        danger: [0xf8, 0x71, 0x71],
    };

    const OBSIDIAN: Self = Self {
        bg: [0x0c, 0x0c, 0x0c],
        bg_elevated: [0x12, 0x12, 0x12],
        surface: [0x18, 0x18, 0x18],
        surface_hover: [0x22, 0x22, 0x22],
        border: [0x26, 0x26, 0x26],
        border_strong: [0x3e, 0x3e, 0x3e],
        fg: [0xf2, 0xf2, 0xf2],
        fg_muted: [0xa3, 0xa3, 0xa3],
        fg_subtle: [0x6e, 0x6e, 0x6e],
        accent: [0xf5, 0xf5, 0xf5],
        ok: [0x7f, 0xa6, 0x8a],
        warn: [0xbf, 0xa0, 0x6c],
        danger: [0xbf, 0x75, 0x75],
    };

    const PAPER: Self = Self {
        bg: [0xf7, 0xf6, 0xf3],
        bg_elevated: [0xfd, 0xfd, 0xfc],
        surface: [0xef, 0xed, 0xe8],
        surface_hover: [0xe5, 0xe2, 0xdb],
        border: [0xde, 0xdb, 0xd4],
        border_strong: [0xb5, 0xb0, 0xa6],
        fg: [0x14, 0x14, 0x13],
        fg_muted: [0x52, 0x50, 0x4c],
        fg_subtle: [0x82, 0x7f, 0x78],
        accent: [0x14, 0x14, 0x13],
        ok: [0x3f, 0x6b, 0x4b],
        warn: [0x8f, 0x6c, 0x2e],
        danger: [0x94, 0x3d, 0x3d],
    };

    const ZINC: Self = Self {
        bg: [0x18, 0x18, 0x1b],
        bg_elevated: [0x1f, 0x1f, 0x23],
        surface: [0x27, 0x27, 0x2c],
        surface_hover: [0x31, 0x31, 0x38],
        border: [0x32, 0x32, 0x3a],
        border_strong: [0x4d, 0x4d, 0x59],
        fg: [0xf4, 0xf4, 0xf6],
        fg_muted: [0xa1, 0xa1, 0xaa],
        fg_subtle: [0x71, 0x71, 0x7a],
        accent: [0xf4, 0xf4, 0xf6],
        ok: [0x7e, 0xa6, 0x8d],
        warn: [0xc2, 0xa4, 0x6e],
        danger: [0xc2, 0x78, 0x7c],
    };

    const CHALK: Self = Self {
        bg: [0xe6, 0xe6, 0xe4],
        bg_elevated: [0xf0, 0xf0, 0xee],
        surface: [0xdc, 0xdc, 0xd9],
        surface_hover: [0xd0, 0xd0, 0xcc],
        border: [0xc4, 0xc4, 0xc0],
        border_strong: [0x92, 0x92, 0x8d],
        fg: [0x17, 0x17, 0x17],
        fg_muted: [0x4a, 0x4a, 0x48],
        fg_subtle: [0x72, 0x72, 0x6f],
        accent: [0x1a, 0x1a, 0x1a],
        ok: [0x38, 0x61, 0x44],
        warn: [0x87, 0x64, 0x28],
        danger: [0x8c, 0x38, 0x38],
    };

    const INK: Self = Self {
        bg: [0x00, 0x00, 0x00],
        bg_elevated: [0x08, 0x08, 0x08],
        surface: [0x11, 0x11, 0x11],
        surface_hover: [0x1d, 0x1d, 0x1d],
        border: [0x2c, 0x2c, 0x2c],
        border_strong: [0x68, 0x68, 0x68],
        fg: [0xff, 0xff, 0xff],
        fg_muted: [0xc2, 0xc2, 0xc2],
        fg_subtle: [0x80, 0x80, 0x80],
        accent: [0xff, 0xff, 0xff],
        ok: [0xff, 0xff, 0xff],
        warn: [0xb8, 0xb8, 0xb8],
        danger: [0xff, 0xff, 0xff],
    };

    fn from_preset(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "allan" => Some(Self::ALLAN),
            "ember" => Some(Self::EMBER),
            "obsidian" => Some(Self::OBSIDIAN),
            "paper" => Some(Self::PAPER),
            "zinc" => Some(Self::ZINC),
            "chalk" => Some(Self::CHALK),
            "ink" => Some(Self::INK),
            _ => None,
        }
    }

    fn parse(spec: &str) -> Self {
        let mut p = Self::ALLAN;
        for part in spec.split(';').map(str::trim).filter(|s| !s.is_empty()) {
            if let Some((key, val)) = part.split_once('=') {
                if key.eq_ignore_ascii_case("preset") {
                    if let Some(preset) = Self::from_preset(val) {
                        p = preset;
                    }
                    continue;
                }
                let Some(rgb) = parse_hex_rgb(val) else { continue };
                match key.trim().to_ascii_lowercase().as_str() {
                    "bg" => p.bg = rgb,
                    "bg-elevated" => p.bg_elevated = rgb,
                    "surface" => p.surface = rgb,
                    "surface-hover" => p.surface_hover = rgb,
                    "border" => p.border = rgb,
                    "border-strong" => p.border_strong = rgb,
                    "fg" => p.fg = rgb,
                    "fg-muted" => p.fg_muted = rgb,
                    "fg-subtle" => p.fg_subtle = rgb,
                    "accent" => p.accent = rgb,
                    "ok" => p.ok = rgb,
                    "warn" => p.warn = rgb,
                    "danger" => p.danger = rgb,
                    _ => {}
                }
            } else if let Some(preset) = Self::from_preset(part) {
                p = preset;
            }
        }
        p
    }

    /// Allan sky-blue secondary highlight harmonized for the active preset.
    fn secondary(&self) -> [u8; 3] {
        if self.accent == Self::ALLAN.accent {
            [0x5f, 0xd0, 0xf5]
        } else {
            blend(self.accent, [0x5f, 0xd0, 0xf5], 0.45)
        }
    }

    fn secondary_container(&self) -> [u8; 3] {
        blend(self.surface, self.secondary(), 0.22)
    }

    fn primary_container(&self) -> [u8; 3] {
        blend(self.surface, self.accent, 0.24)
    }

    fn ok_container(&self) -> [u8; 3] {
        blend(self.bg_elevated, self.ok, 0.17)
    }

    fn warn_container(&self) -> [u8; 3] {
        blend(self.bg_elevated, self.warn, 0.17)
    }

    fn selected_band(&self) -> [u8; 3] {
        blend(self.surface, self.secondary(), 0.18)
    }

    fn text(&self) -> [u8; 3] {
        blend(self.fg, self.fg_muted, 0.10)
    }
}

fn palette() -> &'static OverlayPalette {
    static PALETTE: OnceLock<OverlayPalette> = OnceLock::new();
    PALETTE.get_or_init(|| {
        std::env::var("LARP_OVERLAY_THEME")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .map(|s| OverlayPalette::parse(&s))
            .unwrap_or(OverlayPalette::ALLAN)
    })
}

pub(crate) fn accent_rgb() -> [u8; 3] {
    palette().accent
}

pub(crate) fn ok_rgb() -> [u8; 3] {
    palette().ok
}

pub(crate) fn free_rgb() -> [u8; 3] {
    palette().border_strong
}

pub(crate) fn other_rgb() -> [u8; 3] {
    palette().fg_subtle
}

pub(crate) fn unnamed_rgb() -> [u8; 3] {
    palette().surface_hover
}

fn tone(t: Tone) -> [u8; 3] {
    let p = palette();
    match t {
        Tone::Heading => p.fg,
        Tone::Text => p.text(),
        Tone::Dim => p.fg_muted,
        Tone::Value => p.accent,
        Tone::Fixed => p.warn,
        Tone::Now => p.ok,
        Tone::Later => p.warn,
        Tone::Rgb(colour) => colour,
    }
}

fn row_height(band: &Band, look: &Look) -> u32 {
    match band {
        Band::Title => TITLE_H,
        Band::Footer => FOOTER_H,
        Band::Rule => RULE_H,
        Band::Bars(_) | Band::Head => 2 * look.row,
        Band::Meter { thick, .. } => {
            let t = if *thick >= 4 { u32::from(*thick).max(6) } else { u32::from(*thick).max(3) };
            t + 4
        }
        Band::Plain | Band::Selected => look.row,
    }
}

/// Where the first row starts before scaling: a title row against the
/// border, any other a margin below it.
fn top(panel: &Panel, look: &Look) -> u32 {
    if panel.rows.first().is_some_and(|r| r.band == Band::Title) { 1 } else { look.margin }
}

/// The panel's size in pixels before scaling.
fn size(panel: &Panel, look: &Look) -> (u32, u32) {
    let width = 2 * look.margin + u32::from(panel.columns) * CELL_W;
    let bottom = if panel.rows.last().is_some_and(|r| r.band == Band::Footer) { 1 } else { look.margin };
    let height = top(panel, look) + bottom + panel.rows.iter().map(|r| row_height(&r.band, look)).sum::<u32>();
    (width, height)
}

/// The largest whole scale at which the menu's panel fits the output, from
/// one for each 1080 rows of it; 0 if it does not fit at 1.
fn scale(panel: &Panel, width: u32, height: u32) -> u32 {
    let (w, h) = size(panel, &Look::menu(1));
    let mut s = (height / 1080).max(1);
    while s > 0 && (w * s > width || h * s > height) {
        s -= 1;
    }
    s
}

/// A panel drawn: `width` x `height` pixels, RGB, rows top to bottom.
pub(crate) struct Picture {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) pixels: Vec<[u8; 3]>,
}

/// Alpha-blends `colour` over `pixels[idx]` with coverage `alpha` in `0.0..=1.0`.
#[inline]
fn blend_px(pixels: &mut [[u8; 3]], idx: usize, colour: [u8; 3], alpha: f32) {
    if alpha <= 0.0 {
        return;
    }
    if alpha >= 1.0 {
        pixels[idx] = colour;
        return;
    }
    let under = pixels[idx];
    pixels[idx] = [
        (f32::from(under[0]) + (f32::from(colour[0]) - f32::from(under[0])) * alpha).round().clamp(0.0, 255.0) as u8,
        (f32::from(under[1]) + (f32::from(colour[1]) - f32::from(under[1])) * alpha).round().clamp(0.0, 255.0) as u8,
        (f32::from(under[2]) + (f32::from(colour[2]) - f32::from(under[2])) * alpha).round().clamp(0.0, 255.0) as u8,
    ];
}

/// Signed distance to an axis-aligned rounded rectangle centered at `(cx, cy)`
/// with half-extents `(hx, hy)` and corner radius `r`.
#[inline]
fn rounded_rect_sdf(px: f32, py: f32, cx: f32, cy: f32, hx: f32, hy: f32, r: f32) -> f32 {
    let qx = (px - cx).abs() - (hx - r).max(0.0);
    let qy = (py - cy).abs() - (hy - r).max(0.0);
    let outside = qx.max(0.0).hypot(qy.max(0.0));
    let inside = qx.max(qy).min(0.0);
    outside + inside - r
}

/// Anti-aliased filled rounded rectangle for M3 pills, selection bands, and meters.
#[allow(clippy::too_many_arguments)]
fn fill_rounded_rect(
    pixels: &mut [[u8; 3]],
    width: u32,
    height: u32,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    radius: f32,
    colour: [u8; 3],
) {
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let r = radius.min((x1 - x0) * 0.5).min((y1 - y0) * 0.5).max(0.0);
    let cx = (x0 + x1) * 0.5;
    let cy = (y0 + y1) * 0.5;
    let hx = (x1 - x0) * 0.5;
    let hy = (y1 - y0) * 0.5;
    let ix0 = (x0.floor() as i32).clamp(0, width as i32) as u32;
    let ix1 = (x1.ceil() as i32).clamp(0, width as i32) as u32;
    let iy0 = (y0.floor() as i32).clamp(0, height as i32) as u32;
    let iy1 = (y1.ceil() as i32).clamp(0, height as i32) as u32;
    for y in iy0..iy1 {
        let py = y as f32 + 0.5;
        let row = (y * width) as usize;
        for x in ix0..ix1 {
            let px = x as f32 + 0.5;
            let d = rounded_rect_sdf(px, py, cx, cy, hx, hy, r);
            if d < 0.5 {
                let cov = (0.5 - d).clamp(0.0, 1.0);
                blend_px(pixels, row + x as usize, colour, cov);
            }
        }
    }
}

/// Anti-aliased 1px-ish rounded outline ring around a rounded rectangle.
#[allow(clippy::too_many_arguments)]
fn stroke_rounded_rect(
    pixels: &mut [[u8; 3]],
    width: u32,
    height: u32,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    radius: f32,
    thickness: f32,
    colour: [u8; 3],
) {
    if x1 <= x0 || y1 <= y0 || thickness <= 0.0 {
        return;
    }
    let r = radius.min((x1 - x0) * 0.5).min((y1 - y0) * 0.5).max(0.0);
    let cx = (x0 + x1) * 0.5;
    let cy = (y0 + y1) * 0.5;
    let hx = (x1 - x0) * 0.5;
    let hy = (y1 - y0) * 0.5;
    let ix0 = (x0.floor() as i32).clamp(0, width as i32) as u32;
    let ix1 = (x1.ceil() as i32).clamp(0, width as i32) as u32;
    let iy0 = (y0.floor() as i32).clamp(0, height as i32) as u32;
    let iy1 = (y1.ceil() as i32).clamp(0, height as i32) as u32;
    for y in iy0..iy1 {
        let py = y as f32 + 0.5;
        let row = (y * width) as usize;
        for x in ix0..ix1 {
            let px = x as f32 + 0.5;
            let d = rounded_rect_sdf(px, py, cx, cy, hx, hy, r);
            if d < 0.5 && d > -(thickness + 0.5) {
                let outer = (0.5 - d).clamp(0.0, 1.0);
                let inner = (d + thickness + 0.5).clamp(0.0, 1.0);
                blend_px(pixels, row + x as usize, colour, outer.min(inner));
            }
        }
    }
}

/// Identifies compact status badges in the right column of the F10 settings menu.
fn is_status_chip(column: u16, text: &str, span_tone: Tone) -> bool {
    column >= 55
        && !text.is_empty()
        && text.len() <= 14
        && matches!(span_tone, Tone::Now | Tone::Later | Tone::Fixed)
}

/// Draws `panel` with Material Design 3 dark tonal surfaces, anti-aliased SDF
/// rounded pills/meters, and embedded TrueType fonts (`Plus Jakarta Sans` +
/// `JetBrains Mono`) with automatic 5x9 bitmap fallback.
fn raster(panel: &Panel, look: Look) -> Picture {
    use font::Face;

    let p = palette();
    let (w, h) = size(panel, &look);
    let px = |v: u32| look.px(v);
    let (width, height) = (px(w).max(1), px(h).max(1));
    let one = px(1).max(1);
    let scale_f = look.scale;
    let mut pixels = vec![p.bg; (width * height) as usize];
    let fill = |pixels: &mut [[u8; 3]], x0: u32, y0: u32, x1: u32, y1: u32, colour: [u8; 3]| {
        let (x0, x1) = (x0.min(width), x1.min(width));
        for y in y0..y1.min(height) {
            let row = (y * width) as usize;
            if x0 < x1 {
                pixels[row + x0 as usize..row + x1 as usize].fill(colour);
            }
        }
    };
    if look.border {
        fill(&mut pixels, 0, 0, width, one, p.border_strong);
        fill(&mut pixels, 0, height - one, width, height, p.border_strong);
        fill(&mut pixels, 0, 0, one, height, p.border_strong);
        fill(&mut pixels, width - one, 0, width, height, p.border_strong);
    }

    struct DrawSpan<'a> {
        band_kind: u8, // 0 Plain, 1 Title, 2 Footer, 3 Selected, 4 Head
        index_in_row: usize,
        column: u16,
        row_y0: u32,
        row_y1: u32,
        row_top_unscaled: u32,
        row_h_unscaled: u32,
        text: &'a str,
        span_tone: Tone,
    }

    let mut y = top(panel, &look);
    let mut texts: Vec<DrawSpan<'_>> = Vec::new();
    for row in &panel.rows {
        let rh = row_height(&row.band, &look);
        let (y0, y1) = (px(y), px(y + rh));
        match &row.band {
            Band::Title => {
                fill(&mut pixels, one, y0, width - one, y1, p.bg_elevated);
                fill(&mut pixels, one, y1.saturating_sub(one), width - one, y1, p.border);
            }
            Band::Footer => {
                fill(&mut pixels, one, y0, width - one, y1, p.bg_elevated);
                fill(&mut pixels, one, y0, width - one, (y0 + one).min(y1), p.border);
            }
            Band::Selected => {
                // M3 Rounded Active List Item Pill + Allan coral leading indicator.
                let pad_x = (look.margin as f32 * 0.45 * scale_f).max(one as f32 + 2.0);
                let pad_y = (1.5 * scale_f).max(1.0);
                let rx0 = pad_x;
                let rx1 = (width as f32 - pad_x).max(rx0 + 4.0);
                let ry0 = y0 as f32 + pad_y;
                let ry1 = (y1 as f32 - pad_y).max(ry0 + 4.0);
                let radius = (8.0 * scale_f).min((ry1 - ry0) * 0.48);
                fill_rounded_rect(&mut pixels, width, height, rx0, ry0, rx1, ry1, radius, p.selected_band());
                stroke_rounded_rect(
                    &mut pixels,
                    width,
                    height,
                    rx0,
                    ry0,
                    rx1,
                    ry1,
                    radius,
                    one as f32,
                    blend(p.border_strong, p.secondary(), 0.35),
                );
                // Leading Allan coral active bar pill inside the left edge.
                let ind_w = (3.5 * scale_f).max(2.0);
                let ind_pad = (4.5 * scale_f).max(2.0);
                fill_rounded_rect(
                    &mut pixels,
                    width,
                    height,
                    rx0 + (4.0 * scale_f).max(2.0),
                    ry0 + ind_pad,
                    rx0 + (4.0 * scale_f).max(2.0) + ind_w,
                    (ry1 - ind_pad).max(ry0 + ind_pad + 2.0),
                    ind_w * 0.5,
                    p.accent,
                );
            }
            Band::Rule => {
                let line = px(y + rh / 2);
                fill(&mut pixels, px(look.margin), line, width - px(look.margin), line + one, p.border);
            }
            Band::Bars(bars) => {
                // Subtle M3 container well + mid guide line + rounded-top frametime bars.
                let (left_u, right_u) = (look.margin, w - look.margin);
                let well_x0 = px(left_u) as f32;
                let well_x1 = px(right_u) as f32;
                let well_y0 = (y0 + one) as f32;
                let well_y1 = y1.saturating_sub(one) as f32;
                fill_rounded_rect(
                    &mut pixels,
                    width,
                    height,
                    well_x0,
                    well_y0,
                    well_x1,
                    well_y1,
                    (6.0 * scale_f).max(2.0),
                    p.bg_elevated,
                );
                // Faint horizontal mid-line cue.
                let mid_y = ((well_y0 + well_y1) * 0.5).round() as u32;
                fill(
                    &mut pixels,
                    px(left_u) + px(4),
                    mid_y,
                    px(right_u).saturating_sub(px(4)),
                    mid_y + one,
                    blend(p.bg_elevated, p.border, 0.55),
                );
                let inner_l = left_u + 3;
                let inner_r = right_u.saturating_sub(3);
                let base_y = well_y1 - (3.0 * scale_f).max(1.0);
                let max_h = (base_y - (well_y0 + (3.0 * scale_f).max(1.0))).max(2.0);
                let shown = bars.len().min((inner_r.saturating_sub(inner_l) / 3) as usize);
                let mut x = inner_r.saturating_sub(shown as u32 * 3);
                for &(tall, tone_of) in &bars[bars.len() - shown..] {
                    let bar_h = (f32::from(tall) / 255.0 * max_h).max(if tall > 0 { 1.5 * scale_f } else { 0.0 });
                    if bar_h > 0.0 {
                        let bx0 = px(x) as f32;
                        let bx1 = (px(x + 2) as f32).max(bx0 + 1.0);
                        let by0 = (base_y - bar_h).max(well_y0 + 1.0);
                        fill_rounded_rect(
                            &mut pixels,
                            width,
                            height,
                            bx0,
                            by0,
                            bx1,
                            base_y,
                            (1.2 * scale_f).min((bx1 - bx0) * 0.5),
                            tone(tone_of),
                        );
                    }
                    x += 3;
                }
                y += rh;
                continue;
            }
            Band::Meter { parts, mark, thick } => {
                // Authentic M3 Linear Progress Indicator (rounded pill track + rounded fill).
                let left = px(look.margin) as f32;
                let right = px(w - look.margin) as f32;
                let base_thick = if *thick >= 4 { f32::from((*thick).max(6)) } else { f32::from((*thick).max(3)) };
                let track_h = (base_thick * scale_f).max(3.0);
                let top_y = (y0 as f32 + y1 as f32 - track_h) * 0.5;
                let bot_y = top_y + track_h;
                let r = track_h * 0.5;
                fill_rounded_rect(&mut pixels, width, height, left, top_y, right, bot_y, r, p.surface_hover);
                let span_w = (right - left).max(1.0);
                let along = |at: u64| left + (at as f32 / f32::from(u16::MAX)) * span_w;
                let mut at = 0u64;
                for &(len, colour) in parts {
                    if len == 0 {
                        continue;
                    }
                    let next = (at + u64::from(len)).min(u64::from(u16::MAX));
                    let sx0 = along(at);
                    let sx1 = along(next).max(sx0 + 1.5);
                    fill_rounded_rect(&mut pixels, width, height, sx0, top_y, sx1, bot_y, r, colour);
                    at = next;
                }
                if let Some(mark) = mark {
                    let mx = along(u64::from(*mark)).min(right - (2.0 * scale_f).max(1.0));
                    let mw = (2.0 * scale_f).max(1.0);
                    fill_rounded_rect(
                        &mut pixels,
                        width,
                        height,
                        mx,
                        top_y - (2.0 * scale_f).max(1.0),
                        mx + mw,
                        bot_y + (2.0 * scale_f).max(1.0),
                        mw * 0.5,
                        p.fg,
                    );
                }
                y += rh;
                continue;
            }
            Band::Plain | Band::Head => {}
        }
        let band_kind = match row.band {
            Band::Title => 1,
            Band::Footer => 2,
            Band::Selected => 3,
            Band::Head => 4,
            _ => 0,
        };
        for (n, span) in row.spans.iter().enumerate() {
            texts.push(DrawSpan {
                band_kind,
                index_in_row: n,
                column: span.column,
                row_y0: y0,
                row_y1: y1,
                row_top_unscaled: y,
                row_h_unscaled: rh,
                text: span.text.as_str(),
                span_tone: span.tone,
            });
        }
        y += rh;
    }

    if look.border {
        // Refined 2px M3 Allan tonal accent hairline along the top edge.
        let stripe = px(2).max(1);
        let y_end = (one + stripe).min(height);
        let x_start = one;
        let x_end = width.saturating_sub(one);
        let span_w = x_end.saturating_sub(x_start).max(1);
        let mid_pink = [0xffu8, 0x70, 0xba];
        let right_sky = p.secondary();
        for x in x_start..x_end {
            let t = (x - x_start) as f32 / span_w as f32;
            let colour = if t < 0.45 {
                blend(p.accent, mid_pink, t / 0.45)
            } else {
                blend(mid_pink, right_sky, (t - 0.45) / 0.55)
            };
            for row_y in one..y_end {
                pixels[(row_y * width + x) as usize] = colour;
            }
        }
    }

    let tt_available = font::face_metrics(Face::Ui, (15.0 * scale_f).round().max(10.0) as u16).is_some();
    let right_limit = width.saturating_sub(px(look.margin)) as i32;

    if tt_available {
        let ui_px = (14.5 * scale_f).round().clamp(10.0, 64.0) as u16;
        let title_px = (15.5 * scale_f).round().clamp(11.0, 72.0) as u16;
        let mono_px = (13.5 * scale_f).round().clamp(10.0, 60.0) as u16;
        let chip_px = (11.5 * scale_f).round().clamp(9.0, 48.0) as u16;
        let head_px = (30.0 * scale_f).round().clamp(18.0, 128.0) as u16;

        for item in texts {
            if item.text.is_empty() {
                continue;
            }
            let base_x = px(look.margin + u32::from(item.column) * CELL_W) as i32;
            let row_mid = (item.row_y0 + item.row_y1) as f32 * 0.5;
            let colour = tone(item.span_tone);

            // 1) M3 Active Pill Tab in Title Bar (`[Picture]`, `[Allan]`, etc.)
            if item.band_kind == 1 && item.text.starts_with('[') && item.text.ends_with(']') && item.text.len() > 2 {
                let inner = &item.text[1..item.text.len() - 1];
                let (tw, m) = font::measure(Face::UiBold, ui_px, inner).unwrap_or((0, font::FaceMetrics { ascent: 12, descent: 3 }));
                let pad_x = (11.0 * scale_f).max(6.0);
                let pill_h = (24.0 * scale_f).min((item.row_y1 - item.row_y0) as f32 - 6.0).max(16.0);
                let px0 = base_x as f32 - (2.0 * scale_f);
                let px1 = px0 + tw as f32 + pad_x * 2.0;
                let py0 = row_mid - pill_h * 0.5;
                let py1 = py0 + pill_h;
                fill_rounded_rect(&mut pixels, width, height, px0, py0, px1, py1, pill_h * 0.5, p.secondary_container());
                stroke_rounded_rect(
                    &mut pixels,
                    width,
                    height,
                    px0,
                    py0,
                    px1,
                    py1,
                    pill_h * 0.5,
                    one as f32,
                    blend(p.secondary(), p.border_strong, 0.35),
                );
                let baseline = (row_mid + (m.ascent - m.descent) as f32 * 0.5).round() as i32;
                let _ = font::draw_text(
                    &mut pixels,
                    width,
                    height,
                    Face::UiBold,
                    ui_px,
                    (px0 + pad_x).round() as i32,
                    baseline,
                    right_limit,
                    inner,
                    p.fg,
                );
                continue;
            }

            // 2) M3 Choice Edit Pill (`< High >`)
            if item.band_kind == 3 && item.text.starts_with("< ") && item.text.ends_with(" >") && item.text.len() > 4 {
                let (tw, m) = font::measure(Face::Mono, mono_px, item.text).unwrap_or((0, font::FaceMetrics { ascent: 11, descent: 3 }));
                let pad_x = (8.0 * scale_f).max(4.0);
                let pill_h = (20.0 * scale_f).min((item.row_y1 - item.row_y0) as f32 - 4.0).max(14.0);
                let px0 = base_x as f32 - pad_x * 0.6;
                let px1 = (px0 + tw as f32 + pad_x * 1.6).min(right_limit as f32);
                let py0 = row_mid - pill_h * 0.5;
                let py1 = py0 + pill_h;
                fill_rounded_rect(&mut pixels, width, height, px0, py0, px1, py1, pill_h * 0.5, p.primary_container());
                stroke_rounded_rect(&mut pixels, width, height, px0, py0, px1, py1, pill_h * 0.5, one as f32, p.accent);
                let baseline = (row_mid + (m.ascent - m.descent) as f32 * 0.5).round() as i32;
                let _ = font::draw_text(
                    &mut pixels,
                    width,
                    height,
                    Face::Mono,
                    mono_px,
                    (px0 + pad_x * 0.8).round() as i32,
                    baseline,
                    px1.round() as i32,
                    item.text,
                    p.fg,
                );
                continue;
            }

            // 3) M3 Status Chip Pill (`LIVE`, `RESTART`, `LIVE (RESET)`, `now`, `next start`, `environment`)
            if matches!(item.band_kind, 0 | 3) && is_status_chip(item.column, item.text, item.span_tone) {
                let (tw, m) = font::measure(Face::Mono, chip_px, item.text).unwrap_or((0, font::FaceMetrics { ascent: 9, descent: 2 }));
                let pad_x = (7.0 * scale_f).max(4.0);
                let pill_h = (18.0 * scale_f).min((item.row_y1 - item.row_y0) as f32 - 5.0).max(13.0);
                let px0 = base_x as f32;
                let px1 = (px0 + tw as f32 + pad_x * 2.0).min(right_limit as f32);
                let py0 = row_mid - pill_h * 0.5;
                let py1 = py0 + pill_h;
                let bg = match item.span_tone {
                    Tone::Now => p.ok_container(),
                    Tone::Later | Tone::Fixed => p.warn_container(),
                    _ => p.surface,
                };
                fill_rounded_rect(&mut pixels, width, height, px0, py0, px1, py1, pill_h * 0.5, bg);
                let baseline = (row_mid + (m.ascent - m.descent) as f32 * 0.5).round() as i32;
                let _ = font::draw_text(
                    &mut pixels,
                    width,
                    height,
                    Face::Mono,
                    chip_px,
                    (px0 + pad_x).round() as i32,
                    baseline,
                    px1.round() as i32,
                    item.text,
                    colour,
                );
                continue;
            }

            // 4) Choose M3 font role + size for the span
            let right_flush = item.column > 0
                && usize::from(item.column) + item.text.chars().count() == usize::from(panel.columns);
            let (face, font_px, is_right_flush) = match item.band_kind {
                4 if item.index_in_row == 0 => (Face::Mono, head_px, false),
                4 => (Face::Mono, mono_px, right_flush),
                1 => {
                    let f = if matches!(item.span_tone, Tone::Heading | Tone::Value) {
                        Face::UiBold
                    } else {
                        Face::Ui
                    };
                    (f, title_px, false)
                }
                2 => (Face::Ui, (13.0 * scale_f).round().clamp(10.0, 56.0) as u16, false),
                3 => {
                    let f = match item.span_tone {
                        Tone::Heading => Face::UiBold,
                        Tone::Value | Tone::Fixed | Tone::Now | Tone::Later => Face::Mono,
                        _ => Face::Ui,
                    };
                    let sz = if f == Face::Mono { mono_px } else { ui_px };
                    (f, sz, false)
                }
                _ => {
                    let f = if right_flush
                        || matches!(item.span_tone, Tone::Value | Tone::Fixed)
                        || (item.column >= 30 && matches!(item.span_tone, Tone::Now | Tone::Later))
                    {
                        Face::Mono
                    } else if item.span_tone == Tone::Heading {
                        Face::UiBold
                    } else {
                        Face::Ui
                    };
                    let sz = if f == Face::Mono { mono_px } else { ui_px };
                    (f, sz, right_flush)
                }
            };

            let (tw, m) = font::measure(face, font_px, item.text).unwrap_or((0, font::FaceMetrics { ascent: 12, descent: 3 }));
            let draw_x = if is_right_flush {
                (right_limit - tw).max(px(look.margin) as i32)
            } else if item.band_kind == 4 && item.index_in_row > 0 {
                // Keep F9 Head suffix neatly separated after the large FPS readout.
                base_x
            } else {
                base_x
            };
            let baseline = if item.band_kind == 4 && item.index_in_row > 0 {
                let head_m = font::face_metrics(Face::Mono, head_px).unwrap_or(m);
                (row_mid + (head_m.ascent - head_m.descent) as f32 * 0.5).round() as i32
            } else {
                (row_mid + (m.ascent - m.descent) as f32 * 0.5).round() as i32
            };
            let draw_colour = if item.band_kind == 1 && item.span_tone == Tone::Value && item.index_in_row == 0 {
                p.accent
            } else if item.band_kind == 3 && item.span_tone == Tone::Value {
                p.secondary()
            } else {
                colour
            };
            let _ = font::draw_text(
                &mut pixels,
                width,
                height,
                face,
                font_px,
                draw_x,
                baseline,
                right_limit,
                item.text,
                draw_colour,
            );
        }
    } else {
        // Fallback 5x9 Scale2x bitmap renderer (only when GDI TrueType is unavailable).
        for item in texts {
            let head = item.band_kind == 4;
            let first = item.row_top_unscaled + item.row_h_unscaled.saturating_sub(GLYPH_H * if head { 2 } else { 1 }) / 2;
            let (big, top_u) = match (head, item.index_in_row) {
                (true, 0) => (2, first),
                (true, _) => (1, first + 14),
                (false, _) => (1, first),
            };
            let colour = tone(item.span_tone);
            for (i, c) in item.text.chars().enumerate() {
                let column = u32::from(item.column) + i as u32 * big;
                if column + big > u32::from(panel.columns) {
                    break;
                }
                if c == ' ' {
                    continue;
                }
                let glyph = font::glyph(c);
                let left = look.margin + column * CELL_W + big;
                let k = look.scale * big as f32;
                let (x0, y0) = (px(left), px(top_u));
                let x1 = px(left + glyph[0].len() as u32 * big).min(width);
                let y1 = px(top_u + GLYPH_H * big).min(height);
                for py in y0..y1 {
                    let (v0, v1) = ((py - y0) as f32 / k, (py + 1 - y0) as f32 / k);
                    for px_x in x0..x1 {
                        let (u0, u1) = ((px_x - x0) as f32 / k, (px_x + 1 - x0) as f32 / k);
                        let mut cover = 0.0f32;
                        for gy in (v0 as usize)..glyph.len().min(v1.ceil() as usize) {
                            let tall = v1.min(gy as f32 + 1.0) - v0.max(gy as f32);
                            for gx in (u0 as usize)..glyph[gy].len().min(u1.ceil() as usize) {
                                if glyph[gy][gx] {
                                    cover += tall * (u1.min(gx as f32 + 1.0) - u0.max(gx as f32));
                                }
                            }
                        }
                        let cover = (cover / ((u1 - u0) * (v1 - v0))).clamp(0.0, 1.0);
                        if cover > 0.0 {
                            blend_px(&mut pixels, (py * width + px_x) as usize, colour, cover);
                        }
                    }
                }
            }
        }
    }

    Picture {
        width,
        height,
        pixels,
    }
}

/// How a back buffer's texel is laid out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Texel {
    Rgba8,
    Bgra8,
    Rgb10a2,
    /// Four half floats; the colours are made linear.
    Rgba16f,
}

impl Texel {
    pub(crate) fn bytes(self) -> usize {
        if self == Texel::Rgba16f { 8 } else { 4 }
    }
}

/// An f32 in [0, 1] as an IEEE half (normal values and zero only).
fn half(v: f32) -> u16 {
    if v <= 0.0 {
        return 0;
    }
    let bits = v.to_bits();
    let exp = ((bits >> 23) & 0xFF) as i32 - 127 + 15;
    if exp <= 0 {
        return 0;
    }
    ((exp as u16) << 10) | ((bits >> 13) & 0x3FF) as u16
}

/// Writes `picture` into `to`, rows `pitch` bytes apart, as `texel`s.
/// The colours are display values: stored as they are in the eight- and
/// ten-bit formats (which the title's frame fills with display values),
/// made linear for the float one.
///
/// # Safety
/// `to` must be writable for `pitch * picture.height` bytes, and `pitch`
/// at least `picture.width * texel.bytes()`.
pub(crate) unsafe fn encode(picture: &Picture, texel: Texel, to: *mut u8, pitch: usize) {
    let pq = (texel == Texel::Rgb10a2 && crate::hdr::hdr_active()).then(crate::hdr::paper_white);
    let mut pq_cache: std::collections::HashMap<[u8; 3], u32> = std::collections::HashMap::new();
    let linear = |v: u8| {
        let c = f32::from(v) / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    for y in 0..picture.height as usize {
        let row = &picture.pixels[y * picture.width as usize..(y + 1) * picture.width as usize];
        // SAFETY: inside the caller's rows.
        let out = unsafe { to.add(y * pitch) };
        for (x, &[r, g, b]) in row.iter().enumerate() {
            // SAFETY: as above; `x` is below the width.
            unsafe {
                match texel {
                    Texel::Rgba8 => out
                        .add(4 * x)
                        .cast::<[u8; 4]>()
                        .write_unaligned([r, g, b, 255]),
                    Texel::Bgra8 => out
                        .add(4 * x)
                        .cast::<[u8; 4]>()
                        .write_unaligned([b, g, r, 255]),
                    Texel::Rgb10a2 => {
                        let ten = |v: u8| u32::from(v) * 1023 / 255;
                        let v = match pq {
                            Some(white) => *pq_cache
                                .entry([r, g, b])
                                .or_insert_with(|| crate::hdr::pq_word([r, g, b], white)),
                            None => ten(r) | ten(g) << 10 | ten(b) << 20 | 3 << 30,
                        };
                        out.add(4 * x).cast::<u32>().write_unaligned(v);
                    }
                    Texel::Rgba16f => {
                        let v = [half(linear(r)), half(linear(g)), half(linear(b)), half(1.0)];
                        out.add(8 * x).cast::<[u16; 4]>().write_unaligned(v);
                    }
                }
            }
        }
    }
}

/// The panel to draw at `place`: its number, its picture and the look it
/// was drawn with (`look_of` gives it, or none if the panel does not fit),
/// unless it is the one numbered `drawn`. Drawn outside the place's lock,
/// which [`show`] takes.
fn picture(place: Place, drawn: u64, look_of: impl FnOnce(&Panel) -> Option<Look>) -> Option<(u64, Picture, Look)> {
    let (number, panel) = {
        let panel = SLOTS[place as usize].panel.lock().unwrap_or_else(|e| e.into_inner());
        let (number, panel) = panel.as_ref()?;
        if *number == drawn {
            return None;
        }
        (*number, panel.clone())
    };
    let look = look_of(&panel)?;
    Some((number, raster(&panel, look), look))
}

pub(crate) use copy::record;
use copy::{CornerOutput, Prepared, prepare_corner};

/// The copy of the drawn panel into the back buffer (D3D12).
mod copy {
    use std::sync::Mutex;

    use windows::Win32::Graphics::Direct3D12::*;
    use windows::Win32::Graphics::Dxgi::Common::*;

    use super::{Look, PLACES, Panel, Picture, Place, SLOTS, Texel, encode, perf, picture, raster, scale, size};

    /// A place's drawn panel: an upload buffer laid out as a texture of the
    /// back buffer's format, for one output, and the number of the panel in
    /// it. A changed panel is drawn into a new buffer; the one before lives
    /// on with the lists that copy from it.
    struct Drawn {
        output: (u32, u32, i32),
        panel: Option<Prepared>,
        number: u64,
    }

    pub(super) type CornerOutput = (u32, u32, DXGI_FORMAT);

    #[derive(Clone)]
    pub(super) struct Prepared {
        buffer: ID3D12Resource,
        footprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT,
        inset: u32,
    }

    /// Between the corner's panel and the output's edges, before scaling.
    const CORNER_INSET: u32 = 16;

    /// The scale the corner's panel is drawn at: the monitor's scale for
    /// text (its DPI over 96) times how much the picture is stretched into
    /// the window, so that the panel is as large on the screen as the
    /// system's setting asks of text. At 96 DPI it is 3/4: the font's lines
    /// are 18 pixels, a little above the system's own text. In eighths, so
    /// that the panel's edges fall the same from one drawing to the next.
    fn corner_scale(back_height: u32) -> f32 {
        const AT_96_DPI: f32 = 0.75;
        let (dpi, client_height) = crate::host::shown_dpi().unwrap_or((96, back_height));
        let stretch = if client_height > 0 { back_height as f32 / client_height as f32 } else { 1.0 };
        ((dpi as f32 / 96.0 * AT_96_DPI * stretch * 8.0).round() / 8.0).clamp(0.5, 4.0)
    }

    static DRAWN: [Mutex<Option<Drawn>>; 3] = [const { Mutex::new(None) }; 3];

    fn texel(format: DXGI_FORMAT) -> Option<Texel> {
        Some(match format {
            DXGI_FORMAT_R8G8B8A8_UNORM => Texel::Rgba8,
            DXGI_FORMAT_B8G8R8A8_UNORM => Texel::Bgra8,
            DXGI_FORMAT_R10G10B10A2_UNORM => Texel::Rgb10a2,
            DXGI_FORMAT_R16G16B16A16_FLOAT => Texel::Rgba16f,
            _ => return None,
        })
    }

    fn corner_look(panel: &Panel, width: u32, height: u32) -> Option<Look> {
        let look = Look::corner(corner_scale(height));
        let (w, h) = size(panel, &look);
        (look.px(w + 2 * CORNER_INSET) <= width && look.px(h + 2 * CORNER_INSET) <= height).then_some(look)
    }

    fn prepare(
        host: &crate::host::Host,
        picture: &Picture,
        format: DXGI_FORMAT,
        texel: Texel,
        inset: u32,
    ) -> Option<Prepared> {
        let pitch = (u64::from(picture.width) * texel.bytes() as u64)
            .next_multiple_of(u64::from(D3D12_TEXTURE_DATA_PITCH_ALIGNMENT));
        let (buffer, data) = host.upload_buffer(crate::hostmem::Pool::Upload, pitch * u64::from(picture.height))?;
        let footprint = D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
            Offset: 0,
            Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                Format: format,
                Width: picture.width,
                Height: picture.height,
                Depth: 1,
                RowPitch: pitch as u32,
            },
        };
        // SAFETY: the new mapped buffer holds pitch bytes for each row.
        unsafe { encode(picture, texel, data, pitch as usize) };
        Some(Prepared { buffer, footprint, inset })
    }

    pub(super) fn prepare_corner(panel: &Panel, (width, height, format): CornerOutput) -> Option<Prepared> {
        let host = crate::host::host()?;
        let look = corner_look(panel, width, height)?;
        let picture = raster(panel, look);
        prepare(host, &picture, format, texel(format)?, look.px(CORNER_INSET))
    }

    /// Records into `list` the copies of the panels shown into `back` (in
    /// the copy-destination state, `width` x `height` of `format`), drawing
    /// a panel first if it changed. Returns the buffers copied from, which
    /// the caller keeps until the list has run; `None` if nothing was
    /// recorded.
    pub(crate) fn record(
        host: &crate::host::Host,
        list: &ID3D12GraphicsCommandList,
        back: &ID3D12Resource,
        format: DXGI_FORMAT,
        width: u32,
        height: u32,
    ) -> Option<Vec<ID3D12Resource>> {
        let texel = texel(format)?;
        let buffers: Vec<ID3D12Resource> = PLACES
            .iter()
            .filter(|&&place| SLOTS[place as usize].shown.load(std::sync::atomic::Ordering::Acquire))
            .filter_map(|&place| record_one(host, list, back, format, texel, width, height, place))
            .collect();
        (!buffers.is_empty()).then_some(buffers)
    }

    /// [`record`] for the panel at `place`.
    #[allow(clippy::too_many_arguments)]
    fn record_one(
        host: &crate::host::Host,
        list: &ID3D12GraphicsCommandList,
        back: &ID3D12Resource,
        format: DXGI_FORMAT,
        texel: Texel,
        width: u32,
        height: u32,
        place: Place,
    ) -> Option<ID3D12Resource> {
        if place == Place::Corner && perf::off_present() {
            let ready = perf::drawn((width, height, format))?;
            return record_prepared(list, back, width, height, place, &ready);
        }
        let mut drawn = DRAWN[place as usize].lock().unwrap_or_else(|e| e.into_inner());
        let output = (width, height, format.0);
        if drawn.as_ref().is_some_and(|d| d.output != output) {
            *drawn = None;
        }
        let d = drawn.get_or_insert_with(|| Drawn { output, panel: None, number: 0 });
        let look_of = |panel: &Panel| match place {
            Place::Middle => {
                let s = scale(panel, width, height);
                (s > 0).then(|| Look::menu(s))
            }
            Place::Corner | Place::Top => corner_look(panel, width, height),
        };
        if let Some((number, picture, look)) = picture(place, d.number, look_of) {
            let inset = if place == Place::Middle { 0 } else { look.px(CORNER_INSET) };
            d.panel = Some(prepare(host, &picture, format, texel, inset)?);
            d.number = number;
        }
        record_prepared(list, back, width, height, place, d.panel.as_ref()?)
    }

    fn record_prepared(
        list: &ID3D12GraphicsCommandList,
        back: &ID3D12Resource,
        width: u32,
        height: u32,
        place: Place,
        panel: &Prepared,
    ) -> Option<ID3D12Resource> {
        let Prepared { buffer, footprint, inset } = panel;
        let inset = *inset;
        let f = footprint.Footprint;
        if f.Width + inset > width || f.Height + inset > height {
            return None;
        }
        let (x, y) = match place {
            Place::Middle => ((width - f.Width) / 2, (height - f.Height) / 2),
            Place::Corner => (inset, inset),
            Place::Top => ((width - f.Width) / 2, inset),
        };
        let from = D3D12_TEXTURE_COPY_LOCATION {
            // SAFETY: a borrowed pointer the location never releases.
            pResource: unsafe { std::mem::transmute_copy(buffer) },
            Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: *footprint },
        };
        let to = D3D12_TEXTURE_COPY_LOCATION {
            // SAFETY: as above.
            pResource: unsafe { std::mem::transmute_copy(back) },
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
        };
        // SAFETY: an open list; the back buffer is a copy destination and
        // holds the footprint at (x, y); the caller keeps the buffer until
        // the list has run.
        unsafe { list.CopyTextureRegion(&to, x, y, 0, &from, None) };
        Some(buffer.clone())
    }
}

#[cfg(test)]
mod theme_tests {
    use super::OverlayPalette;

    #[test]
    fn overlay_palette_parses_presets_and_token_overrides() {
        assert_eq!(OverlayPalette::parse("allan"), OverlayPalette::ALLAN);
        assert_eq!(OverlayPalette::parse("ember"), OverlayPalette::EMBER);
        assert_eq!(OverlayPalette::parse("paper"), OverlayPalette::PAPER);
        assert_eq!(OverlayPalette::parse("ink"), OverlayPalette::INK);
        assert_eq!(OverlayPalette::parse("unknown"), OverlayPalette::ALLAN);

        let custom = OverlayPalette::parse("obsidian;accent=#ff5500;bg=#101010;ok=#00ff88");
        assert_eq!(custom.bg, [0x10, 0x10, 0x10]);
        assert_eq!(custom.accent, [0xff, 0x55, 0x00]);
        assert_eq!(custom.ok, [0x00, 0xff, 0x88]);
        assert_eq!(custom.fg, OverlayPalette::OBSIDIAN.fg);
    }

    #[test]
    fn m3_f10_menu_fits_1920x816_ultrawide_and_rasterizes_cleanly() {
        use super::{Band, Look, Panel, Row, Span, Tone, raster, scale};
        let mut rows = vec![
            Row {
                band: Band::Title,
                spans: vec![
                    Span { column: 1, text: "Allan".into(), tone: Tone::Value },
                    Span { column: 7, text: "Settings".into(), tone: Tone::Heading },
                    Span { column: 36, text: "[Picture]".into(), tone: Tone::Value },
                    Span { column: 46, text: " Allan ".into(), tone: Tone::Dim },
                ],
            },
            Row { band: Band::Plain, spans: vec![Span { column: 1, text: "Subtitle".into(), tone: Tone::Dim }] },
            Row { band: Band::Rule, spans: Vec::new() },
        ];
        for i in 0..14 {
            rows.push(Row {
                band: if i == 0 { Band::Selected } else { Band::Plain },
                spans: vec![
                    Span { column: 2, text: "Upscaler".into(), tone: if i == 0 { Tone::Heading } else { Tone::Text } },
                    Span { column: 36, text: if i == 0 { "< DLSS >".into() } else { "Auto".into() }, tone: Tone::Value },
                    Span { column: 63, text: "LIVE".into(), tone: Tone::Now },
                ],
            });
        }
        rows.extend([
            Row { band: Band::Rule, spans: Vec::new() },
            Row { band: Band::Plain, spans: vec![Span { column: 1, text: "About line 1".into(), tone: Tone::Text }] },
            Row { band: Band::Plain, spans: vec![Span { column: 1, text: "About line 2".into(), tone: Tone::Text }] },
            Row { band: Band::Plain, spans: vec![Span { column: 1, text: "Effect 1".into(), tone: Tone::Now }] },
            Row { band: Band::Plain, spans: vec![Span { column: 1, text: "Effect 2".into(), tone: Tone::Now }] },
            Row { band: Band::Plain, spans: vec![Span { column: 1, text: "Note".into(), tone: Tone::Later }] },
            Row { band: Band::Rule, spans: Vec::new() },
            Row { band: Band::Footer, spans: vec![Span { column: 1, text: "Up/Down Move   Enter Edit".into(), tone: Tone::Dim }] },
        ]);
        let panel = Panel { columns: 80, rows };
        assert_eq!(scale(&panel, 1920, 816), 1, "F10 menu must fit 1920x816 ultrawide at scale 1");
        assert_eq!(scale(&panel, 3840, 2160), 2, "F10 menu must scale cleanly to 2x at 4K");
        let pic = raster(&panel, Look::menu(1));
        assert!(pic.width <= 1920 && pic.height <= 816, "got {}x{}", pic.width, pic.height);
    }
}
