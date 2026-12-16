//! RT Bypass (Hemispheric Fallback) shader deployment, HDR calibration `#define`
//! injection, `.manu-backup` preservation/restoration, and `settings.ini` sync.

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};

use crate::{config::LaunchOptions, settings};

pub const HASHES_FILE: &str = "rt_bypass_hashes.json";
const STATE_FILE: &str = ".rt_bypass_state.json";
const CUSTOM_TEMPLATE_FILE: &str = "rt_bypass_template.hlsl";

/// Default hemispheric RTGI fallback compute shader template.
/// Uses linear HDR scaling (`GI_INTENSITY`) and a smooth Reinhard-style soft-clamp
/// (`MAX_GI`) so linear GI output never blows out auto-exposure or bloom.
pub const DEFAULT_HEMISPHERIC_HLSL: &str = r#"// Allan RT Bypass — Hemispheric GI Fallback with Linear HDR Soft-Clamp
// Generated automatically by Allan launcher. Edit rt_bypass_template.hlsl to customize.
#ifndef GI_INTENSITY
#define GI_INTENSITY 0.06
#endif
#ifndef MAX_GI
#define MAX_GI 0.15
#endif

// Bindings follow the title's shader-replace register contract (adjust via
// rt_bypass_template.hlsl if a specific PIX hash uses different SRV/UAV slots).
Texture2D<float4> g_GBufferNormal : register(t0);
RWTexture2D<float4> g_RTGIOutput  : register(u0);

float3 decode_normal(float3 enc) {
    // Supports both [0,1] unorm-encoded and [-1,1] signed normals safely.
    float3 n = (min(enc.x, min(enc.y, enc.z)) < -0.01) ? enc : (enc * 2.0 - 1.0);
    float len2 = dot(n, n);
    return (len2 > 1e-5) ? (n * rsqrt(len2)) : float3(0.0, 1.0, 0.0);
}

float3 soft_clamp_hdr(float3 color, float max_val) {
    float3 c = max(color, 0.0);
    float m = max(max_val, 1e-4);
    // Smooth shoulder compression below `max_val` to avoid harsh clipping & bloom spikes.
    float3 compressed = c / (1.0 + c / m);
    return min(compressed, m);
}

[numthreads(8, 8, 1)]
void main(uint3 tid : SV_DispatchThreadID) {
    uint width = 0, height = 0;
    g_RTGIOutput.GetDimensions(width, height);
    if (tid.x >= width || tid.y >= height) {
        return;
    }

    float3 normalWS = decode_normal(g_GBufferNormal.Load(int3(tid.xy, 0)).xyz);
    // Upward sky weight [0..1] (Y-up or Z-up compatible fallback via dominant vertical axis).
    float up = saturate(normalWS.y * 0.5 + 0.5);

    // Cool sky zenith + warm ground bounce + gentle interior floor to avoid crushed blacks.
    const float3 skyColor      = float3(0.42, 0.58, 0.85);
    const float3 groundBounce  = float3(0.28, 0.24, 0.20);
    const float3 interiorFloor = float3(0.12, 0.12, 0.13);

    float3 hemi = lerp(groundBounce, skyColor, up);
    float3 giLinear = max(hemi, interiorFloor) * (float)GI_INTENSITY;
    float3 giSafe = soft_clamp_hdr(giLinear, (float)MAX_GI);

    g_RTGIOutput[tid.xy] = float4(giSafe, 1.0);
}
"#;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct HashTarget {
    pub hash: String,
    #[serde(default = "default_stage")]
    pub stage: String,
    #[serde(default)]
    pub label: String,
}

