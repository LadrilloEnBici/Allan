//! DirectX 12 Hardware Variable Rate Shading (`LARP_VRS_MODE=off|1x2|2x2`).
//!
//! Queries `D3D12_FEATURE_D3D12_OPTIONS6.VariableShadingRateTier` at device
//! startup. When enabled (`1x2` or `2x2`) on a Tier 1/2 GPU (NVIDIA Turing RTX
//! 20-series and newer), injects `ID3D12GraphicsCommandList5::RSSetShadingRate`
//! on eligible heavy raster passes and always restores `1x1` before UI, HUD,
//! post-processing, depth-only passes, and multi-RT G-Buffer passes.
//!
//! Optional `shader-replace/vrs_hashes.toml` allows explicit `include_hashes`
//! (surgical allowlist) and `exclude_hashes` (always force `1x1`).

use std::collections::HashSet;
use std::path::Path;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};

use windows::Win32::Graphics::Direct3D12::{
    D3D12_FEATURE_D3D12_OPTIONS6, D3D12_FEATURE_DATA_D3D12_OPTIONS6, D3D12_SHADING_RATE,
    D3D12_SHADING_RATE_1X1, D3D12_SHADING_RATE_1X2, D3D12_SHADING_RATE_2X2,
    D3D12_VARIABLE_SHADING_RATE_TIER_NOT_SUPPORTED, ID3D12Device,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Off,
    Rate1x2,
    Rate2x2,
}

impl Mode {
    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "1x2" => Mode::Rate1x2,
            "2x2" => Mode::Rate2x2,
            _ => Mode::Off,
        }
    }

    pub fn shading_rate(self) -> D3D12_SHADING_RATE {
        match self {
            Mode::Off => D3D12_SHADING_RATE_1X1,
            Mode::Rate1x2 => D3D12_SHADING_RATE_1X2,
            Mode::Rate2x2 => D3D12_SHADING_RATE_2X2,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Mode::Off => "off",
            Mode::Rate1x2 => "1x2",
            Mode::Rate2x2 => "2x2",
        }
    }
}

#[derive(Default)]
struct HashConfig {
    include: HashSet<String>,
    exclude: HashSet<String>,
}

static HOST_TIER: OnceLock<i32> = OnceLock::new();
static LIVE_MODE: AtomicU8 = AtomicU8::new(u8::MAX);
static HASH_CONFIG: OnceLock<HashConfig> = OnceLock::new();
static APPLIED_DRAWS: AtomicU64 = AtomicU64::new(0);

fn encode_mode(m: Mode) -> u8 {
    match m {
        Mode::Off => 0,
        Mode::Rate1x2 => 1,
        Mode::Rate2x2 => 2,
    }
}

fn decode_mode(v: u8) -> Mode {
    match v {
        1 => Mode::Rate1x2,
        2 => Mode::Rate2x2,
        _ => Mode::Off,
    }
}

/// Configured VRS mode (initialized from `LARP_VRS_MODE`, live-updatable via `ask_mode`).
pub fn mode() -> Mode {
    let raw = LIVE_MODE.load(Ordering::Relaxed);
    if raw != u8::MAX {
        return decode_mode(raw);
    }
    let initial = Mode::parse(&std::env::var("LARP_VRS_MODE").unwrap_or_default());
    let _ = LIVE_MODE.compare_exchange(u8::MAX, encode_mode(initial), Ordering::AcqRel, Ordering::Acquire);
    decode_mode(LIVE_MODE.load(Ordering::Relaxed))
}

/// Updates VRS mode live from the in-game settings menu.
pub fn ask_mode(mode: Mode) {
    LIVE_MODE.store(encode_mode(mode), Ordering::Relaxed);
}

