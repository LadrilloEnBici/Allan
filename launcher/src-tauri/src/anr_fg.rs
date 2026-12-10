//! Apex Neural Rendering (ANR FG Beta) launcher bridge.
//!
//! Stages the verified `anr-fg/` package (`dxgi.dll` Apex OptiScaler proxy,
//! `OptiScaler.ini`, and `OptiScaler/custom/Apex Neural Rendering FG/...`)
//! beside `vodka.exe` when `anr_frame_generation != "off"`, preserving any
//! pre-existing non-Allan `dxgi.dll` or `OptiScaler.ini` as `.manu-backup`.
//! When turned back to `"off"`, cleans up Allan-staged files and restores any
//! backups so the runtime folder returns to its exact original state.

use std::{fs, path::Path};

use anyhow::{Context, Result, bail, ensure};

use crate::config::LaunchOptions;

const MARKER_REL: &str = "OptiScaler/.allan-anr-managed";
const ANR_DLL_REL: &str = "OptiScaler/custom/Apex Neural Rendering FG/dlssg/nvngx_dlssg.dll";

fn backup_path(path: &Path) -> std::path::PathBuf {
    let mut name = path
        .file_name()
        .map(|n| n.to_os_string())
        .unwrap_or_default();
    name.push(".manu-backup");
    path.with_file_name(name)
}

fn files_identical(a: &Path, b: &Path) -> bool {
    let (Ok(ma), Ok(mb)) = (fs::metadata(a), fs::metadata(b)) else {
        return false;
    };
    if ma.len() != mb.len() {
        return false;
    }
    matches!((fs::read(a), fs::read(b)), (Ok(ba), Ok(bb)) if ba == bb)
}

fn copy_if_changed(src: &Path, dst: &Path, label: &str) -> Result<()> {
    if dst.is_file() && files_identical(src, dst) {
        return Ok(());
    }
    if let Err(err) = fs::copy(src, dst) {
        // On Windows, a DLL mapped by the launcher's WebView2 in the same folder
        // cannot be overwritten in-place (os error 32), but NTFS allows renaming
        // the mapped file aside and writing the fresh copy into place.
        let aside = dst.with_extension("allan-stale");
        let _ = fs::remove_file(&aside);
        if dst.is_file() && fs::rename(dst, &aside).is_ok() {
            fs::copy(src, dst).with_context(|| label.to_owned())?;
            let _ = fs::remove_file(&aside);
            return Ok(());
        }
        return Err(err).with_context(|| label.to_owned());
    }
    Ok(())
}

fn copy_tree(src: &Path, dst: &Path) -> Result<()> {
    fs::create_dir_all(dst).with_context(|| format!("Creating {}", dst.display()))?;
    for entry in fs::read_dir(src).with_context(|| format!("Reading {}", src.display()))? {
        let entry = entry?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if from.is_dir() {
            copy_tree(&from, &to)?;
        } else {
            copy_if_changed(
                &from,
                &to,
                &format!("Copying {} to {}", from.display(), to.display()),
            )?;
        }
    }
    Ok(())
}

fn backup_if_unmanaged(path: &Path, already_managed: bool) -> Result<()> {
    if !already_managed && path.is_file() {
        let bak = backup_path(path);
        if !bak.exists() {
            fs::copy(path, &bak)
                .with_context(|| format!("Backing up {} before enabling ANR FG", path.display()))?;
        }
    }
    Ok(())
}

fn restore_or_remove(path: &Path) -> Result<()> {
    let bak = backup_path(path);
    if bak.is_file() {
        if path.exists() {
            if fs::remove_file(path).is_err() {
                let aside = path.with_extension("allan-stale");
                let _ = fs::remove_file(&aside);
                let _ = fs::rename(path, &aside);
            }
        }
        fs::rename(&bak, path)
            .with_context(|| format!("Restoring {} from backup", path.display()))?;
    } else if path.is_file() {
        if let Err(err) = fs::remove_file(path) {
            let aside = path.with_extension("allan-stale");
            let _ = fs::remove_file(&aside);
            fs::rename(path, &aside)
                .with_context(|| format!("Removing staged {} ({err})", path.display()))?;
        }
    }
    Ok(())
}