fn default_stage() -> String {
    "compute".into()
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct HashConfig {
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub targets: Vec<HashTarget>,
}

impl Default for HashConfig {
    fn default() -> Self {
        Self {
            note: "Add 16-hex PIX shader hashes to replace when RT Bypass (Hemispheric) is enabled. Example: {\"hash\":\"0123456789abcdef\",\"stage\":\"compute\",\"label\":\"RTGI pass\"}".into(),
            targets: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
struct DeployedState {
    files: Vec<PathBuf>,
}

fn is_valid_hash(hash: &str) -> bool {
    hash.len() == 16 && hash.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn stage_profile(stage: &str) -> Option<&'static str> {
    match stage {
        "compute" => Some("cs_6_6"),
        "pixel" => Some("ps_6_6"),
        _ => None,
    }
}

/// Ensures `rt_bypass_hashes.json` exists beside the launcher so users can drop
/// in PIX hashes without recompiling.
pub fn ensure_hashes_file(root: &Path) -> Result<HashConfig> {
    let path = root.join(HASHES_FILE);
    if !path.is_file() {
        let default = HashConfig::default();
        let mut bytes = serde_json::to_vec_pretty(&default)?;
        bytes.push(b'\n');
        settings::atomic_write(&path, &bytes)?;
        return Ok(default);
    }
    let raw = fs::read(&path).with_context(|| format!("Reading {}", path.display()))?;
    let cfg: HashConfig =
        serde_json::from_slice(&raw).with_context(|| format!("Invalid JSON in {}", path.display()))?;
    for t in &cfg.targets {
        ensure!(
            is_valid_hash(&t.hash),
            "Invalid RT Bypass hash '{}' in {} (expected 16 lowercase hex chars)",
            t.hash,
            HASHES_FILE
        );
        ensure!(
            stage_profile(&t.stage).is_some(),
            "Unsupported RT Bypass stage '{}' for hash {} (use compute or pixel)",
            t.stage,
            t.hash
        );
    }
    Ok(cfg)
}

/// Renders the hemispheric HLSL shader source with calibrated HDR `#define`s.
pub fn render_hlsl(root: &Path, gi_intensity: f32, hdr_clamp: f32) -> String {
    let custom = root.join(CUSTOM_TEMPLATE_FILE);
    let body = fs::read_to_string(&custom).unwrap_or_else(|_| DEFAULT_HEMISPHERIC_HLSL.to_owned());
    format!(
        "// Generated by Allan RT Bypass (Hemispheric)\r\n#define GI_INTENSITY {gi_intensity:.4}\r\n#define MAX_GI {hdr_clamp:.4}\r\n\r\n{body}"
    )
}

fn backup_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(".manu-backup");
    PathBuf::from(name)
}

fn write_with_backup(path: &Path, bytes: &[u8]) -> Result<()> {
    let backup = backup_path(path);
    if path.is_file() && !backup.exists() {
        fs::copy(path, &backup)
            .with_context(|| format!("Backing up {} to {}", path.display(), backup.display()))?;
    }
    settings::atomic_write(path, bytes)
}

fn restore_or_remove(path: &Path) -> Result<()> {
    let backup = backup_path(path);
    if backup.is_file() {
        let bytes = fs::read(&backup)
            .with_context(|| format!("Reading backup {}", backup.display()))?;
        settings::atomic_write(path, &bytes)?;
        let _ = fs::remove_file(&backup);
    } else if path.is_file() {
        fs::remove_file(path)
            .with_context(|| format!("Removing generated RT Bypass file {}", path.display()))?;
    }
    Ok(())
}

/// Locates `dxc.exe` (explicit `DXC` env var, `<root>/dxc/dxc.exe`, newest Windows
/// SDK x64 `dxc.exe`, or `PATH`).
pub fn find_dxc(root: &Path) -> Option<PathBuf> {
    if let Some(named) = std::env::var_os("DXC").filter(|v| !v.is_empty()) {
        let p = PathBuf::from(named);
        if p.is_file() {
            return Some(p);
        }
    }
    let bundled = root.join("dxc").join("dxc.exe");
    if bundled.is_file() {
        return Some(bundled);
    }
    #[cfg(windows)]
    {
        let kits = PathBuf::from(r"C:\Program Files (x86)\Windows Kits\10\bin");
        if let Ok(entries) = fs::read_dir(&kits) {
            let mut found: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path().join("x64").join("dxc.exe"))
                .filter(|p| p.is_file())
                .collect();
            found.sort();
            if let Some(newest) = found.pop() {
                return Some(newest);
            }
        }
    }
    None
}

fn compile_hlsl(dxc: &Path, hlsl: &Path, dxil_out: &Path, profile: &str) -> Result<()> {
    let part = dxil_out.with_extension("dxil.part");
    let out = Command::new(dxc)
        .args([
            "-nologo",
            "-T",
            profile,
            "-E",
            "main",
            "-HV",
            "2021",
            "-O3",
            "-Qstrip_reflect",
        ])
        .arg(hlsl)
        .arg("-Fo")
        .arg(&part)
        .output()
        .with_context(|| format!("Running DXC at {}", dxc.display()))?;
    if !out.status.success() {
        let _ = fs::remove_file(&part);
        let stderr = String::from_utf8_lossy(&out.stderr);
        bail!("DXC failed compiling {}: {}", hlsl.display(), stderr.trim());
    }
    let bytes = fs::read(&part)?;
    let _ = fs::remove_file(&part);
    write_with_backup(dxil_out, &bytes)
}

/// Deploys or cleans up RT Bypass replacement shaders in `shader_dir` according to
/// `options.rt_bypass`. Safe to call on config save and immediately before launch.
pub fn sync_shaders(root: &Path, shader_dir: Option<&Path>, options: &LaunchOptions) -> Result<()> {
    let state_path = root.join(STATE_FILE);
    let previous: DeployedState = fs::read(&state_path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();

    if matches!(
        options.rt_bypass.as_str(),
        "off" | "radiance_cascades" | "hybrid_zero_rt" | "hybrid_rt_shadows"
    ) {
        for file in &previous.files {
            restore_or_remove(file)?;
        }
        if state_path.is_file() {
            let _ = fs::remove_file(&state_path);
        }
        return Ok(());
    }

    ensure!(
        options.rt_bypass == "hemispheric",
        "Unsupported RT Bypass mode: {}",
        options.rt_bypass
    );

    let cfg = ensure_hashes_file(root)?;
    let Some(shader_dir) = shader_dir.filter(|p| p.is_dir()) else {
        return Ok(());
    };

    let source = render_hlsl(root, options.rt_bypass_gi_intensity, options.rt_bypass_hdr_clamp);
    let dxc = find_dxc(root);
    let mut active_files = Vec::new();

    for target in &cfg.targets {
        let base = format!("{}.{}", target.hash, target.stage);
        let hlsl_path = shader_dir.join(format!("{base}.hlsl"));
        write_with_backup(&hlsl_path, source.as_bytes())?;
        active_files.push(hlsl_path.clone());

        if let Some(dxc_exe) = dxc.as_deref()
            && let Some(profile) = stage_profile(&target.stage)
        {
            let dxil_path = shader_dir.join(format!("{base}.dxil"));
            compile_hlsl(dxc_exe, &hlsl_path, &dxil_path, profile)?;
            active_files.push(dxil_path);
        }
    }

    // Restore any previously deployed file that is no longer in `targets`.
    for old in &previous.files {
        if !active_files.contains(old) {
            restore_or_remove(old)?;
        }
    }

    let state = DeployedState { files: active_files };
    let mut bytes = serde_json::to_vec_pretty(&state)?;
    bytes.push(b'\n');
    settings::atomic_write(&state_path, &bytes)
}

/// Persists Allan's RT Bypass, HDR calibration, and Neural Denoiser fields into
/// `settings.ini` alongside the title's settings without touching existing keys.
pub fn sync_settings_ini(data_dir: &Path, options: &LaunchOptions) -> Result<()> {
    if data_dir.as_os_str().is_empty() {
        return Ok(());
    }
    let path = settings::path(data_dir);
    let text = settings::read_optional(&path)?;
    let updated = rewrite_allan_keys(&text, options);
    if updated != text {
        settings::atomic_write(&path, updated.as_bytes())?;
    }
    Ok(())
}

fn rewrite_allan_keys(text: &str, options: &LaunchOptions) -> String {
    let mut pairs: Vec<(&str, String)> = vec![
        ("rt_bypass", options.rt_bypass.clone()),
        (
            "rt_bypass_gi_intensity",
            format!("{:.4}", options.rt_bypass_gi_intensity),
        ),
        (
            "rt_bypass_hdr_clamp",
            format!("{:.4}", options.rt_bypass_hdr_clamp),
        ),
        (
            "skip_rt_build",
            if options.skip_rt_build { "on" } else { "off" }.into(),
        ),
        (
            "neural_denoiser",
            if options.neural_denoiser { "on" } else { "off" }.into(),
        ),
        (
            "neural_radiance_cache",
            if options.neural_radiance_cache { "on" } else { "off" }.into(),
        ),
        ("vrs_mode", options.vrs_mode.clone()),
        (
            "offload_cold_l0",
            if options.offload_cold_l0 { "on" } else { "off" }.into(),
        ),
        ("frame_pacing", options.frame_pacing.clone()),
        (
            "frame_pacing_offset_ms",
            format!("{:.2}", options.frame_pacing_offset_ms),
        ),
        ("rt_half_rate", options.rt_half_rate.clone()),
        (
            "rt_skip_far",
            if options.rt_skip_far { "on" } else { "off" }.into(),
        ),
        ("city_governor", options.city_governor.clone()),
        (
            "rt_max_dist",
            if options.rt_max_dist == "off" {
                "off".into()
            } else {
                format!("{}m", options.rt_max_dist)
            },
        ),
        ("rt_foliage", options.rt_foliage.clone()),
        (
            "downgrade_fp16_rt",
            if options.downgrade_fp16_rt { "on" } else { "off" }.into(),
        ),
        (
            "async_compute",
            if options.async_compute { "on" } else { "off" }.into(),
        ),
        ("volumetrics_half_rate", "off".into()),
    ];
    match options.foliage_preset.as_str() {
        "balanced" => {
            pairs.extend([
                ("tree_tessellation_enabled", "off".into()),
                ("shadow_alpha_tinted_shadows", "off".into()),
                ("directional_screen_space_shadow_quality", "0".into()),
                ("shadow_grass_shadows", "low".into()),
            ]);
        }
        "performance" => {
            pairs.extend([
                ("tree_tessellation_enabled", "off".into()),
                ("tree_quality", "low".into()),
                ("shadow_alpha_shadow_quality", "low".into()),
                ("shadow_alpha_tinted_shadows", "off".into()),
                ("directional_screen_space_shadow_quality", "0".into()),
                ("shadow_grass_shadows", "low".into()),
                ("grass_lod", "0.5".into()),
                ("bvh_quality", "low".into()),
                ("imposter_quality", "low".into()),
            ]);
        }
        _ => {}
    }
    // AURA (nogueiraaaabb v1.0.3) safe GTX 1660 / 6-8 GB performance tips
    // applied automatically to both 1660 No-RT (S) and 1660 RT On (S).
    if matches!(options.console.as_str(), "series-s-1660" | "series-s-1660-rt") {
        let mut upsert = |k: &'static str, v: &'static str| {
            if let Some(existing) = pairs.iter_mut().find(|(name, _)| *name == k) {
                existing.1 = v.into();
            } else {
                pairs.push((k, v.into()));
            }
        };
        for (k, v) in [
            ("vehicle_hd_count", "1"),
            ("decal_quality", "low"),
            ("lod_scale", "0.5"),
            ("max_tex_upgrades_per_frame", "20"),
            ("small_cull_threshold", "2"),
            ("ssro_sample_count", "1"),
            ("tree_quality", "low"),
            ("imposter_quality", "low"),
            ("grass_lod", "0.25"),
            ("bvh_quality", "low"),
            ("shadow_grass_shadows", "low"),
            ("shadow_long_shadows", "off"),
            ("shadow_particle_shadows", "off"),
            ("reflection_quality", "low"),
            ("mirror_quality", "low"),
            ("volumetrics_quality", "low"),
            ("volumetrics_lighting_quality", "low"),
            ("water_quality", "low"),
            ("water_lighting_quality", "low"),
            ("water_simulation_quality", "low"),
            ("subsurface_scatter_quality", "low"),
            ("particle_quality", "low"),
            ("map_msaa", "off"),
            ("lens_flares_screen_res_div_exponent", "2"),
            ("ped_prop_max_texture_quality", "low"),
            ("decoration_resolution_shift", "1"),
            ("world_height_shadow_quality", "1"),
        ] {
            upsert(k, v);
        }
        if options.console == "series-s-1660-rt" {
            // Keep GI high for zero RT shadow flickering, and ensure RT Bypass/Skip are off.
            upsert("global_illumination_quality", "high");
            upsert("rt_bypass", "off");
            upsert("skip_rt_build", "off");
        } else {
            upsert("skip_rt_build", "on");
        }
    }

    // Allan Bestia 1 / Bestia 2 / Bestia 3 dedicated turbo profiles (Series S lean targets).
    if matches!(options.console.as_str(), "bestia-1" | "bestia-2" | "bestia-3") {
        let mut upsert = |k: &'static str, v: &'static str| {
            if let Some(existing) = pairs.iter_mut().find(|(name, _)| *name == k) {
                existing.1 = v.into();
            } else {
                pairs.push((k, v.into()));
            }
        };
        match options.console.as_str() {
            // Bestia 1: Full Hardware RT + DLSS 4.5 Ray Reconstruction + IR Spatial Denoiser Bypass.
            "bestia-1" => {
                for (k, v) in [
                    ("global_illumination_quality", "high"),
                    ("ray_reconstruction", "on"),
                    ("rt_bypass", "off"),
                    ("skip_rt_build", "off"),
                    ("rt_skip_far", "on"),
                    ("rt_foliage", "auto"),
                    ("vrs_mode", "edge-locked"),
                    ("upscaler_sharpener", "clarity"),
                    ("upscaler_sharpening", "0.5"),
                    ("lod_scale", "0.75"),
                    ("grass_lod", "0.6"),
                    ("tree_tessellation_enabled", "off"),
                    ("shadow_alpha_tinted_shadows", "off"),
                    ("shadow_long_shadows", "off"),
                    ("bvh_quality", "low"),
                    ("reflex", "on+boost"),
                ] {
                    upsert(k, v);
                }
            }
            // Bestia 2: Allan Hybrid Zero-RT 2.0 (Radiance Cascades v2 + Native Half-Res Glossy SSR + Contact Shadows).
            "bestia-2" => {
                for (k, v) in [
                    ("rt_bypass", "hybrid_zero_rt"),
                    ("rt_bypass_gi_intensity", "0.1000"),
                    ("rt_bypass_hdr_clamp", "0.2400"),
                    ("skip_rt_build", "on"),
                    ("ray_reconstruction", "off"),
                    ("volumetrics_half_rate", "off"),
                    ("vrs_mode", "edge-locked"),
                    ("upscaler_sharpener", "clarity"),
                    ("upscaler_sharpening", "0.55"),
                    ("lod_scale", "0.75"),
                    ("water_quality", "medium"),
                    ("decal_quality", "medium"),
                    ("grass_lod", "0.55"),
                    ("tree_tessellation_enabled", "off"),
                    ("shadow_alpha_tinted_shadows", "off"),
                    ("bvh_quality", "low"),
                    ("reflex", "on+boost"),
                ] {
                    upsert(k, v);
                }
            }
            // Bestia 3: Maximum FPS Overdrive (Hybrid Zero-RT 2.0 + R11G11B10F HDR + Downtown Crusher; sky froxels full-rate for zero flicker).
            "bestia-3" => {
                for (k, v) in [
                    ("rt_bypass", "hybrid_zero_rt"),
                    ("rt_bypass_gi_intensity", "0.1000"),
                    ("rt_bypass_hdr_clamp", "0.2400"),
                    ("skip_rt_build", "on"),
                    ("ray_reconstruction", "off"),
                    ("downgrade_fp16_rt", "on"),
                    ("volumetrics_half_rate", "off"),
                    ("vrs_mode", "edge-locked"),
                    ("city_governor", "auto"),
                    ("upscaler_sharpener", "clarity"),
                    ("upscaler_sharpening", "0.6"),
                    ("lod_scale", "0.6"),
                    ("grass_lod", "0.35"),
                    ("tree_quality", "low"),
                    ("tree_tessellation_enabled", "off"),
                    ("imposter_quality", "low"),
                    ("bvh_quality", "low"),
                    ("shadow_alpha_shadow_quality", "low"),
                    ("shadow_alpha_tinted_shadows", "off"),
                    ("shadow_grass_shadows", "low"),
                    ("shadow_long_shadows", "off"),
                    ("shadow_particle_shadows", "off"),
                    ("volumetrics_quality", "low"),
                    ("volumetrics_lighting_quality", "low"),
                    ("reflection_quality", "low"),
                    ("mirror_quality", "low"),
                    ("water_quality", "low"),
                    ("particle_quality", "low"),
                    ("subsurface_scatter_quality", "low"),
                    ("small_cull_threshold", "2"),
                    ("reflex", "on+boost"),
                ] {
                    upsert(k, v);
                }
            }
            _ => {}
        }
    }

    let newline = if text.contains("\r\n") || text.is_empty() {
        "\r\n"
    } else {
        "\n"
    };
    let mut out: Vec<String> = Vec::new();
    let mut seen = vec![false; pairs.len()];

    for line in text.lines() {
        let trimmed = line.trim();
        let mut replaced = false;
        if !trimmed.starts_with([';', '#', '['])
            && let Some((k, _)) = trimmed.split_once('=')
        {
            let key = k.trim();
            for (idx, (name, val)) in pairs.iter().enumerate() {
                if key.eq_ignore_ascii_case(name) {
                    if !seen[idx] {
                        out.push(format!("{name} = {val}"));
                        seen[idx] = true;
                    }
                    replaced = true;
                    break;
                }
            }
        }
        if !replaced {
            out.push(line.to_owned());
        }
    }

    for (idx, (name, val)) in pairs.iter().enumerate() {
        if !seen[idx] {
            out.push(format!("{name} = {val}"));
        }
    }

    let mut joined = out.join(newline);
    if !joined.is_empty() {
        joined.push_str(newline);
    }
    joined
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_calibrated_hdr_defines() {
        let dir = tempfile::tempdir().unwrap();
        let hlsl = render_hlsl(dir.path(), 0.08, 0.20);
        assert!(hlsl.contains("#define GI_INTENSITY 0.0800"));
        assert!(hlsl.contains("#define MAX_GI 0.2000"));
        assert!(hlsl.contains("soft_clamp_hdr"));
    }

    #[test]
    fn deploys_with_backup_and_restores_cleanly_on_off() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("allan");
        let shaders = root.join("shader-replace");
        fs::create_dir_all(&shaders).unwrap();

        let existing_hlsl = shaders.join("0123456789abcdef.compute.hlsl");
        fs::write(&existing_hlsl, b"// original shader").unwrap();

        let cfg = HashConfig {
            note: String::new(),
            targets: vec![
                HashTarget {
                    hash: "0123456789abcdef".into(),
                    stage: "compute".into(),
                    label: "existing".into(),
                },
                HashTarget {
                    hash: "fedcba9876543210".into(),
                    stage: "compute".into(),
                    label: "new".into(),
                },
            ],
        };
        fs::write(root.join(HASHES_FILE), serde_json::to_vec_pretty(&cfg).unwrap()).unwrap();

        let mut opts = LaunchOptions {
            rt_bypass: "hemispheric".into(),
            rt_bypass_gi_intensity: 0.09,
            rt_bypass_hdr_clamp: 0.18,
            ..Default::default()
        };
        sync_shaders(&root, Some(&shaders), &opts).unwrap();

        assert!(backup_path(&existing_hlsl).is_file());
        assert_eq!(fs::read(backup_path(&existing_hlsl)).unwrap(), b"// original shader");
        let deployed = fs::read_to_string(&existing_hlsl).unwrap();
        assert!(deployed.contains("#define GI_INTENSITY 0.0900"));
        assert!(deployed.contains("#define MAX_GI 0.1800"));
        let new_hlsl = shaders.join("fedcba9876543210.compute.hlsl");
        assert!(new_hlsl.is_file());
        assert!(!backup_path(&new_hlsl).exists());

        opts.rt_bypass = "off".into();
        sync_shaders(&root, Some(&shaders), &opts).unwrap();

        assert_eq!(fs::read(&existing_hlsl).unwrap(), b"// original shader");
        assert!(!backup_path(&existing_hlsl).exists());
        assert!(!new_hlsl.exists());
    }

    #[test]
    fn settings_ini_sync_preserves_existing_keys_and_updates_allan_fields() {
        let initial = "# header\r\nupscaler = dlss\r\nrt_bypass = off\r\n";
        let opts = LaunchOptions {
            console: "series-s".into(),
            foliage_preset: "off".into(),
            rt_bypass: "hemispheric".into(),
            rt_bypass_gi_intensity: 0.06,
            rt_bypass_hdr_clamp: 0.15,
            neural_denoiser: true,
            ..Default::default()
        };
        let out = rewrite_allan_keys(initial, &opts);
        assert!(out.contains("# header\r\nupscaler = dlss\r\n"));
        assert!(out.contains("rt_bypass = hemispheric\r\n"));
        assert!(out.contains("rt_bypass_gi_intensity = 0.0600\r\n"));
        assert!(out.contains("rt_bypass_hdr_clamp = 0.1500\r\n"));
        assert!(out.contains("neural_denoiser = on\r\n"));
        assert!(out.contains("volumetrics_half_rate = off\r\n"));
        assert!(!out.contains("tree_tessellation_enabled"));

        let fg_opts = LaunchOptions {
            foliage_preset: "performance".into(),
            ..Default::default()
        };
        let fg_out = rewrite_allan_keys(initial, &fg_opts);
        assert!(fg_out.contains("tree_tessellation_enabled = off\r\n"));
        assert!(fg_out.contains("tree_quality = low\r\n"));
        assert!(fg_out.contains("shadow_alpha_shadow_quality = low\r\n"));
        assert!(fg_out.contains("directional_screen_space_shadow_quality = 0\r\n"));
        assert!(fg_out.contains("bvh_quality = low\r\n"));
    }
}
