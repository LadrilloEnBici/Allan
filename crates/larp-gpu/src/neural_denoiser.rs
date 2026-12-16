//! Retail SM 6.10 DirectX Linear Algebra Neural Denoiser runtime integration
//! (`LARP_NEURAL_DENOISER=1`, FP16 + INT8 `dx::linalg::Matrix`) and optional
//! PyTorch training-pair dumper (`LARP_DUMP_DENOISER=1`).
//!
//! Reads `neural_denoiser.toml` from the active `shader-replace` directory (or
//! `LARP_NEURAL_DENOISER_CONFIG`):
//! - `precision`: `"auto"` (prefers FP16 Tensor Cores, falls back to INT8), `"fp16"`, or `"int8"`.
//! - `entry_hash`: first compute dispatch of the RT denoiser replaced by
//!   `neural_denoiser_fp16.cs610.dxil` or `neural_denoiser_int8.cs610.dxil`
//!   (only when `linalg::neural_denoiser_active()` confirms SM 6.10 + LinAlg hardware support).
//! - `skip_hashes`: redundant intermediate denoiser dispatches turned into
//!   no-ops in `draw.rs`, with Enhanced Barrier UAV/SRV reconciliation so
//!   downstream reads remain coherent without TDRs.
//! - `weights_fp16` / `weights`: FP16 (`>= 1632` bytes) or INT8 (`>= 960` bytes) weights.
//! - `LARP_DUMP_DENOISER=1`: dumps entry inputs and final denoiser output
//!   metadata/buffers into `dumps/denoiser/frame_XXXX/` for offline PyTorch training.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

/// Minimum weight payload for the 3-layer 16x16 INT8 MLP:
/// 3 * (256B INT8 weights + 64B INT32 biases) = 960 bytes.
pub const MIN_WEIGHTS_BYTES: usize = 960;

/// Minimum weight payload for the retail SM 6.10 3-layer 16x16 FP16 MLP:
/// 3 * (512B FP16 weights + 32B FP16 biases) = 1632 bytes.
pub const MIN_WEIGHTS_FP16_BYTES: usize = 1632;

/// Parsed contents of `neural_denoiser.toml`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    pub entry_hash: Option<String>,
    pub skip_hashes: Vec<String>,
    pub precision: String,
    pub shader_fp16: String,
    pub weights_fp16: String,
    pub shader: String,
    pub weights: String,
    pub dump_dir: PathBuf,
    pub dump_max_frames: u64,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            entry_hash: None,
            skip_hashes: Vec::new(),
            precision: "auto".to_owned(),
            shader_fp16: "neural_denoiser_fp16.cs610.dxil".to_owned(),
            weights_fp16: "neural_denoiser_weights_fp16.bin".to_owned(),
            shader: "neural_denoiser_int8.cs610.dxil".to_owned(),
            weights: "neural_denoiser_weights_dummy.bin".to_owned(),
            dump_dir: PathBuf::from("dumps").join("denoiser"),
            dump_max_frames: 8,
        }
    }
}

struct Runtime {
    config: Config,
    skip_set: HashSet<String>,
    shader_fp16_path: Option<PathBuf>,
    shader_fp16_dxil: Option<Vec<u8>>,
    weights_fp16_bytes: Option<Vec<u8>>,
    shader_path: Option<PathBuf>,
    shader_dxil: Option<Vec<u8>>,
    weights_bytes: Option<Vec<u8>>,
    dump_enabled: bool,
}

static RUNTIME: OnceLock<Runtime> = OnceLock::new();
static SKIPPED_PASSES: AtomicU64 = AtomicU64::new(0);
static DUMP_FRAME_COUNTER: AtomicU64 = AtomicU64::new(0);
static DUMP_LOCK: Mutex<()> = Mutex::new(());

/// Whether `LARP_DUMP_DENOISER=1` is enabled in the environment.
pub fn dump_requested() -> bool {
    matches!(
        std::env::var("LARP_DUMP_DENOISER").as_deref(),
        Ok("1" | "true" | "TRUE" | "yes" | "on")
    )
}

