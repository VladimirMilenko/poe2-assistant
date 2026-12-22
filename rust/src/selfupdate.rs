//! Updating the app itself. The update source is set in Setup (config.local.json "appUpdateSource"):
//!   - "owner/repo" — GitHub releases; the latest release's .zip asset (as made by scripts\package-native.ps1).
//!     Private repos work with a login: config "githubToken", or the GitHub CLI's (`gh auth login`).
//!   - a folder — a newer packaged build (its version.txt is compared), e.g. your own dist-native\PoE2 Assistant
//! Applying it copies the new files over this install after the app exits, then starts it again. Your settings
//! (config.local.json, .cache, the downloaded Path of Building) are kept.
use anyhow::{bail, Context, Result};
use serde_json::Value;
use std::path::{Path, PathBuf};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone, Debug)]
pub struct Release {
    pub version: String,
    pub notes: String,
    /// zip download (GitHub) or folder (local)
    pub from: Source,
}
#[derive(Clone, Debug)]
pub enum Source {
    Zip(String),
    Folder(PathBuf),
}

/// GitHub login for private release repos: config "githubToken", else the GitHub CLI's (`gh auth token`).
fn github_token() -> Option<String> {
    if let Some(t) = crate::config::read().get("githubToken").and_then(|v| v.as_str()).filter(|t| !t.trim().is_empty()) {
        return Some(t.trim().to_string());
    }
    let mut cands = vec![PathBuf::from("gh")];
    for base in ["ProgramFiles", "LOCALAPPDATA"] {
        if let Ok(b) = std::env::var(base) {
            cands.push(Path::new(&b).join("GitHub CLI").join("gh.exe"));
            cands.push(Path::new(&b).join("Programs").join("GitHub CLI").join("gh.exe"));
        }
    }
    use std::os::windows::process::CommandExt;
    cands.into_iter().find_map(|gh| {
        let o = std::process::Command::new(gh).args(["auth", "token"]).creation_flags(0x08000000).output().ok()?;
        let t = String::from_utf8_lossy(&o.stdout).trim().to_string();
        (o.status.success() && !t.is_empty()).then_some(t)
    })
}
fn gh_get(url: &str, accept: &str) -> ureq::Request {
    let mut r = ureq::AgentBuilder::new().redirects(0).build().get(url).set("User-Agent", "poe2-assistant/3.0").set("Accept", accept).timeout(std::time::Duration::from_secs(60));
    if let Some(t) = github_token() {
        r = r.set("Authorization", &format!("Bearer {t}"));
    }
    r
}

/// Release builds made by GitHub Actions know their own repo (POE2_UPDATE_REPO at build time).
pub const BUILT_FROM: Option<&str> = option_env!("POE2_UPDATE_REPO");

pub fn source() -> Option<String> {
    crate::config::read()
        .get("appUpdateSource")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| BUILT_FROM.filter(|s| !s.is_empty()).map(String::from))
}
pub fn set_source(s: &str) {
    let mut c = crate::config::read();
    if s.trim().is_empty() {
        c.remove("appUpdateSource");
    } else {
        c.insert("appUpdateSource".into(), Value::String(s.trim().into()));
    }
    crate::config::write(&c);
}

fn parse_ver(v: &str) -> Vec<u64> {
    v.trim().trim_start_matches(['v', 'V']).split(|c: char| !c.is_ascii_digit()).filter(|x| !x.is_empty()).map(|x| x.parse().unwrap_or(0)).collect()
}
pub fn newer(candidate: &str, current: &str) -> bool {
    let (a, b) = (parse_ver(candidate), parse_ver(current));
    for i in 0..a.len().max(b.len()) {
        let (x, y) = (a.get(i).copied().unwrap_or(0), b.get(i).copied().unwrap_or(0));
        if x != y {
            return x > y;
        }
    }
    false
}

/// A newer version from the configured source, if any.
pub fn check() -> Result<Option<Release>> {
    let Some(src) = source() else { return Ok(None) };
    let folder = PathBuf::from(&src);
    if folder.is_dir() {
        let v = std::fs::read_to_string(folder.join("version.txt")).context("That folder has no version.txt, so it isn't a packaged version of the app.")?;
        let v = v.trim().to_string();
        return Ok(newer(&v, VERSION).then(|| Release { version: v, notes: String::new(), from: Source::Folder(folder) }));
    }
    if !src.contains('/') || src.contains(' ') {
        bail!("Update source should be a GitHub \"owner/repo\" or a folder.");
    }
    let r: Value = match gh_get(&format!("https://api.github.com/repos/{src}/releases/latest"), "application/vnd.github+json").call() {
        Ok(r) => r.into_json()?,
        Err(ureq::Error::Status(404, _)) => return Ok(None), // no release yet (or a private repo we can't see)
        Err(e) => bail!("GitHub: {e}"),
    };
    let tag = r["tag_name"].as_str().unwrap_or("").to_string();
    // the asset's API url works for private repos too (with a token); it redirects to the file
    let Some(zip) = r["assets"].as_array().into_iter().flatten().find(|a| a["name"].as_str().map_or(false, |n| n.ends_with(".zip"))).and_then(|a| a["url"].as_str()) else {
        return Ok(None);
    };
    Ok(newer(&tag, VERSION).then(|| Release { version: tag.trim_start_matches('v').into(), notes: r["body"].as_str().unwrap_or("").chars().take(600).collect(), from: Source::Zip(zip.into()) }))
}

