//! Overlay font rasterizer: embedded Material Design 3 TrueType fonts
//! (`Plus Jakarta Sans` Medium/Bold for crisp UI typography + `JetBrains Mono`
//! Medium for tabular telemetry/values), rasterized via Windows GDI
//! `GetGlyphOutlineW(GGO_GRAY8_BITMAP)` (65-level anti-aliasing) with an
//! in-memory glyph cache and automatic 5x9 bitmap fallback if GDI is unavailable.

/// Embedded OFL Material Design 3 typefaces (registered in-process via
/// `AddFontMemResourceEx`, zero disk dependency).
const FONT_SANS_MEDIUM: &[u8] = include_bytes!("fonts/PlusJakartaSans-Medium.ttf");
const FONT_SANS_BOLD: &[u8] = include_bytes!("fonts/PlusJakartaSans-Bold.ttf");
const FONT_MONO_MEDIUM: &[u8] = include_bytes!("fonts/JetBrainsMono-Medium.ttf");

/// Typography roles matching Material Design 3 overlay hierarchy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Face {
    /// Clean geometric sans (Plus Jakarta Sans Medium) for option labels and body copy.
    Ui,
    /// Emphasized sans (Plus Jakarta Sans Bold) for titles, active tabs, and selected labels.
    UiBold,
    /// Tabular monospace (JetBrains Mono Medium) for values, FPS counters, and keycaps.
    Mono,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct FaceMetrics {
    pub(crate) ascent: i32,
    pub(crate) descent: i32,
}

#[derive(Debug, Clone)]
struct RasterGlyph {
    width: u32,
    height: u32,
    origin_x: i32,
    origin_y: i32,
    advance_x: i32,
    /// Coverage alpha in 0..=255 (gamma-compensated for light-on-dark clarity).
    alpha: Vec<u8>,
}

/// Converts GDI's 0..=64 grayscale coverage into 0..=255 alpha with subtle
/// dark-mode stem compensation so light text on dark M3 tonal surfaces stays crisp.
#[inline]
fn gray64_to_alpha(v: u8) -> u8 {
    if v == 0 {
        return 0;
    }
    if v >= 64 {
        return 255;
    }
    let lin = f32::from(v) / 64.0;
    (lin.powf(0.86) * 255.0).round().clamp(1.0, 255.0) as u8
}

#[cfg(windows)]
mod gdi {
    use std::collections::HashMap;
    use std::ffi::c_void;
    use std::sync::{Arc, Mutex, OnceLock};

    use windows::Win32::Graphics::Gdi::{
        ANTIALIASED_QUALITY, AddFontMemResourceEx, CLIP_DEFAULT_PRECIS, CreateCompatibleDC, CreateFontW,
        DEFAULT_CHARSET, DEFAULT_PITCH, DeleteDC, DeleteObject, FF_DONTCARE, FIXED, FW_BOLD, FW_MEDIUM, GDI_ERROR,
        GGO_GRAY8_BITMAP, GGO_METRICS, GLYPHMETRICS, GetGlyphOutlineW, GetTextMetricsW, HDC, HFONT, HGDIOBJ, MAT2,
        OUT_TT_PRECIS, SelectObject, TEXTMETRICW,
    };
    use windows::core::PCWSTR;

    use super::{FONT_MONO_MEDIUM, FONT_SANS_BOLD, FONT_SANS_MEDIUM, Face, FaceMetrics, RasterGlyph, gray64_to_alpha};

    const IDENTITY_MAT2: MAT2 = MAT2 {
        eM11: FIXED { fract: 0, value: 1 },
        eM12: FIXED { fract: 0, value: 0 },
        eM21: FIXED { fract: 0, value: 0 },
        eM22: FIXED { fract: 0, value: 1 },
    };

    struct Engine {
        hdc: HDC,
        fonts: HashMap<(Face, u16), (HFONT, FaceMetrics)>,
        glyphs: HashMap<(Face, u16, char), Arc<RasterGlyph>>,
    }

