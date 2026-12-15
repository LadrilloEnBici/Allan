//! Hardware-aware Auto-Config (`balanced` and `high_fps` presets).
//!
//! Reads the PC's actual GPU model, VRAM, and CPU core count via `hardware::detect()`
//! and produces a tailored, glitch-free `Config` + `settings.ini` update:
//! - Never lowers `global_illumination_quality` (kept at `high`) or the RT/cascade
//!   shadow keys that cause temporal shadow flickering.
//! - Never enables `rt_half_rate` (known visual artifacts).

use std::collections::BTreeMap;

use anyhow::{Result, bail};
use serde::Serialize;

use crate::{config::Config, hardware::Hardware, settings::Values};

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoConfigResult {
    pub config: Config,
    pub settings: Values,
    pub summary: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Balanced,
    HighFps,
}

impl Mode {
    pub fn parse(raw: &str) -> Result<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "balanced" | "medium" => Ok(Self::Balanced),
            "high_fps" | "high-fps" | "performance" | "max" => Ok(Self::HighFps),
            other => bail!("Unsupported auto-config mode '{other}'"),
        }
    }
}

fn gpu_flags(name: &str) -> (bool, bool, bool, bool, bool) {
    let low = name.to_ascii_lowercase();
    let nvidia = low.contains("nvidia") || low.contains("geforce") || low.contains("rtx") || low.contains("gtx");
    let rtx20 = low.contains("rtx 20");
    let rtx30 = low.contains("rtx 30");
    let rtx40_50 = low.contains("rtx 40") || low.contains("rtx 50");
    let no_rt_hw = low.contains("gtx 16") || low.contains("gtx 10") || low.contains("rx 5");
    (nvidia, rtx20, rtx30, rtx40_50, no_rt_hw)
}

