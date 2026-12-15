#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod anr_fg;
mod autoconfig;
mod bindings;
mod config;
mod diagnostics;
mod hardware;
mod manu_mfg;
mod pcsetup;
mod process;
mod rt_bypass;
mod runtimes;
mod save_profiles;
mod settings;
mod updater;

use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use anyhow::{Context, Result, ensure};
use config::{Config, LaunchOptions, validate_path};
use serde::Serialize;
use settings::Values;
use tauri::{AppHandle, Manager, State, WindowEvent, async_runtime};

#[derive(Clone)]
struct Launcher {
    base: PathBuf,
    operations: Arc<Mutex<()>>,
    settings_io: Arc<Mutex<()>>,
    runner: process::Runner,
}

type Reply<T> = std::result::Result<T, String>;

fn reply<T>(result: Result<T>) -> Reply<T> {
    result.map_err(|error| format!("{error:#}"))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Bootstrap {
    app_version: String,
    config: Config,
    config_path: PathBuf,
    default_launch: LaunchOptions,
    definitions: Vec<settings::Definition>,
    notice: Option<String>,
}

#[tauri::command]
fn bootstrap(state: State<'_, Launcher>) -> Bootstrap {
    let (config, notice) = match Config::load(&state.base) {
        Ok(config) => (config, None),
        Err(error) => (Config::initial(&state.base), Some(format!("{error:#}"))),
    };
    Bootstrap {
        app_version: updater::CURRENT_VERSION.to_owned(),
        config,
        config_path: state.base.join("launcher-config.json"),
        default_launch: LaunchOptions::default(),
        definitions: settings::definitions(),
        notice,
    }
}

#[tauri::command]
fn apply_auto_config(
    state: State<'_, Launcher>,
    mode: String,
) -> Reply<autoconfig::AutoConfigResult> {
    let _lock = state.settings_io.lock().unwrap();
    reply((|| {
        let parsed = autoconfig::Mode::parse(&mode)?;
        let current = Config::load(&state.base).unwrap_or_else(|_| Config::initial(&state.base));
        let hw = hardware::detect();
        let (next_cfg, ini_changes, summary) = autoconfig::build_profile(&current, &hw, parsed);
        next_cfg.save(&state.base)?;
        let data_dir = config::data_dir(&next_cfg.paths.data_dir)?;
        let _ = rt_bypass::sync_settings_ini(&data_dir, &next_cfg.launch);
        let merged = settings::save(&data_dir, &ini_changes)?;
        Ok(autoconfig::AutoConfigResult {
            config: next_cfg,
            settings: merged,
            summary,
        })
    })())
}

#[tauri::command]
fn hardware_info() -> hardware::Hardware {
    hardware::detect()
}

#[tauri::command]
fn check_path(key: String, path: PathBuf) -> Reply<()> {
    reply(validate_path(&key, &path))
}

#[tauri::command]
fn resolve_cache_dir(path: PathBuf) -> Reply<config::CacheResolution> {
    reply((|| {
        validate_path("cacheDir", &path)?;
        Ok(config::inspect_shader_cache_dir(&path))
    })())
}

#[tauri::command]
fn save_config(state: State<'_, Launcher>, config: Config) -> Reply<()> {
    let _lock = state.settings_io.lock().unwrap();
    reply((|| {
        let prev_profile = Config::load(&state.base)
            .ok()
            .map(|c| c.launch.save_profile)
            .unwrap_or_else(|| "default".into());
        config.save(&state.base)?;
        if let Ok(data_dir) = config::data_dir(&config.paths.data_dir) {
            let _ = rt_bypass::sync_settings_ini(&data_dir, &config.launch);
            if save_profiles::normalize_profile(&prev_profile)
                != save_profiles::normalize_profile(&config.launch.save_profile)
            {
                let root = runtime_root(&state, &config);
                let _ = save_profiles::switch_profile(
                    &root,
                    &data_dir,
                    &prev_profile,
                    &config.launch.save_profile,
                );
            }
        }
        let resolved_shader_dir = if !config.paths.shader_replace.as_os_str().is_empty() {
            Some(config.paths.shader_replace.clone())
        } else {
            let beside = state.base.join("shader-replace");
            beside.is_dir().then_some(beside)
        };
        rt_bypass::sync_shaders(&state.base, resolved_shader_dir.as_deref(), &config.launch)?;
        Ok(())
    })())
}

#[tauri::command]
fn load_settings(state: State<'_, Launcher>, data_dir: PathBuf) -> Reply<Values> {
    let _lock = state.settings_io.lock().unwrap();
    reply(config::data_dir(&data_dir).and_then(|dir| settings::load_or_seed(&dir)))
}

#[tauri::command]
fn save_settings(state: State<'_, Launcher>, data_dir: PathBuf, changes: Values) -> Reply<Values> {
    let _lock = state.settings_io.lock().unwrap();
    reply(config::data_dir(&data_dir).and_then(|dir| settings::save(&dir, &changes)))
}

#[tauri::command]
fn load_bindings(
    state: State<'_, Launcher>,
    bindings_path: PathBuf,
    game_dir: PathBuf,
) -> Reply<bindings::BindingsPayload> {
    let _lock = state.settings_io.lock().unwrap();
    let target = bindings::resolve_path(&bindings_path, &game_dir, &state.base);
    reply(bindings::load(&target))
}

#[tauri::command]
fn save_bindings(
    state: State<'_, Launcher>,
    bindings_path: PathBuf,
    game_dir: PathBuf,
    bindings: bindings::Bindings,
) -> Reply<bindings::BindingsPayload> {
    let _lock = state.settings_io.lock().unwrap();
    let target = bindings::resolve_path(&bindings_path, &game_dir, &state.base);
    reply(bindings::save(&target, bindings))
}

#[tauri::command]
fn reset_bindings(
    state: State<'_, Launcher>,
    bindings_path: PathBuf,
    game_dir: PathBuf,
) -> Reply<bindings::BindingsPayload> {
    let _lock = state.settings_io.lock().unwrap();
    let target = bindings::resolve_path(&bindings_path, &game_dir, &state.base);
    reply(bindings::save(&target, bindings::Bindings::default()))
}

#[tauri::command]
fn start_process(
    app: AppHandle,
    state: State<'_, Launcher>,
    config: Config,
    kind: process::Kind,
    changes: Values,
) -> Reply<()> {
    let _operation = state
        .operations
        .try_lock()
        .map_err(|_| "Runtime installation is in progress".to_owned())?;
    let _settings = state.settings_io.lock().unwrap();
    reply(state.runner.start(app, &state.base, config, kind, changes))
}

#[tauri::command]
fn stop_process(state: State<'_, Launcher>) -> Reply<()> {
    reply(state.runner.stop())
}

#[tauri::command]
async fn runtime_status(larp_exe: PathBuf) -> Reply<Vec<runtimes::Status>> {
    async_runtime::spawn_blocking(move || {
        let root = process::runtime_dir(&larp_exe).ok();
        runtimes::list(root.as_deref())
    })
    .await
    .map_err(|error| error.to_string())
}

fn runtime_operation(
    state: &Launcher,
    exe: &Path,
    action: impl FnOnce(&Path) -> Result<()>,
) -> Result<Vec<runtimes::Status>> {
    let _operation = state
        .operations
        .try_lock()
        .map_err(|_| anyhow::anyhow!("An installation is already in progress"))?;
    ensure!(
        !state.runner.busy(),
        "Stop the current LARP operation before installing runtimes"
    );
    let root = process::runtime_dir(exe)?;
    action(&root)?;
    Ok(runtimes::list(Some(&root)))
}

#[tauri::command]
async fn install_runtimes(
    app: AppHandle,
    state: State<'_, Launcher>,
    larp_exe: PathBuf,
    id: Option<String>,
) -> Reply<Vec<runtimes::Status>> {
    let state = state.inner().clone();
    async_runtime::spawn_blocking(move || {
        reply(runtime_operation(&state, &larp_exe, |root| {
            runtimes::install(&app, root, id.as_deref())
        }))
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
async fn import_runtime(
    app: AppHandle,
    state: State<'_, Launcher>,
    larp_exe: PathBuf,
    id: String,
    files: Vec<PathBuf>,
) -> Reply<Vec<runtimes::Status>> {
    let state = state.inner().clone();
    async_runtime::spawn_blocking(move || {
        reply(runtime_operation(&state, &larp_exe, |root| {
            runtimes::import(&app, root, &id, &files)
        }))
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
async fn check_update() -> Reply<updater::UpdateInfo> {
    async_runtime::spawn_blocking(|| reply(updater::check()))
        .await
        .map_err(|error| error.to_string())?
}

#[tauri::command]
async fn install_update(
    app: AppHandle,
    state: State<'_, Launcher>,
    larp_exe: PathBuf,
) -> Reply<updater::UpdateInfo> {
    let state = state.inner().clone();
    async_runtime::spawn_blocking(move || {
        reply((|| {
            let _operation = state
                .operations
                .try_lock()
                .map_err(|_| anyhow::anyhow!("Another installation or update is already in progress"))?;
            ensure!(
                !state.runner.busy(),
                "Stop Allan / VODKA before installing an update"
            );
            updater::install_and_restart(&app, &state.base, &larp_exe)
        })())
    })
    .await
    .map_err(|error| error.to_string())?
}

/// Community links the launcher may open. Only these fixed URLs are accepted.
const COMMUNITY_LINKS: &[(&str, &str)] = &[
    ("fluxer", "https://fluxer.gg/KWtkSeP9"),
    ("kofi", "https://ko-fi.com/skuza"),
    ("larpcity-releases", "https://github.com/larpcity/larp/releases"),
    ("allan-releases", "https://github.com/LadrilloEnBici/Allan/releases/latest"),
    ("nvidia-driver", "https://www.nvidia.com/en-us/geforce/drivers/"),
    (
        "lossless-scaling",
        "https://store.steampowered.com/app/993090/Lossless_Scaling/",
    ),
];

/// The folder `vodka.exe` runs from (its runtimes, the MFG ini), or the
/// launcher's own folder when vodka.exe is not chosen yet.
fn runtime_root(state: &Launcher, config: &Config) -> PathBuf {
    process::runtime_dir(&config.paths.larp_exe).unwrap_or_else(|_| state.base.clone())
}

#[tauri::command]
async fn pc_checks(state: State<'_, Launcher>, config: Config, console: String, texture: String) -> Reply<Vec<pcsetup::Check>> {
    let root = runtime_root(&state, &config);
    async_runtime::spawn_blocking(move || pcsetup::run_checks(&config, &root, &console, &texture))
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
async fn pc_fix(state: State<'_, Launcher>, config: Config, id: String) -> Reply<String> {
    let root = runtime_root(&state, &config);
    let result = async_runtime::spawn_blocking(move || pcsetup::apply(&id, &config, &root))
        .await
        .map_err(|error| error.to_string())?;
    reply(result)
}

#[tauri::command]
fn find_saves(data_dir: PathBuf, extra: Option<PathBuf>) -> Vec<pcsetup::SaveSource> {
    pcsetup::find_saves(&data_dir, extra.as_deref())
}

#[tauri::command]
fn import_saves(state: State<'_, Launcher>, source: PathBuf, data_dir: PathBuf) -> Reply<String> {
    let _settings = state.settings_io.lock().unwrap();
    reply(pcsetup::import_saves(&source, &data_dir))
}

#[tauri::command]
fn save_profiles_info(
    state: State<'_, Launcher>,
    config: Config,
) -> Reply<Vec<save_profiles::SaveProfileSummary>> {
    let _settings = state.settings_io.lock().unwrap();
    reply((|| {
        let data_dir = config::data_dir(&config.paths.data_dir)?;
        let root = runtime_root(&state, &config);
        Ok(save_profiles::inspect_profiles(
            &root,
            &data_dir,
            &config.launch.save_profile,
        ))
    })())
}

#[tauri::command]
async fn export_savegame(
    state: State<'_, Launcher>,
    config: Config,
    profile: String,
    path: PathBuf,
    note: Option<String>,
) -> Reply<save_profiles::ExportSaveResult> {
    let state = state.inner().clone();
    async_runtime::spawn_blocking(move || {
        let _settings = state.settings_io.lock().unwrap();
        reply((|| {
            let data_dir = config::data_dir(&config.paths.data_dir)?;
            let root = runtime_root(&state, &config);
            save_profiles::export_save_archive(
                &root,
                &data_dir,
                &profile,
                &config.launch.save_profile,
                &path,
                note,
            )
        })())
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
async fn import_savegame(
    state: State<'_, Launcher>,
    config: Config,
    profile: String,
    path: PathBuf,
) -> Reply<save_profiles::ImportSaveResult> {
    let state = state.inner().clone();
    async_runtime::spawn_blocking(move || {
        let _settings = state.settings_io.lock().unwrap();
        reply((|| {
            ensure!(
                !state.runner.busy(),
                "Stop the game before importing a savegame archive"
            );
            let data_dir = config::data_dir(&config.paths.data_dir)?;
            let root = runtime_root(&state, &config);
            save_profiles::import_save_archive(
                &root,
                &data_dir,
                &profile,
                &config.launch.save_profile,
                &path,
            )
        })())
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
fn open_link(name: String) -> Reply<()> {
    reply((|| {
        let url = COMMUNITY_LINKS
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, url)| *url)
            .context("Unknown link")?;
        let explorer = std::env::var_os("WINDIR")
            .map(PathBuf::from)
            .context("The Windows folder could not be located")?
            .join("explorer.exe");
        process::command(explorer)
            .arg(url)
            .spawn()
            .context("Opening the link in your browser")?;
        Ok(())
    })())
}

#[tauri::command]
fn open_logs(state: State<'_, Launcher>) -> Reply<()> {
    reply((|| {
        let logs = state.base.join("logs");
        fs::create_dir_all(&logs).context("Creating the logs folder")?;
        let explorer = std::env::var_os("WINDIR")
            .map(PathBuf::from)
            .context("The Windows folder could not be located")?
            .join("explorer.exe");
        process::command(explorer)
            .arg(logs)
            .spawn()
            .context("Opening the logs folder")?;
        Ok(())
    })())
}

#[tauri::command]
async fn export_logs_bundle(
    state: State<'_, Launcher>,
    config: Config,
    path: PathBuf,
    session_summary: Option<String>,
    live_console: Option<String>,
) -> Reply<diagnostics::ExportLogsResult> {
    let base = state.base.clone();
    async_runtime::spawn_blocking(move || {
        reply(diagnostics::export_bundle(
            &base,
            &config,
            &path,
            session_summary.as_deref(),
            live_console.as_deref(),
        ))
    })
    .await
    .map_err(|error| error.to_string())?
}

/// The build's identity (`build.rs`), kept in the executable as
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct SharedProfile {
    schema: String,
    allan_version: String,
    launch: config::LaunchOptions,
    #[serde(default)]
    theme: config::Theme,
}

#[tauri::command]
fn export_profile(state: State<'_, Launcher>, path: String) -> Result<String, String> {
    let cfg = config::Config::load(&state.base).map_err(|e| format!("{e:#}"))?;
    let mut launch = cfg.launch;
    // Strip machine-specific binary path before sharing.
    launch.mfg_unlocker = PathBuf::new();
    let profile = SharedProfile {
        schema: "allan-profile-v1".into(),
        allan_version: env!("CARGO_PKG_VERSION").into(),
        launch,
        theme: cfg.theme,
    };
    let json = serde_json::to_string_pretty(&profile).map_err(|e| format!("{e:#}"))?;
    fs::write(&path, json).map_err(|e| format!("Could not write profile: {e}"))?;
    Ok(path)
}

#[tauri::command]
fn import_profile(state: State<'_, Launcher>, path: String) -> Result<config::Config, String> {
    let raw = fs::read_to_string(&path).map_err(|e| format!("Could not read profile: {e}"))?;
    let profile: SharedProfile =
        serde_json::from_str(&raw).map_err(|e| format!("Invalid Allan profile JSON: {e}"))?;
    if profile.schema != "allan-profile-v1" {
        return Err(format!("Unsupported profile schema: {}", profile.schema));
    }
    let mut cfg = config::Config::load(&state.base).map_err(|e| format!("{e:#}"))?;
    let keep_mfg = cfg.launch.mfg_unlocker.clone();
    cfg.launch = profile.launch;
    if cfg.launch.mfg_unlocker.as_os_str().is_empty() {
        cfg.launch.mfg_unlocker = keep_mfg;
    }
    cfg.theme = profile.theme;
    cfg.validate().map_err(|e| format!("{e:#}"))?;
    cfg.save(&state.base).map_err(|e| format!("{e:#}"))?;
    Ok(cfg)
}

#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct ModEntry {
    file_name: String,
    display_name: String,
    kind: String,
    enabled: bool,
    size_bytes: u64,
}

#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct ModsInfo {
    dir: String,
    exists: bool,
    has_vicehook: bool,
    mods: Vec<ModEntry>,
}

fn mods_dir_for(state: &Launcher, config: &Config) -> PathBuf {
    runtime_root(state, config).join("mods")
}

fn classify_mod_file(file_name: &str) -> Option<(String, &'static str, bool)> {
    let lower = file_name.to_ascii_lowercase();
    for (suffix, kind, enabled) in [
        (".dll.off", "dll", false),
        (".asi.off", "asi", false),
        (".dll.disabled", "dll", false),
        (".asi.disabled", "asi", false),
        (".dll", "dll", true),
        (".asi", "asi", true),
    ] {
        if lower.ends_with(suffix) {
            let base = file_name[..file_name.len() - suffix.len()].to_owned();
            if base.is_empty() {
                return None;
            }
            return Some((base, kind, enabled));
        }
    }
    None
}

fn scan_mods(dir: &Path) -> ModsInfo {
    let exists = dir.is_dir();
    let mut mods = Vec::new();
    let mut has_vicehook = false;
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let Some(file_name) = path.file_name().and_then(|n| n.to_str()).map(str::to_owned)
            else {
                continue;
            };
            let Some((display_name, kind, enabled)) = classify_mod_file(&file_name) else {
                continue;
            };
            if enabled && file_name.eq_ignore_ascii_case("vicehook.dll") {
                has_vicehook = true;
            }
            let size_bytes = entry.metadata().map(|m| m.len()).unwrap_or(0);
            mods.push(ModEntry {
                file_name,
                display_name,
                kind: kind.to_owned(),
                enabled,
                size_bytes,
            });
        }
    }
    mods.sort_by(|a, b| {
        a.display_name
            .to_ascii_lowercase()
            .cmp(&b.display_name.to_ascii_lowercase())
            .then_with(|| a.file_name.cmp(&b.file_name))
    });
    ModsInfo {
        dir: dir.to_string_lossy().into_owned(),
        exists,
        has_vicehook,
        mods,
    }
}

#[tauri::command]
fn list_mods(state: State<'_, Launcher>, config: Config) -> ModsInfo {
    scan_mods(&mods_dir_for(&state, &config))
}

#[tauri::command]
fn toggle_mod(
    state: State<'_, Launcher>,
    config: Config,
    file_name: String,
    enable: bool,
) -> Reply<ModsInfo> {
    reply((|| {
        ensure!(
            !file_name.is_empty()
                && !file_name.contains('/')
                && !file_name.contains('\\')
                && !file_name.contains(".."),
            "Invalid mod file name"
        );
        let dir = mods_dir_for(&state, &config);
        let src = dir.join(&file_name);
        ensure!(src.is_file(), "Mod file not found: {file_name}");
        let (base, kind, currently_enabled) =
            classify_mod_file(&file_name).context("Unsupported mod file extension")?;
        if currently_enabled != enable {
            let target_name = if enable {
                format!("{base}.{kind}")
            } else {
                format!("{base}.{kind}.off")
            };
            let dst = dir.join(&target_name);
            ensure!(
                !dst.exists(),
                "Cannot rename because {target_name} already exists in mods/"
            );
            fs::rename(&src, &dst)
                .with_context(|| format!("Renaming {file_name} to {target_name}"))?;
        }
        Ok(scan_mods(&dir))
    })())
}

#[tauri::command]
fn add_mod(state: State<'_, Launcher>, config: Config, source: PathBuf) -> Reply<ModsInfo> {
    reply((|| {
        ensure!(source.is_file(), "Selected mod file does not exist");
        let file_name = source
            .file_name()
            .and_then(|n| n.to_str())
            .context("Invalid source file name")?;
        let lower = file_name.to_ascii_lowercase();
        ensure!(
            lower.ends_with(".dll") || lower.ends_with(".asi"),
            "Only .dll and .asi mod files can be added"
        );
        let dir = mods_dir_for(&state, &config);
        fs::create_dir_all(&dir).context("Creating the mods folder")?;
        let dst = dir.join(file_name);
        if dst != source {
            fs::copy(&source, &dst)
                .with_context(|| format!("Copying {file_name} into {}", dir.display()))?;
        }
        Ok(scan_mods(&dir))
    })())
}

#[tauri::command]
fn open_mods_dir(state: State<'_, Launcher>, config: Config) -> Reply<()> {
    reply((|| {
        let dir = mods_dir_for(&state, &config);
        fs::create_dir_all(&dir).context("Creating the mods folder")?;
        let explorer = std::env::var_os("WINDIR")
            .map(PathBuf::from)
            .context("The Windows folder could not be located")?
            .join("explorer.exe");
        process::command(explorer)
            .arg(dir)
            .spawn()
            .context("Opening the mods folder")?;
        Ok(())
    })())
}

/// `VODKA-BUILD-ID:<id>;` for scripts/build-release.ps1 to check.
#[used]
static BUILD_ID: &str = concat!("VODKA-BUILD-ID:", env!("VODKA_BUILD_ID"), ";");

fn main() {
    std::hint::black_box(BUILD_ID);
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            updater::cleanup_old_launcher();
            let user_data = Path::new("F:/UserData");
            let portable = std::env::current_exe()
                .ok()
                .and_then(|exe| exe.parent().map(Path::to_owned))
                .filter(|dir| dir.join("launcher-config.json").is_file());
            let base = if let Some(dir) = portable {
                dir
            } else if user_data.is_dir() {
                user_data.join("larp-launcher")
            } else {
                app.path().app_config_dir()?
            };
            let webview_data = base.join("webview");
            fs::create_dir_all(&webview_data)?;
            // If iGPU Offload is enabled, steer the launcher's WebView2 GPU process
            // to the low-power integrated GPU so it doesn't consume dGPU VRAM/3D cycles.
            if let Ok(cfg) = config::Config::load(&base)
                && cfg.launch.igpu_offload
                && std::env::var_os("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS").is_none()
            {
                // SAFETY: called once on the main thread before WebView2 creation.
                unsafe {
                    std::env::set_var(
                        "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS",
                        "--gpu-preference=low-power",
                    );
                }
            }
            app.manage(Launcher {
                base,
                operations: Arc::default(),
                settings_io: Arc::default(),
                runner: process::Runner::default(),
            });
            let window = &app.config().app.windows[0];
            tauri::WebviewWindowBuilder::from_config(app, window)?
                .data_directory(webview_data)
                .build()?;
            Ok(())
        })
        .on_window_event(|window, event| {
            if matches!(event, WindowEvent::CloseRequested { .. }) {
                let _ = window.state::<Launcher>().runner.stop();
            }
        })
        .invoke_handler(tauri::generate_handler![
            bootstrap,
            apply_auto_config,
            hardware_info,
            check_path,
            resolve_cache_dir,
            save_config,
            load_settings,
            save_settings,
            load_bindings,
            save_bindings,
            reset_bindings,
            start_process,
            stop_process,
            runtime_status,
            install_runtimes,
            import_runtime,
            check_update,
            install_update,
            open_logs,
            export_logs_bundle,
            open_link,
            pc_checks,
            pc_fix,
            find_saves,
            import_saves,
            save_profiles_info,
            export_savegame,
            import_savegame,
            export_profile,
            import_profile,
            list_mods,
            toggle_mod,
            add_mod,
            open_mods_dir,
        ])
        .run(tauri::generate_context!())
        .expect("LARP Launcher failed to start");
}