    // SAFETY: `Engine` is exclusively accessed through a global `Mutex`, so GDI
    // calls on its private memory DC are strictly serialized.
    unsafe impl Send for Engine {}

    impl Drop for Engine {
        fn drop(&mut self) {
            // SAFETY: handles created by this Engine and no longer selected.
            unsafe {
                for (_, (hfont, _)) in self.fonts.drain() {
                    let _ = DeleteObject(HGDIOBJ(hfont.0));
                }
                let _ = DeleteDC(self.hdc);
            }
        }
    }

    fn register_embedded_fonts() {
        static REGISTERED: OnceLock<()> = OnceLock::new();
        REGISTERED.get_or_init(|| {
            for data in [FONT_SANS_MEDIUM, FONT_SANS_BOLD, FONT_MONO_MEDIUM] {
                let mut count = 0u32;
                // SAFETY: static byte slices remain valid for the process lifetime.
                let _ = unsafe {
                    AddFontMemResourceEx(
                        data.as_ptr().cast::<c_void>(),
                        data.len() as u32,
                        None,
                        &mut count,
                    )
                };
            }
        });
    }

    fn face_spec(face: Face) -> (&'static str, i32) {
        match face {
            Face::Ui => ("Plus Jakarta Sans Medium", FW_MEDIUM.0 as i32),
            Face::UiBold => ("Plus Jakarta Sans", FW_BOLD.0 as i32),
            Face::Mono => ("JetBrains Mono Medium", FW_MEDIUM.0 as i32),
        }
    }

    fn create_hfont(hdc: HDC, face: Face, px: u16) -> Option<(HFONT, FaceMetrics)> {
        let (name, weight) = face_spec(face);
        let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
        // Negative cHeight specifies exact character em-height in device pixels.
        // SAFETY: valid null-terminated UTF-16 face name.
        let hfont = unsafe {
            CreateFontW(
                -(i32::from(px.max(8))),
                0,
                0,
                0,
                weight,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_TT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                ANTIALIASED_QUALITY,
                u32::from(DEFAULT_PITCH.0) | u32::from(FF_DONTCARE.0),
                PCWSTR(wide.as_ptr()),
            )
        };
        if hfont.is_invalid() {
            return None;
        }
        let mut tm = TEXTMETRICW::default();
        // SAFETY: valid private memory DC and newly created font handle.
        let ok = unsafe {
            let prev = SelectObject(hdc, HGDIOBJ(hfont.0));
            let ok = GetTextMetricsW(hdc, &mut tm).as_bool();
            let _ = SelectObject(hdc, prev);
            ok
        };
        if !ok {
            // SAFETY: clean up failed font.
            unsafe {
                let _ = DeleteObject(HGDIOBJ(hfont.0));
            }
            return None;
        }
        let metrics = FaceMetrics {
            ascent: tm.tmAscent,
            descent: tm.tmDescent,
        };
        Some((hfont, metrics))
    }

    impl Engine {
        fn new() -> Option<Self> {
            register_embedded_fonts();
            // SAFETY: creates a private screen-compatible memory DC.
            let hdc = unsafe { CreateCompatibleDC(None) };
            if hdc.is_invalid() {
                return None;
            }
            Some(Self {
                hdc,
                fonts: HashMap::new(),
                glyphs: HashMap::new(),
            })
        }

        fn ensure_font(&mut self, face: Face, px: u16) -> Option<(HFONT, FaceMetrics)> {
            if let Some(&entry) = self.fonts.get(&(face, px)) {
                return Some(entry);
            }
            let entry = create_hfont(self.hdc, face, px)?;
            self.fonts.insert((face, px), entry);
            Some(entry)
        }

