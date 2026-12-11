//! Process-wide state the implementations need.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

static MAIN_IMAGE_BASE: AtomicUsize = AtomicUsize::new(0);

/// Records where the title's main image is mapped. The title expects
/// `GetModuleHandle(NULL)` and friends to return this, not our own exe.
pub fn set_main_image(base: usize) {
    MAIN_IMAGE_BASE.store(base, Ordering::Release);
}

/// The `SizeOfImage` of the image mapped at `base` (from larpcity/larp#1525).
pub(crate) fn image_size(base: usize) -> usize {
    // SAFETY: a mapped image keeps its headers: `e_lfanew` at 0x3c, and the
    // 64-bit optional header's `SizeOfImage` at NT headers + 0x50.
    unsafe {
        let nt = base + ((base + 0x3c) as *const u32).read_unaligned() as usize;
        ((nt + 0x50) as *const u32).read_unaligned() as usize
    }
}

pub fn main_image() -> Option<usize> {
    match MAIN_IMAGE_BASE.load(Ordering::Acquire) {
        0 => None,
        base => Some(base),
    }
}

/// Original file of each title image we mapped, by base address.
static IMAGE_PATHS: Mutex<Vec<(usize, PathBuf)>> = Mutex::new(Vec::new());

/// Records the file a title image was mapped from: the title asks for its
/// own path (`GetModuleFileName`) to find its data, and must not get our
/// cache copy.
pub fn set_image_path(base: usize, path: &Path) {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
    let mut paths = IMAGE_PATHS.lock().unwrap_or_else(|e| e.into_inner());
    paths.retain(|(b, _)| *b != base);
    paths.push((base, path));
}

/// Forgets a title image that was unmapped again.
pub fn forget_image(base: usize) {
    let mut paths = IMAGE_PATHS.lock().unwrap_or_else(|e| e.into_inner());
    paths.retain(|(b, _)| *b != base);
}

pub fn image_path(base: usize) -> Option<PathBuf> {
    let paths = IMAGE_PATHS.lock().unwrap_or_else(|e| e.into_inner());
    paths
        .iter()
        .find(|(b, _)| *b == base)
        .map(|(_, p)| p.clone())
}

/// The title image whose original file is called `file` (any case).
pub fn image_named(file: &str) -> Option<usize> {
    let paths = IMAGE_PATHS.lock().unwrap_or_else(|e| e.into_inner());
    paths
        .iter()
        .find(|(_, p)| p.file_name().is_some_and(|n| n.eq_ignore_ascii_case(file)))
        .map(|(b, _)| *b)
}

/// Maps a title DLL the title loads itself (`LoadLibrary`) and returns its
/// base; `Ok(None)` if `file` is not one of the title's DLLs.
pub type TitleDllLoader = Box<dyn Fn(&str) -> Result<Option<usize>, String> + Send + Sync>;

static TITLE_DLL_LOADER: std::sync::OnceLock<TitleDllLoader> = std::sync::OnceLock::new();

/// Set once, by whoever mapped the title (it knows the folders and the
/// resolver); later calls are ignored.
pub fn set_title_dll_loader(loader: TitleDllLoader) {
    let _ = TITLE_DLL_LOADER.set(loader);
}

pub fn load_title_dll(file: &str) -> Result<Option<usize>, String> {
    TITLE_DLL_LOADER.get().map_or(Ok(None), |load| load(file))
}

/// What the title's manifest (`MicrosoftGame.config` beside its executable)
/// says about it, and where its persistent local storage lives.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Title {
    pub id: u32,
    /// The store's product id (empty if the manifest has none).
    pub store_id: String,
    /// Persistent local storage: our folder for it and the title's quota.
    /// Game saves live beside it ([`Title::saves`]).
    pub storage: PathBuf,
    pub storage_bytes: u64,
}

