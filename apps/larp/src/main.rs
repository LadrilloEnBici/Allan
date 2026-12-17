//! `larp`: the command-line front end.
//!
//! Every command reads the user's own files and writes only to stdout or to
//! the user's cache directory (outside the repository).

mod agility;
mod census;
mod copyback;
mod gi_ultra;
mod heap_events;
mod hooks;
mod inspect;
mod mips;
mod mods;
mod pieces;
mod run;
mod shader;
mod subrender;
mod texmod;
mod translate;
mod weather;

use std::path::PathBuf;

use anyhow::Result;
use clap::{Parser, Subcommand, ValueEnum};

/// The process's allocator: mimalloc v3 (3.3.2), whose per-thread heaps
/// keep the translation workers and the recording threads from queueing on
/// the system heap's locks. Only Rust's global allocator goes through
/// mimalloc; the title's CRT `malloc`, `XMemVirtualAlloc`, D3D12 and the
/// driver keep the system's heaps and `VirtualAlloc`.
#[cfg(not(feature = "diagnostics"))]
#[global_allocator]
static HEAP: mimalloc::MiMalloc = mimalloc::MiMalloc;

#[cfg(feature = "diagnostics")]
#[global_allocator]
static HEAP: larp_gpu::Counting<mimalloc::MiMalloc> = larp_gpu::Counting(mimalloc::MiMalloc);

/// The build's identity (`build.rs` `build_id`), kept in the executable as
/// `VODKA-BUILD-ID:<id>;` for the release script to check and logged at start.
#[used]
static BUILD_ID: &str = concat!("VODKA-BUILD-ID:", env!("VODKA_BUILD_ID"), ";");