/// Validates a 16-character lowercase hex shader hash.
pub fn is_valid_hash(s: &str) -> bool {
    s.len() == 16 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Parses `neural_denoiser.toml` without external crate dependencies.
pub fn parse_toml(text: &str) -> Config {
    let mut cfg = Config::default();
    let mut in_skip_array = false;
    let mut skip_buf = String::new();

    for raw_line in text.lines() {
        let line = strip_comment(raw_line).trim();
        if line.is_empty() {
            continue;
        }
        if in_skip_array {
            skip_buf.push(' ');
            skip_buf.push_str(line);
            if line.contains(']') {
                in_skip_array = false;
                parse_hash_array(&skip_buf, &mut cfg.skip_hashes);
                skip_buf.clear();
            }
            continue;
        }
        let Some((key, val)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let val = val.trim();
        match key {
            "entry_hash" => {
                if let Some(s) = unquote(val) {
                    let norm = s.trim().to_ascii_lowercase();
                    if is_valid_hash(&norm) {
                        cfg.entry_hash = Some(norm);
                    }
                }
            }
            "skip_hashes" => {
                if val.contains(']') {
                    parse_hash_array(val, &mut cfg.skip_hashes);
                } else if val.starts_with('[') {
                    in_skip_array = true;
                    skip_buf.clear();
                    skip_buf.push_str(val);
                }
            }
            "precision" => {
                if let Some(s) = unquote(val) {
                    let norm = s.trim().to_ascii_lowercase();
                    if matches!(norm.as_str(), "auto" | "fp16" | "int8") {
                        cfg.precision = norm;
                    }
                }
            }
            "shader_fp16" => {
                if let Some(s) = unquote(val)
                    && !s.trim().is_empty()
                {
                    cfg.shader_fp16 = s.trim().to_owned();
                }
            }
            "weights_fp16" => {
                if let Some(s) = unquote(val)
                    && !s.trim().is_empty()
                {
                    cfg.weights_fp16 = s.trim().to_owned();
                }
            }
            "shader" => {
                if let Some(s) = unquote(val)
                    && !s.trim().is_empty()
                {
                    cfg.shader = s.trim().to_owned();
                }
            }
            "weights" => {
                if let Some(s) = unquote(val)
                    && !s.trim().is_empty()
                {
                    cfg.weights = s.trim().to_owned();
                }
            }
            "dump_dir" => {
                if let Some(s) = unquote(val)
                    && !s.trim().is_empty()
                {
                    cfg.dump_dir = PathBuf::from(s.trim());
                }
            }
            "dump_max_frames" => {
                if let Ok(n) = val.parse::<u64>() {
                    cfg.dump_max_frames = n.clamp(1, 256);
                }
            }
            _ => {}
        }
    }

    // Deduplicate skip_hashes while preserving order and excluding entry_hash.
    let entry = cfg.entry_hash.clone();
    let mut seen = HashSet::new();
    cfg.skip_hashes
        .retain(|h| entry.as_deref() != Some(h.as_str()) && seen.insert(h.clone()));
    cfg
}

fn strip_comment(line: &str) -> &str {
    let mut in_quotes = false;
    for (idx, b) in line.bytes().enumerate() {
        match b {
            b'"' => in_quotes = !in_quotes,
            b'#' if !in_quotes => return &line[..idx],
            _ => {}
        }
    }
    line
}

fn unquote(val: &str) -> Option<&str> {
    let v = val.trim();
    v.strip_prefix('"')?.strip_suffix('"')
}

fn parse_hash_array(raw: &str, out: &mut Vec<String>) {
    let inner = raw
        .trim()
        .strip_prefix('[')
        .unwrap_or(raw)
        .strip_suffix(']')
        .unwrap_or(raw);
    for item in inner.split(',') {
        let Some(s) = unquote(item.trim()) else {
            continue;
        };
        let norm = s.trim().to_ascii_lowercase();
        if is_valid_hash(&norm) {
            out.push(norm);
        }
    }
}

/// Initializes the neural denoiser configuration from `replace_dir` (called once from
/// `shader_replace::open`). Safe when `neural_denoiser.toml` does not exist.
pub fn init(replace_dir: &Path) {
    let _ = RUNTIME.get_or_init(|| {
        let dump_enabled = dump_requested();
        let config_path = std::env::var_os("LARP_NEURAL_DENOISER_CONFIG")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| replace_dir.join("neural_denoiser.toml"));

        let config = match std::fs::read_to_string(&config_path) {
            Ok(text) => parse_toml(&text),
            Err(_) => Config::default(),
        };

        let base_dir = config_path.parent().unwrap_or(replace_dir);
        let shader_fp16_candidate = base_dir.join(&config.shader_fp16);
        let shader_fp16_dxil = std::fs::read(&shader_fp16_candidate).ok().filter(|b| b.len() >= 32);
        let shader_fp16_path = shader_fp16_dxil.as_ref().map(|_| shader_fp16_candidate);

        let weights_fp16_candidate = base_dir.join(&config.weights_fp16);
        let weights_fp16_bytes = std::fs::read(&weights_fp16_candidate)
            .ok()
            .filter(|b| b.len() >= MIN_WEIGHTS_FP16_BYTES);

        let shader_candidate = base_dir.join(&config.shader);
        let shader_dxil = std::fs::read(&shader_candidate).ok().filter(|b| b.len() >= 32);
        let shader_path = shader_dxil.as_ref().map(|_| shader_candidate);

        let weights_candidate = base_dir.join(&config.weights);
        let weights_bytes = std::fs::read(&weights_candidate)
            .ok()
            .filter(|b| b.len() >= MIN_WEIGHTS_BYTES);

        let skip_set: HashSet<String> = config.skip_hashes.iter().cloned().collect();

        if crate::linalg::neural_denoiser_requested() || dump_enabled {
            tracing::info!(
                config = %config_path.display(),
                precision = %config.precision,
                entry_hash = config.entry_hash.as_deref().unwrap_or("<unset>"),
                skip_count = skip_set.len(),
                fp16_dxil_loaded = shader_fp16_dxil.is_some(),
                fp16_weights_bytes = weights_fp16_bytes.as_ref().map_or(0, Vec::len),
                int8_dxil_loaded = shader_dxil.is_some(),
                int8_weights_bytes = weights_bytes.as_ref().map_or(0, Vec::len),
                dump_enabled,
                "neural denoiser: retail SM 6.10 configuration loaded"
            );
        }

        Runtime {
            config,
            skip_set,
            shader_fp16_path,
            shader_fp16_dxil,
            weights_fp16_bytes,
            shader_path,
            shader_dxil,
            weights_bytes,
            dump_enabled,
        }
    });
}

fn select_backend(rt: &Runtime) -> Option<(&Path, &[u8], &[u8])> {
    let want_fp16 = rt.config.precision != "int8" && crate::linalg::neural_denoiser_fp16_ready();
    let want_int8 = rt.config.precision != "fp16" && crate::linalg::neural_denoiser_int8_ready();
    if want_fp16
        && let (Some(p), Some(dxil), Some(w)) = (
            rt.shader_fp16_path.as_deref(),
            rt.shader_fp16_dxil.as_deref(),
            rt.weights_fp16_bytes.as_deref(),
        )
    {
        return Some((p, dxil, w));
    }
    if want_int8
        && let (Some(p), Some(dxil), Some(w)) = (
            rt.shader_path.as_deref(),
            rt.shader_dxil.as_deref(),
            rt.weights_bytes.as_deref(),
        )
    {
        return Some((p, dxil, w));
    }
    None
}

/// Returns `(shader_path, dxil_bytes)` if `hash`/`stage` matches `entry_hash` AND
/// `LARP_NEURAL_DENOISER=1` AND the host GPU passed retail SM 6.10 + LinAlg checks.
pub fn entry_override(hash: &str, stage: &str) -> Option<(&'static Path, &'static [u8])> {
    if stage != "compute" || !crate::linalg::neural_denoiser_active() {
        return None;
    }
    let rt = RUNTIME.get()?;
    if rt.config.entry_hash.as_deref() != Some(hash) {
        return None;
    }
    let Some((path, bytes, _)) = select_backend(rt) else {
        tracing::warn!(
            hash,
            precision = %rt.config.precision,
            "neural denoiser: SM 6.10 shader or weight binary unavailable for host LinAlg precision; falling back to SM 6.6"
        );
        return None;
    };
    Some((path, bytes))
}

/// Returns `true` when `hash` is listed in `skip_hashes` AND the SM 6.10
/// neural denoiser is actively running on this device.
pub fn should_skip_compute(hash: &str) -> bool {
    if !crate::linalg::neural_denoiser_active() {
        return false;
    }
    let Some(rt) = RUNTIME.get() else {
        return false;
    };
    rt.config.entry_hash.is_some() && select_backend(rt).is_some() && rt.skip_set.contains(hash)
}

/// Records one skipped redundant denoiser pass for telemetry.
pub fn note_skipped(hash: &str) {
    let n = SKIPPED_PASSES.fetch_add(1, Ordering::Relaxed) + 1;
    if n == 1 || n.is_multiple_of(500) {
        tracing::debug!(hash, skipped_total = n, "neural denoiser: skipped redundant pass with UAV/SRV barrier reconciliation");
    }
}

/// Total redundant denoiser passes skipped since process start.
pub fn skipped_passes() -> u64 {
    SKIPPED_PASSES.load(Ordering::Relaxed)
}

/// Loaded weight payload for the active SM 6.10 LinAlg backend, when available.
pub fn weights_bytes() -> Option<&'static [u8]> {
    let rt = RUNTIME.get()?;
    select_backend(rt).map(|(_, _, w)| w).or(rt.weights_bytes.as_deref())
}