        fn glyph(&mut self, face: Face, px: u16, c: char) -> Option<Arc<RasterGlyph>> {
            if let Some(g) = self.glyphs.get(&(face, px, c)) {
                return Some(Arc::clone(g));
            }
            let (hfont, _) = self.ensure_font(face, px)?;
            // SAFETY: private DC serialized by mutex; valid font handle.
            let prev = unsafe { SelectObject(self.hdc, HGDIOBJ(hfont.0)) };
            let mut gm = GLYPHMETRICS::default();
            // SAFETY: query required buffer size for 65-level antialiased bitmap.
            let bytes = unsafe {
                GetGlyphOutlineW(
                    self.hdc,
                    c as u32,
                    GGO_GRAY8_BITMAP,
                    &mut gm,
                    0,
                    None,
                    &IDENTITY_MAT2,
                )
            };
            let raster = if bytes == GDI_ERROR as u32 {
                // Fallback to metrics only (e.g. control or non-outline glyphs).
                let mut m = GLYPHMETRICS::default();
                let res = unsafe {
                    GetGlyphOutlineW(self.hdc, c as u32, GGO_METRICS, &mut m, 0, None, &IDENTITY_MAT2)
                };
                if res == GDI_ERROR as u32 {
                    None
                } else {
                    Some(RasterGlyph {
                        width: 0,
                        height: 0,
                        origin_x: 0,
                        origin_y: 0,
                        advance_x: i32::from(m.gmCellIncX).max(1),
                        alpha: Vec::new(),
                    })
                }
            } else if bytes == 0 || gm.gmBlackBoxX == 0 || gm.gmBlackBoxY == 0 {
                // Whitespace glyph (e.g. ' '): keep exact horizontal advance.
                Some(RasterGlyph {
                    width: 0,
                    height: 0,
                    origin_x: 0,
                    origin_y: 0,
                    advance_x: i32::from(gm.gmCellIncX).max(1),
                    alpha: Vec::new(),
                })
            } else {
                let mut buf = vec![0u8; bytes as usize];
                let got = unsafe {
                    GetGlyphOutlineW(
                        self.hdc,
                        c as u32,
                        GGO_GRAY8_BITMAP,
                        &mut gm,
                        bytes,
                        Some(buf.as_mut_ptr().cast::<c_void>()),
                        &IDENTITY_MAT2,
                    )
                };
                if got == GDI_ERROR as u32 {
                    None
                } else {
                    let bw = gm.gmBlackBoxX;
                    let bh = gm.gmBlackBoxY;
                    // GDI pads each scanline of GGO_GRAY8_BITMAP to a 4-byte boundary.
                    let stride = (bw as usize + 3) & !3;
                    let mut alpha = vec![0u8; (bw * bh) as usize];
                    for row in 0..bh as usize {
                        let src_row = row * stride;
                        let dst_row = row * bw as usize;
                        for col in 0..bw as usize {
                            if let Some(&g) = buf.get(src_row + col) {
                                alpha[dst_row + col] = gray64_to_alpha(g);
                            }
                        }
                    }
                    Some(RasterGlyph {
                        width: bw,
                        height: bh,
                        origin_x: gm.gmptGlyphOrigin.x,
                        origin_y: gm.gmptGlyphOrigin.y,
                        advance_x: i32::from(gm.gmCellIncX),
                        alpha,
                    })
                }
            };
            // SAFETY: restore previous DC font object.
            unsafe {
                let _ = SelectObject(self.hdc, prev);
            }
            let glyph = Arc::new(raster?);
            self.glyphs.insert((face, px, c), Arc::clone(&glyph));
            Some(glyph)
        }
    }