/// Computes a tailored `Config` + `settings.ini` delta for `hw` and `mode`.
pub fn build_profile(base_config: &Config, hw: &Hardware, mode: Mode) -> (Config, Values, String) {
    let mut cfg = base_config.clone();
    let mut ini: Values = BTreeMap::new();

    let gpu_name = hw.gpu.as_deref().unwrap_or("Unknown GPU");
    let vram_gb = hw
        .vram_bytes
        .map(|b| (b as f64) / (1024.0 * 1024.0 * 1024.0))
        .unwrap_or(8.0);
    let (nvidia, rtx20, rtx30, rtx40_50, no_rt_hw) = gpu_flags(gpu_name);

    let tight_6gb = vram_gb <= 6.6;
    let tier_8gb = !tight_6gb && vram_gb <= 9.5;
    let tier_12gb = !tight_6gb && !tier_8gb && vram_gb <= 13.5;

    // Never enable artifact-prone switches.
    cfg.launch.rt_half_rate = "off".into();
    cfg.launch.rt_bypass = "off".into();
    cfg.launch.rt_max_dist = "off".into();
    cfg.launch.prioritize_ram = false;
    cfg.launch.offload_cold_l0 = true;
    cfg.launch.subrender_workers = if hw.logical_cores >= 8 { 8 } else { 5 };
    cfg.launch.async_compute = false;

    // Upscaler selection by vendor.
    if nvidia && !no_rt_hw {
        ini.insert("upscaler".into(), "dlss".into());
        cfg.launch.dlss_preset = if rtx20 || (rtx30 && mode == Mode::HighFps) {
            "E".into()
        } else {
            "K".into()
        };
    } else {
        ini.insert("upscaler".into(), "fsr".into());
    }

    // Always keep GI high so RT shadows never flicker, and keep console VRS off
    // so title-side coarse shading never creates 16x16 blocky asphalt tiles.
    ini.insert("global_illumination_quality".into(), "high".into());
    ini.insert("vrs_enabled".into(), "off".into());
    ini.insert("rt_half_rate".into(), "off".into());
    ini.insert("rt_bypass".into(), "off".into());
    ini.insert("heat_haze".into(), "off".into());
    ini.insert("motion_blur".into(), "off".into());
    ini.insert("depth_of_field".into(), "off".into());

    if tight_6gb || no_rt_hw {
        cfg.launch.console = "series-s-1660".into();
        cfg.launch.stream_budget = Some(2048);
        cfg.launch.vram_guard = "balanced".into();
        cfg.launch.foliage_preset = if mode == Mode::HighFps { "performance" } else { "balanced" }.into();
        cfg.launch.xess_frame_generation = "off".into();
        cfg.launch.xess_target_30_fps = false;
        ini.insert("texture_detail".into(), "2 levels down".into());
        ini.insert(
            "upscaler_mode".into(),
            if mode == Mode::HighFps { "balanced" } else { "quality" }.into(),
        );
        ini.insert("frame_rate".into(), "30".into());
    } else if tier_8gb {
        cfg.launch.console = "series-s".into();
        cfg.launch.stream_budget = Some(2560);
        cfg.launch.card_budget = None;
        cfg.launch.kept_mips_mb = None;
        cfg.launch.vram_guard = "balanced".into();
        cfg.launch.foliage_preset = if mode == Mode::HighFps { "performance" } else { "balanced" }.into();
        ini.insert(
            "texture_detail".into(),
            if mode == Mode::HighFps || rtx20 { "2 levels down" } else { "1 level down" }.into(),
        );
        ini.insert(
            "upscaler_mode".into(),
            if mode == Mode::HighFps { "balanced" } else { "quality" }.into(),
        );
        ini.insert("frame_rate".into(), "30".into());
        if rtx20 || rtx30 {
            cfg.launch.xess_frame_generation = "2x".into();
            cfg.launch.xess_target_30_fps = true;
            ini.insert("frame_generation".into(), "2x".into());
            ini.insert("frame_generator".into(), "dlss".into());
            ini.insert("reflex".into(), "on".into());
        }
    } else if tier_12gb {
        cfg.launch.console = if mode == Mode::HighFps { "series-s" } else { "series-x" }.into();
        cfg.launch.stream_budget = Some(3584);
        cfg.launch.vram_guard = "off".into();
        cfg.launch.foliage_preset = if mode == Mode::HighFps { "balanced" } else { "off" }.into();
        ini.insert("texture_detail".into(), "default".into());
        ini.insert("upscaler_mode".into(), "quality".into());
        ini.insert("frame_rate".into(), "60".into());
        if rtx40_50 {
            cfg.launch.xess_frame_generation = "off".into();
            cfg.launch.xess_target_30_fps = false;
            ini.insert("frame_generation".into(), "2x".into());
            ini.insert("frame_generator".into(), "dlss".into());
            ini.insert("reflex".into(), "on".into());
        }
    } else {
        // 16 GB+ enthusiast tier
        cfg.launch.console = "series-x".into();
        cfg.launch.stream_budget = None;
        cfg.launch.vram_guard = "off".into();
        cfg.launch.foliage_preset = "off".into();
        cfg.launch.xess_frame_generation = "off".into();
        cfg.launch.xess_target_30_fps = false;
        ini.insert("texture_detail".into(), "default".into());
        ini.insert("upscaler_mode".into(), "quality".into());
        ini.insert("frame_rate".into(), "60".into());
    }

    if mode == Mode::HighFps {
        // Safe, flicker-free RAGE 9 GPU relief keys.
        for (k, v) in [
            ("bvh_quality", "low"),
            ("reflection_quality", "low"),
            ("mirror_quality", "low"),
            ("ssro_sample_count", "1"),
            ("alpha_transmission", "low"),
            ("volumetrics_quality", "low"),
            ("volumetrics_lighting_quality", "low"),
            ("volumetrics_raymarch_resolution_unclamped", "off"),
            ("water_quality", "low"),
            ("water_lighting_quality", "low"),
            ("water_simulation_quality", "low"),
            ("water_surface_wave_sim_quality", "low"),
            ("water_tessellation_quality", "low"),
            ("water_reflection_res_x", "512"),
            ("water_reflection_res_y", "256"),
            ("shadow_long_shadows", "off"),
            ("shadow_particle_shadows", "off"),
            ("tessellation", "low"),
            ("pom_quality", "low"),
            ("deepsurface_quality", "low"),
            ("subsurface_scatter_quality", "low"),
            ("hair_simulation_quality", "low"),
            ("particle_quality", "low"),
            ("decal_quality", "low"),
            ("vehicle_hd_count", "1"),
            ("lod_scale", "0.5"),
            ("max_tex_upgrades_per_frame", "20"),
            ("small_cull_threshold", "2"),
            ("draw_scale", if tight_6gb || tier_8gb { "80%" } else { "90%" }),
        ] {
            ini.insert(k.into(), v.into());
        }
    } else {
        // Balanced mode: crisp visuals with moderate GPU relief.
        for (k, v) in [
            ("bvh_quality", "medium"),
            ("reflection_quality", "medium"),
            ("mirror_quality", "medium"),
            ("ssro_sample_count", "2"),
            ("volumetrics_quality", "medium"),
            ("volumetrics_raymarch_resolution_unclamped", "off"),
            ("water_quality", "medium"),
            ("shadow_long_shadows", "off"),
            ("shadow_particle_shadows", "off"),
            ("draw_scale", if tight_6gb || tier_8gb { "85%" } else { "100%" }),
        ] {
            ini.insert(k.into(), v.into());
        }
    }

    let mode_label = match mode {
        Mode::Balanced => "Balanced",
        Mode::HighFps => "High FPS (Safe)",
    };
    let summary = format!(
        "Applied {mode_label} for {gpu_name} ({vram_gb:.0} GB, {}T): console={}, DLSS={}, foliage={}, GI=high (flicker-safe).",
        hw.logical_cores,
        cfg.launch.console,
        cfg.launch.dlss_preset,
        cfg.launch.foliage_preset,
    );
    (cfg, ini, summary)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rtx_2060_super_8gb_high_fps_keeps_gi_high_and_avoids_flicker_keys() {
        let hw = Hardware {
            gpu: Some("NVIDIA GeForce RTX 2060 SUPER".into()),
            vram_bytes: Some(8 * 1024 * 1024 * 1024),
            logical_cores: 12,
            os: "Windows 11".into(),
            ..Default::default()
        };
        let (cfg, ini, summary) = build_profile(&Config::default(), &hw, Mode::HighFps);
        assert_eq!(cfg.launch.console, "series-s");
        assert_eq!(cfg.launch.dlss_preset, "E");
        assert_eq!(cfg.launch.foliage_preset, "performance");
        assert_eq!(cfg.launch.rt_half_rate, "off");
        assert_eq!(ini.get("global_illumination_quality").map(String::as_str), Some("high"));
        assert_eq!(ini.get("vrs_enabled").map(String::as_str), Some("off"));
        assert!(!ini.contains_key("rt_directional_shadows"));
        assert!(!ini.contains_key("shadow_soft_shadows"));
        assert!(summary.contains("High FPS (Safe)"));
    }

    #[test]
    fn gtx_1660_6gb_selects_series_s_1660_nort() {
        let hw = Hardware {
            gpu: Some("NVIDIA GeForce GTX 1660 SUPER".into()),
            vram_bytes: Some(6 * 1024 * 1024 * 1024),
            logical_cores: 12,
            os: "Windows 11".into(),
            ..Default::default()
        };
        let (cfg, ini, _) = build_profile(&Config::default(), &hw, Mode::Balanced);
        assert_eq!(cfg.launch.console, "series-s-1660");
        assert_eq!(ini.get("upscaler").map(String::as_str), Some("fsr"));
    }

    #[test]
    fn rtx_4080_16gb_selects_series_x() {
        let hw = Hardware {
            gpu: Some("NVIDIA GeForce RTX 4080".into()),
            vram_bytes: Some(16 * 1024 * 1024 * 1024),
            logical_cores: 16,
            os: "Windows 11".into(),
            ..Default::default()
        };
        let (cfg, ini, _) = build_profile(&Config::default(), &hw, Mode::Balanced);
        assert_eq!(cfg.launch.console, "series-x");
        assert_eq!(cfg.launch.dlss_preset, "K");
        assert_eq!(ini.get("texture_detail").map(String::as_str), Some("default"));
    }
}
