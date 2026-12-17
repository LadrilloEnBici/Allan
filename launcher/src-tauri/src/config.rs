use std::{
    env, fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

use crate::settings::{self, DEFAULT, SETTINGS};

pub const GAME_EXE: &str = "game_scarlett_master.exe";
pub const THEME_TOKENS: &[&str] = &[
    "bg",
    "bg-elevated",
    "surface",
    "surface-hover",
    "border",
    "border-strong",
    "fg",
    "fg-muted",
    "fg-subtle",
    "accent",
    "accent-fg",
    "ok",
    "warn",
    "danger",
];

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Paths {
    pub game_dir: PathBuf,
    pub larp_exe: PathBuf,
    pub data_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub bindings: PathBuf,
    pub shader_replace: PathBuf,
    pub loading_screens: PathBuf,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LaunchOptions {
    pub console: String,
    pub save_profile: String,
    pub resolution: String,
    pub skip_intro: bool,
    pub stream_budget: Option<u64>,
    pub card_budget: Option<u64>,
    pub kept_mips_mb: Option<u64>,
    pub ultimate_edition: bool,
    pub vice_city_pack: bool,
    pub dlss_preset: String,
    pub dlss_int8: String,
    pub rt: String,
    pub mip_bias: Option<f32>,
    pub subrender_workers: u8,
    pub lazy_pipelines: bool,
    pub perf_overlay: bool,
    pub hide_pipeline_banner: bool,
    pub auto_minimize: bool,
    pub game_language: String,
    pub ultrawide: bool,
    pub allow_tearing: bool,
    pub vsync: bool,
    pub weather_fix: bool,
    pub ds_triggers: bool,
    pub ds_trigger_strength: String,
    pub ds_lightbar: String,
    pub ds_haptics: bool,
    pub dstorage_cache_gb: Option<u64>,
    pub use_mfg_unlocker: bool,
    pub mfg_unlocker: PathBuf,
    pub anr_frame_generation: String,
    pub xess_frame_generation: String,
    pub xess_target_30_fps: bool,
    pub mfg_menu_key: String,
    pub vram_guard: String,
    pub foliage_preset: String,
    pub rt_max_dist: String,
    pub rt_foliage: String,
    pub rt_skip_far: bool,
    pub native_rt_gi: bool,
    pub city_governor: String,
    pub max_anisotropy: String,
    pub igpu_offload: bool,
    pub rt_bypass: String,
    pub rt_bypass_gi_intensity: f32,
    pub rt_bypass_hdr_clamp: f32,
    pub rr_rt_blend: String,
    pub skip_rt_build: bool,
    pub neural_denoiser: bool,
    pub neural_radiance_cache: bool,
    pub vrs_mode: String,
    pub offload_cold_l0: bool,
    pub prioritize_ram: bool,
    pub frame_pacing: String,
    pub frame_pacing_offset_ms: f32,
    pub rt_half_rate: String,
    pub downgrade_fp16_rt: bool,
    pub async_compute: bool,
    pub scan_rtgi: bool,
    pub profile_gpu_passes: bool,
    pub mods_enabled: bool,
}

impl Default for LaunchOptions {
    fn default() -> Self {
        Self {
            console: "series-s-1660-rt".into(),
            save_profile: "default".into(),
            resolution: DEFAULT.into(),
            skip_intro: true,
            stream_budget: Some(2048),
            card_budget: None,
            kept_mips_mb: None,
            ultimate_edition: false,
            vice_city_pack: false,
            dlss_preset: "E".into(),
            dlss_int8: "off".into(),
            rt: "hardware".into(),
            mip_bias: None,
            subrender_workers: 8,
            lazy_pipelines: false,
            perf_overlay: true,
            hide_pipeline_banner: false,
            auto_minimize: true,
            game_language: "auto".into(),
            ultrawide: false,
            allow_tearing: true,
            vsync: false,
            weather_fix: true,
            ds_triggers: true,
            ds_trigger_strength: "strong".into(),
            ds_lightbar: "dynamic".into(),
            ds_haptics: true,
            dstorage_cache_gb: None,
            use_mfg_unlocker: true,
            mfg_unlocker: PathBuf::new(),
            anr_frame_generation: "off".into(),
            xess_frame_generation: "off".into(),
            xess_target_30_fps: false,
            mfg_menu_key: "f11".into(),
            vram_guard: "aggressive".into(),
            foliage_preset: "performance".into(),
            rt_max_dist: "50".into(),
            rt_foliage: "off".into(),
            rt_skip_far: false,
            native_rt_gi: true,
            city_governor: "off".into(),
            max_anisotropy: "auto".into(),
            igpu_offload: false,
            rt_bypass: "off".into(),
            rt_bypass_gi_intensity: 0.10,
            rt_bypass_hdr_clamp: 0.24,
            rr_rt_blend: "off".into(),
            skip_rt_build: false,
            neural_denoiser: false,
            neural_radiance_cache: false,
            vrs_mode: "off".into(),
            offload_cold_l0: true,
            prioritize_ram: false,
            frame_pacing: "off".into(),
            frame_pacing_offset_ms: 1.0,
            rt_half_rate: "off".into(),
            downgrade_fp16_rt: false,
            async_compute: false,
            scan_rtgi: false,
            profile_gpu_passes: false,
            mods_enabled: true,
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Theme {
    pub preset: String,
    pub colors: settings::Values,
}

impl Default for Theme {
    fn default() -> Self {
        Self {
            preset: "ember".into(),
            colors: Default::default(),
        }
    }
}

fn default_language() -> String {
    "en".into()
}

pub const SUPPORTED_LANGUAGES: &[&str] = &[
    "en", "zh-CN", "zh-TW", "es", "pt-BR", "fr", "de", "ru", "it", "pl", "tr", "ko",
];

pub const SUPPORTED_GAME_LANGUAGES: &[&str] = &[
    "auto", "en-US", "fr-FR", "de-DE", "it-IT", "es-ES", "es-MX", "pt-BR", "pt-PT", "ru-RU",
    "pl-PL", "ko-KR", "zh-CN", "zh-TW",
];

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Config {
    pub paths: Paths,
    pub launch: LaunchOptions,
    pub theme: Theme,
    #[serde(default = "default_language")]
    pub language: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            paths: Paths::default(),
            launch: LaunchOptions::default(),
            theme: Theme::default(),
            language: default_language(),
        }
    }
}

impl Config {
    pub fn initial(base: &Path) -> Self {
        let from_env = |key| {
            env::var_os(key)
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        };
        let cwd = env::current_dir().ok();
        let launcher = env::current_exe().ok();
        let beside = launcher.as_deref().and_then(Path::parent);
        let game_dir = from_env("LARP_GAME_DIR")
            .or_else(|| {
                [cwd.as_deref(), beside, beside.and_then(Path::parent)]
                    .into_iter()
                    .flatten()
                    .find(|dir| dir.join(GAME_EXE).is_file())
                    .map(Path::to_owned)
            })
            .unwrap_or_default();
        let larp_exe = [beside, cwd.as_deref(), Some(game_dir.as_path())]
            .into_iter()
            .flatten()
            .filter(|dir| !dir.as_os_str().is_empty())
            .flat_map(|dir| {
                [
                    dir.join("allan.exe"),
                    dir.join("bin").join("allan.exe"),
                    dir.join("vodka.exe"),
                    dir.join("bin").join("vodka.exe"),
                    dir.join("larp.exe"),
                    dir.join("bin").join("larp.exe"),
                ]
            })
            .find(|file| file.is_file())
            .unwrap_or_default();
        let bindings = from_env("LARP_MNK_BINDINGS").unwrap_or_else(|| {
            let file = game_dir.join("bindings.ini");
            if file.is_absolute() && file.is_file() {
                file
            } else {
                PathBuf::new()
            }
        });
        let data_dir = from_env("LARP_DATA_DIR").unwrap_or_else(|| {
            let packaged = game_dir.join("data");
            if packaged.is_absolute() && packaged.is_dir() {
                packaged
            } else {
                base.join("data")
            }
        });
        let loading_screens = from_env("LARP_LOADING_SCREENS").unwrap_or_else(|| {
            [beside, cwd.as_deref()]
                .into_iter()
                .flatten()
                .flat_map(|dir| [dir.join("loading"), dir.join("loading-screens")])
                .find(|dir| dir.is_dir())
                .unwrap_or_default()
        });
        Self {
            paths: Paths {
                game_dir,
                larp_exe,
                data_dir,
                bindings,
                cache_dir: from_env("LARP_CACHE_DIR").unwrap_or_else(|| base.join("cache")),
                shader_replace: from_env("LARP_SHADER_REPLACE").unwrap_or_default(),
                loading_screens,
            },
            ..Self::default()
        }
    }

    pub fn load(base: &Path) -> Result<Self> {
        let path = base.join("launcher-config.json");
        match fs::read(&path) {
            Ok(bytes) => {
                let mut config: Self = serde_json::from_slice(&bytes)
                    .with_context(|| format!("Reading {}", path.display()))?;
                let beside = env::current_exe()
                    .ok()
                    .and_then(|exe| exe.parent().map(Path::to_owned));
                let mut dirty = migrate_core_exe(&mut config.paths, beside.as_deref());
                let clamped = config.launch.subrender_workers.clamp(5, 8);
                if clamped != config.launch.subrender_workers {
                    config.launch.subrender_workers = clamped;
                    dirty = true;
                }
                if config.launch.rt != "hardware" {
                    config.launch.rt = "hardware".into();
                    dirty = true;
                }
                if !SUPPORTED_LANGUAGES.contains(&config.language.as_str()) {
                    config.language = default_language();
                    dirty = true;
                }
                if !SUPPORTED_GAME_LANGUAGES.contains(&config.launch.game_language.as_str()) {
                    config.launch.game_language = "auto".into();
                    dirty = true;
                }
                if dirty {
                    let _ = config.save(base);
                }
                Ok(config)
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Self::initial(base)),
            Err(error) => Err(error).with_context(|| format!("Opening {}", path.display())),
        }
    }

    pub fn save(&self, base: &Path) -> Result<()> {
        self.validate()?;
        let mut bytes = serde_json::to_vec_pretty(self)?;
        bytes.push(b'\n');
        settings::atomic_write(&base.join("launcher-config.json"), &bytes)
    }

    pub fn validate(&self) -> Result<()> {
        let options = &self.launch;
        ensure!(
            matches!(options.anr_frame_generation.as_str(), "off" | "2x" | "3x" | "4x"),
            "Choose a supported Apex ANR Frame Generation multiplier"
        );
        ensure!(matches!(options.xess_frame_generation.as_str(), "off" | "2x" | "3x" | "4x"), "Choose a supported XeSS frame multiplier");
        ensure!(matches!(options.mfg_menu_key.as_str(), "keep" | "insert" | "backspace" | "f11"), "Choose a supported MFG menu key");
        ensure!(
            matches!(options.vram_guard.as_str(), "off" | "balanced" | "aggressive"),
            "Choose a supported VRAM guard profile"
        );
        ensure!(
            matches!(options.foliage_preset.as_str(), "off" | "balanced" | "performance"),
            "Choose a supported Trees & Shadows preset"
        );
        ensure!(
            matches!(options.rt_max_dist.as_str(), "off" | "100" | "75" | "50"),
            "Choose a supported RT Distance Culling radius"
        );
        ensure!(
            matches!(options.rt_foliage.as_str(), "off" | "opaque" | "cull"),
            "Choose a supported Selective RT Foliage mode"
        );
        ensure!(
            matches!(options.city_governor.as_str(), "off" | "auto" | "city"),
            "Choose a supported Big-City GPU Governor mode"
        );
        ensure!(
            matches!(options.max_anisotropy.as_str(), "auto" | "16" | "8" | "4"),
            "Choose a supported Max Anisotropy cap"
        );
        ensure!(
            matches!(
                options.rt_half_rate.as_str(),
                "off" | "balanced" | "staggered" | "half" | "third"
            ),
            "Choose a supported RT Phase Scheduler mode"
        );
        ensure!(
            matches!(
                options.rt_bypass.as_str(),
                "off" | "hemispheric" | "radiance_cascades" | "hybrid_zero_rt" | "hybrid_rt_shadows"
            ),
            "Choose a supported RT Bypass mode"
        );
        ensure!(
            matches!(options.rr_rt_blend.as_str(), "off" | "0.5" | "raw"),
            "Choose a supported Ray Reconstruction denoiser bypass mode"
        );
        ensure!(
            options.rt_bypass_gi_intensity.is_finite()
                && (0.01..=0.25).contains(&options.rt_bypass_gi_intensity),
            "RT Bypass GI intensity must be between 0.01 and 0.25"
        );
        ensure!(
            options.rt_bypass_hdr_clamp.is_finite()
                && (0.05..=0.50).contains(&options.rt_bypass_hdr_clamp),
            "RT Bypass HDR soft-clamp must be between 0.05 and 0.50"
        );
        ensure!(
            matches!(
                options.console.as_str(),
                "series-x"
                    | "series-s"
                    | "series-s-1660"
                    | "series-s-1660-rt"
                    | "series-s-bandaid"
                    | "bestia-1"
                    | "bestia-2"
                    | "bestia-3"
            ),
            "Choose a console"
        );
        ensure!(
            matches!(
                options.save_profile.as_str(),
                "default" | "profile-2" | "profile-3"
            ),
            "Choose a supported Savegame Profile"
        );
        ensure!(
            options.resolution == DEFAULT
                || SETTINGS.iter().any(|def| {
                    def.key == "resolution"
                        && def
                            .choices
                            .iter()
                            .any(|choice| choice.text == options.resolution)
                }),
            "Choose a supported resolution"
        );
        ensure!(
            matches!(
                options.dlss_preset.as_str(),
                "default" | "M" | "L" | "K" | "J" | "E" | "D" | "C" | "B" | "A"
            ),
            "Choose a supported DLSS preset"
        );
        ensure!(
            matches!(
                options.dlss_int8.as_str(),
                "off"
                    | "auto-precision"
                    | "auto-performance"
                    | "m-int8"
                    | "m-perf"
                    | "l-int8"
                    | "l-perf"
            ),
            "Choose a supported DLSS INT8 mode"
        );
        ensure!(
            matches!(options.rt.as_str(), "hardware" | "off"),
            "Choose a ray tracing mode"
        );
        ensure!(
            matches!(
                options.vrs_mode.as_str(),
                "off" | "edge-locked" | "adaptive" | "adaptive-city" | "1x2" | "2x2"
            ),
            "Choose a supported VRS mode"
        );
        ensure!(
            matches!(options.frame_pacing.as_str(), "off" | "stepped"),
            "Choose a supported frame pacing mode"
        );
        ensure!(
            options.frame_pacing_offset_ms.is_finite()
                && (0.0..=4.0).contains(&options.frame_pacing_offset_ms),
            "Frame pacing offset must be between 0.0 and 4.0 ms"
        );
        ensure!(
            SUPPORTED_LANGUAGES.contains(&self.language.as_str()),
            "Choose a supported launcher language"
        );
        ensure!(
            SUPPORTED_GAME_LANGUAGES.contains(&options.game_language.as_str()),
            "Choose a supported game language"
        );
        ensure!(
            options.mip_bias.is_none_or(f32::is_finite),
            "Mip bias must be a finite number"
        );
        ensure!(
            (5..=8).contains(&options.subrender_workers),
            "Subrender workers must be between 5 and 8"
        );
        for (label, value) in [
            ("Stream budget", options.stream_budget),
            ("Card budget", options.card_budget),
        ] {
            ensure!(
                value.is_none_or(|amount| (1..=(u64::MAX >> 20)).contains(&amount)),
                "{label} must be a positive number of MB"
            );
        }
        ensure!(
            options
                .dstorage_cache_gb
                .is_none_or(|amount| amount <= (u64::MAX >> 30)),
            "DirectStorage cache cap is too large"
        );
        ensure!(
            matches!(
                self.theme.preset.as_str(),
                "ember" | "obsidian" | "paper" | "zinc" | "chalk"
            ),
            "Unknown theme"
        );
        for (key, value) in &self.theme.colors {
            let digits = value.strip_prefix('#').unwrap_or("");
            ensure!(
                THEME_TOKENS.contains(&key.as_str())
                    && digits.len() == 6
                    && digits.bytes().all(|digit| digit.is_ascii_hexdigit()),
                "Invalid theme color {key}"
            );
        }
        Ok(())
    }
}

pub fn absolute(path: &Path) -> Result<PathBuf> {
    ensure!(path.is_absolute(), "Choose an absolute path");
    // Keep the user-facing Windows path syntax for arguments and environment variables.
    Ok(path.to_owned())
}

fn is_in_source_tree(path: &Path) -> bool {
    path.ancestors().any(|dir| dir.join(".larp-root").is_file())
}

pub fn writable_dir(path: &Path) -> Result<PathBuf> {
    let path = absolute(path)?;
    let parent = path
        .ancestors()
        .find(|dir| dir.exists())
        .context("This drive does not exist")?;
    let resolved = parent.canonicalize()?;
    ensure!(resolved.is_dir(), "{} is a file", parent.display());
    ensure!(
        !is_in_source_tree(&resolved),
        "Choose a folder outside the LARP source tree"
    );
    Ok(path)
}

pub fn data_dir(path: &Path) -> Result<PathBuf> {
    let dir = writable_dir(path)?;
    writable_dir(&dir.join("7952987A"))?;
    Ok(dir)
}

pub fn is_launcher_exe(path: &Path) -> bool {
    let by_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| {
            let low = n.to_ascii_lowercase();
            low == "vodka-launcher.exe"
                || low == "larp-launcher.exe"
                || (low.starts_with("allan launcher") && low.ends_with(".exe"))
        });
    if by_name {
        return true;
    }
    if let (Ok(given), Ok(current)) = (path.canonicalize(), std::env::current_exe().and_then(|p| p.canonicalize())) {
        return given == current;
    }
    false
}

pub fn validate_path(key: &str, path: &Path) -> Result<()> {
    match key {
        "gameDir" => {
            ensure!(
                absolute(path)?.join(GAME_EXE).is_file(),
                "Select the folder containing {GAME_EXE}"
            );
        }
        "larpExe" => {
            ensure!(
                absolute(path)?.is_file()
                    && path
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("exe")),
                "Select the Allan core executable (allan.exe)"
            );
            ensure!(
                !is_launcher_exe(path),
                "That is the launcher itself. Select allan.exe instead."
            );
        }
        "dataDir" => {
            data_dir(path)?;
        }
        "cacheDir" => {
            writable_dir(path)?;
        }
        "shaderReplace" => {
            ensure!(
                path.as_os_str().is_empty() || absolute(path)?.is_dir(),
                "Select a shader replacement folder"
            );
        }
        "loadingScreens" => {
            ensure!(
                path.as_os_str().is_empty() || absolute(path)?.is_dir(),
                "Select a loading screens folder"
            );
        }
        "bindings" | "mfgUnlocker" => {
            let ext = if key == "bindings" { "ini" } else { "dll" };
            ensure!(
                path.as_os_str().is_empty()
                    || (absolute(path)?.is_file()
                        && path
                            .extension()
                            .is_some_and(|given| given.eq_ignore_ascii_case(ext))),
                "Select an existing .{ext} file"
            );
        }
        _ => anyhow::bail!("Unknown path field"),
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CacheResolution {
    pub resolved: PathBuf,
    pub discovered_subfolder: bool,
    pub has_shaders: bool,
    pub has_pipelines: bool,
    pub summary: String,
}

fn dir_has_entries(path: &Path) -> bool {
    fs::read_dir(path)
        .ok()
        .and_then(|mut it| it.next())
        .is_some()
}

fn cache_root_score(dir: &Path) -> (u32, bool, bool) {
    if !dir.is_dir() {
        return (0, false, false);
    }
    let shaders_dir = dir.join("shaders");
    let pipelines_dir = dir.join("pipelines");
    let has_shaders = shaders_dir.is_dir() && dir_has_entries(&shaders_dir);
    let has_created = pipelines_dir.join("created-pipelines.bin").is_file();
    let has_blobs = pipelines_dir.is_dir()
        && fs::read_dir(&pipelines_dir)
            .ok()
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .any(|e| {
                e.file_name()
                    .to_str()
                    .is_some_and(|n| n == "blobs" || n.starts_with("blobs-"))
            });
    let has_pipelines = has_created || has_blobs || (pipelines_dir.is_dir() && dir_has_entries(&pipelines_dir));

    let mut score = 0u32;
    if has_created || has_blobs {
        score += 100;
    } else if has_pipelines {
        score += 45;
    }
    if has_shaders {
        score += 60;
    } else if shaders_dir.is_dir() {
        score += 20;
    }
    if dir.join("dstorage").is_dir() {
        score += 10;
    }
    (score, has_shaders, has_pipelines)
}

fn skip_cache_scan_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        ".git"
            | "node_modules"
            | "target"
            | "dlss"
            | "dlss-int8"
            | "fsr"
            | "streamline"
            | "dxc"
            | "d3d12"
            | "logs"
            | "mfg"
            | "anr-fg"
            | "ultrawide"
            | "shader-replace"
            | "saves"
            | "storage"
            | "dist"
            | "game"
    ) || lower.starts_with("blobs")
}

/// Inspects `selected` and searches up to 3 subfolder levels for an existing
/// VODKA / larp shader & pipeline cache (`shaders/` + `pipelines/` / `blobs*`).
/// If the user picked `.../cache/shaders` or `.../cache/pipelines`, normalizes
/// back to the parent cache root. Returns `selected` unchanged when empty/new.
pub fn inspect_shader_cache_dir(selected: &Path) -> CacheResolution {
    // 1. Direct child (`.../cache/shaders` or `.../cache/pipelines`) -> parent root.
    if let Some(name) = selected.file_name().and_then(|n| n.to_str())
        && (name.eq_ignore_ascii_case("shaders") || name.eq_ignore_ascii_case("pipelines"))
        && let Some(parent) = selected.parent()
    {
        let (pscore, pshaders, ppipelines) = cache_root_score(parent);
        if pscore >= 45 {
            return CacheResolution {
                resolved: parent.to_path_buf(),
                discovered_subfolder: true,
                has_shaders: pshaders,
                has_pipelines: ppipelines,
                summary: cache_summary(pshaders, ppipelines, true),
            };
        }
    }

    // 2. Selected directory itself is already a cache root.
    let (self_score, self_shaders, self_pipelines) = cache_root_score(selected);
    if self_score >= 45 {
        return CacheResolution {
            resolved: selected.to_path_buf(),
            discovered_subfolder: false,
            has_shaders: self_shaders,
            has_pipelines: self_pipelines,
            summary: cache_summary(self_shaders, self_pipelines, false),
        };
    }

    // 3. Breadth-first scan of subfolders (depth 1..=3) for an original VODKA cache.
    if selected.is_dir() {
        let mut queue = std::collections::VecDeque::from([(selected.to_path_buf(), 0usize)]);
        let mut best: Option<(u32, usize, PathBuf, bool, bool)> = None;
        let mut visited = 0usize;
        while let Some((dir, depth)) = queue.pop_front() {
            if depth >= 3 || visited >= 120 {
                continue;
            }
            let Ok(entries) = fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                visited += 1;
                if visited > 120 {
                    break;
                }
                let path = entry.path();
                if !path.is_dir() {
                    continue;
                }
                let name = entry.file_name();
                if name
                    .to_str()
                    .is_some_and(skip_cache_scan_name)
                {
                    continue;
                }
                let next_depth = depth + 1;
                let (score, has_shaders, has_pipelines) = cache_root_score(&path);
                if score >= 45 {
                    let better = match &best {
                        None => true,
                        Some((best_score, best_depth, _, _, _)) => {
                            score > *best_score || (score == *best_score && next_depth < *best_depth)
                        }
                    };
                    if better {
                        best = Some((score, next_depth, path.clone(), has_shaders, has_pipelines));
                    }
                } else if next_depth < 3 {
                    queue.push_back((path, next_depth));
                }
            }
        }
        if let Some((_, _, resolved, has_shaders, has_pipelines)) = best {
            return CacheResolution {
                resolved,
                discovered_subfolder: true,
                has_shaders,
                has_pipelines,
                summary: cache_summary(has_shaders, has_pipelines, true),
            };
        }
    }

    CacheResolution {
        resolved: selected.to_path_buf(),
        discovered_subfolder: false,
        has_shaders: self_shaders,
        has_pipelines: self_pipelines,
        summary: "New / empty cache folder".into(),
    }
}

