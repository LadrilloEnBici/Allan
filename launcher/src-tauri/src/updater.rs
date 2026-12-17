use std::{
    cmp::Ordering,
    fs::{self, File},
    io::{Read, Seek, SeekFrom, Write},
    path::{Component, Path, PathBuf},
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow, bail, ensure};
use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Emitter};
use tempfile::NamedTempFile;
use zip::ZipArchive;

use crate::{config::Config, process};

pub const REPO: &str = "LadrilloEnBici/Allan";

/// Where Allan releases are published (GitHub Releases of `LadrilloEnBici/Allan`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    GitHub,
}

impl Source {
    fn name(self) -> &'static str {
        match self {
            Source::GitHub => "GitHub (LadrilloEnBici/Allan)",
        }
    }

    fn latest_api(self) -> String {
        match self {
            Source::GitHub => format!("https://api.github.com/repos/{REPO}/releases/latest"),
        }
    }

    fn latest_page(self) -> String {
        match self {
            Source::GitHub => format!("https://github.com/{REPO}/releases/latest"),
        }
    }
}
pub const ASSET_NAME: &str = "allan_win64.zip";
const ACCEPTED_ASSET_NAMES: &[&str] = &["allan_win64.zip", "allan-win64.zip"];
pub const CHECKSUMS_NAME: &str = "SHA256SUMS.txt";
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const CURRENT_BUILD_ID: &str = env!("VODKA_BUILD_ID");

const MAX_RELEASE_ZIP: u64 = 256 * 1024 * 1024;
const MAX_RELEASE_MEMBER: u64 = 128 * 1024 * 1024;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub current_version: String,
    pub latest_version: String,
    pub update_available: bool,
    pub release_name: String,
    pub release_url: String,
    pub notes: String,
    pub asset_name: Option<String>,
    pub asset_url: Option<String>,
    pub asset_size: Option<u64>,
    pub checksums_url: Option<String>,
    /// Which release host this came from ("GitHub (LadrilloEnBici/Allan)").
    pub source: String,
    /// True when this update is a same-version hotfix signaled via release-body flags.
    pub is_hotfix: bool,
    /// True when the GitHub Release description carries `<!-- allan-launcher-update: true -->`.
    pub launcher_update_flag: bool,
    /// Optional build ID embedded in the GitHub Release description (`<!-- allan-build: ... -->`).
    pub remote_build_id: Option<String>,
    /// Short player-facing release highlights parsed from the release description.
    pub highlights: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateProgress {
    pub stage: String,
    pub message: String,
    pub bytes: u64,
    pub total: Option<u64>,
}

#[derive(Deserialize)]
struct GitHubRelease {
    tag_name: String,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    name: String,
    #[serde(default)]
    body: String,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    assets: Vec<GitHubAsset>,
}

#[derive(Deserialize)]
struct GitHubAsset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct SemVer {
    major: u64,
    minor: u64,
    patch: u64,
    pre: String,
}

fn compare_prerelease(a: &str, b: &str) -> Ordering {
    let mut ai = a.split('.');
    let mut bi = b.split('.');
    loop {
        match (ai.next(), bi.next()) {
            (Some(sa), Some(sb)) => {
                let ord = match (sa.parse::<u64>(), sb.parse::<u64>()) {
                    (Ok(na), Ok(nb)) => na.cmp(&nb),
                    _ => sa.cmp(sb),
                };
                if ord != Ordering::Equal {
                    return ord;
                }
            }
            (Some(_), None) => return Ordering::Greater,
            (None, Some(_)) => return Ordering::Less,
            (None, None) => return Ordering::Equal,
        }
    }
}

fn is_allan_tag(pre: &str) -> bool {
    pre.starts_with("allan.") || pre == "allan"
}

/// Experimental builds are manual installs, never an automatic update source or target.
fn automatic_channel_allowed(current: &str, latest: &str, prerelease: bool, draft: bool) -> bool {
    !prerelease && !draft
        && !current.to_ascii_lowercase().contains("experimental")
        && !latest.to_ascii_lowercase().contains("experimental")
}