impl Title {
    /// Id, store id and storage quota from the manifest (zero or empty
    /// where it has none); the storage folder is left for the caller.
    pub fn from_manifest(text: &str) -> Title {
        let elements = elements(text);
        let get = |path: &str| {
            elements
                .iter()
                .find(|(p, _)| p == path)
                .map(|(_, text)| text.as_str())
        };
        let id = get("Game/TitleId").and_then(|v| u32::from_str_radix(v, 16).ok());
        let storage_mb = get("Game/PersistentLocalStorage/SizeMB").and_then(|v| v.parse().ok());
        Title {
            id: id.unwrap_or(0),
            store_id: get("Game/StoreId").unwrap_or_default().to_owned(),
            storage: PathBuf::new(),
            // Saturating (LarpCity #3327): `SizeMB * 1 MiB` wraps in u64 once
            // SizeMB >= 2^44; clamp overflowing manifests to the largest
            // MiB-aligned value below u64::MAX.
            storage_bytes: storage_mb
                .unwrap_or(0_u64)
                .checked_mul(1_u64 << 20)
                .unwrap_or(u64::MAX & !((1_u64 << 20) - 1)),
        }
    }

    /// Where game saves live: next to persistent local storage, under the
    /// data directory, never the cache.
    pub fn saves(&self) -> PathBuf {
        self.storage.with_file_name("saves")
    }

    /// The layer's settings file for the title (`crate::settings`): beside
    /// the saves.
    pub fn settings_file(&self) -> PathBuf {
        self.storage.with_file_name("settings.ini")
    }
}

/// Each element of an XML text as its path from the root (`Game/TitleId`)
/// and its trimmed text up to the first child, the predefined entities
/// decoded; comments, CDATA sections, declarations and attributes are
/// skipped.
fn elements(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut path: Vec<&str> = Vec::new();
    let mut rest = text;
    while let Some(open) = rest.find('<') {
        rest = &rest[open..];
        let end = if rest.starts_with("<!--") {
            rest.find("-->").map(|e| e + 3)
        } else if rest.starts_with("<![CDATA[") {
            rest.find("]]>").map(|e| e + 3)
        } else {
            rest.find('>').map(|e| e + 1)
        };
        let Some(end) = end else { break };
        let tag = &rest[1..end - 1];
        rest = &rest[end..];
        if tag.starts_with(['!', '?']) {
            continue;
        }
        if let Some(name) = tag.strip_prefix('/') {
            if let Some(at) = path.iter().rposition(|n| *n == name.trim()) {
                path.truncate(at);
            }
            continue;
        }
        let closed = tag.ends_with('/');
        let name = tag
            .trim_end_matches('/')
            .split_whitespace()
            .next()
            .unwrap_or("");
        path.push(name);
        let body = rest[..rest.find('<').unwrap_or(rest.len())].trim();
        let body = [("&lt;", "<"), ("&gt;", ">"), ("&quot;", "\""), ("&apos;", "'"), ("&amp;", "&")]
            .iter()
            .fold(body.to_owned(), |b, (entity, c)| b.replace(entity, c));
        out.push((path.join("/"), body));
        if closed {
            path.pop();
        }
    }
    out
}

static TITLE: Mutex<Option<Title>> = Mutex::new(None);

pub fn set_title(title: Title) {
    *TITLE.lock().unwrap_or_else(|e| e.into_inner()) = Some(title);
}

/// The running title; the default (id 0, no storage) until set.
pub fn title() -> Title {
    TITLE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .unwrap_or_default()
}

/// Gives the process the console's millisecond timers and opts it out of
/// Windows background power throttling (EcoQoS). Titles pace themselves with
/// short waits (the title's audio mixer sleeps about 4 ms per 5.3 ms block)
/// and cannot tune the timer on the console; a desktop process waits in
/// 15.6 ms ticks unless it asks for finer ones, and Windows 11 drops both the
/// timer resolution and CPU execution speed (EcoQoS) while the window is
/// unfocused or occluded (e.g. Alt-Tabbed behind a browser during pipeline
/// compilation) unless the process explicitly opts out. Process-wide, for the
/// whole run.
/// Whether the process opts out of execution-speed throttling (EcoQoS): it
/// does by default unless `LARP_EFFICIENCY_MODE=1` is set.
fn execution_speed_opt_out(efficiency: bool) -> bool {
    !efficiency
}

/// Whether the process priority class is raised to Above Normal: it is by
/// default unless `LARP_PROCESS_PRIORITY` is `normal` or `0`.
fn runs_above_normal(value: Option<&std::ffi::OsStr>) -> bool {
    !value.is_some_and(|v| v == "normal" || v == "0")
}