    fn engine() -> Option<&'static Mutex<Engine>> {
        static ENGINE: OnceLock<Option<Mutex<Engine>>> = OnceLock::new();
        ENGINE.get_or_init(|| Engine::new().map(Mutex::new)).as_ref()
    }

    pub(super) fn metrics(face: Face, px: u16) -> Option<FaceMetrics> {
        let mut eng = engine()?.lock().unwrap_or_else(|e| e.into_inner());
        Some(eng.ensure_font(face, px)?.1)
    }

    pub(super) fn get_glyph(face: Face, px: u16, c: char) -> Option<Arc<RasterGlyph>> {
        let mut eng = engine()?.lock().unwrap_or_else(|e| e.into_inner());
        eng.glyph(face, px, c)
    }

    pub(super) fn measure(face: Face, px: u16, text: &str) -> Option<(i32, FaceMetrics)> {
        let mut eng = engine()?.lock().unwrap_or_else(|e| e.into_inner());
        let (_, metrics) = eng.ensure_font(face, px)?;
        let mut w = 0i32;
        for c in text.chars() {
            if let Some(g) = eng.glyph(face, px, c) {
                w += g.advance_x;
            }
        }
        Some((w, metrics))
    }
}

/// Returns font vertical metrics for `face` at pixel em-height `px`.
pub(crate) fn face_metrics(face: Face, px: u16) -> Option<FaceMetrics> {
    #[cfg(windows)]
    {
        gdi::metrics(face, px)
    }
    #[cfg(not(windows))]
    {
        let _ = (face, px);
        None
    }
}

/// Measures `text` rendered in `face` at pixel em-height `px`, returning
/// `(pixel_width, metrics)` if TrueType rasterization is available.
pub(crate) fn measure(face: Face, px: u16, text: &str) -> Option<(i32, FaceMetrics)> {
    #[cfg(windows)]
    {
        gdi::measure(face, px, text)
    }
    #[cfg(not(windows))]
    {
        let _ = (face, px, text);
        None
    }
}

/// Draws anti-aliased TrueType `text` onto an RGB surface `pixels` (`width` x `height`)
/// starting at `(x, baseline_y)`, clipping cleanly at `max_x`. Returns `Some(end_x)`
/// when rendered via TrueType, or `None` if the caller should use the bitmap fallback.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_text(
    pixels: &mut [[u8; 3]],
    width: u32,
    height: u32,
    face: Face,
    px: u16,
    x: i32,
    baseline_y: i32,
    max_x: i32,
    text: &str,
    colour: [u8; 3],
) -> Option<i32> {
    #[cfg(windows)]
    {
        // Fast check that the engine is live.
        gdi::metrics(face, px)?;
        let mut pen_x = x;
        let w_i32 = width as i32;
        let h_i32 = height as i32;
        let clip_x = max_x.min(w_i32);
        for c in text.chars() {
            let Some(g) = gdi::get_glyph(face, px, c) else {
                continue;
            };
            if pen_x >= clip_x {
                break;
            }
            if g.width > 0 && g.height > 0 {
                let gx0 = pen_x + g.origin_x;
                let gy0 = baseline_y - g.origin_y;
                for row in 0..g.height as i32 {
                    let py = gy0 + row;
                    if py < 0 || py >= h_i32 {
                        continue;
                    }
                    let dst_row = py as usize * width as usize;
                    let src_row = row as usize * g.width as usize;
                    for col in 0..g.width as i32 {
                        let px_x = gx0 + col;
                        if px_x < 0 || px_x >= clip_x {
                            continue;
                        }
                        let a = u32::from(g.alpha[src_row + col as usize]);
                        if a == 0 {
                            continue;
                        }
                        let at = dst_row + px_x as usize;
                        if a == 255 {
                            pixels[at] = colour;
                        } else {
                            let inv = 255 - a;
                            let under = pixels[at];
                            pixels[at] = [
                                ((u32::from(under[0]) * inv + u32::from(colour[0]) * a + 127) / 255) as u8,
                                ((u32::from(under[1]) * inv + u32::from(colour[1]) * a + 127) / 255) as u8,
                                ((u32::from(under[2]) * inv + u32::from(colour[2]) * a + 127) / 255) as u8,
                            ];
                        }
                    }
                }
            }
            pen_x += g.advance_x;
        }
        Some(pen_x)
    }
    #[cfg(not(windows))]
    {
        let _ = (pixels, width, height, face, px, x, baseline_y, max_x, text, colour);
        None
    }
}