#[test]
fn experimental_channel_is_never_automatic() {
    assert!(!automatic_channel_allowed("61.0.0", "62.0.0-experimental.1", false, false));
    assert!(!automatic_channel_allowed("62.0.0-experimental.1", "63.0.0", false, false));
    assert!(!automatic_channel_allowed("61.0.0", "62.0.0", true, false));
    assert!(!automatic_channel_allowed("61.0.0", "62.0.0", false, true));
    assert!(automatic_channel_allowed("61.0.0", "62.0.0", false, false));
}

impl Ord for SemVer {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(|| match (self.pre.is_empty(), other.pre.is_empty()) {
                (true, true) => Ordering::Equal,
                // Allan fork revisions (`0.4.13-allan.2`) supersede a bare upstream base (`0.4.13`).
                (true, false) if is_allan_tag(&other.pre) => Ordering::Less,
                (false, true) if is_allan_tag(&self.pre) => Ordering::Greater,
                (true, false) => Ordering::Greater,
                (false, true) => Ordering::Less,
                (false, false) => compare_prerelease(&self.pre, &other.pre),
            })
    }
}

impl PartialOrd for SemVer {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

fn parse_semver(raw: &str) -> Option<SemVer> {
    let trimmed = raw.trim();
    let stripped = trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed);
    let (core, pre) = match stripped.split_once('-') {
        Some((c, p)) => (c, p.to_owned()),
        None => (stripped, String::new()),
    };
    let mut parts = core.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next().unwrap_or("0").parse().ok()?;
    let patch = parts.next().unwrap_or("0").parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some(SemVer {
        major,
        minor,
        patch,
        pre,
    })
}

pub fn is_newer(current: &str, latest: &str) -> bool {
    match (parse_semver(current), parse_semver(latest)) {
        (Some(cur), Some(lat)) => lat > cur,
        _ => false,
    }
}

