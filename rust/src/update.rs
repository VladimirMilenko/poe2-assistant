//! Path of Building: fetched on first start, and kept current. Game patches change mods, bases, gems and the passive tree, and
//! PoB follows them within days; updating rebuilds the item data too.
//!
//! No git needed. GitHub lists every file of a commit with its checksum (git's own: the SHA-1 of the content behind a short
//! header), so only what's missing or different is downloaded, and every file is checked before it's put in place. PoB's whole
//! archive would be 500 MB, nearly all textures the app never draws; what it needs is about 30 MB to download.
use anyhow::{bail, Context, Result};
use sha1::{Digest, Sha1};
use std::collections::HashSet;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use crate::paths;

const REPO: &str = "PathOfBuildingCommunity/PathOfBuilding-PoE2";
const BRANCH: &str = "dev";
/// Downloads at the same time.
const LANES: usize = 8;

#[derive(Clone, Debug, Default)]
pub struct Status {
    pub current: String,
    pub latest: String,
    pub available: bool,
}

/// How the first download is going, for the page.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Stage {
    #[default]
    Idle,
    /// files here, files needed (0: not known yet)
    Getting(usize, usize),
    Failed(String),
}
static STAGE: Mutex<Stage> = Mutex::new(Stage::Idle);
pub fn stage() -> Stage {
    STAGE.lock().unwrap().clone()
}
/// There's nothing to calculate with yet.
pub fn missing() -> bool {
    !paths::pob_installed() || stage() != Stage::Idle
}
/// The engine runs: nothing to wait for any more. True if someone did.
pub fn arrived() -> bool {
    std::mem::take(&mut *STAGE.lock().unwrap()) != Stage::Idle
}

#[cfg(feature = "shots")]
pub fn pretend(s: Stage) {
    *STAGE.lock().unwrap() = s;
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new().timeout_connect(Duration::from_secs(20)).timeout_read(Duration::from_secs(60)).user_agent("poe2-assistant/3.0").build()
}
fn api(path: &str, accept: &str) -> Result<ureq::Response> {
    let mut r = agent().get(&format!("https://api.github.com/repos/{REPO}/{path}")).set("Accept", accept);
    // (GitHub counts questions per address; the build server shares its address with others)
    if let Ok(t) = std::env::var("POE2_GITHUB_TOKEN") {
        r = r.set("Authorization", &format!("Bearer {t}"));
    }
    match r.call() {
        Ok(r) => Ok(r),
        Err(ureq::Error::Status(403 | 429, _)) => bail!("GitHub asks for a pause. Try again in an hour."),
        Err(ureq::Error::Status(n, _)) => bail!("GitHub answered with error {n}. Try again later."),
        Err(ureq::Error::Transport(_)) => bail!("Couldn't reach GitHub. Check your internet connection."),
    }
}
/// The newest commit.
fn newest() -> Result<String> {
    let sha = api(&format!("commits/{BRANCH}"), "application/vnd.github.sha")?.into_string()?.trim().to_string();
    if sha.len() != 40 || !sha.chars().all(|c| c.is_ascii_hexdigit()) {
        bail!("GitHub gave an answer the app doesn't know.");
    }
    Ok(sha)
}
fn short(commit: &str) -> String {
    commit.chars().take(7).collect()
}

#[derive(Clone, Debug, PartialEq)]
struct File {
    /// in PoB's project, with forward slashes
    path: String,
    /// git's checksum of the content
    sha: String,
}
/// Only code and data. Images are for drawing, which the headless engine never does; the passive icon sheets are for the app.
fn wanted(p: &str) -> bool {
    let sheet = p.starts_with("src/TreeData/") && (p.ends_with("/skills_64_64_BC1.dds.zst") || p.ends_with("/skills_128_128_BC1.dds.zst"));
    let picture = [".png", ".jpg", ".zst", ".dds"].iter().any(|e| p.ends_with(e));
    let engine = cfg!(windows) && matches!(p, "runtime/lua51.dll" | "runtime/lua-utf8.dll");
    // (nothing may end up outside of PoB's folder)
    let safe = !p.contains(['\\', ':']) && p.split('/').all(|s| !matches!(s, "" | "." | ".."));
    safe && (sheet || engine || p == "LICENSE.md" || p.starts_with("runtime/lua/") || (p.starts_with("src/") && !picture))
}
/// The files needed of a commit.
fn files(commit: &str) -> Result<Vec<File>> {
    let v: serde_json::Value = api(&format!("git/trees/{commit}?recursive=1"), "application/vnd.github+json")?.into_json()?;
    let all = read_list(&v);
    if v["truncated"] == true || !all.iter().any(|f| f.path == "src/HeadlessWrapper.lua") {
        bail!("GitHub's list of Path of Building's files isn't complete. Try again later.");
    }
    Ok(all)
}
fn read_list(v: &serde_json::Value) -> Vec<File> {
    let file = |x: &serde_json::Value| Some(File { path: x["path"].as_str()?.into(), sha: x["sha"].as_str()?.into() });
    v["tree"].as_array().into_iter().flatten().filter(|x| x["type"] == "blob").filter_map(file).filter(|f| wanted(&f.path)).collect()
}

