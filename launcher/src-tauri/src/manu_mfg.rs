//! Experimental XeMFG launcher bridge; the VODKA graphics core is unchanged.
use std::{fs, path::Path};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use crate::{config::LaunchOptions, settings};

fn write_preserving_original(path: &Path, bytes: &[u8]) -> Result<()> {
    if path.is_file() {
        let backup = path.with_extension("manu-backup");
        if !backup.exists() { fs::copy(path, backup).context("Backing up MFG preferences")?; }
    }
    settings::atomic_write(path, bytes)
}

fn overlay_key(text: &str, key: u32) -> String {
    let mut output = Vec::new();
    let mut in_overlay = false;
    let mut seen = false;
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with('[') && t.ends_with(']') {
            in_overlay = t.eq_ignore_ascii_case("[Overlay]");
            output.push(line.to_owned());
            if in_overlay { seen = true; output.push(format!("ToggleKey={key}")); }
        } else if !(in_overlay && t.split_once('=').is_some_and(|(n, _)| n.trim().eq_ignore_ascii_case("ToggleKey"))) {
            output.push(line.to_owned());
        }
    }
    if !seen { output.push("[Overlay]".into()); output.push(format!("ToggleKey={key}")); }
    output.join("\r\n") + "\r\n"
}

pub fn prepare(root: &Path, mfg: Option<&Path>, options: &LaunchOptions) -> Result<()> {
    let frames = match options.xess_frame_generation.as_str() {
        "off" => None, "2x" => Some(2), "3x" => Some(3), "4x" => Some(4),
        _ => anyhow::bail!("Unsupported XeSS multiplier"),
    };
    if frames.is_some() {
        let dll = mfg.context("XeSS needs Built-in MFG Unlocker enabled and Streamline installed")?;
        let runtimes = dll.parent().context("MFG DLL has no parent")?.join("RTXMFG-XeSS");
        for name in ["libxess_fg.dll", "libxell.dll"] {
            ensure!(runtimes.join(name).is_file(), "Missing Intel runtime: {}. Install the tested XeSS SDK 3.0.2 pair beside MFG Unlocker.", runtimes.join(name).display());
        }
    }
    if mfg.is_none() { return Ok(()); }
    let path = root.join("RTXMFG-Universal.json");
    if frames.is_some() || path.is_file() {
        let mut control: Value = if path.is_file() {
            serde_json::from_slice(&fs::read(&path)?).context("Invalid MFG configuration; original not overwritten")?
        } else { json!({"mode":"follow", "followGame":true, "multiplier":2}) };
        ensure!(control.is_object(), "MFG configuration must be a JSON object");
        control["xemfgStandalone"] = json!(u32::from(frames.is_some()));
        if let Some(count) = frames {
            control["xemfgFrames"] = json!(count);
            control["xemfgDynamic"] = json!(0);
            control["xemfgStreamline"] = json!(0);
            if options.xess_target_30_fps {
                control["xemfgTargetAsCap"] = json!(1);
                control["xemfgTargetFps"] = json!(30);
            } else {
                control["xemfgTargetAsCap"] = json!(0);
            }
        }
        write_preserving_original(&path, &serde_json::to_vec_pretty(&control)?)?;
    }
    let key = match options.mfg_menu_key.as_str() {
        "keep" => return Ok(()), "insert" => 45, "backspace" => 8, "f11" => 122,
        _ => anyhow::bail!("Unsupported MFG menu key"),
    };
    let ini = root.join("RTX40MFG-UI.ini");
    let text = match fs::read_to_string(&ini) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e.into()),
    };
    write_preserving_original(&ini, overlay_key(&text, key).as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn key_preserves_other_preferences() {
        let r = overlay_key("[Overlay]\nToggleKey=8\nFirstLaunchMenuShown=1\n[Keybinds]\nToggleKey=99\n", 45);
        assert!(r.contains("ToggleKey=45\r\nFirstLaunchMenuShown=1"));
        assert!(r.contains("[Keybinds]\r\nToggleKey=99"));
        assert!(!r.contains("ToggleKey=8"));
    }
    #[test]
    fn missing_runtime_refuses_without_writes() {
        let dir = tempfile::tempdir().unwrap();
        let options = LaunchOptions { xess_frame_generation: "2x".into(), ..Default::default() };
        assert!(prepare(dir.path(), Some(&dir.path().join("MFGUnlocker.dll")), &options).is_err());
        assert!(!dir.path().join("RTXMFG-Universal.json").exists());
    }
    #[test]
    fn bridge_preserves_values_and_original_backup() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir(root.join("RTXMFG-XeSS")).unwrap();
        for name in ["libxess_fg.dll", "libxell.dll"] { fs::write(root.join("RTXMFG-XeSS").join(name), b"test").unwrap(); }
        let file = root.join("RTXMFG-Universal.json");
        let original = br#"{"multiplier":2,"followGame":true,"dlssSrPreset":75}"#;
        fs::write(&file, original).unwrap();
        let mut options = LaunchOptions { xess_frame_generation: "3x".into(), xess_target_30_fps: true, ..Default::default() };
        prepare(root, Some(&root.join("MFGUnlocker.dll")), &options).unwrap();
        let value: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        assert_eq!(value["xemfgStandalone"], 1);
        assert_eq!(value["xemfgFrames"], 3);
        assert_eq!(value["xemfgTargetAsCap"], 1);
        assert_eq!(value["xemfgTargetFps"], 30);
        assert_eq!(value["dlssSrPreset"], 75);
        options.xess_target_30_fps = false;
        prepare(root, Some(&root.join("MFGUnlocker.dll")), &options).unwrap();
        let value: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        assert_eq!(value["xemfgTargetAsCap"], 0);
        options.xess_frame_generation = "off".into();
        prepare(root, Some(&root.join("MFGUnlocker.dll")), &options).unwrap();
        let value: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        assert_eq!(value["xemfgStandalone"], 0);
        assert_eq!(fs::read(file.with_extension("manu-backup")).unwrap(), original);
    }
    #[test]
    fn malformed_configuration_is_not_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("RTXMFG-Universal.json");
        fs::write(&file, b"broken").unwrap();
        assert!(prepare(dir.path(), Some(&dir.path().join("MFGUnlocker.dll")), &LaunchOptions::default()).is_err());
        assert_eq!(fs::read(file).unwrap(), b"broken");
    }
}