pub fn is_same_version(current: &str, latest: &str) -> bool {
    match (parse_semver(current), parse_semver(latest)) {
        (Some(cur), Some(lat)) => lat == cur,
        _ => false,
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReleaseFlags {
    pub launcher_update: bool,
    pub build_id: Option<String>,
}

/// Parses hidden HTML comment directives embedded in a GitHub Release description:
/// - `<!-- allan-launcher-update: true -->`
/// - `<!-- allan-build: <commit12>-<yyyyMMddHHmmss> -->`
pub fn parse_release_flags(body: &str) -> ReleaseFlags {
    let mut flags = ReleaseFlags::default();
    let mut rest = body;
    while let Some(start) = rest.find("<!--") {
        let after = &rest[start + 4..];
        let Some(end) = after.find("-->") else {
            break;
        };
        let comment = after[..end].trim();
        if let Some((key, val)) = comment.split_once(':') {
            let k = key.trim().to_ascii_lowercase();
            let v = val.trim();
            match k.as_str() {
                "allan-launcher-update" | "allan-update"
                    if matches!(
                        v.to_ascii_lowercase().as_str(),
                        "true" | "1" | "yes" | "force" | "latest"
                    ) =>
                {
                    flags.launcher_update = true;
                }
                "allan-build" | "allan-build-id" if !v.is_empty() => {
                    flags.build_id = Some(v.to_owned());
                }
                _ => {}
            }
        }
        rest = &after[end + 3..];
    }
    flags
}

fn parse_build_id(raw: &str) -> Option<(&str, u64)> {
    let (commit, ts_str) = raw.trim().split_once('-')?;
    if commit.len() < 7 || !commit.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    if ts_str.len() != 14 || !ts_str.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let ts = ts_str.parse::<u64>().ok()?;
    Some((commit, ts))
}

/// Returns true only when `remote` is a strictly newer release build ID from a different commit
/// than `local` (prevents update loops once installed and avoids false triggers on `"dev"` builds).
pub fn is_newer_build(local: &str, remote: &str) -> bool {
    let (Some((local_commit, local_ts)), Some((remote_commit, remote_ts))) =
        (parse_build_id(local), parse_build_id(remote))
    else {
        return false;
    };
    !local_commit.eq_ignore_ascii_case(remote_commit) && remote_ts > local_ts
}

/// Extracts up to `max_items` clean player-facing bullet highlights from a Markdown release body.
pub fn extract_highlights(body: &str, max_items: usize) -> Vec<String> {
    let mut cleaned = String::with_capacity(body.len());
    let mut rest = body;
    while let Some(start) = rest.find("<!--") {
        cleaned.push_str(&rest[..start]);
        let after = &rest[start + 4..];
        if let Some(end) = after.find("-->") {
            rest = &after[end + 3..];
        } else {
            rest = "";
            break;
        }
    }
    cleaned.push_str(rest);

    let mut out = Vec::new();
    for line in cleaned.lines() {
        let trimmed = line.trim();
        let bullet = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
            .or_else(|| trimmed.strip_prefix("• "));
        let Some(item) = bullet else {
            continue;
        };
        let plain = item
            .replace("**", "")
            .replace('`', "")
            .trim()
            .to_owned();
        let plain = plain
            .strip_prefix("Unique to Allan — ")
            .or_else(|| plain.strip_prefix("Unique to Allan - "))
            .unwrap_or(&plain)
            .trim();
        if plain.is_empty() {
            continue;
        }
        // Keep only the concise headline before verbose parenthetical/colon details if too long.
        let short = if plain.chars().count() > 145 {
            let cut: String = plain.chars().take(142).collect();
            format!("{}…", cut.trim_end())
        } else {
            plain.to_owned()
        };
        out.push(short);
        if out.len() >= max_items {
            break;
        }
    }
    out
}

fn parse_checksum(contents: &str, filename: &str) -> Option<String> {
    for line in contents.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let hash = parts.next()?;
        let name = parts.next().unwrap_or("").trim_start_matches('*');
        if hash.len() == 64
            && hash.bytes().all(|b| b.is_ascii_hexdigit())
            && (name.eq_ignore_ascii_case(filename)
                || Path::new(name)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.eq_ignore_ascii_case(filename)))
        {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

fn allowed_update_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let host = rest.split('/').next().unwrap_or("");
    matches!(
        host,
        "api.github.com"
            | "github.com"
            | "objects.githubusercontent.com"
            | "release-assets.githubusercontent.com"
            | "uploads.github.com"
    )
}

fn http_client(timeout: Duration) -> Result<Client> {
    Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .timeout(timeout)
        .user_agent(format!("Allan-Launcher/{CURRENT_VERSION}"))
        .build()
        .context("Creating HTTP client for updater")
}

/// Remove any `.old` / `.new` launcher artifact left behind by a previous self-update.
pub fn cleanup_old_launcher() {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let old = append_suffix(&exe, ".old");
    if old.is_file() {
        let _ = fs::remove_file(&old);
    }
    let staged = append_suffix(&exe, ".new");
    if staged.is_file() {
        let _ = fs::remove_file(&staged);
    }
    if let Some(dir) = exe.parent()
        && let Ok(entries) = fs::read_dir(dir)
    {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_file()
                && p != exe
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| {
                        let low = n.to_ascii_lowercase();
                        low.ends_with(".exe.old") || low.ends_with(".exe.new")
                    })
            {
                let _ = fs::remove_file(&p);
            }
        }
    }
}

fn append_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut os = path.as_os_str().to_os_string();
    os.push(suffix);
    PathBuf::from(os)
}

/// The latest Allan release on GitHub (`LadrilloEnBici/Allan`).
pub fn check() -> Result<UpdateInfo> {
    check_source(Source::GitHub)
}

fn check_source(source: Source) -> Result<UpdateInfo> {
    let url = source.latest_api();
    let client = http_client(Duration::from_secs(20))?;
    let request = client
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28");
    let name = source.name();
    let response = request
        .send()
        .with_context(|| format!("Checking {name} for Allan updates"))?;
    ensure!(
        response.status().is_success(),
        "{name} returned HTTP {}",
        response.status()
    );
    let body = response
        .text()
        .with_context(|| format!("Reading the {name} release response"))?;
    let release: GitHubRelease = serde_json::from_str(&body)
        .with_context(|| format!("Parsing the {name} release metadata"))?;
    let latest_version = release
        .tag_name
        .trim()
        .trim_start_matches(['v', 'V'])
        .to_owned();
    let asset = ACCEPTED_ASSET_NAMES
        .iter()
        .find_map(|wanted| release.assets.iter().find(|a| a.name.eq_ignore_ascii_case(wanted)));
    let checksums = release
        .assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case(CHECKSUMS_NAME));
    let flags = parse_release_flags(&release.body);
    let semver_newer = is_newer(CURRENT_VERSION, &latest_version);
    let is_hotfix = !semver_newer
        && is_same_version(CURRENT_VERSION, &latest_version)
        && flags.launcher_update
        && flags
            .build_id
            .as_deref()
            .is_some_and(|remote| is_newer_build(CURRENT_BUILD_ID, remote));
    let update_available = automatic_channel_allowed(
        CURRENT_VERSION, &latest_version, release.prerelease, release.draft,
    ) && (semver_newer || is_hotfix) && asset.is_some();
    let highlights = extract_highlights(&release.body, 3);

    Ok(UpdateInfo {
        current_version: CURRENT_VERSION.to_owned(),
        latest_version,
        update_available,
        release_name: if release.name.trim().is_empty() {
            release.tag_name
        } else {
            release.name
        },
        release_url: if release.html_url.is_empty() {
            source.latest_page()
        } else {
            release.html_url
        },
        notes: release.body,
        asset_name: asset.map(|a| a.name.clone()),
        asset_url: asset.map(|a| a.browser_download_url.clone()),
        asset_size: asset.map(|a| a.size),
        checksums_url: checksums.map(|a| a.browser_download_url.clone()),
        source: name.to_owned(),
        is_hotfix,
        launcher_update_flag: flags.launcher_update,
        remote_build_id: flags.build_id,
        highlights,
    })
}