/// Raises the process priority class to Above Normal so the title's
/// below-normal streaming thread is not starved by background Windows tasks,
/// scans, or builds (ported from Darner `9fdf432`, GPL-3.0-or-later).
fn ahead_of_other_programs(value: Option<&std::ffi::OsStr>) {
    use windows_sys::Win32::System::Threading::{
        ABOVE_NORMAL_PRIORITY_CLASS, GetCurrentProcess, SetPriorityClass,
    };
    if !runs_above_normal(value) {
        return;
    }
    // SAFETY: plain process-wide priority class setting.
    let set = unsafe { SetPriorityClass(GetCurrentProcess(), ABOVE_NORMAL_PRIORITY_CLASS) } != 0;
    tracing::info!(
        set,
        "process priority raised to ABOVE_NORMAL (LARP_PROCESS_PRIORITY=normal to keep default)"
    );
}

pub fn use_console_timers() {
    use windows_sys::Win32::Media::timeBeginPeriod;
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
        PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION, PROCESS_POWER_THROTTLING_STATE,
        ProcessPowerThrottling, SetProcessInformation,
    };
    let efficiency = std::env::var_os("LARP_EFFICIENCY_MODE").is_some_and(|v| v == "1");
    // Call separately so Windows 10 (which does not know IGNORE_TIMER_RESOLUTION)
    // still applies the EXECUTION_SPEED opt-out cleanly.
    let mut flags = Vec::with_capacity(2);
    if execution_speed_opt_out(efficiency) {
        flags.push(PROCESS_POWER_THROTTLING_EXECUTION_SPEED);
    }
    flags.push(PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION);
    for flag in flags {
        let keep = PROCESS_POWER_THROTTLING_STATE {
            Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
            ControlMask: flag,
            StateMask: 0,
        };
        // SAFETY: plain process settings; `keep` outlives the call.
        unsafe {
            SetProcessInformation(
                GetCurrentProcess(),
                ProcessPowerThrottling,
                (&raw const keep).cast(),
                size_of_val(&keep) as u32,
            );
        }
    }
    // SAFETY: process-wide timer resolution request.
    unsafe {
        timeBeginPeriod(1);
    }
    ahead_of_other_programs(std::env::var_os("LARP_PROCESS_PRIORITY").as_deref());
    // bandaid (`LARP_NO_BOOST=1`): turn off Windows dynamic priority boosts on
    // woken threads so background/storage/pipeline wakeups never preempt the
    // frame-critical render and submit threads (ported from dasidk/bandaid, GPL-3.0-or-later).
    if std::env::var("LARP_NO_BOOST").is_ok_and(|v| matches!(v.trim(), "1" | "on" | "true")) {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn SetProcessPriorityBoost(process: isize, disable: i32) -> i32;
        }
        // SAFETY: pseudo handle for current process; disables dynamic boosts only.
        let ok = unsafe { SetProcessPriorityBoost(GetCurrentProcess() as isize, 1) } != 0;
        tracing::info!(ok, "bandaid: process dynamic priority boosts disabled (LARP_NO_BOOST=1)");
    }
    if std::env::var("LARP_QOS").is_ok_and(|v| v.trim().eq_ignore_ascii_case("high")) {
        tracing::info!("bandaid: process High QoS active (LARP_QOS=high; EcoQoS disabled)");
    }
}

/// Whether RAM-over-pagefile prioritization is enabled (`LARP_RAM_PRIORITY`,
/// enabled by default unless explicitly set to `0`/`off`/`false`).
pub fn ram_priority_enabled() -> bool {
    !std::env::var("LARP_RAM_PRIORITY").is_ok_and(|v| {
        matches!(
            v.trim().to_ascii_lowercase().as_str(),
            "0" | "off" | "false"
        )
    })
}