/// Whether the training-pair dumper (`LARP_DUMP_DENOISER=1`) is enabled.
pub fn dump_enabled() -> bool {
    RUNTIME.get().map_or_else(dump_requested, |rt| rt.dump_enabled)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DumpRole {
    EntryInput,
    FinalOutput,
}

impl DumpRole {
    fn tag(self) -> &'static str {
        match self {
            DumpRole::EntryInput => "entry_noisy_gbuffer",
            DumpRole::FinalOutput => "output_denoised",
        }
    }

    fn bin_name(self) -> &'static str {
        match self {
            DumpRole::EntryInput => "input_noisy_gbuffer.bin",
            DumpRole::FinalOutput => "output_denoised.bin",
        }
    }
}

/// Classifies a compute dispatch hash for `LARP_DUMP_DENOISER=1`.
pub fn dump_role_for(hash: &str) -> Option<DumpRole> {
    let rt = RUNTIME.get()?;
    if !rt.dump_enabled {
        return None;
    }
    let entry = rt.config.entry_hash.as_deref()?;
    if let Some(last_skip) = rt.config.skip_hashes.last().map(String::as_str) {
        if hash == entry {
            Some(DumpRole::EntryInput)
        } else if hash == last_skip {
            Some(DumpRole::FinalOutput)
        } else {
            None
        }
    } else if hash == entry {
        Some(DumpRole::EntryInput)
    } else {
        None
    }
}