fn emit_progress(app: &AppHandle, stage: &str, message: impl Into<String>, bytes: u64, total: Option<u64>) {
    let _ = app.emit(
        "update-progress",
        UpdateProgress {
            stage: stage.to_owned(),
            message: message.into(),
            bytes,
            total,
        },
    );
}

fn download_verified_zip(
    app: &AppHandle,
    client: &Client,
    info: &UpdateInfo,
    dir: &Path,
) -> Result<NamedTempFile> {
    let asset_name = info.asset_name.as_deref().unwrap_or(ASSET_NAME);
    let asset_url = info
        .asset_url
        .as_deref()
        .with_context(|| format!("Release is missing {asset_name}"))?;
    ensure!(
        allowed_update_url(asset_url),
        "Refusing download from an unknown host"
    );

    let checksums_url = info
        .checksums_url
        .as_deref()
        .context("Release is missing SHA256SUMS.txt — cannot verify update integrity")?;
    ensure!(
        allowed_update_url(checksums_url),
        "Refusing checksums from an unknown host"
    );

    emit_progress(
        app,
        "checking",
        format!("Fetching checksums for v{}…", info.latest_version),
        0,
        info.asset_size,
    );
    let sums_resp = client
        .get(checksums_url)
        .send()
        .context("Downloading SHA256SUMS.txt")?;
    ensure!(
        sums_resp.status().is_success(),
        "SHA256SUMS.txt download returned HTTP {}",
        sums_resp.status()
    );
    let sums_text = sums_resp.text().context("Reading SHA256SUMS.txt")?;
    let expected_hash = parse_checksum(&sums_text, asset_name)
        .with_context(|| format!("SHA256SUMS.txt did not contain a SHA-256 entry for {asset_name}"))?;

    emit_progress(
        app,
        "downloading",
        format!("Downloading Allan v{}…", info.latest_version),
        0,
        info.asset_size,
    );
    let mut response = client
        .get(asset_url)
        .send()
        .with_context(|| format!("Downloading {asset_name}"))?;
    ensure!(
        response.status().is_success(),
        "Update download returned HTTP {}",
        response.status()
    );
    let total = response.content_length().or(info.asset_size);
    if let Some(len) = total {
        ensure!(len <= MAX_RELEASE_ZIP, "Update archive exceeds size limit");
    }

    let mut temp = NamedTempFile::new_in(dir)
        .or_else(|_| NamedTempFile::new())
        .context("Creating temporary download file")?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    let mut downloaded = 0u64;
    let mut last_emit = Instant::now();
    loop {
        let n = response
            .read(&mut buffer)
            .context("Reading update archive")?;
        if n == 0 {
            break;
        }
        downloaded += n as u64;
        ensure!(
            downloaded <= MAX_RELEASE_ZIP,
            "Update archive exceeded size limit"
        );
        hasher.update(&buffer[..n]);
        temp.write_all(&buffer[..n])
            .context("Writing update archive")?;
        if last_emit.elapsed() >= Duration::from_millis(100) {
            emit_progress(
                app,
                "downloading",
                format!("Downloading Allan v{}…", info.latest_version),
                downloaded,
                total,
            );
            last_emit = Instant::now();
        }
    }
    temp.flush().context("Flushing update archive")?;
    temp.as_file_mut().seek(SeekFrom::Start(0))?;

    emit_progress(
        app,
        "verifying",
        "Verifying SHA-256 checksum…",
        downloaded,
        total,
    );
    let actual_hash = format!("{:x}", hasher.finalize());
    ensure!(
        actual_hash.eq_ignore_ascii_case(&expected_hash),
        "SHA-256 mismatch for {asset_name}: expected {expected_hash}, got {actual_hash}"
    );

    Ok(temp)
}

