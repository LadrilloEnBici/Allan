//! RTGI & Denoiser compute-dispatch hash and binding scanner.
//!
//! Provides two zero-overhead-when-off workflows so users never have to hunt
//! blindly through multi-gigabyte PIX captures:
//! 1. **Offline CLI (`vodka scan-rtgi`)**: lists all known GTA VI ray-tracing
//!    `WALKERS` and denoiser hashes categorized by role (`RTGI_ScreenProbes`,
//!    `RTGI_IrradianceCache`, `RT_Reflections`, `RT_Shadows`, `Denoiser`), checks
//!    which hashes exist in `shader-replace/` and `LARP_CACHE_DIR/shaders/`, and
//!    writes `rtgi_scan_report.json`.
//! 2. **Live Runtime Scanner (`LARP_SCAN_RTGI=1`)**: observes compute dispatches
//!    for the first 120 gameplay frames in `draw.rs`, recording each hash's grid
//!    size, call frequency, root-table / SRV / UAV counts, and RTAS usage, then
//!    emits `rtgi_scan_report.json` with ranked RTGI & denoiser candidates.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

/// Known GTA VI ray-tracing and denoiser compute shader catalog:
/// `(16-hex hash, role, name)`.
pub const KNOWN_RT_SHADERS: [(&str, &str, &str); 14] = [
    ("f22a76fcb967ee59", "RTGI_ScreenProbes", "ScreenProbes_TraceRays_RayBinning_BVH_Mixed_ShaderBinning_WithFar"),
    ("b58eb3ca6ee46427", "RTGI_IrradianceCache", "IrradianceCache_GatherVBuffer_WithFar"),
    ("f607780aa8e502d0", "RTGI_IrradianceCache", "IrradianceCache_ShadowTrace_WithFar"),
    ("6d7fe7745ab9c6d8", "RT_Reflections", "RaytraceVBuffer_RayBinning_ShaderBinning_Mixed_WithFar"),
    ("3592426e3e9142d8", "RT_VBuffer", "Primary_GatherVBuffer_WithFar"),
    ("36f04a4ed0ad1d9b", "RT_VBuffer", "GatherAlphaVBuffer_WithFar"),
    ("0873f80dd84a3c5c", "RT_Shadows", "RaytraceShadows_Mixed"),
    ("559d9f0184e15fe3", "RT_Shadows", "TraceShadowRays_Checkerboard"),
    ("32ed072b9f845048", "RT_Shadows", "LaserLightShadowRaytracing"),
    ("17829ac71aab4e8d", "RT_DistantShadows", "RTDistantShadowTraceTemporalUpsample4X32_Tiled"),
    ("a1b20bc47e3c9597", "RT_DistantShadows", "RTDistantShadowTrace32_Tiled"),
    ("afeea48bbb9913ad", "RT_DistantShadows", "RTDistantShadowTraceLeakPlugTemporalUpsample4X32_Tiled"),
    ("e8c962358d862e3f", "RT_DistantShadows", "RTDistantShadowTraceLeakPlug32_Tiled"),
    ("0ea6fac38d096770", "Denoiser_Shadows", "DenoiseShadowMaskLDSPacked"),
];

/// Looks up a hash in [`KNOWN_RT_SHADERS`], returning `(role, name)`.
pub fn lookup_known(hash: &str) -> Option<(&'static str, &'static str)> {
    KNOWN_RT_SHADERS
        .iter()
        .find(|(h, _, _)| h.eq_ignore_ascii_case(hash))
        .map(|(_, role, name)| (*role, *name))
}

/// Whether `LARP_SCAN_RTGI=1` is enabled for this run.
pub fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        matches!(
            std::env::var("LARP_SCAN_RTGI").as_deref().map(str::trim),
            Ok("1" | "true" | "TRUE" | "on" | "ON" | "yes")
        )
    })
}

const SCAN_FRAMES: u64 = 120;

#[derive(Clone, Debug)]
struct ObservedDispatch {
    calls: u64,
    last_frame: u64,
    max_grid: [u32; 3],
    tables: usize,
    root_srvs: usize,
    root_uavs: usize,
    has_rtas: bool,
    stores_images: bool,
}