// ============================================================================
// Fallback 5x9 Scale2x bitmap font (used only if GDI is unavailable)
// ============================================================================

/// Glyphs from 0x20 (space) to 0x7E (tilde).
const GLYPHS: [&str; 95] = [
    "...../...../...../...../...../...../...../...../.....", // space
    "..#../..#../..#../..#../..#../...../..#../...../.....", // !
    ".#.#./.#.#./...../...../...../...../...../...../.....", // "
    ".#.#./.#.#./#####/.#.#./#####/.#.#./.#.#./...../.....", // #
    "..#../.####/#.#../.###./..#.#/####./..#../...../.....", // $
    "##.../##..#/...#./..#../.#.../#..##/...##/...../.....", // %
    ".##../#..#./#.#../.#.../#.#.#/#..#./.##.#/...../.....", // &
    "..#../..#../...../...../...../...../...../...../.....", // '
    "...#./..#../.#.../.#.../.#.../..#../...#./...../.....", // (
    ".#.../..#../...#./...#./...#./..#../.#.../...../.....", // )
    "...../..#../#.#.#/.###./#.#.#/..#../...../...../.....", // *
    "...../..#../..#../#####/..#../..#../...../...../.....", // +
    "...../...../...../...../...../..#../..#../.#.../.....", // ,
    "...../...../...../#####/...../...../...../...../.....", // -
    "...../...../...../...../...../...../..#../...../.....", // .
    "...../....#/...#./..#../.#.../#..../...../...../.....", // /
    ".###./#...#/#..##/#.#.#/##..#/#...#/.###./...../.....", // 0
    "..#../.##../..#../..#../..#../..#../.###./...../.....", // 1
    ".###./#...#/....#/...#./..#../.#.../#####/...../.....", // 2
    "#####/...#./..#../...#./....#/#...#/.###./...../.....", // 3
    "...#./..##./.#.#./#..#./#####/...#./...#./...../.....", // 4
    "#####/#..../####./....#/....#/#...#/.###./...../.....", // 5
    "..##./.#.../#..../####./#...#/#...#/.###./...../.....", // 6
    "#####/....#/...#./..#../.#.../.#.../.#.../...../.....", // 7
    ".###./#...#/#...#/.###./#...#/#...#/.###./...../.....", // 8
    ".###./#...#/#...#/.####/....#/...#./.##../...../.....", // 9
    "...../...../..#../...../...../..#../...../...../.....", // :
    "...../...../..#../...../...../..#../.#.../...../.....", // ;
    "...#./..#../.#.../#..../.#.../..#../...#./...../.....", // <
    "...../...../#####/...../#####/...../...../...../.....", // =
    ".#.../..#../...#./....#/...#./..#../.#.../...../.....", // >
    ".###./#...#/....#/...#./..#../...../..#../...../.....", // ?
    ".###./#...#/....#/.##.#/#.#.#/#.#.#/.###./...../.....", // @
    ".###./#...#/#...#/#####/#...#/#...#/#...#/...../.....", // A
    "####./#...#/#...#/####./#...#/#...#/####./...../.....", // B
    ".###./#...#/#..../#..../#..../#...#/.###./...../.....", // C
    "###../#..#./#...#/#...#/#...#/#..#./###../...../.....", // D
    "#####/#..../#..../####./#..../#..../#####/...../.....", // E
    "#####/#..../#..../####./#..../#..../#..../...../.....", // F
    ".###./#...#/#..../#.###/#...#/#...#/.####/...../.....", // G
    "#...#/#...#/#...#/#####/#...#/#...#/#...#/...../.....", // H
    ".###./..#../..#../..#../..#../..#../.###./...../.....", // I
    "..###/...#./...#./...#./...#./#..#./.##../...../.....", // J
    "#...#/#..#./#.#../##.../#.#../#..#./#...#/...../.....", // K
    "#..../#..../#..../#..../#..../#..../#####/...../.....", // L
    "#...#/##.##/#.#.#/#.#.#/#...#/#...#/#...#/...../.....", // M
    "#...#/#...#/##..#/#.#.#/#..##/#...#/#...#/...../.....", // N
    ".###./#...#/#...#/#...#/#...#/#...#/.###./...../.....", // O
    "####./#...#/#...#/####./#..../#..../#..../...../.....", // P
    ".###./#...#/#...#/#...#/#.#.#/#..#./.##.#/...../.....", // Q
    "####./#...#/#...#/####./#.#../#..#./#...#/...../.....", // R
    ".####/#..../#..../.###./....#/....#/####./...../.....", // S
    "#####/..#../..#../..#../..#../..#../..#../...../.....", // T
    "#...#/#...#/#...#/#...#/#...#/#...#/.###./...../.....", // U
    "#...#/#...#/#...#/#...#/#...#/.#.#./..#../...../.....", // V
    "#...#/#...#/#...#/#.#.#/#.#.#/#.#.#/.#.#./...../.....", // W
    "#...#/#...#/.#.#./..#../.#.#./#...#/#...#/...../.....", // X
    "#...#/#...#/#...#/.#.#./..#../..#../..#../...../.....", // Y
    "#####/....#/...#./..#../.#.../#..../#####/...../.....", // Z
    ".###./.#.../.#.../.#.../.#.../.#.../.###./...../.....", // [
    "...../#..../.#.../..#../...#./....#/...../...../.....", // backslash
    ".###./...#./...#./...#./...#./...#./.###./...../.....", // ]
    "..#../.#.#./#...#/...../...../...../...../...../.....", // ^
    "...../...../...../...../...../...../#####/...../.....", // _
    ".#.../..#../...../...../...../...../...../...../.....", // `
    "...../...../.###./....#/.####/#...#/.####/...../.....", // a
    "#..../#..../#.##./##..#/#...#/#...#/####./...../.....", // b
    "...../...../.###./#..../#..../#...#/.###./...../.....", // c
    "....#/....#/.##.#/#..##/#...#/#...#/.####/...../.....", // d
    "...../...../.###./#...#/#####/#..../.###./...../.....", // e
    "..##./.#..#/.#.../###../.#.../.#.../.#.../...../.....", // f
    "...../...../.####/#...#/#...#/#...#/.####/....#/.###.", // g
    "#..../#..../#.##./##..#/#...#/#...#/#...#/...../.....", // h
    "..#../...../.##../..#../..#../..#../.###./...../.....", // i
    "...#./...../..##./...#./...#./...#./...#./#..#./.##..", // j
    "#..../#..../#..#./#.#../##.../#.#../#..#./...../.....", // k
    ".##../..#../..#../..#../..#../..#../.###./...../.....", // l
    "...../...../##.#./#.#.#/#.#.#/#.#.#/#.#.#/...../.....", // m
    "...../...../#.##./##..#/#...#/#...#/#...#/...../.....", // n
    "...../...../.###./#...#/#...#/#...#/.###./...../.....", // o
    "...../...../####./#...#/#...#/#...#/####./#..../#....", // p
    "...../...../.####/#...#/#...#/#...#/.####/....#/....#", // q
    "...../...../#.##./##..#/#..../#..../#..../...../.....", // r
    "...../...../.###./#..../.###./....#/####./...../.....", // s
    ".#.../.#.../###../.#.../.#.../.#..#/..##./...../.....", // t
    "...../...../#...#/#...#/#...#/#..##/.##.#/...../.....", // u
    "...../...../#...#/#...#/#...#/.#.#./..#../...../.....", // v
    "...../...../#...#/#...#/#.#.#/#.#.#/.#.#./...../.....", // w
    "...../...../#...#/.#.#./..#../.#.#./#...#/...../.....", // x
    "...../...../#...#/#...#/#...#/#...#/.####/....#/.###.", // y
    "...../...../#####/...#./..#../.#.../#####/...../.....", // z
    "...#./..#../..#../.#.../..#../..#../...#./...../.....", // {
    "..#../..#../..#../..#../..#../..#../..#../...../.....", // |
    ".#.../..#../..#../...#./..#../..#../.#.../...../.....", // }
    "...../...../.#.../#.#.#/...#./...../...../...../.....", // ~
];

