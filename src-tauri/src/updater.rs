//! Finds a newer release on GitHub and installs it from inside the app.
//! A download is only used when its SHA-256 matches the release's checksum file.

use anyhow::{anyhow, bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;
use std::{fs, io::Read};
use tauri::AppHandle;

const LATEST: &str = "https://api.github.com/repos/Kamel21211/runout/releases/latest";
const DOWNLOADS: &str = "https://github.com/Kamel21211/runout/releases/download/";
const AGENT: &str = concat!("Runout/", env!("CARGO_PKG_VERSION"));
const CHECK_TIMEOUT: Duration = Duration::from_secs(20);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(600);
const MAX_TEXT_BYTES: u64 = 2 * 1024 * 1024;
const MAX_FILE_BYTES: u64 = 250 * 1024 * 1024;

/// How this copy of Runout was installed, which decides what replaces it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    WindowsSetup,
    WindowsPortable,
    AppImage,
    Deb,
    Rpm,
    Mac,
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    assets: Vec<Asset>,
}

#[derive(Clone, Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
}

struct Plan {
    version: String,
    file: Asset,
    sums: Asset,
}

#[derive(Serialize)]
pub struct Available {
    version: String,
    current: &'static str,
    /// False when the download opens in the system installer for the user to finish.
    restarts: bool,
}

fn installed_kind() -> Option<Kind> {
    if cfg!(target_os = "macos") {
        return Some(Kind::Mac);
    }
    if cfg!(windows) {
        let exe = std::env::current_exe().ok()?;
        let installed = exe.parent()?.join("uninstall.exe").exists();
        return Some(if installed { Kind::WindowsSetup } else { Kind::WindowsPortable });
    }
    if std::env::var_os("APPIMAGE").is_some() {
        Some(Kind::AppImage)
    } else if Path::new("/var/lib/dpkg/info/runout.list").exists() {
        Some(Kind::Deb)
    } else if std::env::current_exe().is_ok_and(|p| p.starts_with("/usr")) {
        Some(Kind::Rpm)
    } else {
        None
    }
}

/// The names the release workflow gives its files: (download, checksum list).
fn asset_names(kind: Kind, arm: bool) -> (String, String) {
    let arch = if arm { "arm64" } else { "x64" };
    let (system, suffix) = match kind {
        Kind::WindowsSetup => (format!("windows-{arch}"), "-setup.exe"),
        Kind::WindowsPortable => (format!("windows-{arch}"), "-portable.zip"),
        Kind::AppImage => (format!("linux-{arch}"), ".AppImage"),
        Kind::Deb => (format!("linux-{arch}"), ".deb"),
        Kind::Rpm => (format!("linux-{arch}"), ".rpm"),
        Kind::Mac => ("macos-universal".to_string(), ".dmg"),
    };
    (format!("Runout-{system}{suffix}"), format!("SHA256-{system}.txt"))
}

fn version_numbers(text: &str) -> Option<[u64; 3]> {
    let mut parts = text.trim().trim_start_matches('v').split('.').map(str::parse);
    let numbers = [parts.next()?.ok()?, parts.next()?.ok()?, parts.next()?.ok()?];
    parts.next().is_none().then_some(numbers)
}

/// None while there is nothing newer, or its files are still being uploaded.
fn plan(release: Release, current: &str, kind: Kind, arm: bool) -> Option<Plan> {
    if version_numbers(&release.tag_name)? <= version_numbers(current)? {
        return None;
    }
    let (file, sums) = asset_names(kind, arm);
    let find = |name: &str| release.assets.iter().find(|a| a.name == name).cloned();
    Some(Plan {
        version: release.tag_name.trim_start_matches('v').to_string(),
        file: find(&file)?,
        sums: find(&sums)?,
    })
}

/// Reads one line of `sha256sum` output: `<hex>  name` or `<hex> *name`.
fn checksum_for<'a>(list: &'a str, name: &str) -> Option<&'a str> {
    list.lines().find_map(|line| {
        let (hash, file) = line.trim().split_once(char::is_whitespace)?;
        (file.trim_start().trim_start_matches('*') == name).then_some(hash)
    })
}

