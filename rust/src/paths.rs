//! Where things live. The project folder (with vendor/pob, data, .cache, config.local.json) is found by walking up
//! from the executable, so `rust/target/release/poe2-helper.exe` and a copied exe next to the project both work.
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

fn find_root() -> PathBuf {
    if let Ok(p) = std::env::var("POE2_HOME") {
        return PathBuf::from(p);
    }
    let mut starts = vec![];
    if let Ok(exe) = std::env::current_exe() {
        starts.push(exe);
    }
    if let Ok(cwd) = std::env::current_dir() {
        starts.push(cwd);
    }
    for s in &starts {
        let mut d: Option<&Path> = Some(s.as_path());
        while let Some(dir) = d {
            if dir.join("vendor").join("pob").is_dir() || dir.join("pob-bridge").join("bridge.lua").is_file() || dir.join("data").join("gamedata.json").is_file() {
                return dir.to_path_buf();
            }
            d = dir.parent();
        }
    }
    std::env::current_dir().unwrap_or_default()
}

pub fn root() -> &'static Path {
    static R: OnceLock<PathBuf> = OnceLock::new();
    R.get_or_init(find_root)
}
pub fn pob_src() -> PathBuf {
    root().join("vendor").join("pob").join("src")
}
pub fn pob_dir() -> PathBuf {
    root().join("vendor").join("pob")
}
pub fn runtime_dir() -> PathBuf {
    root().join("vendor").join("pob-runtime")
}
pub fn lua_dll() -> PathBuf {
    runtime_dir().join("lua51.dll")
}
pub fn pob_installed() -> bool {
    pob_src().join("HeadlessWrapper.lua").is_file() && (!cfg!(windows) || lua_dll().is_file())
}
pub fn data_file() -> PathBuf {
    root().join("data").join("gamedata.json")
}
/// Local state (synced character, app setup). POE2_STATE_DIR lets tests use a separate folder.
pub fn state_dir() -> PathBuf {
    std::env::var("POE2_STATE_DIR").map(PathBuf::from).unwrap_or_else(|_| root().join(".cache"))
}
/// Settings incl. API key and PoE tokens. POE2_CONFIG lets a test instance use its own settings.
pub fn config_file() -> PathBuf {
    std::env::var("POE2_CONFIG").map(PathBuf::from).unwrap_or_else(|_| root().join("config.local.json"))
}

pub fn fwd(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

/// Path of Building's version (manifest) for the User-Agent, like PoB itself sends.
pub fn pob_version() -> Option<String> {
    let m = std::fs::read_to_string(pob_dir().join("manifest.xml")).ok()?;
    let re = regex::Regex::new(r#"<Version number="([^"]+)""#).ok()?;
    re.captures(&m).map(|c| c[1].to_string())
}
/// The commit PoB is at, in short. (It was a git checkout up to v0.6.0.)
pub fn pob_commit() -> Option<String> {
    if let Some(c) = crate::update::commit(&pob_dir()) {
        return Some(c);
    }
    let git = pob_dir().join(".git");
    let head = std::fs::read_to_string(git.join("HEAD")).ok()?.trim().to_string();
    let hash = if let Some(r) = head.strip_prefix("ref: ") {
        let loose = git.join(r);
        if loose.is_file() {
            std::fs::read_to_string(loose).ok()?.trim().to_string()
        } else {
            let packed = std::fs::read_to_string(git.join("packed-refs")).ok()?;
            packed.lines().find(|l| l.ends_with(&format!(" {r}")))?.split(' ').next()?.to_string()
        }
    } else {
        head
    };
    Some(hash.chars().take(7).collect())
}