/// A glyph's size before smoothing.
pub(crate) const WIDTH: usize = 5;
pub(crate) const HEIGHT: usize = 9;

fn rows(c: char) -> [u8; HEIGHT] {
    let code = c as u32;
    if !(0x20..0x7F).contains(&code) {
        return [0x1F, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1F, 0, 0];
    }
    let mut out = [0u8; HEIGHT];
    for (row, text) in GLYPHS[(code - 0x20) as usize].split('/').enumerate().take(HEIGHT) {
        out[row] = text.bytes().fold(0, |bits, b| (bits << 1) | u8::from(b == b'#'));
    }
    out
}

/// The glyph of `c` smoothed to twice its size: `2 * HEIGHT` rows of
/// `2 * WIDTH` pixels, true where set.
pub(crate) fn glyph(c: char) -> [[bool; 2 * WIDTH]; 2 * HEIGHT] {
    let rows = rows(c);
    let at = |x: isize, y: isize| {
        (0..WIDTH as isize).contains(&x)
            && (0..HEIGHT as isize).contains(&y)
            && rows[y as usize] >> (WIDTH as isize - 1 - x) & 1 != 0
    };
    let mut out = [[false; 2 * WIDTH]; 2 * HEIGHT];
    for y in 0..HEIGHT as isize {
        for x in 0..WIDTH as isize {
            let p = at(x, y);
            let (up, left, right, down) = (at(x, y - 1), at(x - 1, y), at(x + 1, y), at(x, y + 1));
            let e0 = if left == up && left != down && up != right { up } else { p };
            let e1 = if up == right && up != left && right != down { right } else { p };
            let e2 = if down == left && down != right && left != up { left } else { p };
            let e3 = if right == down && right != up && down != left { down } else { p };
            let (ox, oy) = (2 * x as usize, 2 * y as usize);
            out[oy][ox] = e0;
            out[oy][ox + 1] = e1;
            out[oy + 1][ox] = e2;
            out[oy + 1][ox + 1] = e3;
        }
    }
    out
}

