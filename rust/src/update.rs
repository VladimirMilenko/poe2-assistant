//! Keeps Path of Building current: game patches change mods, bases, gems and the passive tree, and PoB follows them
//! within days. Checks the vendored PoB checkout (git) against its branch; updating rebuilds the item data too.
use anyhow::{bail, Context, Result};
use std::process::Command;

use crate::paths;

const BRANCH: &str = "dev";

fn git(args: &[&str]) -> Result<String> {
    let mut cmd = Command::new("git");
    cmd.arg("-C").arg(paths::pob_dir()).args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let out = cmd.output().context("git is not installed (https://git-scm.com) — it is needed to update Path of Building")?;
    if !out.status.success() {
        bail!("git {}: {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

#[derive(Clone, Debug, Default)]
pub struct Status {
    pub current: String,
    pub latest: String,
    pub available: bool,
}

/// Fetch the branch head (shallow) and compare with what's checked out.
pub fn check() -> Result<Status> {
    if !paths::pob_dir().join(".git").exists() {
        bail!("Path of Building isn't a git checkout here — delete the vendor\\pob folder and restart the app to reinstall it.");
    }
    git(&["fetch", "--depth", "1", "origin", BRANCH])?;
    let current = git(&["rev-parse", "--short", "HEAD"])?;
    let latest = git(&["rev-parse", "--short", "FETCH_HEAD"])?;
    Ok(Status { available: current != latest, current, latest })
}

/// Move the checkout to the fetched head. The caller restarts PoB and rebuilds item data.
pub fn apply() -> Result<String> {
    git(&["reset", "--hard", "FETCH_HEAD"])?;
    git(&["rev-parse", "--short", "HEAD"])
}

const REPO: &str = "PathOfBuildingCommunity/PathOfBuilding-PoE2";

/// First-run install without Node: sparse git checkout of PoB's src + runtime/lua, and (Windows) its LuaJIT DLLs.
pub fn install() -> Result<()> {
    let dir = paths::pob_dir();
    std::fs::create_dir_all(dir.parent().unwrap())?;
    if !dir.join(".git").exists() {
        let mut cmd = Command::new("git");
        cmd.args(["clone", "--depth", "1", "--branch", BRANCH, "--filter=blob:none", "--sparse", &format!("https://github.com/{REPO}.git")]).arg(&dir);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        let out = cmd.output().context("git is needed to download Path of Building (https://git-scm.com)")?;
        if !out.status.success() {
            bail!("Downloading Path of Building failed: {}", String::from_utf8_lossy(&out.stderr).trim());
        }
        // Only code and data: PoB's images/textures (~450 MB) are for drawing, which the headless host never does.
        // (passive icon sheets are added back: the app draws node icons)
        git(&["sparse-checkout", "set", "--no-cone", "/src/", "!*.png", "!*.jpg", "!*.zst", "!*.dds", "/runtime/lua/", "/src/TreeData/*/skills_64_64_BC1.dds.zst", "/src/TreeData/*/skills_128_128_BC1.dds.zst"])?;
    }
    if cfg!(windows) {
        let rt = paths::runtime_dir();
        std::fs::create_dir_all(&rt)?;
        for f in ["lua51.dll", "lua-utf8.dll"] {
            if rt.join(f).is_file() {
                continue;
            }
            let r = ureq::get(&format!("https://github.com/{REPO}/raw/{BRANCH}/runtime/{f}")).call().map_err(|e| anyhow::anyhow!("Download of {f} failed: {e}"))?;
            let mut bytes = vec![];
            std::io::Read::read_to_end(&mut r.into_reader(), &mut bytes)?;
            std::fs::write(rt.join(f), bytes)?;
        }
    }
    Ok(())
}

/// Add patterns to a sparse checkout made by `install` (no-op for full checkouts).
pub fn add_sparse(patterns: &[&str]) -> Result<()> {
    let sparse = git(&["config", "--get", "core.sparseCheckout"]).unwrap_or_default();
    if sparse != "true" {
        return Ok(());
    }
    let mut args = vec!["sparse-checkout", "add"];
    args.extend_from_slice(patterns);
    git(&args).map(|_| ())
}