/// Probes `D3D12_OPTIONS6.VariableShadingRateTier` on `device` during `Host::new`.
pub fn init_host(device: &ID3D12Device) -> i32 {
    *HOST_TIER.get_or_init(|| {
        let mut o6 = D3D12_FEATURE_DATA_D3D12_OPTIONS6::default();
        // SAFETY: `o6` matches `D3D12_FEATURE_DATA_D3D12_OPTIONS6`.
        let ok = unsafe {
            device
                .CheckFeatureSupport(
                    D3D12_FEATURE_D3D12_OPTIONS6,
                    (&raw mut o6).cast(),
                    size_of_val(&o6) as u32,
                )
                .is_ok()
        };
        let tier = if ok {
            o6.VariableShadingRateTier.0
        } else {
            D3D12_VARIABLE_SHADING_RATE_TIER_NOT_SUPPORTED.0
        };
        let m = mode();
        tracing::info!(
            vrs_tier = tier,
            mode = m.label(),
            active = (tier > 0 && m != Mode::Off),
            "host device: Variable Rate Shading (VRS)"
        );
        if m != Mode::Off && tier <= 0 {
            tracing::warn!(
                mode = m.label(),
                "LARP_VRS_MODE requested, but host GPU/driver does not support VRS; keeping 1x1"
            );
        }
        tier
    })
}

/// Loads optional `vrs_hashes.toml` from `replace_dir` (called from `shader_replace::open`).
pub fn init_config(replace_dir: &Path) {
    let _ = HASH_CONFIG.get_or_init(|| {
        let path = replace_dir.join("vrs_hashes.toml");
        match std::fs::read_to_string(&path) {
            Ok(text) => parse_vrs_toml(&text),
            Err(_) => HashConfig::default(),
        }
    });
}