struct Scanner {
    start_frame: Option<u64>,
    flushed: bool,
    entries: BTreeMap<String, ObservedDispatch>,
}

static SCANNER: Mutex<Option<Scanner>> = Mutex::new(None);
static FLUSHED: AtomicBool = AtomicBool::new(false);
static TOTAL_OBSERVED: AtomicU64 = AtomicU64::new(0);

/// Fast-path observation hook called from `draw.rs` on compute dispatches when
/// [`enabled()`] is true. Costs one relaxed atomic read after the scan window ends.
#[allow(clippy::too_many_arguments)]
pub(crate) fn observe(
    hash: &str,
    grid: [u32; 3],
    tables: usize,
    root_srvs: usize,
    root_uavs: usize,
    has_rtas: bool,
    stores_images: bool,
) {
    if !enabled() || FLUSHED.load(Relaxed) {
        return;
    }
    let frame = crate::frame::current();
    if frame == 0 {
        return;
    }
    TOTAL_OBSERVED.fetch_add(1, Relaxed);
    let report = {
        let mut guard = SCANNER.lock().unwrap_or_else(|e| e.into_inner());
        let sc = guard.get_or_insert_with(|| Scanner {
            start_frame: None,
            flushed: false,
            entries: BTreeMap::new(),
        });
        if sc.flushed {
            return;
        }
        let first = *sc.start_frame.get_or_insert(frame);
        let entry = sc.entries.entry(hash.to_owned()).or_insert(ObservedDispatch {
            calls: 0,
            last_frame: frame,
            max_grid: grid,
            tables,
            root_srvs,
            root_uavs,
            has_rtas,
            stores_images,
        });
        entry.calls += 1;
        entry.last_frame = frame;
        entry.max_grid = [
            entry.max_grid[0].max(grid[0]),
            entry.max_grid[1].max(grid[1]),
            entry.max_grid[2].max(grid[2]),
        ];
        entry.has_rtas |= has_rtas;
        entry.stores_images |= stores_images;

        if frame < first + SCAN_FRAMES {
            return;
        }
        sc.flushed = true;
        FLUSHED.store(true, Relaxed);
        format_runtime_json(first, frame, &sc.entries)
    };

    let out_path = report_output_path();
    match std::fs::write(&out_path, report.as_bytes()) {
        Ok(()) => {
            tracing::info!(
                path = %out_path.display(),
                dispatches = TOTAL_OBSERVED.load(Relaxed),
                "rtgi scanner: wrote live compute dispatch & binding report"
            );
        }
        Err(error) => {
            tracing::warn!(
                path = %out_path.display(),
                %error,
                "rtgi scanner: failed writing report"
            );
        }
    }
}

fn report_output_path() -> PathBuf {
    if let Some(dir) = std::env::var_os("LARP_SCAN_RTGI_OUT").filter(|v| !v.is_empty()) {
        return PathBuf::from(dir);
    }
    std::env::current_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join("rtgi_scan_report.json")
}

fn format_runtime_json(
    first_frame: u64,
    last_frame: u64,
    entries: &BTreeMap<String, ObservedDispatch>,
) -> String {
    let mut ranked: Vec<(&String, &ObservedDispatch)> = entries.iter().collect();
    ranked.sort_by(|(ha, a), (hb, b)| {
        let ka = lookup_known(ha).is_some();
        let kb = lookup_known(hb).is_some();
        kb.cmp(&ka)
            .then_with(|| b.has_rtas.cmp(&a.has_rtas))
            .then_with(|| b.stores_images.cmp(&a.stores_images))
            .then_with(|| b.calls.cmp(&a.calls))
    });

    let mut out = String::with_capacity(4096);
    let _ = writeln!(out, "{{");
    let _ = writeln!(out, "  \"mode\": \"runtime\",");
    let _ = writeln!(out, "  \"frames_captured\": [{first_frame}, {last_frame}],");
    let _ = writeln!(out, "  \"total_unique_compute_shaders\": {},", ranked.len());
    let _ = writeln!(out, "  \"candidates\": [");
    let limit = ranked.len().min(96);
    for (idx, (hash, info)) in ranked.into_iter().take(limit).enumerate() {
        let (role, name) = lookup_known(hash).unwrap_or((
            if info.has_rtas {
                "Unknown_RayQuery"
            } else if info.stores_images && info.max_grid[0] >= 60 && info.max_grid[1] >= 30 {
                "ScreenSpace_Compute_Candidate"
            } else {
                "Compute"
            },
            "",
        ));
        let comma = if idx + 1 < limit { "," } else { "" };
        let _ = writeln!(
            out,
            "    {{\"hash\":\"{hash}\",\"role\":\"{role}\",\"name\":\"{name}\",\"calls\":{},\"max_grid\":[{},{},{}],\"tables\":{},\"root_srvs\":{},\"root_uavs\":{},\"has_rtas\":{},\"stores_images\":{}}}{comma}",
            info.calls,
            info.max_grid[0],
            info.max_grid[1],
            info.max_grid[2],
            info.tables,
            info.root_srvs,
            info.root_uavs,
            info.has_rtas,
            info.stores_images,
        );
    }
    let _ = writeln!(out, "  ]");
    let _ = writeln!(out, "}}");
    out
}