fn is_launcher_archive_name(name: &str) -> bool {
    let low = name.to_ascii_lowercase();
    low == "vodka-launcher.exe"
        || low == "larp-launcher.exe"
        || (low.starts_with("allan launcher") && low.ends_with(".exe"))
}

fn is_core_archive_name(name: &str) -> bool {
    let low = name.to_ascii_lowercase();
    low == "allan.exe" || low == "vodka.exe" || low == "larp.exe"
}

/// Relative path allowed to be extracted from an Allan release archive.
/// Never touches `data/`, `cache/`, `loading/`, runtime DLL folders, `launcher-config.json`, `rt_bypass_hashes.json`, or game files.
fn allowed_release_entry(raw: &str) -> Option<PathBuf> {
    let normalized = raw.replace('\\', "/");
    let mut trimmed = normalized.trim_start_matches("./");
    for prefix in ["allan_win64/", "allan-win64/"] {
        if let Some(rest) = trimmed.strip_prefix(prefix) {
            trimmed = rest;
            break;
        }
    }
    if trimmed.is_empty() || trimmed.ends_with('/') {
        return None;
    }
    let path = Path::new(trimmed);
    let mut clean = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::Normal(part) => clean.push(part),
            _ => return None,
        }
    }
    let mut iter = clean.components();
    let first = iter.next()?.as_os_str().to_str()?;
    let second = iter.next();
    match (first, second) {
        (name, None)
            if is_core_archive_name(name)
                || is_launcher_archive_name(name)
                || matches!(name, "LICENSE" | "README.md" | "MANU.md" | "CHANGELOG.md") =>
        {
            Some(clean)
        }
        ("scripts" | "licenses" | "shader-replace", Some(_)) => Some(clean),
        _ => None,
    }
}

fn write_atomic_file(dest: &Path, bytes: &[u8]) -> Result<()> {
    let parent = dest
        .parent()
        .context("Missing destination parent directory")?;
    fs::create_dir_all(parent)
        .with_context(|| format!("Creating folder {}", parent.display()))?;
    let mut temp = NamedTempFile::new_in(parent)
        .with_context(|| format!("Creating temp file in {}", parent.display()))?;
    temp.write_all(bytes)
        .with_context(|| format!("Writing {}", dest.display()))?;
    temp.flush()?;
    match temp.persist(dest) {
        Ok(_) => Ok(()),
        Err(err) => {
            // On Windows `persist` fails if destination is read-only or locked; try explicit replace.
            let file = err.file;
            if dest.exists() {
                fs::remove_file(dest).with_context(|| {
                    format!(
                        "Could not replace {} — close VODKA / the game before updating",
                        dest.display()
                    )
                })?;
            }
            file.persist(dest)
                .map(|_| ())
                .map_err(|e| anyhow!("Replacing {}: {}", dest.display(), e.error))
        }
    }
}

fn self_replace_executable(current_exe: &Path, new_bytes: &[u8]) -> Result<()> {
    let parent = current_exe
        .parent()
        .context("Current launcher path has no parent directory")?;
    let staged = append_suffix(current_exe, ".new");
    let backup = append_suffix(current_exe, ".old");

    {
        let mut f = File::create(&staged)
            .with_context(|| format!("Staging {}", staged.display()))?;
        f.write_all(new_bytes)
            .with_context(|| format!("Writing {}", staged.display()))?;
        f.flush()?;
    }

    if backup.exists() {
        let _ = fs::remove_file(&backup);
    }

    // Windows allows renaming a running executable on the same volume.
    fs::rename(current_exe, &backup).with_context(|| {
        format!(
            "Backing up running launcher in {} before replacement",
            parent.display()
        )
    })?;

    if let Err(err) = fs::rename(&staged, current_exe) {
        let _ = fs::rename(&backup, current_exe);
        let _ = fs::remove_file(&staged);
        return Err(err).with_context(|| format!("Installing updated {}", current_exe.display()));
    }

    Ok(())
}