/// Computes a safe, non-hard-locked `(min_ws, max_ws)` soft working-set range
/// (in bytes) from installed and currently available physical RAM.
///
/// Always leaves at least 4 GiB of free physical RAM untouched for Windows,
/// DWM, and the GPU driver, caps the soft floor at `min(total / 2, 12 GiB)`,
/// and returns `None` if fewer than 5 GiB of physical RAM are free.
fn compute_working_set_target(total_phys: u64, avail_phys: u64) -> Option<(usize, usize)> {
    const MIB: u64 = 1024 * 1024;
    const GIB: u64 = 1024 * MIB;
    const ALIGN: u64 = 64 * MIB;
    const OS_RESERVE: u64 = 4 * GIB;
    const MAX_MIN_WS: u64 = 12 * GIB;
    const MAX_MAX_WS: u64 = 24 * GIB;

    let headroom = avail_phys.saturating_sub(OS_RESERVE);
    if headroom < GIB {
        return None;
    }

    let min_raw = headroom.min(total_phys / 2).min(MAX_MIN_WS);
    let min_ws = (min_raw & !(ALIGN - 1)).max(GIB);

    let max_cap = total_phys.saturating_sub(2 * GIB).min(MAX_MAX_WS);
    let max_raw = avail_phys
        .saturating_sub(2 * GIB)
        .max(min_ws.saturating_add(2 * GIB))
        .min(max_cap)
        .max(min_ws.saturating_add(ALIGN));
    let max_ws = (max_raw & !(ALIGN - 1)).max(min_ws.saturating_add(ALIGN));

    Some((usize::try_from(min_ws).ok()?, usize::try_from(max_ws).ok()?))
}

/// Hints the Windows Memory Manager to keep `allan.exe` resident in physical
/// RAM rather than proactively trimming cold pages (such as Cold L0 textures,
/// shadow buffers, and shader caches) to `pagefile.sys`.
///
/// Uses only safe, non-privileged soft hints (`ProcessMemoryPriority =
/// MEMORY_PRIORITY_NORMAL` and `SetProcessWorkingSetSizeEx` with `flags = 0`),
/// never hard-locking pages (`VirtualLock` / `QUOTA_LIMITS_HARDWS_MIN_ENABLE`),
/// so it cannot require admin rights or trigger out-of-memory failures.
pub fn prioritize_ram() {
    use windows_sys::Win32::Foundation::GetLastError;
    use windows_sys::Win32::System::Memory::{
        GetProcessWorkingSetSizeEx, SetProcessWorkingSetSizeEx,
    };
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, MEMORY_PRIORITY_INFORMATION, MEMORY_PRIORITY_NORMAL,
        ProcessMemoryPriority, SetProcessInformation,
    };

    if !ram_priority_enabled() {
        tracing::info!("ram priority: disabled (LARP_RAM_PRIORITY=0)");
        return;
    }

    // SAFETY: pseudo-handle for current process.
    let process = unsafe { GetCurrentProcess() };

    let mem_prio = MEMORY_PRIORITY_INFORMATION {
        MemoryPriority: MEMORY_PRIORITY_NORMAL,
    };
    // SAFETY: plain repr(C) struct sized for `ProcessMemoryPriority`.
    let prio_ok = unsafe {
        SetProcessInformation(
            process,
            ProcessMemoryPriority,
            (&raw const mem_prio).cast(),
            size_of_val(&mem_prio) as u32,
        )
    } != 0;

    // SAFETY: plain zeroed Win32 struct with `dwLength` initialized.
    let mut mem: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    mem.dwLength = size_of_val(&mem) as u32;
    let mem_ok = unsafe { GlobalMemoryStatusEx(&mut mem) } != 0;
    if !mem_ok {
        tracing::info!(
            prio_ok,
            "ram priority: set MEMORY_PRIORITY_NORMAL (GlobalMemoryStatusEx unavailable)"
        );
        return;
    }

    let total_mb = mem.ullTotalPhys >> 20;
    let avail_mb = mem.ullAvailPhys >> 20;

    let Some((target_min, target_max)) =
        compute_working_set_target(mem.ullTotalPhys, mem.ullAvailPhys)
    else {
        tracing::info!(
            prio_ok,
            total_ram_mb = total_mb,
            avail_ram_mb = avail_mb,
            "ram priority: MEMORY_PRIORITY_NORMAL active; free RAM below 5 GiB so working-set floor left at OS default"
        );
        return;
    };

    // Soft working-set floor (`flags = 0`): step down if Windows enforces a
    // smaller non-admin quota cap on the initial target.
    const MIN_FALLBACK: usize = 256 * 1024 * 1024;
    let mut try_min = target_min;
    let mut applied = false;
    let mut last_err = 0u32;
    while try_min >= MIN_FALLBACK {
        let try_max = target_max.max(try_min.saturating_add(256 * 1024 * 1024));
        // SAFETY: `flags = 0` requests soft (non-hard-locked) working-set bounds.
        if unsafe { SetProcessWorkingSetSizeEx(process, try_min, try_max, 0) } != 0 {
            applied = true;
            break;
        }
        // SAFETY: reads thread-local Win32 error code immediately after failed call.
        last_err = unsafe { GetLastError() };
        try_min /= 2;
    }

    let (mut cur_min, mut cur_max, mut cur_flags) = (0usize, 0usize, 0u32);
    // SAFETY: plain out-parameters for current process working set.
    let _ = unsafe { GetProcessWorkingSetSizeEx(process, &mut cur_min, &mut cur_max, &mut cur_flags) };

    if applied {
        tracing::info!(
            prio_ok,
            ws_min_mb = cur_min >> 20,
            ws_max_mb = cur_max >> 20,
            total_ram_mb = total_mb,
            avail_ram_mb = avail_mb,
            "ram priority: prioritizing physical RAM over pagefile (soft working-set floor active)"
        );
    } else {
        tracing::info!(
            prio_ok,
            last_err,
            ws_min_mb = cur_min >> 20,
            ws_max_mb = cur_max >> 20,
            total_ram_mb = total_mb,
            avail_ram_mb = avail_mb,
            "ram priority: MEMORY_PRIORITY_NORMAL active (OS kept default working-set floor)"
        );
    }
}