fn blob_sha(content: &[u8]) -> String {
    let mut h = Sha1::new();
    h.update(format!("blob {}\0", content.len()));
    h.update(content);
    hex::encode(h.finalize())
}
/// The same file. (Git on Windows may have written it with Windows line ends.)
fn same(content: &[u8], sha: &str) -> bool {
    if blob_sha(content) == sha {
        return true;
    }
    if content.contains(&0) || !content.windows(2).any(|w| w == b"\r\n") {
        return false;
    }
    let mut plain = Vec::with_capacity(content.len());
    for (i, b) in content.iter().enumerate() {
        if !(*b == b'\r' && content.get(i + 1) == Some(&b'\n')) {
            plain.push(*b);
        }
    }
    blob_sha(&plain) == sha
}

/// Where PoB is put. The Lua engine's DLLs have a folder of their own.
struct Place {
    pob: PathBuf,
    runtime: PathBuf,
}
impl Place {
    fn real() -> Place {
        Place { pob: paths::pob_dir(), runtime: paths::runtime_dir() }
    }
    fn of(&self, path: &str) -> PathBuf {
        match path.strip_prefix("runtime/").filter(|f| f.ends_with(".dll") && !f.contains('/')) {
            Some(dll) => self.runtime.join(dll),
            None => self.pob.join(path),
        }
    }
    /// Downloads wait here until all of them are complete.
    fn stage(&self) -> PathBuf {
        self.pob.with_file_name("pob-new")
    }
}

fn get(commit: &str, f: &File, agent: &ureq::Agent, stage: &Path) -> Result<()> {
    let to = stage.join(&f.sha);
    // from a download that was cut short
    if std::fs::read(&to).map_or(false, |b| blob_sha(&b) == f.sha) {
        return Ok(());
    }
    let path = f.path.split('/').map(|s| urlencoding::encode(s).into_owned()).collect::<Vec<_>>().join("/");
    let url = format!("https://raw.githubusercontent.com/{REPO}/{commit}/{path}");
    let mut wrong = String::new();
    for n in 0..4u64 {
        let wait = match agent.get(&url).call() {
            Ok(r) => {
                let mut b = vec![];
                match r.into_reader().read_to_end(&mut b) {
                    Ok(_) if blob_sha(&b) == f.sha => return std::fs::write(&to, b).with_context(|| format!("Couldn't save {}", to.display())),
                    Ok(_) => wrong = "it arrived damaged".into(),
                    Err(e) => wrong = e.to_string(),
                }
                n
            }
            Err(ureq::Error::Status(c, r)) => {
                wrong = format!("error {c}");
                r.header("retry-after").and_then(|x| x.parse().ok()).unwrap_or(2 * n + 1).min(30)
            }
            Err(ureq::Error::Transport(_)) => {
                wrong = "no connection".into();
                2 * n + 1
            }
        };
        std::thread::sleep(Duration::from_secs(wait));
    }
    bail!("Couldn't download {} ({wrong}). Try again: what's here already is kept.", f.path)
}

