use std::{
    fs::{self, File},
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use serde::Serialize;
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

use crate::{config::Config, hardware, settings, updater};

const MAX_LAUNCHER_LOG_BYTES: usize = 3 * 1024 * 1024;
const MAX_CRASH_LOG_BYTES: usize = 1024 * 1024;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportLogsResult {
    pub path: String,
    pub files_included: Vec<String>,
    pub size_bytes: u64,
}

/// Replaces Windows user-profile folder names (`C:\Users\<name>` or `C:/Users/<name>`)
/// with `<USER>` so players can share diagnostic logs without exposing their Windows username.
pub fn sanitize_usernames(input: &str) -> String {
    let bytes = input.as_bytes();
    let lower = input.to_ascii_lowercase();
    let lower_bytes = lower.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;

    while i < bytes.len() {
        let rem = &lower_bytes[i..];
        let matched = if rem.starts_with(b"\\users\\") {
            Some((b'\\', 7usize))
        } else if rem.starts_with(b"/users/") {
            Some((b'/', 7usize))
        } else {
            None
        };

        if let Some((sep, prefix_len)) = matched {
            out.push_str(&input[i..i + prefix_len]);
            let name_start = i + prefix_len;
            let mut name_end = name_start;
            while name_end < bytes.len() {
                let b = bytes[name_end];
                if b == b'\\'
                    || b == b'/'
                    || b == b'"'
                    || b == b'\''
                    || b == b'\r'
                    || b == b'\n'
                    || b == b'\t'
                    || b == b'<'
                    || b == b'>'
                    || b == b','
                    || b == b';'
                    || b == b')'
                    || b == b']'
                {
                    break;
                }
                name_end += 1;
            }
            let seg = &input[name_start..name_end];
            let keep_public = seg.is_empty()
                || seg.eq_ignore_ascii_case("public")
                || seg.eq_ignore_ascii_case("default")
                || seg.eq_ignore_ascii_case("all users");
            if keep_public {
                out.push_str(seg);
            } else {
                let _ = sep;
                out.push_str("<USER>");
            }
            i = name_end;
        } else {
            // Advance by one full UTF-8 character.
            let ch = input[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }

    out
}

fn read_tail_utf8(path: &Path, max_bytes: usize) -> Option<String> {
    let mut file = File::open(path).ok()?;
    let len = file.metadata().ok()?.len() as usize;
    if len == 0 {
        return None;
    }
    let truncated = len > max_bytes;
    let start = len.saturating_sub(max_bytes);
    if start > 0 {
        file.seek(SeekFrom::Start(start as u64)).ok()?;
    }
    let mut buf = Vec::with_capacity(len.min(max_bytes));
    file.read_to_end(&mut buf).ok()?;
    let raw = String::from_utf8_lossy(&buf);
    if truncated {
        let trimmed = raw
            .find('\n')
            .map(|idx| &raw[idx + 1..])
            .unwrap_or(&raw);
        Some(format!(
            "[... earlier log entries omitted; last {} KiB of {} KiB shown ...]\n{}",
            max_bytes / 1024,
            len / 1024,
            trimmed
        ))
    } else {
        Some(raw.into_owned())
    }
}

fn redact_path_field(path: &Path) -> PathBuf {
    if path.as_os_str().is_empty() {
        PathBuf::new()
    } else {
        PathBuf::from("<REDACTED_LOCAL_PATH>")
    }
}

fn format_gib(bytes: u64) -> String {
    format!("{:.1} GiB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
}

fn extract_latest_card_times(log_text: &str) -> Option<String> {
    let lines: Vec<&str> = log_text.lines().collect();
    let last_idx = lines
        .iter()
        .rposition(|line| line.contains("the card's time by what ran (LARP_CARD_TIMES)"))?;

    let mut out = String::new();
    let main_line = lines[last_idx].trim();
    if let Some((head, rest)) = main_line.split_once("the heaviest as ms a frame") {
        out.push_str(head.trim());
        out.push('\n');
        let (heaviest_part, draws_part) = rest
            .split_once("; the draws of all pipelines")
            .map(|(h, d)| (h, Some(d)))
            .unwrap_or((rest, None));
        let heaviest_body = heaviest_part
            .split_once("):")
            .map(|(_, b)| b.trim())
            .unwrap_or(heaviest_part.trim());
        out.push_str("Top GPU passes (ms/frame | stretches/frame, longest ms):\n");
        for (idx, item) in heaviest_body.split("; ").enumerate().take(25) {
            let trimmed = item.trim();
            if !trimmed.is_empty() {
                out.push_str(&format!("  {:>2}. {trimmed}\n", idx + 1));
            }
        }
        if let Some(draws_tail) = draws_part {
            let draws_body = draws_tail
                .split_once("a frame:")
                .map(|(_, b)| b.trim())
                .unwrap_or(draws_tail.trim());
            if !draws_body.is_empty() {
                out.push_str("Top pixel-stage draw groups (ms/frame):\n");
                for (idx, item) in draws_body.split("; ").enumerate().take(15) {
                    let trimmed = item.trim();
                    if !trimmed.is_empty() {
                        out.push_str(&format!("  {:>2}. {trimmed}\n", idx + 1));
                    }
                }
            }
        }
    } else {
        out.push_str(main_line);
        out.push('\n');
    }

    for extra in lines.iter().skip(last_idx + 1).take(12) {
        if extra.contains("(LARP_CARD_TIMES)") {
            out.push_str(extra.trim());
            out.push('\n');
        }
    }

    Some(out)
}

fn build_summary_report(
    config: &Config,
    session_summary: Option<&str>,
    card_times_block: Option<&str>,
) -> String {
    let hw = hardware::detect();
    let mut out = String::new();
    out.push_str("============================================================\n");
    out.push_str("Allan Diagnostic Log Bundle\n");
    out.push_str("============================================================\n");
    out.push_str(&format!(
        "Allan Version : v{} ({})\n",
        updater::CURRENT_VERSION,
        env!("VODKA_BUILD_ID")
    ));
    out.push_str(&format!("OS            : {}\n", hw.os));
    out.push_str(&format!(
        "CPU           : {} ({} logical threads)\n",
        hw.cpu_name.as_deref().unwrap_or("Unknown"),
        hw.logical_cores
    ));
    if hw.ram_total_bytes > 0 {
        out.push_str(&format!(
            "RAM           : {} total ({} available, {} commit limit)\n",
            format_gib(hw.ram_total_bytes),
            format_gib(hw.ram_avail_bytes),
            format_gib(hw.pagefile_total_bytes)
        ));
    }
    if !hw.gpus.is_empty() {
        for (idx, gpu) in hw.gpus.iter().enumerate() {
            let role = if gpu.is_integrated { "iGPU" } else { "dGPU" };
            out.push_str(&format!(
                "GPU #{:<2}       : [{}] {} (VRAM: {}, Shared: {})\n",
                idx + 1,
                role,
                gpu.name,
                format_gib(gpu.vram_bytes),
                format_gib(gpu.shared_bytes)
            ));
        }
    } else if let Some(gpu) = &hw.gpu {
        let vram = hw
            .vram_bytes
            .map(|b| format_gib(b as u64))
            .unwrap_or_else(|| "Unknown".into());
        out.push_str(&format!("GPU           : {} (VRAM: {})\n", gpu, vram));
    }

    let l = &config.launch;
    out.push_str("\n--- Active Launch Configuration ---\n");
    out.push_str(&format!(
        "Console       : {}\nResolution    : {} (Ultrawide: {})\n",
        l.console, l.resolution, l.ultrawide
    ));
    out.push_str(&format!(
        "City Governor : {} | VRS: {} | RT Phase: {} | Far-TLAS Skip: {}\n",
        l.city_governor, l.vrs_mode, l.rt_half_rate, l.rt_skip_far
    ));
    out.push_str(&format!(
        "RT Max Dist   : {} | RT Foliage: {} | Max Aniso: {} | Foliage Preset: {}\n",
        l.rt_max_dist, l.rt_foliage, l.max_anisotropy, l.foliage_preset
    ));
    out.push_str(&format!(
        "VRAM Guard    : {} | Offload Cold L0: {} | Prioritize RAM: {}\n",
        l.vram_guard, l.offload_cold_l0, l.prioritize_ram
    ));
    out.push_str(&format!(
        "MFG Unlocker  : {} | DLSS Preset: {} | DLSS INT8: {} | XeSS FG: {} | ANR FG: {}\n",
        l.use_mfg_unlocker, l.dlss_preset, l.dlss_int8, l.xess_frame_generation, l.anr_frame_generation
    ));
    out.push_str(&format!(
        "RT Bypass     : {} | RR Denoiser Bypass: {} | Skip RT Build: {} | 32-bit HDR RT: {} | Async Compute: {} | Subrender Workers: {}\n",
        l.rt_bypass, l.rr_rt_blend, l.skip_rt_build, l.downgrade_fp16_rt, l.async_compute, l.subrender_workers
    ));
    out.push_str(&format!(
        "Allow Tearing : {} | VSync: {} | iGPU Offload: {} | Mods Enabled: {}\n",
        l.allow_tearing, l.vsync, l.igpu_offload, l.mods_enabled
    ));

    if let Some(summary) = session_summary.map(str::trim).filter(|s| !s.is_empty()) {
        out.push_str("\n--- Last Gameplay Session Stats ---\n");
        out.push_str(&sanitize_usernames(summary));
        out.push('\n');
    }

    if let Some(card_times) = card_times_block.map(str::trim).filter(|s| !s.is_empty()) {
        out.push_str("\n--- GPU Pass Breakdown (LARP_CARD_TIMES) ---\n");
        out.push_str(&sanitize_usernames(card_times));
        out.push('\n');
    }

    out
}

pub fn export_bundle(
    base: &Path,
    config: &Config,
    dest: &Path,
    session_summary: Option<&str>,
    live_console: Option<&str>,
) -> Result<ExportLogsResult> {
    if let Some(parent) = dest.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .with_context(|| format!("Creating folder {}", parent.display()))?;
    }

    let file = File::create(dest)
        .with_context(|| format!("Creating diagnostic archive {}", dest.display()))?;
    let mut zip = ZipWriter::new(file);
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    let mut files_included = Vec::new();

    // 1. Read main launcher log (if present) so we can also embed any LARP_CARD_TIMES breakdown in summary.
    let launcher_log = base.join("logs").join("launcher.log");
    let log_text = read_tail_utf8(&launcher_log, MAX_LAUNCHER_LOG_BYTES);
    let card_times_block = log_text
        .as_deref()
        .and_then(extract_latest_card_times)
        .or_else(|| live_console.and_then(extract_latest_card_times));

    // 2. Hardware + active config + last session telemetry + GPU pass breakdown
    let summary = build_summary_report(config, session_summary, card_times_block.as_deref());
    zip.start_file("session-summary.txt", opts)?;
    zip.write_all(summary.as_bytes())?;
    files_included.push("session-summary.txt".into());

    // 3. Main launcher + game runtime log (sanitized tail up to 3 MiB)
    if let Some(log_text) = log_text {
        let clean = sanitize_usernames(&log_text);
        zip.start_file("launcher.log", opts)?;
        zip.write_all(clean.as_bytes())?;
        files_included.push("launcher.log".into());
    } else if let Some(console) = live_console.map(str::trim).filter(|s| !s.is_empty()) {
        let clean = sanitize_usernames(console);
        zip.start_file("console-capture.log", opts)?;
        zip.write_all(clean.as_bytes())?;
        files_included.push("console-capture.log".into());
    }

    // 3. Crash log + settings.ini from the game data directory (if present)
    let data_dir = if !config.paths.data_dir.as_os_str().is_empty() {
        Some(config.paths.data_dir.clone())
    } else {
        None
    };
    if let Some(data_dir) = data_dir {
        let crash_log = data_dir.join("7952987A").join("crashes.log");
        if let Some(crash_text) = read_tail_utf8(&crash_log, MAX_CRASH_LOG_BYTES) {
            let clean = sanitize_usernames(&crash_text);
            zip.start_file("crashes.log", opts)?;
            zip.write_all(clean.as_bytes())?;
            files_included.push("crashes.log".into());
        }

        let ini_path = settings::path(&data_dir);
        if let Ok(ini_text) = fs::read_to_string(&ini_path)
            && !ini_text.trim().is_empty()
        {
            let clean = sanitize_usernames(&ini_text);
            zip.start_file("settings.ini", opts)?;
            zip.write_all(clean.as_bytes())?;
            files_included.push("settings.ini".into());
        }
    }

    // 4. Sanitized launcher-config.json (redacting personal local paths)
    let mut redacted = config.clone();
    redacted.paths.game_dir = redact_path_field(&redacted.paths.game_dir);
    redacted.paths.larp_exe = redact_path_field(&redacted.paths.larp_exe);
    redacted.paths.data_dir = redact_path_field(&redacted.paths.data_dir);
    redacted.paths.cache_dir = redact_path_field(&redacted.paths.cache_dir);
    redacted.paths.bindings = redact_path_field(&redacted.paths.bindings);
    redacted.paths.shader_replace = redact_path_field(&redacted.paths.shader_replace);
    redacted.paths.loading_screens = redact_path_field(&redacted.paths.loading_screens);
    redacted.launch.mfg_unlocker = redact_path_field(&redacted.launch.mfg_unlocker);
    if let Ok(json) = serde_json::to_string_pretty(&redacted) {
        zip.start_file("launcher-config.json", opts)?;
        zip.write_all(json.as_bytes())?;
        files_included.push("launcher-config.json".into());
    }

    let finished = zip.finish().context("Finalizing diagnostic ZIP archive")?;
    let size_bytes = finished.metadata().map(|m| m.len()).unwrap_or(0);

    Ok(ExportLogsResult {
        path: dest.to_string_lossy().into_owned(),
        files_included,
        size_bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use zip::ZipArchive;

    #[test]
    fn sanitizes_windows_user_paths() {
        let raw = concat!(
            "Opening C:\\Users\\SecretPlayer\\AppData\\Roaming\\Allan\\launcher.log\n",
            "Path: c:/users/Alice/Documents/save.dat\n",
            "Keep: C:\\Users\\Public\\Games\\GTA6 and G:\\Grand Theft Auto VI\\allan.exe\n",
        );
        let clean = sanitize_usernames(raw);
        assert!(!clean.contains("SecretPlayer"), "cleaned: {clean}");
        assert!(!clean.contains("Alice"), "cleaned: {clean}");
        assert!(clean.contains("C:\\Users\\<USER>\\AppData\\Roaming\\Allan\\launcher.log"));
        assert!(clean.contains("c:/users/<USER>/Documents/save.dat"));
        assert!(clean.contains("C:\\Users\\Public\\Games\\GTA6"));
        assert!(clean.contains("G:\\Grand Theft Auto VI\\allan.exe"));
    }

    #[test]
    fn exports_sanitized_diagnostic_zip_bundle() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().join("base");
        let data_dir = dir.path().join("data");
        fs::create_dir_all(base.join("logs")).unwrap();
        fs::create_dir_all(data_dir.join("7952987A")).unwrap();

        fs::write(
            base.join("logs").join("launcher.log"),
            "[stdout] loading C:\\Users\\PrivateUser\\Games\\gta.exe\n[stdout] 48.2 fps, 20.7 ms/frame, 7900 draws/frame\n",
        )
        .unwrap();
        fs::write(
            data_dir.join("7952987A").join("crashes.log"),
            "crash at C:\\Users\\PrivateUser\\allan.exe+0x1234\n",
        )
        .unwrap();
        fs::write(
            data_dir.join("7952987A").join("settings.ini"),
            "[picture]\nupscaler = dlss\n",
        )
        .unwrap();

        let mut cfg = Config::initial(&base);
        cfg.paths.data_dir = data_dir.clone();
        cfg.paths.game_dir = PathBuf::from("C:\\Users\\PrivateUser\\GTA6");

        let dest = dir.path().join("allan-logs.zip");
        let res = export_bundle(
            &base,
            &cfg,
            &dest,
            Some("Duration: 12:34\nAvg FPS: 48.2\n1% Low: 34.0"),
            None,
        )
        .unwrap();

        assert!(res.size_bytes > 0);
        assert_eq!(res.files_included.len(), 5);

        let mut archive = ZipArchive::new(File::open(&dest).unwrap()).unwrap();
        let mut read_member = |name: &str| {
            let mut s = String::new();
            archive.by_name(name).unwrap().read_to_string(&mut s).unwrap();
            s
        };

        let summary = read_member("session-summary.txt");
        assert!(summary.contains("Avg FPS: 48.2"));
        assert!(summary.contains("1% Low: 34.0"));

        let log = read_member("launcher.log");
        assert!(!log.contains("PrivateUser"));
        assert!(log.contains("C:\\Users\\<USER>\\Games\\gta.exe"));

        let crash = read_member("crashes.log");
        assert!(!crash.contains("PrivateUser"));

        let cfg_json = read_member("launcher-config.json");
        assert!(!cfg_json.contains("PrivateUser"));
        assert!(cfg_json.contains("<REDACTED_LOCAL_PATH>"));

        let ini = read_member("settings.ini");
        assert!(ini.contains("upscaler = dlss"));
    }

    #[test]
    fn embeds_latest_larp_card_times_breakdown_in_summary() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().join("base");
        fs::create_dir_all(base.join("logs")).unwrap();
        fs::write(
            base.join("logs").join("launcher.log"),
            concat!(
                "[stdout] INFO the card's time by what ran (LARP_CARD_TIMES), per frame over 120 frames: graphics queue 24.50 ms in 10 kinds, compute queue 2.10 ms in 2 kinds, 0.0 marks not taken (list full); the heaviest as ms a frame (stretches a frame, the longest stretch in ms): cs_ffd9788b 6.400 (1.0, 6.400); draws: ps_aa11 4.200 (12.0, 0.900); the draws of all pipelines by their last stage's program (the pixel program where there is one), the heaviest thirty of 2 as ms a frame: ps_aa11 4.200\n",
                "[stdout] INFO the time submissions stood sent and not begun (LARP_CARD_TIMES), per frame over 120 frames, by the waits put on their queue ahead of them: behind a wait for the copy queue 0.420 ms\n",
            ),
        )
        .unwrap();

        let cfg = Config::initial(&base);
        let dest = dir.path().join("gpu-pass-logs.zip");
        export_bundle(&base, &cfg, &dest, None, None).unwrap();

        let mut archive = ZipArchive::new(File::open(&dest).unwrap()).unwrap();
        let mut summary = String::new();
        archive
            .by_name("session-summary.txt")
            .unwrap()
            .read_to_string(&mut summary)
            .unwrap();
        assert!(summary.contains("GPU Pass Breakdown (LARP_CARD_TIMES)"));
        assert!(summary.contains("1. cs_ffd9788b 6.400"));
        assert!(summary.contains("1. ps_aa11 4.200"));
        assert!(summary.contains("behind a wait for the copy queue 0.420 ms"));
    }
}