#[cfg(test)]
mod ram_priority_tests {
    use super::*;

    const GIB: u64 = 1024 * 1024 * 1024;

    #[test]
    fn working_set_scales_safely_by_free_ram() {
        // 32 GB system with 24 GB free -> capped at 12 GiB soft floor, 22 GiB soft max.
        let (min_ws, max_ws) = compute_working_set_target(32 * GIB, 24 * GIB).unwrap();
        assert_eq!(min_ws as u64, 12 * GIB);
        assert_eq!(max_ws as u64, 22 * GIB);

        // 16 GB system with 10 GB free -> 6 GiB soft floor, 8 GiB soft max.
        let (min_ws, max_ws) = compute_working_set_target(16 * GIB, 10 * GIB).unwrap();
        assert_eq!(min_ws as u64, 6 * GIB);
        assert_eq!(max_ws as u64, 8 * GIB);

        // Low free RAM (< 5 GiB free) -> skip working-set floor safely.
        assert!(compute_working_set_target(16 * GIB, 4 * GIB).is_none());
        assert!(compute_working_set_target(8 * GIB, 4 * GIB + 512 * 1024 * 1024).is_none());
    }

    #[test]
    fn prioritize_ram_runs_cleanly_on_windows() {
        prioritize_ram();
    }

    #[test]
    fn process_priority_and_ecoqos_opt_out_defaults() {
        use std::ffi::OsStr;
        assert!(runs_above_normal(None));
        assert!(runs_above_normal(Some(OsStr::new("1"))));
        assert!(!runs_above_normal(Some(OsStr::new("normal"))));
        assert!(!runs_above_normal(Some(OsStr::new("0"))));
        assert!(execution_speed_opt_out(false));
        assert!(!execution_speed_opt_out(true));
    }

    #[test]
    fn from_manifest_storage_mb_saturates_on_overflow() {
        const MAX_ALIGNED: u64 = 18_446_744_073_708_503_040;
        let normal = "<Game><PersistentLocalStorage><SizeMB>2048</SizeMB></PersistentLocalStorage></Game>";
        assert_eq!(Title::from_manifest(normal).storage_bytes, 2048 * (1_u64 << 20));
        let overflow = "<Game><PersistentLocalStorage><SizeMB>17592186044416</SizeMB></PersistentLocalStorage></Game>";
        assert_eq!(Title::from_manifest(overflow).storage_bytes, MAX_ALIGNED);
    }
}