/// Everything a commit has that isn't in the folder yet, downloaded and checked. Nothing in the folder has changed so far.
pub struct Ready {
    commit: String,
    all: Vec<File>,
    need: Vec<File>,
}
fn download(commit: &str, place: &Place, tick: &(dyn Fn(usize, usize) + Sync)) -> Result<Ready> {
    let all = files(commit)?;
    let need: Vec<File> = all.iter().filter(|f| !std::fs::read(place.of(&f.path)).map_or(false, |b| same(&b, &f.sha))).cloned().collect();
    let have = all.len() - need.len();
    let stage = place.stage();
    std::fs::create_dir_all(&stage).with_context(|| format!("Couldn't write to {}", stage.display()))?;
    let (next, done) = (AtomicUsize::new(0), AtomicUsize::new(have));
    let failed: Mutex<Option<anyhow::Error>> = Mutex::new(None);
    // (one content can have several names: no two lanes on the same one)
    let mut seen = HashSet::new();
    let once: Vec<&File> = need.iter().filter(|f| seen.insert(f.sha.as_str())).collect();
    let of = have + once.len();
    tick(have, of);
    let agent = agent();
    std::thread::scope(|s| {
        for _ in 0..LANES.min(once.len()) {
            s.spawn(|| {
                while failed.lock().unwrap().is_none() {
                    let Some(f) = once.get(next.fetch_add(1, Ordering::Relaxed)) else { break };
                    match get(commit, f, &agent, &stage) {
                        Ok(()) => tick(done.fetch_add(1, Ordering::Relaxed) + 1, of),
                        Err(e) => *failed.lock().unwrap() = Some(e),
                    }
                }
            });
        }
    });
    if let Some(e) = failed.into_inner().unwrap() {
        return Err(e);
    }
    Ok(Ready { commit: commit.into(), all, need })
}
/// Put what was downloaded in place, and take away what PoB no longer has.
fn put(new: &Ready, place: &Place) -> Result<()> {
    let Ready { commit, all, need } = new;
    let old = Kept::read(&place.pob);
    // cut short from here on, the folder is a mix of two versions: the next start has to finish it (`unfinished`)
    std::fs::create_dir_all(&place.pob)?;
    Kept { unfinished: true, commit: old.commit.clone(), files: old.files.clone() }.write(&place.pob)?;
    // what marks PoB as installed goes last
    let last = |f: &&File| f.path == "src/HeadlessWrapper.lua";
    for f in need.iter().filter(|f| !last(f)).chain(need.iter().filter(last)) {
        let to = place.of(&f.path);
        std::fs::create_dir_all(to.parent().context("no folder")?)?;
        // (a copy, not a move: another file may have the same content)
        std::fs::copy(place.stage().join(&f.sha), &to).with_context(|| format!("Couldn't write {}. Close Path of Building if it's open, and try again.", to.display()))?;
    }
    // (to Windows, a file whose name only changed its capitals is the same file)
    let now: HashSet<String> = all.iter().map(|f| f.path.to_lowercase()).collect();
    for p in old.files.iter().filter(|p| !now.contains(&p.to_lowercase()) && wanted(p)) {
        let _ = std::fs::remove_file(place.of(p));
    }
    Kept { unfinished: false, commit: commit.clone(), files: all.iter().map(|f| f.path.clone()).collect() }.write(&place.pob)?;
    let _ = std::fs::remove_dir_all(place.stage());
    Ok(())
}