fn fetch(url: &str, limit: u64, timeout: Duration) -> Result<Vec<u8>> {
    let mut response = ureq::get(url)
        .header("User-Agent", AGENT)
        .config()
        .timeout_global(Some(timeout))
        .build()
        .call()
        .context("could not reach GitHub")?;
    Ok(response.body_mut().with_config().limit(limit).read_to_vec()?)
}

fn latest(kind: Kind) -> Result<Option<Plan>> {
    // Tests point this at a stand-in release.
    let url = std::env::var("RUNOUT_UPDATE_URL").ok();
    let body = fetch(url.as_deref().unwrap_or(LATEST), MAX_TEXT_BYTES, CHECK_TIMEOUT)?;
    let release: Release = serde_json::from_slice(&body).context("unexpected reply from GitHub")?;
    let found = plan(release, env!("CARGO_PKG_VERSION"), kind, cfg!(target_arch = "aarch64"));
    if let (None, Some(plan)) = (&url, &found) {
        let ours = [&plan.file, &plan.sums].iter().all(|a| a.browser_download_url.starts_with(DOWNLOADS));
        ensure!(ours, "the release points outside Runout's repository");
    }
    Ok(found)
}

fn download(plan: &Plan) -> Result<Vec<u8>> {
    let sums = fetch(&plan.sums.browser_download_url, MAX_TEXT_BYTES, CHECK_TIMEOUT)?;
    let sums = String::from_utf8(sums).context("unreadable checksum file")?;
    let expected = checksum_for(&sums, &plan.file.name).ok_or_else(|| anyhow!("no checksum for {}", plan.file.name))?;
    let bytes = fetch(&plan.file.browser_download_url, MAX_FILE_BYTES, DOWNLOAD_TIMEOUT)?;
    let actual: String = Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
    ensure!(actual.eq_ignore_ascii_case(expected), "the download is damaged (checksum differs)");
    Ok(bytes)
}

fn exe_from_zip(bytes: &[u8]) -> Result<Vec<u8>> {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes))?;
    let mut exe = Vec::new();
    archive.by_name("Runout.exe")?.take(MAX_FILE_BYTES).read_to_end(&mut exe)?;
    Ok(exe)
}

/// Swaps the file at `target`. A running program can be renamed but not overwritten.
fn replace_file(target: &Path, bytes: &[u8]) -> Result<()> {
    let fresh = target.with_extension("new");
    let old = old_name(target);
    fs::write(&fresh, bytes).with_context(|| format!("cannot write beside {}", target.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&fresh, fs::Permissions::from_mode(0o755))?;
    }
    let _ = fs::remove_file(&old);
    fs::rename(target, &old)?;
    if let Err(e) = fs::rename(&fresh, target) {
        fs::rename(&old, target)?;
        return Err(e.into());
    }
    Ok(())
}

fn old_name(target: &Path) -> PathBuf {
    let extension = target.extension().and_then(|e| e.to_str()).unwrap_or("bin");
    target.with_extension(format!("old.{extension}"))
}

/// Removes what the previous update left behind.
pub fn clean_up() {
    let target = std::env::var_os("APPIMAGE").map(PathBuf::from).or_else(|| std::env::current_exe().ok());
    if let Some(target) = target {
        // Still locked if the old copy has not quit yet; the next start gets it.
        let _ = fs::remove_file(old_name(&target));
    }
}

fn save(folder: &Path, name: &str, bytes: &[u8]) -> Result<PathBuf> {
    fs::create_dir_all(folder)?;
    let path = folder.join(name);
    fs::write(&path, bytes)?;
    Ok(path)
}