fn parse_vrs_toml(text: &str) -> HashConfig {
    let mut cfg = HashConfig::default();
    let mut active_list: Option<&'static str> = None;
    let mut buf = String::new();

    for raw in text.lines() {
        let line = strip_comment(raw).trim();
        if line.is_empty() {
            continue;
        }
        if let Some(target) = active_list {
            buf.push(' ');
            buf.push_str(line);
            if line.contains(']') {
                let set = if target == "include" { &mut cfg.include } else { &mut cfg.exclude };
                collect_hashes(&buf, set);
                buf.clear();
                active_list = None;
            }
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let target = match k.trim() {
            "include_hashes" => "include",
            "exclude_hashes" => "exclude",
            _ => continue,
        };
        let v = v.trim();
        if v.contains(']') {
            let set = if target == "include" { &mut cfg.include } else { &mut cfg.exclude };
            collect_hashes(v, set);
        } else if v.starts_with('[') {
            active_list = Some(target);
            buf.clear();
            buf.push_str(v);
        }
    }
    cfg
}

fn strip_comment(line: &str) -> &str {
    let mut in_quotes = false;
    for (i, b) in line.bytes().enumerate() {
        match b {
            b'"' => in_quotes = !in_quotes,
            b'#' if !in_quotes => return &line[..i],
            _ => {}
        }
    }
    line
}

fn collect_hashes(raw: &str, out: &mut HashSet<String>) {
    let inner = raw
        .trim()
        .strip_prefix('[')
        .unwrap_or(raw)
        .strip_suffix(']')
        .unwrap_or(raw);
    for item in inner.split(',') {
        let Some(s) = item.trim().strip_prefix('"').and_then(|s| s.strip_suffix('"')) else {
            continue;
        };
        let norm = s.trim().to_ascii_lowercase();
        if crate::neural_denoiser::is_valid_hash(&norm) {
            out.insert(norm);
        }
    }
}

/// Fast-path check: `true` only when `LARP_VRS_MODE != off` AND hardware supports VRS Tier 1+.
#[inline]
pub fn active() -> bool {
    mode() != Mode::Off && HOST_TIER.get().is_some_and(|&tier| tier > 0)
}

/// Decides the shading rate for a raster draw call:
/// - Always forces `1x1` for UI / HUD / post-processing (`!has_depth`), depth-only / shadow maps
///   (`target_count == 0`), multi-RT G-Buffer geometry (`target_count >= 3`), missing pixel shader,
///   or any pixel shader in `exclude_hashes`.
/// - When `include_hashes` is populated, applies VRS exclusively to those pixel shaders.
/// - Otherwise applies VRS to 3D raster passes with depth bound and 1–2 render targets
///   (volumetrics, particles, smoke, water, decals, transparents, forward lighting).
pub fn rate_for_draw(
    pixel_hash: Option<&str>,
    target_count: usize,
    has_depth: bool,
) -> D3D12_SHADING_RATE {
    let m = mode();
    if m == Mode::Off || !active() {
        return D3D12_SHADING_RATE_1X1;
    }
    let cfg = HASH_CONFIG.get();
    if decide_apply(m, pixel_hash, target_count, has_depth, cfg) {
        APPLIED_DRAWS.fetch_add(1, Ordering::Relaxed);
        m.shading_rate()
    } else {
        D3D12_SHADING_RATE_1X1
    }
}

fn decide_apply(
    m: Mode,
    pixel_hash: Option<&str>,
    target_count: usize,
    has_depth: bool,
    cfg: Option<&HashConfig>,
) -> bool {
    if m == Mode::Off {
        return false;
    }
    let Some(ps) = pixel_hash else {
        return false;
    };
    if let Some(c) = cfg {
        if c.exclude.contains(ps) {
            return false;
        }
        if !c.include.is_empty() {
            return c.include.contains(ps);
        }
    }
    // Conservative automatic mode: protect UI/post-FX (no depth), depth-only (0 RTs),
    // and multi-RT G-Buffer (3+ RTs); accelerate 1-2 RT depth-tested 3D passes.
    has_depth && (1..=2).contains(&target_count)
}

pub fn applied_draws() -> u64 {
    APPLIED_DRAWS.load(Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_vrs_modes() {
        assert_eq!(Mode::parse("off"), Mode::Off);
        assert_eq!(Mode::parse(""), Mode::Off);
        assert_eq!(Mode::parse("1x2"), Mode::Rate1x2);
        assert_eq!(Mode::parse("2X2"), Mode::Rate2x2);
        assert_eq!(Mode::parse("invalid"), Mode::Off);
    }

    #[test]
    fn conservative_heuristic_protects_ui_depth_only_and_gbuffer() {
        let ps = Some("0123456789abcdef");
        // UI / post-FX (no depth) -> 1x1
        assert!(!decide_apply(Mode::Rate1x2, ps, 1, false, None));
        // Depth-only / shadow map (0 RTs) -> 1x1
        assert!(!decide_apply(Mode::Rate1x2, ps, 0, true, None));
        // Multi-RT G-Buffer (3+ RTs) -> 1x1
        assert!(!decide_apply(Mode::Rate2x2, ps, 4, true, None));
        // Missing pixel shader -> 1x1
        assert!(!decide_apply(Mode::Rate2x2, None, 1, true, None));
        // Forward / volumetric / particle / reflection pass (1-2 RTs + depth) -> VRS applied!
        assert!(decide_apply(Mode::Rate1x2, ps, 1, true, None));
        assert!(decide_apply(Mode::Rate2x2, ps, 2, true, None));
    }

    #[test]
    fn toml_include_and_exclude_hashes_override_heuristic() {
        let cfg = parse_vrs_toml(
            r#"
            # VRS overrides
            include_hashes = ["aaaaaaaaaaaaaaaa"]
            exclude_hashes = ["bbbbbbbbbbbbbbbb"]
            "#,
        );
        assert!(decide_apply(Mode::Rate2x2, Some("aaaaaaaaaaaaaaaa"), 1, false, Some(&cfg)));
        assert!(!decide_apply(Mode::Rate2x2, Some("cccccccccccccccc"), 1, true, Some(&cfg)));
        assert!(!decide_apply(Mode::Rate2x2, Some("bbbbbbbbbbbbbbbb"), 1, true, Some(&cfg)));
    }
}