/// What's in the folder.
#[derive(Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Kept {
    /// files are being replaced
    unfinished: bool,
    commit: String,
    files: Vec<String>,
}
impl Kept {
    fn file(pob: &Path) -> PathBuf {
        pob.join("installed.json")
    }
    fn read(pob: &Path) -> Kept {
        std::fs::read_to_string(Kept::file(pob)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }
    fn write(&self, pob: &Path) -> Result<()> {
        let (to, aside) = (Kept::file(pob), pob.join("installed.json.new"));
        std::fs::write(&aside, serde_json::to_string(self)?)?;
        Ok(std::fs::rename(aside, to)?)
    }
}
/// The commit PoB is at, in short.
pub fn commit(pob: &Path) -> Option<String> {
    Some(Kept::read(pob).commit).filter(|c| !c.is_empty()).map(|c| short(&c))
}

/// An update was cut short while files were being replaced.
pub fn unfinished() -> bool {
    Kept::read(&paths::pob_dir()).unfinished
}

/// Is there a newer one than what's here?
pub fn check() -> Result<Status> {
    let latest = short(&newest()?);
    let current = paths::pob_commit().unwrap_or_else(|| "unknown".into());
    Ok(Status { available: current != latest, current, latest })
}
/// Download the newest one. PoB can go on running meanwhile.
pub fn fetch() -> Result<Ready> {
    download(&newest()?, &Place::real(), &|_, _| {})
}
impl Ready {
    /// Put it in place. The caller has stopped PoB, restarts it and rebuilds the item data.
    pub fn apply(&self) -> Result<String> {
        put(self, &Place::real())?;
        Ok(short(&self.commit))
    }
}
/// The first download. `tick`: it got on, `stage()` says how far.
pub fn install(tick: &(dyn Fn() + Sync)) -> Result<()> {
    let say = |s: Stage| {
        *STAGE.lock().unwrap() = s;
        tick();
    };
    say(Stage::Getting(0, 0));
    let r = newest().and_then(|commit| {
        let new = download(&commit, &Place::real(), &|got, of| {
            *STAGE.lock().unwrap() = Stage::Getting(got, of);
            if got % 15 == 0 || got == of {
                tick();
            }
        })?;
        put(&new, &Place::real())
    });
    // (when it's here, it still has to start: `arrived`)
    if let Err(e) = &r {
        say(Stage::Failed(format!("{e:#}")));
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_code_and_data_only() {
        for p in ["src/HeadlessWrapper.lua", "src/Data/Bases/axe.lua", "runtime/lua/xml.lua", "src/TreeData/0_4/skills_64_64_BC1.dds.zst", "LICENSE.md"] {
            assert!(wanted(p), "{p}");
        }
        for p in ["src/Assets/ring.png", "src/TreeData/0_4/background_1024_1024_BC7.dds.zst", "runtime/Update.exe", "runtime/lcurl.dll", "spec/a.lua", "src/../../evil.exe", "src/a\\..\\b.lua", "src//a.lua", "/src/a.lua", "src/c:/a.lua"] {
            assert!(!wanted(p), "{p}");
        }
        let v = serde_json::json!({ "tree": [{ "path": "src", "type": "tree", "sha": "1" }, { "path": "src/a.lua", "type": "blob", "sha": "2" }, { "path": "src/a.png", "type": "blob", "sha": "3" }] });
        assert_eq!(read_list(&v), [File { path: "src/a.lua".into(), sha: "2".into() }]);
    }
    #[test]
    fn knows_a_file_by_gits_checksum() {
        // `git hash-object`
        assert_eq!(blob_sha(b""), "e69de29bb2d1d6434b8b29ae775ad8c2e48c5391");
        assert_eq!(blob_sha(b"hello\n"), "ce013625030ba8dba906f756967f9e9ca394464a");
        assert!(same(b"hello\r\n", "ce013625030ba8dba906f756967f9e9ca394464a"));
        assert!(!same(b"hello \r\n", "ce013625030ba8dba906f756967f9e9ca394464a"));
        assert!(!same(b"hell\r\n\0", &blob_sha(b"hell\n\0")));
    }
    #[test]
    fn puts_files_in_place_and_takes_old_ones_away() {
        let dir = std::env::temp_dir().join(format!("poe2-update-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let place = Place { pob: dir.join("pob"), runtime: dir.join("pob-runtime") };
        let file = |p: &str, text: &str| {
            std::fs::create_dir_all(place.stage()).unwrap();
            std::fs::write(place.stage().join(blob_sha(text.as_bytes())), text).unwrap();
            File { path: p.into(), sha: blob_sha(text.as_bytes()) }
        };
        let read = |p: &str| std::fs::read_to_string(place.of(p)).ok();
        let one = [file("src/HeadlessWrapper.lua", "a"), file("src/Data/old.lua", "b"), file("src/Data/twin.lua", "b"), file("runtime/lua/xml.lua", "c")];
        let new = |commit: &str, all: &[File], need: &[File]| Ready { commit: commit.into(), all: all.to_vec(), need: need.to_vec() };
        put(&new("1111111aaa", &one, &one), &place).unwrap();
        assert_eq!((commit(&place.pob).as_deref(), read("src/Data/old.lua").as_deref(), read("src/Data/twin.lua").as_deref()), (Some("1111111"), Some("b"), Some("b")));
        // PoB's own files, which it made itself, stay
        std::fs::write(place.pob.join("src/Settings.xml"), "mine").unwrap();
        let two = [one[0].clone(), file("src/Data/twin.lua", "new"), one[3].clone()];
        put(&new("2222222bbb", &two, &two[1..2]), &place).unwrap();
        assert_eq!((commit(&place.pob).as_deref(), read("src/Data/old.lua"), read("src/Data/twin.lua").as_deref(), read("src/Settings.xml").as_deref()), (Some("2222222"), None, Some("new"), Some("mine")));
        // only its capitals changed: it's not an old file to take away
        let three = [one[0].clone(), file("src/Data/Twin.lua", "newer"), one[3].clone()];
        put(&new("3333333ccc", &three, &three[1..2]), &place).unwrap();
        assert_eq!(read("src/Data/Twin.lua").as_deref(), Some("newer"));
        // cut short: a download that isn't there can't be put in place, and the next start knows
        let four = [one[0].clone(), File { path: "src/Data/more.lua".into(), sha: blob_sha(b"never came") }];
        assert!(!Kept::read(&place.pob).unfinished);
        assert!(put(&new("4444444ddd", &four, &four[1..]), &place).is_err());
        assert!(Kept::read(&place.pob).unfinished && commit(&place.pob).as_deref() == Some("3333333"));
        assert_eq!(place.of("runtime/lua51.dll"), dir.join("pob-runtime").join("lua51.dll"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
