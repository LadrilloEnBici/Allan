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
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};

const TITLE_ID: &str = "7952987A";
const PROFILES_DIR: &str = "save-profiles";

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
}