type AppliedArchive = (Option<(String, Vec<u8>)>, bool);

/// Extract validated payload entries from `archive_file` into `install_dir`.
/// Returns any new launcher executable `(filename, bytes)` separately so the caller
/// can perform self-replacement only after every non-launcher file (including `allan.exe`) succeeds.
fn apply_archive(archive_file: File, install_dir: &Path) -> Result<AppliedArchive> {
    let mut archive = ZipArchive::new(archive_file).context("Opening downloaded ZIP archive")?;
    let mut entries: Vec<(PathBuf, Vec<u8>)> = Vec::new();
    let mut launcher_payload: Option<(String, Vec<u8>)> = None;
    let mut installed_core_exe = false;

    for i in 0..archive.len() {
        let mut member = archive.by_index(i).context("Reading ZIP entry")?;
        if member.is_dir() {
            continue;
        }
        let Some(rel) = allowed_release_entry(member.name()) else {
            continue;
        };
        ensure!(
            member.size() <= MAX_RELEASE_MEMBER,
            "Archive member {} exceeds size limit",
            rel.display()
        );
        let mut bytes = Vec::with_capacity(member.size().min(MAX_RELEASE_MEMBER) as usize);
        member
            .by_ref()
            .take(MAX_RELEASE_MEMBER + 1)
            .read_to_end(&mut bytes)
            .with_context(|| format!("Extracting {}", rel.display()))?;
        ensure!(
            bytes.len() as u64 <= MAX_RELEASE_MEMBER,
            "Archive member {} exceeded size limit",
            rel.display()
        );
        let top_name = rel
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        if rel.parent().is_none_or(|p| p.as_os_str().is_empty()) && is_launcher_archive_name(top_name) {
            launcher_payload = Some((top_name.to_owned(), bytes));
        } else {
            if rel.parent().is_none_or(|p| p.as_os_str().is_empty()) && is_core_archive_name(top_name) {
                installed_core_exe = true;
            }
            entries.push((rel, bytes));
        }
    }

    ensure!(
        !entries.is_empty() || launcher_payload.is_some(),
        "Downloaded release archive contained no Allan files"
    );

    // Replace core executable first so if an external game process holds a lock we abort cleanly
    // before touching shader-replace/ or the launcher executable.
    entries.sort_by_key(|(rel, _)| {
        let is_core = rel
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(is_core_archive_name);
        if is_core { 0 } else { 1 }
    });

    // Track shipped shader-replace/ files so retired .dxil/.views files left over from
    // older releases are pruned once the new release is written.
    let mut new_shader_files = std::collections::HashSet::new();
    for (rel, bytes) in entries {
        if let Ok(inner) = rel.strip_prefix("shader-replace")
            && let Some(name) = inner.file_name()
        {
            new_shader_files.insert(name.to_ascii_lowercase());
        }
        let dest = install_dir.join(&rel);
        write_atomic_file(&dest, &bytes)?;
    }
    if !new_shader_files.is_empty() {
        let shader_dir = install_dir.join("shader-replace");
        if let Ok(read_dir) = fs::read_dir(&shader_dir) {
            for entry in read_dir.flatten() {
                let path = entry.path();
                if path.is_file()
                    && !new_shader_files.contains(&entry.file_name().to_ascii_lowercase())
                {
                    let _ = fs::remove_file(&path);
                }
            }
        }
    }

    Ok((launcher_payload, installed_core_exe))
}

