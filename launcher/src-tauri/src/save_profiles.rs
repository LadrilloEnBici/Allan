//! Launcher-managed Savegame Profiles (`<launcher_base>/save-profiles/<profile>/`).
//!
//! Automatically protects GTA VI story saves (`<data_dir>/7952987A/saves`):
//! - Before Play: if the active save directory is empty/missing and the selected
//!   profile has saved files, restores them automatically; otherwise snapshots
//!   the active saves into the profile (keeping a rolling `.prev` backup).
//! - After Exit: syncs the latest active saves back into the selected profile so
//!   progress is never lost or reset across launches or config changes.
//! - On Profile Switch: saves the outgoing profile first, then loads the incoming
//!   profile into the active save folder.

use std::{
    fs::{self, File},
    io::{Read, Write},
    path::{Component, Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

use crate::updater;

const TITLE_ID: &str = "7952987A";
const PROFILES_DIR: &str = "save-profiles";
pub const SAVE_ARCHIVE_SCHEMA: &str = "allan-save-v1";
const MANIFEST_ENTRY: &str = "allan-save.json";
const FILES_PREFIX: &str = "files/";
const MAX_IMPORT_FILES: usize = 4096;
const MAX_IMPORT_BYTES: u64 = 128 * 1024 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SaveFileEntry {
    pub path: String,
    pub size_bytes: u64,
    pub sha256: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveArchiveManifest {
    pub schema: String,
    pub allan_version: String,
    pub title_id: String,
    pub profile: String,
    pub exported_at_unix: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    pub file_count: usize,
    pub total_bytes: u64,
    pub files: Vec<SaveFileEntry>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveProfileSummary {
    pub id: String,
    pub file_count: usize,
    pub total_bytes: u64,
    pub newest_unix: u64,
    pub is_active: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportSaveResult {
    pub path: String,
    pub profile: String,
    pub file_count: usize,
    pub total_bytes: u64,
    pub archive_bytes: u64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportSaveResult {
    pub profile: String,
    pub file_count: usize,
    pub total_bytes: u64,
    pub verified_manifest: bool,
    pub source_profile: Option<String>,
    pub source_version: Option<String>,
    pub activated: bool,
}

pub fn normalize_profile(raw: &str) -> &'static str {
    match raw.trim() {
        "profile-2" => "profile-2",
        "profile-3" => "profile-3",
        _ => "default",
    }
}

pub fn active_saves_dir(data_dir: &Path) -> PathBuf {
    data_dir.join(TITLE_ID).join("saves")
}

pub fn profile_dir(base: &Path, profile: &str) -> PathBuf {
    base.join(PROFILES_DIR).join(normalize_profile(profile))
}

fn count_files(dir: &Path) -> usize {
    if !dir.is_dir() {
        return 0;
    }
    let mut total = 0;
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            total += count_files(&path);
        } else if path.is_file() {
            total += 1;
        }
    }
    total
}

fn copy_tree(from: &Path, to: &Path) -> Result<usize> {
    fs::create_dir_all(to).with_context(|| format!("Creating {}", to.display()))?;
    let mut copied = 0usize;
    for entry in fs::read_dir(from).with_context(|| format!("Reading {}", from.display()))? {
        let entry = entry?;
        let src = entry.path();
        let dst = to.join(entry.file_name());
        if src.is_dir() {
            copied += copy_tree(&src, &dst)?;
        } else if src.is_file() {
            fs::copy(&src, &dst)
                .with_context(|| format!("Copying {} to {}", src.display(), dst.display()))?;
            copied += 1;
        }
    }
    Ok(copied)
}

/// Atomically mirrors `src` into `dst` using a staging folder and a rolling
/// `.prev` backup so a mid-copy interruption can never wipe existing saves.
fn atomic_mirror(src: &Path, dst: &Path) -> Result<usize> {
    let parent = dst
        .parent()
        .context("Save profile destination has no parent folder")?;
    fs::create_dir_all(parent)?;
    let name = dst
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("saves");
    let staging = parent.join(format!("{name}.staging"));
    let prev = parent.join(format!("{name}.prev"));

    if staging.exists() {
        let _ = fs::remove_dir_all(&staging);
    }
    let copied = copy_tree(src, &staging)?;
    if prev.exists() {
        let _ = fs::remove_dir_all(&prev);
    }
    if dst.exists() {
        fs::rename(dst, &prev)
            .with_context(|| format!("Rotating {} to {}", dst.display(), prev.display()))?;
    }
    if let Err(err) = fs::rename(&staging, dst) {
        if prev.exists() && !dst.exists() {
            let _ = fs::rename(&prev, dst);
        }
        return Err(err)
            .with_context(|| format!("Committing {} to {}", staging.display(), dst.display()));
    }
    Ok(copied)
}

/// Called right before `allan.exe` launches:
/// - If active saves are missing/empty and the profile has files -> restores them.
/// - If active saves exist -> backs them up into the profile.
pub fn sync_before_play(base: &Path, data_dir: &Path, profile: &str) -> Result<Option<String>> {
    let prof = normalize_profile(profile);
    let active = active_saves_dir(data_dir);
    let stored = profile_dir(base, prof);

    let active_count = count_files(&active);
    let stored_count = count_files(&stored);

    if active_count == 0 && stored_count > 0 {
        let restored = atomic_mirror(&stored, &active)?;
        return Ok(Some(format!(
            "Savegame profile '{prof}': restored {restored} files into active saves."
        )));
    }
    if active_count > 0 {
        let saved = atomic_mirror(&active, &stored)?;
        return Ok(Some(format!(
            "Savegame profile '{prof}': backed up {saved} files before launch."
        )));
    }
    Ok(None)
}

/// Called when `allan.exe` exits: mirrors active saves into the launcher profile.
pub fn sync_after_exit(base: &Path, data_dir: &Path, profile: &str) -> Result<Option<String>> {
    let prof = normalize_profile(profile);
    let active = active_saves_dir(data_dir);
    let stored = profile_dir(base, prof);

    if count_files(&active) == 0 {
        return Ok(None);
    }
    let saved = atomic_mirror(&active, &stored)?;
    Ok(Some(format!(
        "Savegame profile '{prof}': saved {saved} files after session."
    )))
}

/// Switches from `from_profile` to `to_profile`:
/// 1. Saves current active saves into `from_profile` (if non-empty).
/// 2. Restores `to_profile` into active saves (or starts a clean active folder
///    if `to_profile` has no saves yet).
pub fn switch_profile(
    base: &Path,
    data_dir: &Path,
    from_profile: &str,
    to_profile: &str,
) -> Result<String> {
    let from = normalize_profile(from_profile);
    let to = normalize_profile(to_profile);
    if from == to {
        return Ok(format!("Savegame profile '{to}' is already active."));
    }
    let active = active_saves_dir(data_dir);
    let from_dir = profile_dir(base, from);
    let to_dir = profile_dir(base, to);

    if count_files(&active) > 0 {
        atomic_mirror(&active, &from_dir)?;
    }

    if count_files(&to_dir) > 0 {
        let restored = atomic_mirror(&to_dir, &active)?;
        Ok(format!(
            "Switched savegame profile '{from}' -> '{to}' ({restored} files loaded)."
        ))
    } else {
        if active.exists() {
            let prev = active
                .parent()
                .map(|p| p.join("saves.prev"))
                .unwrap_or_else(|| active.with_extension("prev"));
            if prev.exists() {
                let _ = fs::remove_dir_all(&prev);
            }
            let _ = fs::rename(&active, &prev);
        }
        fs::create_dir_all(&active)?;
        Ok(format!(
            "Switched savegame profile '{from}' -> '{to}' (fresh profile; '{from}' safely backed up)."
        ))
    }
}

/// Manual one-click restore from the selected profile into active saves.
#[allow(dead_code)]
pub fn restore_now(base: &Path, data_dir: &Path, profile: &str) -> Result<String> {
    let prof = normalize_profile(profile);
    let stored = profile_dir(base, prof);
    if count_files(&stored) == 0 {
        bail!("Savegame profile '{prof}' has no backed-up saves yet.");
    }
    let active = active_saves_dir(data_dir);
    let restored = atomic_mirror(&stored, &active)?;
    Ok(format!(
        "Restored {restored} files from savegame profile '{prof}'."
    ))
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut hex = String::with_capacity(digest.len() * 2);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(hex, "{b:02x}");
    }
    hex
}

fn collect_relative_files(root: &Path, current: &Path, out: &mut Vec<(String, PathBuf)>) -> Result<()> {
    if !current.is_dir() {
        return Ok(());
    }
    for entry in fs::read_dir(current).with_context(|| format!("Reading {}", current.display()))? {
        let entry = entry?;
        let path = entry.path();
        if path.is_dir() {
            collect_relative_files(root, &path, out)?;
        } else if path.is_file() {
            let rel = path
                .strip_prefix(root)
                .with_context(|| format!("Computing relative path for {}", path.display()))?;
            let posix = rel
                .components()
                .filter_map(|c| match c {
                    Component::Normal(seg) => Some(seg.to_string_lossy().into_owned()),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join("/");
            if !posix.is_empty() {
                out.push((posix, path));
            }
        }
    }
    Ok(())
}

fn dir_stats(dir: &Path) -> (usize, u64, u64) {
    if !dir.is_dir() {
        return (0, 0, 0);
    }
    let mut files = Vec::new();
    if collect_relative_files(dir, dir, &mut files).is_err() {
        return (0, 0, 0);
    }
    let mut total_bytes = 0u64;
    let mut newest = 0u64;
    for (_, path) in &files {
        if let Ok(meta) = fs::metadata(path) {
            total_bytes = total_bytes.saturating_add(meta.len());
            if let Ok(mtime) = meta.modified()
                && let Ok(dur) = mtime.duration_since(UNIX_EPOCH)
            {
                newest = newest.max(dur.as_secs());
            }
        }
    }
    (files.len(), total_bytes, newest)
}

/// Validates and converts a POSIX archive relative path into a safe `PathBuf`.
/// Rejects path traversal (`..`), absolute paths, drive letters (`:`), and null bytes.
fn safe_relative_path(raw: &str) -> Result<PathBuf> {
    let trimmed = raw.trim().replace('\\', "/");
    ensure!(!trimmed.is_empty(), "Archive contains an empty file path");
    ensure!(
        !trimmed.starts_with('/') && !trimmed.contains('\0') && !trimmed.contains(':'),
        "Unsafe path inside save archive: {raw}"
    );
    let mut clean = PathBuf::new();
    for segment in trimmed.split('/') {
        if segment.is_empty() || segment == "." {
            continue;
        }
        ensure!(
            segment != "..",
            "Archive path attempts directory traversal: {raw}"
        );
        clean.push(segment);
    }
    ensure!(
        !clean.as_os_str().is_empty(),
        "Archive contains an empty relative path: {raw}"
    );
    Ok(clean)
}

/// Inspects all three launcher savegame profiles (`default`, `profile-2`, `profile-3`).
pub fn inspect_profiles(base: &Path, data_dir: &Path, active_profile: &str) -> Vec<SaveProfileSummary> {
    let active_prof = normalize_profile(active_profile);
    let active_dir = active_saves_dir(data_dir);
    ["default", "profile-2", "profile-3"]
        .into_iter()
        .map(|id| {
            let stored_dir = profile_dir(base, id);
            let (file_count, total_bytes, newest_unix) = if id == active_prof {
                let live = dir_stats(&active_dir);
                if live.0 > 0 { live } else { dir_stats(&stored_dir) }
            } else {
                dir_stats(&stored_dir)
            };
            SaveProfileSummary {
                id: id.to_owned(),
                file_count,
                total_bytes,
                newest_unix,
                is_active: id == active_prof,
            }
        })
        .collect()
}

/// Exports the requested savegame profile into a portable, SHA-256-verified `.allansave` archive.
pub fn export_save_archive(
    base: &Path,
    data_dir: &Path,
    profile: &str,
    active_profile: &str,
    dest_path: &Path,
    note: Option<String>,
) -> Result<ExportSaveResult> {
    let prof = normalize_profile(profile);
    let active_prof = normalize_profile(active_profile);
    let active_dir = active_saves_dir(data_dir);
    let stored_dir = profile_dir(base, prof);

    let source_dir = if prof == active_prof {
        if count_files(&active_dir) > 0 {
            let _ = atomic_mirror(&active_dir, &stored_dir);
            active_dir
        } else {
            stored_dir
        }
    } else {
        stored_dir
    };

    let mut collected = Vec::new();
    collect_relative_files(&source_dir, &source_dir, &mut collected)?;
    collected.sort_by(|a, b| a.0.cmp(&b.0));
    if collected.is_empty() {
        bail!("Savegame profile '{prof}' has no save files to export yet.");
    }

    if let Some(parent) = dest_path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .with_context(|| format!("Creating folder {}", parent.display()))?;
    }

    let tmp_dest = dest_path.with_extension("allansave.tmp");
    let file = File::create(&tmp_dest)
        .with_context(|| format!("Creating save archive {}", tmp_dest.display()))?;
    let mut zip = ZipWriter::new(file);
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

    let mut manifest_files = Vec::with_capacity(collected.len());
    let mut total_bytes = 0u64;

    for (rel_posix, abs_path) in &collected {
        let bytes = fs::read(abs_path)
            .with_context(|| format!("Reading save file {}", abs_path.display()))?;
        let size_bytes = bytes.len() as u64;
        let sha256 = sha256_hex(&bytes);
        total_bytes = total_bytes.saturating_add(size_bytes);
        zip.start_file(format!("{FILES_PREFIX}{rel_posix}"), opts)?;
        zip.write_all(&bytes)?;
        manifest_files.push(SaveFileEntry {
            path: rel_posix.clone(),
            size_bytes,
            sha256,
        });
    }

    let manifest = SaveArchiveManifest {
        schema: SAVE_ARCHIVE_SCHEMA.to_owned(),
        allan_version: updater::CURRENT_VERSION.to_owned(),
        title_id: TITLE_ID.to_owned(),
        profile: prof.to_owned(),
        exported_at_unix: unix_now(),
        note: note.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty()),
        file_count: manifest_files.len(),
        total_bytes,
        files: manifest_files,
    };
    let manifest_json = serde_json::to_vec_pretty(&manifest)?;
    zip.start_file(MANIFEST_ENTRY, opts)?;
    zip.write_all(&manifest_json)?;
    zip.finish().context("Finalizing .allansave archive")?;

    if dest_path.exists() {
        let _ = fs::remove_file(dest_path);
    }
    fs::rename(&tmp_dest, dest_path).with_context(|| {
        format!(
            "Moving {} to {}",
            tmp_dest.display(),
            dest_path.display()
        )
    })?;
    let archive_bytes = fs::metadata(dest_path).map(|m| m.len()).unwrap_or(0);

    Ok(ExportSaveResult {
        path: dest_path.to_string_lossy().into_owned(),
        profile: prof.to_owned(),
        file_count: manifest.file_count,
        total_bytes,
        archive_bytes,
    })
}

fn strip_known_raw_prefix(name: &str) -> &str {
    let normalized = name.trim_start_matches('/');
    for prefix in [
        "files/",
        "7952987A/saves/",
        "7952987a/saves/",
        "data/7952987A/saves/",
        "data/7952987a/saves/",
        "saves/",
    ] {
        if let Some(rest) = normalized.strip_prefix(prefix) {
            return rest;
        }
    }
    normalized
}

/// Imports a `.allansave` (or raw `.zip` save backup) into `target_profile`.
/// Verifies SHA-256 checksums when a manifest is present, protects against path traversal,
/// and atomically mirrors with automatic `.prev` backup of any existing saves.
pub fn import_save_archive(
    base: &Path,
    data_dir: &Path,
    target_profile: &str,
    active_profile: &str,
    archive_path: &Path,
) -> Result<ImportSaveResult> {
    ensure!(
        archive_path.is_file(),
        "Selected save archive does not exist: {}",
        archive_path.display()
    );
    let target = normalize_profile(target_profile);
    let active_prof = normalize_profile(active_profile);

    let file = File::open(archive_path)
        .with_context(|| format!("Opening save archive {}", archive_path.display()))?;
    let mut archive = ZipArchive::new(file)
        .with_context(|| format!("Reading save archive {} (expected .allansave or .zip)", archive_path.display()))?;

    ensure!(
        archive.len() <= MAX_IMPORT_FILES + 4,
        "Save archive contains too many entries ({})",
        archive.len()
    );

    let staging = tempfile::tempdir().context("Creating temporary staging folder for save import")?;
    let stage_root = staging.path().join("saves");
    fs::create_dir_all(&stage_root)?;

    let manifest_opt: Option<SaveArchiveManifest> = match archive.by_name(MANIFEST_ENTRY) {
        Ok(mf) => {
            let mut raw = String::new();
            mf.take(2 * 1024 * 1024).read_to_string(&mut raw)?;
            let parsed: SaveArchiveManifest = serde_json::from_str(&raw)
                .context("Invalid allan-save.json manifest inside .allansave archive")?;
            ensure!(
                parsed.schema == SAVE_ARCHIVE_SCHEMA,
                "Unsupported save archive schema '{}' (expected '{SAVE_ARCHIVE_SCHEMA}')",
                parsed.schema
            );
            ensure!(
                parsed.title_id.eq_ignore_ascii_case(TITLE_ID),
                "Save archive is for title '{}' instead of GTA VI ('{TITLE_ID}')",
                parsed.title_id
            );
            ensure!(
                !parsed.files.is_empty() && parsed.files.len() <= MAX_IMPORT_FILES,
                "Save archive manifest contains an invalid file count ({})",
                parsed.files.len()
            );
            Some(parsed)
        }
        Err(zip::result::ZipError::FileNotFound) => None,
        Err(err) => return Err(err).context("Reading manifest from save archive"),
    };

    let mut extracted_files = 0usize;
    let mut total_bytes = 0u64;
    let verified_manifest;
    let mut source_profile = None;
    let mut source_version = None;

    if let Some(manifest) = manifest_opt {
        verified_manifest = true;
        source_profile = Some(manifest.profile.clone());
        source_version = Some(manifest.allan_version.clone());

        for entry in &manifest.files {
            let rel = safe_relative_path(&entry.path)?;
            let member_name = format!("{FILES_PREFIX}{}", entry.path.replace('\\', "/"));
            let member = archive
                .by_name(&member_name)
                .with_context(|| format!("Missing save file '{}' declared in manifest", entry.path))?;
            ensure!(
                entry.size_bytes <= MAX_IMPORT_BYTES
                    && total_bytes.saturating_add(entry.size_bytes) <= MAX_IMPORT_BYTES,
                "Save archive exceeds 128 MiB safety limit"
            );
            let mut buf = Vec::with_capacity(entry.size_bytes.min(4 * 1024 * 1024) as usize);
            member
                .take(MAX_IMPORT_BYTES.saturating_sub(total_bytes).saturating_add(1))
                .read_to_end(&mut buf)?;
            ensure!(
                buf.len() as u64 == entry.size_bytes,
                "Size mismatch for '{}': expected {} bytes, got {}",
                entry.path,
                entry.size_bytes,
                buf.len()
            );
            let actual_sha = sha256_hex(&buf);
            ensure!(
                actual_sha.eq_ignore_ascii_case(&entry.sha256),
                "Integrity check failed (SHA-256 mismatch) for '{}' — archive may be corrupted",
                entry.path
            );
            total_bytes = total_bytes.saturating_add(buf.len() as u64);
            let out_path = stage_root.join(rel);
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(&out_path, &buf)?;
            extracted_files += 1;
        }
    } else {
        verified_manifest = false;
        for idx in 0..archive.len() {
            let member = archive.by_index(idx)?;
            if member.is_dir() {
                continue;
            }
            let raw_name = member.name().replace('\\', "/");
            if raw_name.ends_with('/') || raw_name.eq_ignore_ascii_case(MANIFEST_ENTRY) {
                continue;
            }
            let stripped = strip_known_raw_prefix(&raw_name);
            let rel = safe_relative_path(stripped)?;
            let mut buf = Vec::new();
            let remaining = MAX_IMPORT_BYTES.saturating_sub(total_bytes);
            member.take(remaining.saturating_add(1)).read_to_end(&mut buf)?;
            ensure!(
                buf.len() as u64 <= remaining,
                "Save archive exceeds 128 MiB safety limit"
            );
            total_bytes = total_bytes.saturating_add(buf.len() as u64);
            let out_path = stage_root.join(rel);
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(&out_path, &buf)?;
            extracted_files += 1;
            ensure!(
                extracted_files <= MAX_IMPORT_FILES,
                "Save archive contains too many files"
            );
        }
    }

    ensure!(
        extracted_files > 0,
        "Save archive did not contain any save files."
    );

    let stored_dir = profile_dir(base, target);
    atomic_mirror(&stage_root, &stored_dir)?;

    let activated = target == active_prof;
    if activated {
        let active_dir = active_saves_dir(data_dir);
        atomic_mirror(&stage_root, &active_dir)?;
    }

    Ok(ImportSaveResult {
        profile: target.to_owned(),
        file_count: extracted_files,
        total_bytes,
        verified_manifest,
        source_profile,
        source_version,
        activated,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_backups_and_restores_when_active_saves_are_wiped() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().join("launcher");
        let data = tmp.path().join("data");
        let slot = active_saves_dir(&data)
            .join("0009000000000001")
            .join("t")
            .join("SARC0001~x")
            .join("v1");
        fs::create_dir_all(&slot).unwrap();
        fs::write(slot.join("0"), b"story-progress").unwrap();

        let msg = sync_before_play(&base, &data, "default").unwrap();
        assert!(msg.unwrap().contains("backed up 1 files"));

        // Simulate active saves getting wiped/reset.
        fs::remove_dir_all(active_saves_dir(&data)).unwrap();
        assert_eq!(count_files(&active_saves_dir(&data)), 0);

        let restored = sync_before_play(&base, &data, "default").unwrap();
        assert!(restored.unwrap().contains("restored 1 files"));
        assert_eq!(fs::read(slot.join("0")).unwrap(), b"story-progress");
    }

    #[test]
    fn switching_profiles_preserves_both_slots() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().join("launcher");
        let data = tmp.path().join("data");
        let slot = active_saves_dir(&data).join("slot.bin");
        fs::create_dir_all(slot.parent().unwrap()).unwrap();
        fs::write(&slot, b"save-A").unwrap();

        // Switch default -> profile-2 (fresh)
        let msg = switch_profile(&base, &data, "default", "profile-2").unwrap();
        assert!(msg.contains("fresh profile"));
        assert!(!slot.exists());

        // Write progress in profile-2
        fs::write(&slot, b"save-B").unwrap();
        sync_after_exit(&base, &data, "profile-2").unwrap();

        // Switch back profile-2 -> default
        let msg = switch_profile(&base, &data, "profile-2", "default").unwrap();
        assert!(msg.contains("1 files loaded"));
        assert_eq!(fs::read(&slot).unwrap(), b"save-A");

        // Switch default -> profile-2 again
        switch_profile(&base, &data, "default", "profile-2").unwrap();
        assert_eq!(fs::read(&slot).unwrap(), b"save-B");
    }

    #[test]
    fn allansave_roundtrip_export_and_import_restores_exact_tree() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().join("launcher");
        let data = tmp.path().join("data");
        let slot_a = active_saves_dir(&data)
            .join("0009000000000001")
            .join("t")
            .join("SARC0001~x")
            .join("v1")
            .join("0");
        let slot_b = active_saves_dir(&data).join("profile.dat");
        fs::create_dir_all(slot_a.parent().unwrap()).unwrap();
        fs::write(&slot_a, b"leonida-chapter-3").unwrap();
        fs::write(&slot_b, b"settings-and-progress").unwrap();

        let archive_path = tmp.path().join("my-story.allansave");
        let exported = export_save_archive(
            &base,
            &data,
            "default",
            "default",
            &archive_path,
            Some("Chapter 3 Vice City".into()),
        )
        .unwrap();
        assert_eq!(exported.file_count, 2);
        assert!(exported.archive_bytes > 0);
        assert!(archive_path.is_file());

        // Wipe active + profile saves and restore into active default profile.
        fs::remove_dir_all(active_saves_dir(&data)).unwrap();
        fs::remove_dir_all(profile_dir(&base, "default")).unwrap();

        let imported = import_save_archive(&base, &data, "default", "default", &archive_path).unwrap();
        assert!(imported.verified_manifest);
        assert!(imported.activated);
        assert_eq!(imported.file_count, 2);
        assert_eq!(imported.source_profile.as_deref(), Some("default"));
        assert_eq!(fs::read(&slot_a).unwrap(), b"leonida-chapter-3");
        assert_eq!(fs::read(&slot_b).unwrap(), b"settings-and-progress");

        // Also import into inactive profile-2 without overwriting active saves.
        fs::write(&slot_b, b"active-default-modified").unwrap();
        let imp2 = import_save_archive(&base, &data, "profile-2", "default", &archive_path).unwrap();
        assert!(!imp2.activated);
        assert_eq!(fs::read(&slot_b).unwrap(), b"active-default-modified");
        assert_eq!(
            fs::read(profile_dir(&base, "profile-2").join("profile.dat")).unwrap(),
            b"settings-and-progress"
        );
    }

    #[test]
    fn allansave_rejects_corrupted_sha256_manifest() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().join("launcher");
        let data = tmp.path().join("data");
        let archive_path = tmp.path().join("tampered.allansave");

        let manifest = SaveArchiveManifest {
            schema: SAVE_ARCHIVE_SCHEMA.into(),
            allan_version: "50.0.0".into(),
            title_id: TITLE_ID.into(),
            profile: "default".into(),
            exported_at_unix: 1,
            note: None,
            file_count: 1,
            total_bytes: 5,
            files: vec![SaveFileEntry {
                path: "slot0.bin".into(),
                size_bytes: 5,
                sha256: "0000000000000000000000000000000000000000000000000000000000000000".into(),
            }],
        };
        {
            let mut zip = ZipWriter::new(File::create(&archive_path).unwrap());
            let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
            zip.start_file("files/slot0.bin", opts).unwrap();
            zip.write_all(b"hello").unwrap();
            zip.start_file(MANIFEST_ENTRY, opts).unwrap();
            zip.write_all(&serde_json::to_vec(&manifest).unwrap()).unwrap();
            zip.finish().unwrap();
        }

        let err = import_save_archive(&base, &data, "default", "default", &archive_path)
            .unwrap_err()
            .to_string();
        assert!(err.contains("SHA-256"), "unexpected error: {err}");
    }

    #[test]
    fn allansave_rejects_path_traversal_and_imports_raw_zip_fallback() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().join("launcher");
        let data = tmp.path().join("data");

        // 1. Path traversal must be rejected.
        let evil_zip = tmp.path().join("evil.zip");
        {
            let mut zip = ZipWriter::new(File::create(&evil_zip).unwrap());
            let opts = SimpleFileOptions::default();
            zip.start_file("../escape.txt", opts).unwrap();
            zip.write_all(b"nope").unwrap();
            zip.finish().unwrap();
        }
        assert!(import_save_archive(&base, &data, "default", "default", &evil_zip).is_err());

        // 2. Clean raw ZIP with `7952987A/saves/` prefix imports cleanly.
        let raw_zip = tmp.path().join("backup.zip");
        {
            let mut zip = ZipWriter::new(File::create(&raw_zip).unwrap());
            let opts = SimpleFileOptions::default();
            zip.start_file("7952987A/saves/slot1/save.bin", opts).unwrap();
            zip.write_all(b"raw-zip-save").unwrap();
            zip.finish().unwrap();
        }
        let imported = import_save_archive(&base, &data, "default", "default", &raw_zip).unwrap();
        assert!(!imported.verified_manifest);
        assert_eq!(imported.file_count, 1);
        assert_eq!(
            fs::read(active_saves_dir(&data).join("slot1").join("save.bin")).unwrap(),
            b"raw-zip-save"
        );
    }
}