fn install(app: &AppHandle, kind: Kind, plan: &Plan) -> Result<()> {
    let bytes = download(plan)?;
    let folder = std::env::temp_dir().join(format!("runout-update-{}", plan.version));
    match kind {
        Kind::WindowsPortable => {
            replace_file(&std::env::current_exe()?, &exe_from_zip(&bytes)?)?;
            app.request_restart();
        }
        Kind::AppImage => {
            let target = std::env::var_os("APPIMAGE").ok_or_else(|| anyhow!("not an AppImage"))?;
            replace_file(Path::new(&target), &bytes)?;
            app.request_restart();
        }
        Kind::WindowsSetup => {
            // Passive progress window, then start Runout again.
            Command::new(save(&folder, &plan.file.name, &bytes)?).args(["/P", "/R", "/UPDATE"]).spawn()?;
            app.exit(0);
        }
        Kind::Deb | Kind::Rpm | Kind::Mac => {
            let program = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
            let status = Command::new(program).arg(save(&folder, &plan.file.name, &bytes)?).status()?;
            if !status.success() {
                bail!("the system could not open the download in {}", folder.display());
            }
        }
    }
    Ok(())
}

#[tauri::command(async)]
pub fn check_update() -> Result<Option<Available>, String> {
    let Some(kind) = installed_kind() else { return Ok(None) };
    let found = latest(kind).map_err(|e| format!("{e:#}"))?;
    Ok(found.map(|plan| Available {
        version: plan.version,
        current: env!("CARGO_PKG_VERSION"),
        restarts: matches!(kind, Kind::WindowsSetup | Kind::WindowsPortable | Kind::AppImage),
    }))
}

#[tauri::command(async)]
pub fn install_update(app: AppHandle) -> Result<(), String> {
    let kind = installed_kind().ok_or("this build cannot update itself")?;
    let plan = latest(kind).map_err(|e| format!("{e:#}"))?.ok_or("Runout is already up to date")?;
    install(&app, kind, &plan).map_err(|e| format!("{e:#}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(tag: &str, names: &[&str]) -> Release {
        let assets = names
            .iter()
            .map(|n| Asset { name: n.to_string(), browser_download_url: format!("{DOWNLOADS}{tag}/{n}") })
            .collect();
        Release { tag_name: tag.to_string(), assets }
    }

    const FILES: [&str; 2] = ["Runout-windows-x64-portable.zip", "SHA256-windows-x64.txt"];

    #[test]
    fn offers_only_newer_versions() {
        let offered = |tag| plan(release(tag, &FILES), "1.2.0", Kind::WindowsPortable, false).is_some();
        assert!(offered("v1.10.0"));
        assert!(offered("v2.0.0"));
        assert!(!offered("v1.2.0"));
        assert!(!offered("v1.1.9"));
        assert!(!offered("nightly"));
    }

    #[test]
    fn waits_until_this_systems_files_are_uploaded() {
        let found = |names: &[&str]| plan(release("v2.0.0", names), "1.0.0", Kind::WindowsPortable, false);
        assert!(found(&FILES[..1]).is_none());
        assert!(found(&["Runout-linux-x64.deb", "SHA256-linux-x64.txt"]).is_none());
        assert_eq!(found(&FILES).unwrap().version, "2.0.0");
    }

    #[test]
    fn names_match_the_release_workflow() {
        assert_eq!(asset_names(Kind::WindowsSetup, true).0, "Runout-windows-arm64-setup.exe");
        assert_eq!(asset_names(Kind::Mac, true), ("Runout-macos-universal.dmg".into(), "SHA256-macos-universal.txt".into()));
        assert_eq!(asset_names(Kind::AppImage, false).0, "Runout-linux-x64.AppImage");
    }

    #[test]
    fn reads_both_checksum_line_styles() {
        let list = "aaa  Runout-linux-x64.deb\nbbb *Runout-windows-x64-setup.exe\n";
        assert_eq!(checksum_for(list, "Runout-linux-x64.deb"), Some("aaa"));
        assert_eq!(checksum_for(list, "Runout-windows-x64-setup.exe"), Some("bbb"));
        assert_eq!(checksum_for(list, "Runout.exe"), None);
    }

    #[test]
    fn swaps_a_file_and_keeps_the_old_one() {
        let dir = std::env::temp_dir().join(format!("runout-swap-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let target = dir.join("Runout.exe");
        fs::write(&target, "old").unwrap();
        replace_file(&target, b"new").unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"new");
        assert_eq!(fs::read(dir.join("Runout.old.exe")).unwrap(), b"old");
        fs::remove_dir_all(dir).unwrap();
    }
}