/// Download, SHA-256 verify, extract, self-replace, and relaunch Allan from the latest GitHub Release.
pub fn install_and_restart(app: &AppHandle, base: &Path, core_exe: &Path) -> Result<UpdateInfo> {
    let info = check()?;
    if !info.update_available {
        bail!("Allan v{} is already up to date", info.current_version);
    }

    let current_exe = std::env::current_exe().context("Locating current launcher executable")?;
    let install_dir = if !core_exe.as_os_str().is_empty() {
        core_exe
            .parent()
            .map(Path::to_owned)
            .or_else(|| current_exe.parent().map(Path::to_owned))
            .context("Could not determine Allan install directory")?
    } else {
        current_exe
            .parent()
            .map(Path::to_owned)
            .context("Could not determine Allan install directory")?
    };

    let client = http_client(Duration::from_secs(300))?;
    let temp = download_verified_zip(app, &client, &info, &install_dir)?;

    emit_progress(
        app,
        "installing",
        format!("Installing Allan v{}…", info.latest_version),
        0,
        None,
    );
    let archive_file = temp.reopen().context("Reopening downloaded update archive")?;
    let (launcher_payload, installed_core_exe) = apply_archive(archive_file, &install_dir)?;
    drop(temp);

    // Migrate saved launcher-config.json from legacy larp.exe / vodka.exe -> allan.exe if applicable.
    if installed_core_exe {
        if let Ok(mut cfg) = Config::load(base)
            && crate::config::migrate_core_exe(&mut cfg.paths, Some(&install_dir))
        {
            let _ = cfg.save(base);
        }
        if install_dir.join("allan.exe").is_file() {
            for legacy_name in ["larp.exe", "vodka.exe"] {
                let legacy = install_dir.join(legacy_name);
                if legacy.is_file() {
                    let _ = fs::remove_file(&legacy);
                }
            }
        }
    }

    let mut relaunch_target = current_exe.clone();
    if let Some((launcher_name, new_launcher)) = launcher_payload {
        let canonical_launcher = install_dir.join(&launcher_name);
        if canonical_launcher == current_exe {
            self_replace_executable(&current_exe, &new_launcher)?;
        } else {
            write_atomic_file(&canonical_launcher, &new_launcher)?;
            // Rename running older launcher to `.old` so next startup cleans it up.
            let old = append_suffix(&current_exe, ".old");
            let _ = fs::remove_file(&old);
            let _ = fs::rename(&current_exe, &old);
            relaunch_target = canonical_launcher;
        }
    }

    emit_progress(
        app,
        "restarting",
        format!("Updated to v{} — restarting Allan…", info.latest_version),
        0,
        None,
    );

    process::command(&relaunch_target)
        .spawn()
        .with_context(|| format!("Relaunching {}", relaunch_target.display()))?;
    app.exit(0);
    Ok(info)
}

#[cfg(test)]
mod tests {
    use super::*;
    use zip::write::SimpleFileOptions;

    #[test]
    fn semver_ordering_handles_v_prefix_and_prereleases() {
        assert!(is_newer("0.1.1", "0.2.0"));
        assert!(is_newer("0.1.1", "v0.2.0"));
        assert!(is_newer("0.2.9", "0.2.10"));
        assert!(is_newer("0.2.0-beta.1", "0.2.0"));
        assert!(is_newer("0.4.13", "v0.4.13-allan.1"));
        assert!(is_newer("0.4.13-allan.1", "v0.4.13-allan.2"));
        assert!(is_newer("0.4.13-allan.2", "v0.4.13-allan.10"));
        assert!(is_newer("0.5.5-allan.20", "v21"));
        assert!(!is_newer("21.0.0", "v21"));
        assert!(is_newer("21.0.0", "v22"));
        assert!(!is_newer("0.4.13-allan.2", "v0.4.13-allan.2"));
        assert!(!is_newer("0.4.13-allan.2", "v0.4.13-allan.1"));
        assert!(!is_newer("0.2.0", "0.2.0"));
        assert!(!is_newer("0.2.0", "0.1.9"));
        assert!(!is_newer("0.2.0", "0.2.0-rc.1"));
        assert!(!is_newer("0.2.0", "not-a-version"));
    }

    #[test]
    fn parses_sha256sums_lines() {
        let hash = "6d8e088e9e26c112fccf49f4655b974637f537947412da59fe8942ec71a720ae";
        let text = format!("# release sums\n{hash}  allan_win64.zip\n");
        assert_eq!(parse_checksum(&text, ASSET_NAME).as_deref(), Some(hash));
        let star = format!("{} *dist/allan_win64.zip\n", hash.to_uppercase());
        assert_eq!(parse_checksum(&star, ASSET_NAME).as_deref(), Some(hash));
        assert_eq!(parse_checksum("badhash  allan_win64.zip", ASSET_NAME), None);
    }