/// Prepares or cleans up Apex ANR FG (Beta) beside `vodka.exe`.
pub fn prepare(root: &Path, options: &LaunchOptions) -> Result<()> {
    let active = match options.anr_frame_generation.as_str() {
        "off" => false,
        "2x" | "3x" | "4x" => true,
        other => bail!("Unsupported Apex ANR Frame Generation mode: {other}"),
    };

    // Clean up any leftover renamed stale proxy DLL from a previous session.
    let _ = fs::remove_file(root.join("dxgi.allan-stale"));
    let _ = fs::remove_file(root.join("OptiScaler.allan-stale"));

    let marker = root.join(MARKER_REL);
    let already_managed = marker.is_file();

    if !active {
        if already_managed {
            restore_or_remove(&root.join("dxgi.dll"))?;
            restore_or_remove(&root.join("OptiScaler.ini"))?;
            let opti_dir = root.join("OptiScaler");
            if opti_dir.is_dir() {
                fs::remove_dir_all(&opti_dir)
                    .with_context(|| format!("Removing staged {}", opti_dir.display()))?;
            }
        }
        return Ok(());
    }

    let pkg_dir = root.join("anr-fg");
    let src_dxgi = pkg_dir.join("dxgi.dll");
    let src_ini = pkg_dir.join("OptiScaler.ini");
    let src_opti = pkg_dir.join("OptiScaler");
    let src_anr_dll = pkg_dir.join(ANR_DLL_REL);

    ensure!(
        src_dxgi.is_file() && src_ini.is_file() && src_anr_dll.is_file(),
        "Missing Apex ANR FG runtime in {}. Open Settings -> Runtimes and install 'Apex Neural Rendering FG Beta' first.",
        pkg_dir.display()
    );

    // Refuse to overwrite an unmanaged user OptiScaler folder without a marker.
    let dst_opti = root.join("OptiScaler");
    ensure!(
        !dst_opti.exists() || already_managed,
        "An unmanaged OptiScaler folder already exists at {}. Remove or back it up before enabling Allan's built-in Apex ANR FG toggle.",
        dst_opti.display()
    );

    backup_if_unmanaged(&root.join("dxgi.dll"), already_managed)?;
    backup_if_unmanaged(&root.join("OptiScaler.ini"), already_managed)?;

    copy_if_changed(
        &src_dxgi,
        &root.join("dxgi.dll"),
        "Staging Apex OptiScaler dxgi.dll for ANR FG",
    )?;
    copy_if_changed(
        &src_ini,
        &root.join("OptiScaler.ini"),
        "Staging OptiScaler.ini for ANR FG",
    )?;
    copy_tree(&src_opti, &dst_opti)?;

    fs::write(&marker, b"allan-anr-fg-v.b20\n")
        .with_context(|| format!("Writing {}", marker.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seed_pkg(root: &Path) {
        let pkg = root.join("anr-fg");
        let dlssg = pkg.join("OptiScaler/custom/Apex Neural Rendering FG/dlssg");
        fs::create_dir_all(&dlssg).unwrap();
        fs::write(pkg.join("dxgi.dll"), b"anr-optiscaler-dxgi").unwrap();
        fs::write(pkg.join("OptiScaler.ini"), b"[FrameGen]\nFGNvngxReplacement=Apex Neural Rendering FG\n").unwrap();
        fs::write(dlssg.join("nvngx_dlssg.dll"), b"anr-fg-dll").unwrap();
    }

    #[test]
    fn missing_runtime_errors_cleanly_without_writes() {
        let dir = tempfile::tempdir().unwrap();
        let options = LaunchOptions {
            anr_frame_generation: "2x".into(),
            ..Default::default()
        };
        assert!(prepare(dir.path(), &options).is_err());
        assert!(!dir.path().join("dxgi.dll").exists());
    }

    #[test]
    fn enable_stages_and_disable_restores_originals() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        seed_pkg(root);
        fs::write(root.join("dxgi.dll"), b"original-dxgi").unwrap();

        let mut options = LaunchOptions {
            anr_frame_generation: "2x".into(),
            ..Default::default()
        };
        prepare(root, &options).unwrap();
        assert_eq!(fs::read(root.join("dxgi.dll")).unwrap(), b"anr-optiscaler-dxgi");
        assert!(root.join(MARKER_REL).is_file());
        assert!(root.join(ANR_DLL_REL).is_file());
        assert_eq!(fs::read(root.join("dxgi.dll.manu-backup")).unwrap(), b"original-dxgi");

        options.anr_frame_generation = "off".into();
        prepare(root, &options).unwrap();
        assert_eq!(fs::read(root.join("dxgi.dll")).unwrap(), b"original-dxgi");
        assert!(!root.join("dxgi.dll.manu-backup").exists());
        assert!(!root.join("OptiScaler.ini").exists());
        assert!(!root.join("OptiScaler").exists());
    }
}