/// Writes a bounded debug training-pair capture (`meta.json` + optional raw bytes)
/// when `LARP_DUMP_DENOISER=1`.
pub fn dump_capture(
    hash: &str,
    role: DumpRole,
    groups: [u32; 3],
    bound_info: &str,
    raw_sample: Option<&[u8]>,
) {
    let Some(rt) = RUNTIME.get() else {
        return;
    };
    if !rt.dump_enabled {
        return;
    }
    let frame_id = match role {
        DumpRole::EntryInput => DUMP_FRAME_COUNTER.fetch_add(1, Ordering::Relaxed),
        DumpRole::FinalOutput => DUMP_FRAME_COUNTER.load(Ordering::Relaxed).saturating_sub(1),
    };
    if frame_id >= rt.config.dump_max_frames {
        return;
    }
    let _guard = DUMP_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = rt.config.dump_dir.join(format!("frame_{frame_id:04}"));
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let meta_path = dir.join(format!("{}_meta.json", role.tag()));
    let escaped_info = bound_info.replace('\\', "\\\\").replace('"', "\\\"");
    let meta = format!(
        "{{\n  \"frame\": {frame_id},\n  \"role\": \"{}\",\n  \"hash\": \"{hash}\",\n  \"groups\": [{}, {}, {}],\n  \"sample_bytes\": {},\n  \"bindings\": \"{escaped_info}\"\n}}\n",
        role.tag(),
        groups[0],
        groups[1],
        groups[2],
        raw_sample.map_or(0, <[u8]>::len),
    );
    let _ = std::fs::write(&meta_path, meta);
    if let Some(bytes) = raw_sample
        && !bytes.is_empty()
    {
        // Bound each sample to 16 MiB so debug dumps stay fast.
        let cap = bytes.len().min(16 * 1024 * 1024);
        let _ = std::fs::write(dir.join(role.bin_name()), &bytes[..cap]);
    }
    if frame_id == 0 {
        tracing::info!(
            dir = %dir.display(),
            role = role.tag(),
            hash,
            "LARP_DUMP_DENOISER: wrote denoiser training capture"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_neural_denoiser_toml_single_and_multiline() {
        let sample = r#"
            # Comment line
            entry_hash = "0123456789abcdef"
            skip_hashes = [
                "aaaaaaaaaaaaaaaa", # spatial pass 1
                "bbbbbbbbbbbbbbbb",
                "0123456789abcdef", # duplicate of entry -> stripped
                "not-a-hash",
            ]
            shader = "custom_int8.cs610.dxil"
            weights = "trained_int8.bin"
            dump_dir = "dumps/custom"
            dump_max_frames = 12
        "#;
        let cfg = parse_toml(sample);
        assert_eq!(cfg.entry_hash.as_deref(), Some("0123456789abcdef"));
        assert_eq!(cfg.skip_hashes, vec!["aaaaaaaaaaaaaaaa", "bbbbbbbbbbbbbbbb"]);
        assert_eq!(cfg.shader, "custom_int8.cs610.dxil");
        assert_eq!(cfg.weights, "trained_int8.bin");
        assert_eq!(cfg.dump_dir, PathBuf::from("dumps/custom"));
        assert_eq!(cfg.dump_max_frames, 12);
    }

    #[test]
    fn empty_placeholder_toml_disables_overrides_safely() {
        let sample = r#"
            entry_hash = ""
            skip_hashes = []
        "#;
        let cfg = parse_toml(sample);
        assert!(cfg.entry_hash.is_none());
        assert!(cfg.skip_hashes.is_empty());
    }

    #[test]
    fn fallback_never_skips_when_sm610_inactive() {
        // Without an initialized SM 6.10 host device, `should_skip_compute` must be false.
        assert!(!should_skip_compute("aaaaaaaaaaaaaaaa"));
        assert!(entry_override("0123456789abcdef", "compute").is_none());
    }
}