fn cache_summary(has_shaders: bool, has_pipelines: bool, discovered: bool) -> String {
    let prefix = if discovered {
        "VODKA cache found in subfolder"
    } else {
        "VODKA cache detected"
    };
    match (has_shaders, has_pipelines) {
        (true, true) => format!("{prefix} (shaders & pipeline blobs ready)"),
        (true, false) => format!("{prefix} (translated shaders ready)"),
        (false, true) => format!("{prefix} (pipeline blobs ready)"),
        (false, false) => "Ready".into(),
    }
}

/// Resolves the effective `LARP_CACHE_DIR`, reusing an existing VODKA cache
/// subfolder if `selected` is a parent directory containing one.
pub fn resolve_shader_cache_dir(selected: &Path) -> PathBuf {
    inspect_shader_cache_dir(selected).resolved
}

pub fn migrate_core_exe(paths: &mut Paths, beside: Option<&Path>) -> bool {
    let is_legacy_name = paths
        .larp_exe
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.eq_ignore_ascii_case("larp.exe") || n.eq_ignore_ascii_case("vodka.exe"));
    if is_legacy_name
        && let Some(parent) = paths.larp_exe.parent()
    {
        for candidate in ["allan.exe", "vodka.exe"] {
            let sibling = parent.join(candidate);
            if sibling.is_file() && sibling != paths.larp_exe {
                paths.larp_exe = sibling;
                return true;
            }
        }
    }
    if (paths.larp_exe.as_os_str().is_empty() || !paths.larp_exe.is_file())
        && let Some(dir) = beside
    {
        for candidate in ["allan.exe", "vodka.exe"] {
            let beside_core = dir.join(candidate);
            if beside_core.is_file() {
                paths.larp_exe = beside_core;
                return true;
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dlss_int8_defaults_and_validates_modes() {
        let mut config: Config =
            serde_json::from_str(r#"{"launch": {"dlssPreset": "K"}}"#).unwrap();
        assert_eq!(config.launch.dlss_int8, "off");
        for mode in [
            "off",
            "auto-precision",
            "auto-performance",
            "m-int8",
            "m-perf",
            "l-int8",
            "l-perf",
        ] {
            config.launch.dlss_int8 = mode.into();
            config.validate().unwrap();
        }
        config.launch.dlss_int8 = "unsupported".into();
        assert_eq!(
            config.validate().unwrap_err().to_string(),
            "Choose a supported DLSS INT8 mode"
        );
    }

    #[test]
    fn migrates_legacy_rt_off_to_hardware() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("launcher-config.json"),
            r#"{"launch": {"rt": "off"}}"#,
        )
        .unwrap();
        let loaded = Config::load(dir.path()).unwrap();
        assert_eq!(loaded.launch.rt, "hardware");
    }

    #[test]
    fn migrates_legacy_larp_exe_to_vodka_exe() {
        let dir = tempfile::tempdir().unwrap();
        let legacy = dir.path().join("larp.exe");
        let vodka = dir.path().join("vodka.exe");
        fs::write(&legacy, b"old").unwrap();
        fs::write(&vodka, b"new").unwrap();
        let mut paths = Paths {
            larp_exe: legacy,
            ..Paths::default()
        };
        assert!(migrate_core_exe(&mut paths, None));
        assert_eq!(paths.larp_exe, vodka);
    }

    #[test]
    fn vram_guard_defaults_and_validates_profiles() {
        let mut config = Config::default();
        assert_eq!(config.launch.vram_guard, "aggressive");
        for mode in ["off", "balanced", "aggressive"] {
            config.launch.vram_guard = mode.into();
            config.validate().unwrap();
        }
        config.launch.vram_guard = "ultra".into();
        assert_eq!(
            config.validate().unwrap_err().to_string(),
            "Choose a supported VRAM guard profile"
        );
    }

    #[test]
    fn rt_bypass_and_neural_denoiser_defaults_and_bounds() {
        let mut config = Config::default();
        assert_eq!(config.launch.rt_bypass, "off");
        assert!((config.launch.rt_bypass_gi_intensity - 0.10).abs() < 1e-6);
        assert!((config.launch.rt_bypass_hdr_clamp - 0.24).abs() < 1e-6);
        assert!(!config.launch.neural_denoiser);
        assert!(!config.launch.neural_radiance_cache);
        assert!(!config.launch.downgrade_fp16_rt);
        assert!(!config.launch.async_compute);
        assert!(config.launch.native_rt_gi);
        assert!(!serde_json::from_str::<LaunchOptions>(r#"{"nativeRtGi":false}"#).unwrap().native_rt_gi);
        assert!(serde_json::from_str::<LaunchOptions>("{}").unwrap().native_rt_gi);
        config.launch.rt_bypass = "radiance_cascades".into();
        config.launch.rt_bypass_gi_intensity = 0.12;
        config.launch.rt_bypass_hdr_clamp = 0.25;
        config.launch.neural_denoiser = true;
        config.launch.neural_radiance_cache = true;
        config.validate().unwrap();
        for mode in ["hybrid_zero_rt", "hybrid_rt_shadows"] {
            config.launch.rt_bypass = mode.into();
            config.validate().unwrap();
        }
        for blend in ["off", "0.5", "raw"] {
            config.launch.rr_rt_blend = blend.into();
            config.validate().unwrap();
        }
        for bestia in ["bestia-1", "bestia-2", "bestia-3"] {
            config.launch.console = bestia.into();
            config.validate().unwrap();
        }
        config.launch.rt_bypass_gi_intensity = 0.5;
        assert!(config.validate().is_err());
        config.launch.rt_bypass_gi_intensity = 0.06;
        config.launch.rt_bypass_hdr_clamp = 0.01;
        assert!(config.validate().is_err());
    }

    #[test]
    fn resolves_vodka_shader_cache_in_subfolders_and_normalizes_children() {
        let dir = tempfile::tempdir().unwrap();
        let vodka_root = dir.path().join("vodka-win64");
        let cache = vodka_root.join("cache");
        fs::create_dir_all(cache.join("shaders")).unwrap();
        fs::create_dir_all(cache.join("pipelines").join("blobs-win-10de")).unwrap();
        fs::write(cache.join("shaders").join("abc.dxil"), b"dxil").unwrap();
        fs::write(cache.join("pipelines").join("created-pipelines.bin"), b"pso").unwrap();

        // Picking parent VODKA directory discovers `vodka-win64/cache`.
        let res = inspect_shader_cache_dir(&vodka_root);
        assert_eq!(res.resolved, cache);
        assert!(res.discovered_subfolder);
        assert!(res.has_shaders && res.has_pipelines);

        // Picking nested `cache/shaders` normalizes back up to `cache`.
        let child_res = inspect_shader_cache_dir(&cache.join("shaders"));
        assert_eq!(child_res.resolved, cache);
        assert!(child_res.discovered_subfolder);

        // Picking a brand-new empty folder preserves it unchanged.
        let fresh = dir.path().join("brand-new-cache");
        let fresh_res = inspect_shader_cache_dir(&fresh);
        assert_eq!(fresh_res.resolved, fresh);
        assert!(!fresh_res.discovered_subfolder);
    }

    #[test]
    fn config_round_trips_paths_launch_and_palette() {
        let dir = tempfile::tempdir().unwrap();
        let mut config = Config::initial(dir.path());
        config.launch.resolution = "2560x1440".into();
        config.launch.card_budget = Some(6144);
        config.theme.preset = "paper".into();
        config
            .theme
            .colors
            .insert("accent".into(), "#333333".into());
        config.save(dir.path()).unwrap();
        assert_eq!(Config::load(dir.path()).unwrap(), config);
        config
            .theme
            .colors
            .insert("accent".into(), "#xyzxyz".into());
        assert!(config.save(dir.path()).is_err());
        assert_eq!(
            Config::load(dir.path()).unwrap().theme.colors["accent"],
            "#333333"
        );
    }
}