/// Download a release asset: ask the API (with the login), then follow its redirect without the login.
fn download(url: &str, to: &Path) -> Result<()> {
    let mut resp = gh_get(url, "application/octet-stream").call().map_err(|e| anyhow::anyhow!("download: {e}"))?;
    for _ in 0..5 {
        if !(300..400).contains(&resp.status()) {
            break;
        }
        let loc = resp.header("location").context("download: redirect without a location")?.to_string();
        resp = ureq::get(&loc).set("User-Agent", "poe2-assistant/3.0").timeout(std::time::Duration::from_secs(300)).call().map_err(|e| anyhow::anyhow!("download: {e}"))?;
    }
    let mut f = std::fs::File::create(to)?;
    std::io::copy(&mut resp.into_reader(), &mut f)?;
    Ok(())
}

/// The folder holding the exe in an unpacked package (the zip has one top folder).
fn package_root(dir: &Path) -> Option<PathBuf> {
    if dir.join("PoE2 Assistant.exe").exists() {
        return Some(dir.to_path_buf());
    }
    std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).filter(|p| p.is_dir()).find_map(|p| package_root(&p))
}

/// Get the new files ready and start a helper that copies them over this install once the app has exited, then
/// restarts it. The caller quits the app right after.
pub fn apply(rel: &Release) -> Result<()> {
    let exe = std::env::current_exe()?;
    let install = exe.parent().context("no install folder")?.to_path_buf();
    let stage = crate::paths::state_dir().join("update");
    let _ = std::fs::remove_dir_all(&stage);
    std::fs::create_dir_all(&stage)?;
    let from = match &rel.from {
        Source::Folder(f) => f.clone(),
        Source::Zip(url) => {
            let zip = stage.join("app.zip");
            download(url, &zip)?;
            let out = stage.join("unpacked");
            let ok = std::process::Command::new("powershell")
                .args(["-NoProfile", "-Command", "Expand-Archive", "-LiteralPath"])
                .arg(&zip)
                .arg("-DestinationPath")
                .arg(&out)
                .args(["-Force"])
                .status()?
                .success();
            if !ok {
                bail!("couldn't unpack the update");
            }
            package_root(&out).context("the update has no \"PoE2 Assistant.exe\"")?
        }
    };
    let new_exe = from.join("PoE2 Assistant.exe");
    if !new_exe.exists() {
        bail!("the update has no \"PoE2 Assistant.exe\"");
    }
    // copy the program files only: settings (.cache, config.local.json) and Path of Building (vendor) stay
    let pid = std::process::id();
    let script = stage.join("apply.cmd");
    let exe_name = exe.file_name().unwrap().to_string_lossy().to_string();
    let body = format!(
        "@echo off\r\n:wait\r\ntasklist /FI \"PID eq {pid}\" | find \"{pid}\" >nul && (timeout /t 1 /nobreak >nul & goto wait)\r\n\
         copy /Y \"{new}\" \"{install}\\{exe_name}\" >nul\r\n\
         if exist \"{from}\\data\" robocopy \"{from}\\data\" \"{install}\\data\" /E /NJH /NJS /NFL /NDL >nul\r\n\
         if exist \"{from}\\README.txt\" copy /Y \"{from}\\README.txt\" \"{install}\\README.txt\" >nul\r\n\
         if exist \"{from}\\version.txt\" copy /Y \"{from}\\version.txt\" \"{install}\\version.txt\" >nul\r\n\
         start \"\" \"{install}\\{exe_name}\"\r\n",
        new = new_exe.display(),
        install = install.display(),
        from = from.display(),
    );
    std::fs::write(&script, body)?;
    use std::os::windows::process::CommandExt;
    std::process::Command::new("cmd").arg("/C").arg(&script).creation_flags(0x08000000 | 0x00000008).spawn()?; // no window, detached
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn compares_versions() {
        assert!(newer("v0.3.0", "0.2.0"));
        assert!(newer("0.2.1", "0.2.0"));
        assert!(!newer("0.2.0", "0.2.0"));
        assert!(!newer("0.1.9", "0.2.0"));
        assert!(newer("1.0", "0.9.9"));
    }
}