/// Offline scan used by `vodka scan-rtgi`: inspects `shader_replace` and
/// `cache_dir/shaders` against [`KNOWN_RT_SHADERS`], returning a formatted
/// summary and JSON payload.
pub fn offline_scan(shader_replace: Option<&Path>, cache_dir: Option<&Path>) -> (String, String) {
    let mut text = String::new();
    let mut json = String::new();
    let _ = writeln!(text, "Allan RTGI & Denoiser Shader Catalog ({} known hashes):", KNOWN_RT_SHADERS.len());
    let _ = writeln!(json, "{{");
    let _ = writeln!(json, "  \"mode\": \"offline_catalog\",");
    let _ = writeln!(json, "  \"known_rt_shaders\": [");

    for (idx, (hash, role, name)) in KNOWN_RT_SHADERS.iter().enumerate() {
        let in_replace = shader_replace.is_some_and(|dir| {
            dir.join(format!("{hash}.compute.dxil")).is_file()
                || dir.join(format!("{hash}.compute.hlsl")).is_file()
        });
        let in_cache = cache_dir.is_some_and(|dir| {
            let shaders = dir.join("shaders");
            shaders.join(format!("{hash}.compute.dxil")).is_file()
                || shaders.join(format!("{hash}.dxil")).is_file()
                || dir.join(format!("{hash}.compute.dxil")).is_file()
        });
        let _ = writeln!(
            text,
            "  {hash}  {role:<20}  replace={:<5}  cache={:<5}  {name}",
            in_replace, in_cache
        );
        let comma = if idx + 1 < KNOWN_RT_SHADERS.len() { "," } else { "" };
        let _ = writeln!(
            json,
            "    {{\"hash\":\"{hash}\",\"role\":\"{role}\",\"name\":\"{name}\",\"in_replace\":{in_replace},\"in_cache\":{in_cache}}}{comma}"
        );
    }
    let _ = writeln!(json, "  ]");
    let _ = writeln!(json, "}}");
    (text, json)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_catalog_includes_screen_probes_and_irradiance_cache() {
        let (role, name) = lookup_known("f22a76fcb967ee59").expect("screen probes hash");
        assert_eq!(role, "RTGI_ScreenProbes");
        assert!(name.contains("ScreenProbes"));
        assert_eq!(lookup_known("b58eb3ca6ee46427").unwrap().0, "RTGI_IrradianceCache");
        assert_eq!(lookup_known("0ea6fac38d096770").unwrap().0, "Denoiser_Shadows");
        assert!(lookup_known("0000000000000000").is_none());
    }

    #[test]
    fn offline_scan_reports_replace_and_valid_json() {
        let dir = std::env::temp_dir().join(format!("allan_rtgi_scan_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("f22a76fcb967ee59.compute.hlsl"), b"// test").unwrap();
        let (summary, json) = offline_scan(Some(&dir), None);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(summary.contains("f22a76fcb967ee59"));
        assert!(summary.contains("replace=true"));
        assert!(json.contains("\"in_replace\":true"));
        assert!(json.contains("\"RTGI_ScreenProbes\""));
    }
}