#[derive(Parser)]
#[command(
    name = "vodka",
    version,
    about = "VODKA — Run an Xbox Series title natively on Windows"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Summarise one PE image: headers, sections, imports, TLS, build id.
    Inspect {
        file: PathBuf,
        /// List every imported function.
        #[arg(long)]
        imports: bool,
        /// List every exported function.
        #[arg(long)]
        exports: bool,
    },
    /// Aggregate the imports of every PE image under the given paths and
    /// show which ones our runtime covers. Defaults to the game directory
    /// (`LARP_GAME_DIR`).
    Census {
        paths: Vec<PathBuf>,
        /// Do not count host pass-through as covered.
        #[arg(long)]
        strict: bool,
        /// List every missing `dll!function`, most used first.
        #[arg(long)]
        missing: bool,
    },
    /// List the `dll!export` pairs an import library describes.
    LibExports {
        lib: PathBuf,
        /// List every export, not just per-DLL counts.
        #[arg(long)]
        list: bool,
    },
    /// Find shader containers in files or directories (also inside engine
    /// archives, if uncompressed) and report their layout.
    ShaderInfo {
        paths: Vec<PathBuf>,
        /// Print one line per container found.
        #[arg(long)]
        verbose: bool,
        /// Also list the decoded native instructions (implies --verbose).
        #[arg(long)]
        disasm: bool,
    },
    /// Run every shader found (containers, SGD5 files) through the
    /// translator and report what it cannot handle yet.
    Translate {
        paths: Vec<PathBuf>,
        /// Check emitted DXIL with dxil.dll's validator (`LARP_DXIL`,
        /// else the newest Windows SDK's).
        #[arg(long)]
        validate: bool,
        /// Also create a host D3D12 pipeline for each emitted shader.
        #[arg(long)]
        pipelines: bool,
        /// Print one line per program and outcome.
        #[arg(long)]
        list: bool,
        /// Worker threads (default: every logical core; with --pipelines
        /// 3/4 of them, 2 to 24, fewer on low commit headroom).
        #[arg(long)]
        jobs: Option<usize>,
    },
    /// Pre-warm the gameplay disk shader cache (`LARP_CACHE_DIR/shaders`)
    /// using the exact same host device limits and cache key as `larp run`.
    PrepareShaders {
        paths: Vec<PathBuf>,
        /// Also warm host D3D12 pipelines for each translated shader.
        #[arg(long)]
        pipelines: bool,
        /// Worker threads (default: every logical core; with --pipelines
        /// 3/4 of them, 2 to 24, fewer on low commit headroom).
        #[arg(long)]
        jobs: Option<usize>,
    },
    /// Prepare, map and bind a title executable; with --execute, run it.
    Run {
        exe: PathBuf,
        /// What unimplemented imports do when called.
        #[arg(long, value_enum, default_value_t = Unimplemented::Trap)]
        unimplemented: Unimplemented,
        /// Disable host pass-through (everything must be implemented by us).
        #[arg(long)]
        strict: bool,
        /// Actually start the title. Without it, stop after binding.
        #[arg(long)]
        execute: bool,
        /// The console model the title sees (device type, memory).
        #[arg(long, value_enum, default_value_t = Console::SeriesX)]
        console: Console,
        /// Target in MB for lowering texture and geometry category budgets,
        /// relative to the console's streaming pool. The native total pool
        /// stays available for required loads. The title drops levels to fit
        /// the category targets.
        #[arg(long, value_name = "MB")]
        stream_budget: Option<u64>,
        /// The budget of the card's memory the layer goes by, in MB, in
        /// place of the system's where it is lower: for a card other
        /// programs share, or to run as a smaller card.
        #[arg(long, value_name = "MB")]
        card_budget: Option<u64>,
        /// Arguments for the title, after `--` (it reads the whole command
        /// line; a title that relaunches itself passes some).
        #[arg(last = true)]
        title_args: Vec<String>,
    },
    /// Show the paths the environment gives (`LARP_GAME_DIR`,
    /// `LARP_CACHE_DIR`, `LARP_DATA_DIR`) and check them.
    Config,
    /// Put NVIDIA's shader heap setting into this program's driver profile
    /// (`larp-gpu` `nvprofile.rs`). Exit code 0 set, 1 failed, 2 needs
    /// administrator rights, 3 nothing to do here.
    Nvprofile,
    /// Probe host DirectX 12 Shader Model 6.10 and LinAlg INT8 (Tensor Core)
    /// capabilities using the bundled Agility SDK 1.621 runtime.
    GpuCaps,
    /// Scan known GTA VI RTGI / Denoiser shader hashes against shader-replace and cache.
    ScanRtgi {
        /// Optional path to write JSON report (`rtgi_scan_report.json` by default).
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Decode one `.dds` file or a dumped texture directory into PNGs (and optional contact sheets).
    DecodeDds {
        input: PathBuf,
        /// Output directory for PNG files (defaults to `<input>/previews` for directories).
        #[arg(long)]
        out: Option<PathBuf>,
        /// Also generate numbered 5x5 contact sheet grids (`sheet_001.png`, ...).
        #[arg(long)]
        sheets: bool,
    },
    /// Encode a PNG/JPG image into a DX10 `.dds` texture mod with optional full mipmap chain.
    EncodeDds {
        input: PathBuf,
        /// Destination `.dds` file path.
        #[arg(long)]
        out: PathBuf,
        /// Target DXGI format (`bc7_srgb`, `bc7`, `bc1_srgb`, `bc3_srgb`, `bc5`, `rgba8`, or numeric DXGI ID).
        #[arg(long, default_value = "bc7_srgb")]
        format: String,
        /// Optional target width (resizes if different from input).
        #[arg(long)]
        width: Option<u32>,
        /// Optional target height (resizes if different from input).
        #[arg(long)]
        height: Option<u32>,
        /// Write only mip 0 instead of a full mipmap chain.
        #[arg(long)]
        no_mips: bool,
    },
    /// Write a 3-panel UV alignment overlay comparison `[Original | 50/50 Blend | Replacement]`.
    BlendCompare {
        original: PathBuf,
        replacement: PathBuf,
        #[arg(long)]
        out: PathBuf,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum Unimplemented {
    Trap,
    Zero,
}

#[derive(Clone, Copy, ValueEnum)]
enum Console {
    SeriesX,
    SeriesS,
}

fn main() -> Result<()> {
    larp_core::logging::init();
    // Logs the whole marker so link-time optimisation cannot drop its text.
    tracing::info!(build = std::hint::black_box(BUILD_ID), "vodka build");
    larp_tracy::thread_name("larp-main");
    larp_tracy::wait_for_profiler();
    let cli = Cli::parse();
    match cli.command {
        Command::Inspect {
            file,
            imports,
            exports,
        } => inspect::run(&file, imports, exports),
        Command::Census {
            paths,
            strict,
            missing,
        } => census::run(paths, strict, missing),
        Command::LibExports { lib, list } => inspect::lib_exports(&lib, list),
        Command::ShaderInfo {
            paths,
            verbose,
            disasm,
        } => shader::run(paths, verbose || disasm, disasm),
        Command::Translate {
            paths,
            validate,
            pipelines,
            list,
            jobs,
        } => {
            // `LARP_VIEW_LIMIT=<null slot>`: translate as on a host whose view heap is capped
            // there, with the end of the title's slots that follows from it.
            if let Some(n) = std::env::var("LARP_VIEW_LIMIT").ok().and_then(|v| v.parse().ok()) {
                larp_hle::translate_as_host(n);
            }
            translate::run(paths, validate, pipelines, list, jobs)
        }
        Command::PrepareShaders {
            paths,
            pipelines,
            jobs,
        } => translate::prepare_shaders(paths, pipelines, jobs),
        Command::Run {
            exe,
            unimplemented,
            strict,
            execute,
            console,
            stream_budget,
            card_budget,
            title_args,
        } => {
            // Mods load before the title is mapped and started, as LarpCity's do.
            let _sched_guard = if execute {
                let guard = boost_process_scheduling();
                mods::start_ultrawide(exe.parent());
                mods::load_mods();
                Some(guard)
            } else {
                None
            };
            run::run(&exe, unimplemented, strict, execute, console, stream_budget, card_budget, &title_args)
        }
        Command::Config => show_config(),
        Command::Nvprofile => std::process::exit(larp_hle::nvprofile::command()),
        Command::GpuCaps => match larp_gpu::linalg::probe_standalone() {
            Ok(caps) => {
                print!("{}", caps.to_kv());
                Ok(())
            }
            Err(err) => anyhow::bail!("{err}"),
        },
        Command::ScanRtgi { out } => {
            let replace_dir = std::env::var_os("LARP_SHADER_REPLACE")
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
                .or_else(|| {
                    std::env::current_exe()
                        .ok()
                        .and_then(|e| e.parent().map(|d| d.join("shader-replace")))
                        .filter(|p| p.is_dir())
                });
            let cache_dir = larp_core::Config::load().ok().map(|c| c.cache_dir);
            let (summary, json) = larp_gpu::rtgi_scan::offline_scan(replace_dir.as_deref(), cache_dir.as_deref());
            print!("{summary}");
            if let Some(path) = out {
                std::fs::write(&path, json.as_bytes())?;
                println!("Wrote {}", path.display());
            }
            Ok(())
        }
        Command::DecodeDds { input, out, sheets } => texmod::decode_dds(&input, out.as_deref(), sheets),
        Command::EncodeDds {
            input,
            out,
            format,
            width,
            height,
            no_mips,
        } => texmod::encode_dds(&input, &out, &format, width, height, no_mips),
        Command::BlendCompare {
            original,
            replacement,
            out,
        } => texmod::blend_compare(&original, &replacement, &out),
    }
}

/// Disables Windows 11 EcoQoS (`ProcessPowerThrottling`) and requests a 1 ms
/// system timer tick (`timeBeginPeriod(1)`) while the title runs so worker
/// threads and Reflex/fence waits are never stretched by power throttling or
/// the default 15.6 ms timer quantum.
struct ProcessSchedulingGuard {
    #[cfg(windows)]
    timer_active: bool,
}

#[cfg(windows)]
impl Drop for ProcessSchedulingGuard {
    fn drop(&mut self) {
        if self.timer_active {
            #[link(name = "winmm")]
            unsafe extern "system" {
                fn timeEndPeriod(uPeriod: u32) -> u32;
            }
            // SAFETY: paired with a successful `timeBeginPeriod(1)` in `boost_process_scheduling`.
            unsafe {
                timeEndPeriod(1);
            }
        }
    }
}

fn boost_process_scheduling() -> ProcessSchedulingGuard {
    #[cfg(windows)]
    {
        #[repr(C)]
        struct ProcessPowerThrottlingState {
            version: u32,
            control_mask: u32,
            state_mask: u32,
        }
        const PROCESS_POWER_THROTTLING: u32 = 4;
        const PROCESS_POWER_THROTTLING_CURRENT_VERSION: u32 = 1;
        const PROCESS_POWER_THROTTLING_EXECUTION_SPEED: u32 = 0x1;

        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetCurrentProcess() -> *mut std::ffi::c_void;
            fn SetProcessInformation(
                hProcess: *mut std::ffi::c_void,
                ProcessInformationClass: u32,
                ProcessInformation: *const std::ffi::c_void,
                ProcessInformationSize: u32,
            ) -> i32;
        }
        #[link(name = "winmm")]
        unsafe extern "system" {
            fn timeBeginPeriod(uPeriod: u32) -> u32;
        }

        let state = ProcessPowerThrottlingState {
            version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
            control_mask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
            state_mask: 0,
        };
        // SAFETY: valid current-process handle and properly sized `PROCESS_POWER_THROTTLING_STATE`.
        let eco_disabled = unsafe {
            SetProcessInformation(
                GetCurrentProcess(),
                PROCESS_POWER_THROTTLING,
                (&raw const state).cast(),
                std::mem::size_of::<ProcessPowerThrottlingState>() as u32,
            ) != 0
        };
        // SAFETY: standard WinMM 1 ms multimedia timer request; released in `Drop`.
        let timer_active = unsafe { timeBeginPeriod(1) == 0 };
        tracing::info!(
            eco_qos_disabled = eco_disabled,
            timer_1ms = timer_active,
            "process scheduling: Windows EcoQoS disabled & 1 ms timer requested"
        );
        ProcessSchedulingGuard { timer_active }
    }
    #[cfg(not(windows))]
    {
        ProcessSchedulingGuard {}
    }
}

fn show_config() -> Result<()> {
    let cfg = larp_core::Config::load()?;
    let game = match &cfg.game_dir {
        Some(p) if p.exists() => format!("{}", p.display()),
        Some(p) => format!("{}  (does not exist)", p.display()),
        None => "(not set)".to_owned(),
    };
    println!("game_dir    : {game}");
    println!("cache_dir   : {}", cfg.cache_dir.display());
    println!("data_dir    : {}", cfg.data_dir.display());
    for p in cfg.game_dir.iter().chain([&cfg.cache_dir, &cfg.data_dir]) {
        if let Err(e) = larp_core::ensure_outside_repo(p) {
            println!("POLICY VIOLATION: {e}");
        }
    }
    Ok(())
}

/// Paths given on the command line, or the game directory (`LARP_GAME_DIR`).
pub(crate) fn default_paths(paths: Vec<PathBuf>) -> Result<Vec<PathBuf>> {
    if !paths.is_empty() {
        return Ok(paths);
    }
    let game = larp_core::Config::load()?.game_dir;
    anyhow::ensure!(game.is_some(), "no paths given and LARP_GAME_DIR is not set");
    Ok(game.into_iter().collect())
}