#[cfg(all(test, windows))]
mod truetype_tests {
    use super::{Face, draw_text, measure};

    #[test]
    fn embedded_m3_fonts_rasterize_antialiased_and_preserve_tabular_digits() {
        let (w_wide, metrics) = measure(Face::Ui, 18, "WWW").expect("Ui font available");
        let (w_thin, _) = measure(Face::Ui, 18, "iii").expect("Ui font available");
        assert!(metrics.ascent > 0 && metrics.ascent + metrics.descent >= 16);
        assert!(w_wide > w_thin, "Plus Jakarta Sans must be proportional: {w_wide} vs {w_thin}");

        let (m0, _) = measure(Face::Mono, 18, "0000").expect("Mono font available");
        let (m1, _) = measure(Face::Mono, 18, "1111").expect("Mono font available");
        assert_eq!(m0, m1, "JetBrains Mono digits must be strictly tabular");

        let mut buf = vec![[17u8, 12, 26]; 128 * 40];
        let end = draw_text(&mut buf, 128, 40, Face::UiBold, 20, 8, 28, 120, "Allan", [245, 239, 251])
            .expect("draw_text succeeds");
        assert!(end > 30);
        let has_aa = buf.iter().any(|&p| p[0] > 30 && p[0] < 230);
        assert!(has_aa, "TrueType glyph must emit smooth intermediate anti-aliased pixels");
    }
}