    #[test]
    fn archive_extraction_updates_release_files_and_preserves_user_data() {
        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path().join("data");
        fs::create_dir_all(&data_dir).unwrap();
        let save_file = data_dir.join("settings.ini");
        fs::write(&save_file, b"heat_haze=off\n").unwrap();

        let zip_path = dir.path().join("release.zip");
        {
            let f = File::create(&zip_path).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            let opts = SimpleFileOptions::default();
            zw.start_file("allan.exe", opts).unwrap();
            zw.write_all(b"NEW-ALLAN-CORE").unwrap();
            zw.start_file("Allan Launcher v11.exe", opts).unwrap();
            zw.write_all(b"NEW-LAUNCHER").unwrap();
            zw.start_file("shader-replace/0123456789abcdef.pixel.dxil", opts)
                .unwrap();
            zw.write_all(b"SHADER").unwrap();
            // Disallowed entries (traversal and user data) must be ignored.
            zw.start_file("../escape.txt", opts).unwrap();
            zw.write_all(b"NOPE").unwrap();
            zw.start_file("data/settings.ini", opts).unwrap();
            zw.write_all(b"OVERWRITE").unwrap();
            zw.finish().unwrap();
        }

        let (launcher, installed_core) =
            apply_archive(File::open(&zip_path).unwrap(), dir.path()).unwrap();
        assert!(installed_core);
        assert_eq!(
            launcher,
            Some(("Allan Launcher v11.exe".to_owned(), b"NEW-LAUNCHER".to_vec()))
        );
        assert_eq!(fs::read(dir.path().join("allan.exe")).unwrap(), b"NEW-ALLAN-CORE");
        assert_eq!(
            fs::read(dir.path().join("shader-replace/0123456789abcdef.pixel.dxil")).unwrap(),
            b"SHADER"
        );
        // User data untouched!
        assert_eq!(fs::read(&save_file).unwrap(), b"heat_haze=off\n");
        assert!(!dir.path().parent().unwrap().join("escape.txt").exists());
    }

    #[test]
    fn allowed_github_hosts_rejects_untrusted_urls() {
        assert!(allowed_update_url(
            "https://github.com/LadrilloEnBici/Allan/releases/download/v0.4.13-allan.2/allan_win64.zip"
        ));
        assert!(allowed_update_url(
            "https://objects.githubusercontent.com/abc/allan_win64.zip"
        ));
        assert!(allowed_update_url(
            "https://release-assets.githubusercontent.com/abc/allan_win64.zip"
        ));
        assert!(!allowed_update_url("http://github.com/LadrilloEnBici/Allan"));
        assert!(!allowed_update_url("https://git.gtahub.st/attachments/x.zip"));
        assert!(!allowed_update_url("https://evil.example.com/allan_win64.zip"));
    }

    #[test]
    fn parses_release_update_flags_and_highlights() {
        let body = concat!(
            "<!-- allan-launcher-update: true -->\n",
            "<!-- allan-build: 3a12a89bcdef-20261215110500 -->\n",
            "Existing v44–v48 caches still work.\n\n",
            "### What's New\n",
            "- **Unique to Allan** — **Hardware Impact Badges**: live green/red GPU, CPU, VRAM & RAM indicators.\n",
            "- **Unique to Allan** — **Last Session Stats & Export Logs**: 1-click diagnostic `.zip` bundle.\n",
        );
        let flags = parse_release_flags(body);
        assert!(flags.launcher_update);
        assert_eq!(
            flags.build_id.as_deref(),
            Some("3a12a89bcdef-20261215110500")
        );

        let highlights = extract_highlights(body, 3);
        assert_eq!(highlights.len(), 2);
        assert!(highlights[0].starts_with("Hardware Impact Badges:"));
        assert!(!highlights[0].contains("**"));
        assert!(!highlights[1].contains('`'));
    }

    #[test]
    fn detects_newer_same_version_hotfix_without_looping() {
        let old_build = "c75dd0e12345-20261215053000";
        let hotfix_build = "3a12a89bcdef-20261215110500";
        assert!(is_same_version("48.0.0", "v48"));
        assert!(is_newer_build(old_build, hotfix_build));
        // Already running the hotfix (or newer) must NOT re-trigger.
        assert!(!is_newer_build(hotfix_build, hotfix_build));
        assert!(!is_newer_build(hotfix_build, old_build));
        // Dev builds must NOT falsely loop on hotfix tags.
        assert!(!is_newer_build("dev", hotfix_build));
    }
}
