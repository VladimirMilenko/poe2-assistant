//! Follows PoE2's logs/Client.txt (local, read-only) for level-ups and zone changes, and finds it by itself.
use regex::Regex;
use std::collections::HashSet;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

const GAME_DIR: &str = "Path of Exile 2";
fn log_in(dir: &Path) -> PathBuf {
    dir.join("logs").join("Client.txt")
}

/// Steam library folders from a Steam install (old and new libraryfolders.vdf locations).
fn steam_libraries(steam: &Path) -> Vec<PathBuf> {
    let mut libs = vec![steam.to_path_buf()];
    static P: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#""path"\s+"([^"]+)""#).unwrap());
    for f in [steam.join("steamapps").join("libraryfolders.vdf"), steam.join("config").join("libraryfolders.vdf")] {
        if let Ok(t) = std::fs::read_to_string(f) {
            for c in P.captures_iter(&t) {
                libs.push(PathBuf::from(c[1].replace("\\\\", "\\")));
            }
        }
    }
    libs
}

/// Fast checks of the usual places (no external commands).
fn quick_candidates() -> Vec<PathBuf> {
    let mut dirs = vec![];
    let pf86 = std::env::var("ProgramFiles(x86)").unwrap_or_else(|_| "C:\\Program Files (x86)".into());
    let pf = std::env::var("ProgramFiles").unwrap_or_else(|_| "C:\\Program Files".into());
    dirs.push(Path::new(&pf86).join("Grinding Gear Games").join(GAME_DIR));
    dirs.push(Path::new(&pf).join("Grinding Gear Games").join(GAME_DIR));
    for sd in [Path::new(&pf86).join("Steam"), Path::new(&pf).join("Steam")] {
        for lib in steam_libraries(&sd) {
            dirs.push(lib.join("steamapps").join("common").join(GAME_DIR));
        }
    }
    if cfg!(windows) {
        for d in 'C'..='Z' {
            let root = PathBuf::from(format!("{d}:\\"));
            if !root.exists() {
                continue;
            }
            for sub in [
                "SteamLibrary\\steamapps\\common",
                "Steam\\steamapps\\common",
                "Program Files (x86)\\Steam\\steamapps\\common",
                "Program Files\\Steam\\steamapps\\common",
                "Games\\SteamLibrary\\steamapps\\common",
                "Games",
                "Program Files (x86)\\Grinding Gear Games",
                "Program Files\\Grinding Gear Games",
                "Grinding Gear Games",
                "",
            ] {
                dirs.push(root.join(sub).join(GAME_DIR));
            }
        }
    } else if let Ok(home) = std::env::var("HOME") {
        for s in [".steam/steam/steamapps/common", ".local/share/Steam/steamapps/common", "Library/Application Support/Steam/steamapps/common"] {
            dirs.push(Path::new(&home).join(s).join(GAME_DIR));
        }
    }
    dirs
}

/// Windows: where the game is installed according to the registry, and where it's running from right now.
fn system_candidates() -> Vec<PathBuf> {
    if !cfg!(windows) {
        return vec![];
    }
    let ps = [
        "$ErrorActionPreference='SilentlyContinue'",
        "foreach($k in 'HKLM:\\SOFTWARE\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\*','HKLM:\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\*','HKCU:\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\*'){ Get-ItemProperty $k | Where-Object { $_.DisplayName -like '*Path of Exile 2*' } | ForEach-Object { if($_.InstallLocation){ 'DIR|' + $_.InstallLocation } } }",
        "$s=(Get-ItemProperty 'HKCU:\\Software\\Valve\\Steam').SteamPath; if($s){ 'STEAM|' + $s }",
        "Get-CimInstance Win32_Process -Filter \"Name like 'PathOfExile%'\" | ForEach-Object { if($_.ExecutablePath){ 'RUN|' + (Split-Path $_.ExecutablePath) } }",
    ]
    .join("; ");
    let mut cmd = std::process::Command::new("powershell.exe");
    cmd.args(["-NoProfile", "-NonInteractive", "-Command", &ps]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let Ok(out) = cmd.output() else { return vec![] };
    let mut dirs = vec![];
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        let Some((kind, val)) = line.split_once('|') else { continue };
        let val = val.trim();
        if val.is_empty() {
            continue;
        }
        match kind {
            "DIR" | "RUN" => dirs.push(PathBuf::from(val)),
            "STEAM" => {
                for lib in steam_libraries(Path::new(&val.replace('/', "\\"))) {
                    dirs.push(lib.join("steamapps").join("common").join(GAME_DIR));
                }
            }
            _ => {}
        }
    }
    dirs
}

/// Most recently written Client.txt among candidate folders (handles PoE1 + PoE2 installs side by side).
fn newest_log(dirs: Vec<PathBuf>) -> Option<PathBuf> {
    static POE2: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)exile\s*2|poe\s*2").unwrap());
    let mut seen = HashSet::new();
    let mut best: Option<(PathBuf, f64)> = None;
    for d in dirs {
        if !seen.insert(d.clone()) {
            continue;
        }
        let f = log_in(&d);
        let Ok(m) = std::fs::metadata(&f) else { continue };
        let mt = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_millis() as f64).unwrap_or(0.0);
        // prefer PoE2 folders; a running "PathOfExile" exe could also be PoE1
        let score = mt + if POE2.is_match(&d.to_string_lossy()) { 1e13 } else { 0.0 };
        if best.as_ref().map_or(true, |b| score > b.1) {
            best = Some((f, score));
        }
    }
    best.map(|b| b.0)
}

/// Quick places, then registry / Steam libraries / the running game process.
pub fn find_client_log() -> Option<PathBuf> {
    newest_log(quick_candidates()).or_else(|| {
        let mut all = quick_candidates();
        all.extend(system_candidates());
        newest_log(all)
    })
}

#[derive(Clone, Debug)]
pub enum LogEvent {
    Level { character: String, class_name: String, level: u32 },
    Area(String),
    /// "X has been slain." — any player in your instance; the service checks the name
    Death(String),
    /// monster level and area id ("G1_4") of the area just generated
    AreaLevel(u32, String),
    /// passives were taken or refunded: `LogStatus::passives` has them (also what was in the log already)
    Passives,
}

#[derive(Clone, Debug, Default)]
pub struct LogStatus {
    pub file: Option<PathBuf>,
    pub watching: bool,
    pub level: Option<u32>,
    pub character: Option<String>,
    pub area: Option<String>,
    pub area_level: Option<u32>,
    /// "G1_4"
    pub area_code: Option<String>,
    /// passives taken and refunded since the login (at a login the account gets the whole character)
    pub passives: Vec<crate::taken::Logged>,
    /// levels reached since the login, by character
    pub levels: std::collections::HashMap<String, u32>,
}

// "... : Kalandra (Mercenary) is now level 33"   /   "... : You have entered Clearfell."   /   "[SCENE] Set Source [Clearfell]"
static LEVEL_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\] : (.+?) \(([^)]+)\) is now level (\d+)").unwrap());
static AREA_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\] : You have entered (.+?)\.?\s*$").unwrap());
static DEATH_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\] : (.+?) has been slain\.?\s*$").unwrap());
static GEN_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"Generating level (\d+) area "([^"]*)""#).unwrap());
// "...] Successfully allocated passive skill id: crossbow16, name: Crossbow Reload Speed"   (or "unallocated")
static PASSIVE_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\] Successfully (un)?allocated passive skill id: (\S+), name: ").unwrap());
static LOGIN_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\S+ \S+ \*+ LOG FILE OPENING|\] Connected to \S*login\S* in ").unwrap());
static SCENE_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[SCENE\] Set Source \[(.+?)\]").unwrap());

pub struct ClientLogWatcher {
    pub status: Arc<Mutex<LogStatus>>,
    stop: Mutex<Option<Arc<AtomicBool>>>,
}

impl ClientLogWatcher {
    pub fn new() -> Self {
        ClientLogWatcher { status: Arc::new(Mutex::new(LogStatus::default())), stop: Mutex::new(None) }
    }
    pub fn stop(&self) {
        if let Some(s) = self.stop.lock().unwrap().take() {
            s.store(true, Ordering::SeqCst);
        }
        self.status.lock().unwrap().watching = false;
    }
    /// Follow `file`: read the tail once to learn the latest level/area, then follow new lines.
    pub fn start(&self, file: &Path, on_event: impl Fn(LogEvent) + Send + 'static) -> bool {
        self.stop();
        let Ok(m) = std::fs::metadata(file) else { return false };
        let stop = Arc::new(AtomicBool::new(false));
        *self.stop.lock().unwrap() = Some(stop.clone());
        {
            let mut s = self.status.lock().unwrap();
            s.file = Some(file.to_path_buf());
            s.watching = true;
        }
        let status = self.status.clone();
        let file = file.to_path_buf();
        let mut pos = m.len().saturating_sub(512 * 1024);
        std::thread::spawn(move || {
            let mut initial = true;
            while !stop.load(Ordering::SeqCst) {
                if let Ok(m) = std::fs::metadata(&file) {
                    let size = m.len();
                    if size < pos {
                        pos = 0; // log rotated
                    }
                    if size > pos {
                        if let Ok(mut f) = std::fs::File::open(&file) {
                            let mut buf = Vec::with_capacity((size - pos) as usize);
                            if f.seek(SeekFrom::Start(pos)).is_ok() && f.take(size - pos).read_to_end(&mut buf).is_ok() {
                                // (up to the last whole line: the rest of it is still being written)
                                let whole = buf.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
                                pos += whole as u64;
                                let mut passives = false;
                                for line in String::from_utf8_lossy(&buf[..whole]).lines() {
                                    match parse(line, &status) {
                                        // (several at once are one change)
                                        Some(LogEvent::Passives) => passives = true,
                                        Some(ev) if !initial => on_event(ev),
                                        _ => {}
                                    }
                                }
                                if passives {
                                    on_event(LogEvent::Passives);
                                }
                            }
                        }
                    }
                }
                initial = false;
                std::thread::sleep(Duration::from_millis(1500));
            }
        });
        true
    }
}

pub(crate) fn parse(line: &str, status: &Mutex<LogStatus>) -> Option<LogEvent> {
    if let Some(c) = DEATH_RE.captures(line) {
        return Some(LogEvent::Death(c[1].to_string()));
    }
    if let Some(c) = GEN_RE.captures(line) {
        let l: u32 = c[1].parse().ok()?;
        let mut s = status.lock().unwrap();
        (s.area_level, s.area_code) = (Some(l), Some(c[2].to_string()));
        return Some(LogEvent::AreaLevel(l, c[2].to_string()));
    }
    if let Some(c) = LEVEL_RE.captures(line) {
        let level: u32 = c[3].parse().ok()?;
        let mut s = status.lock().unwrap();
        s.character = Some(c[1].to_string());
        s.level = Some(level);
        s.levels.insert(c[1].to_string(), level);
        return Some(LogEvent::Level { character: c[1].to_string(), class_name: c[2].to_string(), level });
    }
    if let Some(c) = PASSIVE_RE.captures(line) {
        status.lock().unwrap().passives.push(crate::taken::Logged { id: c[2].to_string(), on: c.get(1).is_none() });
        return Some(LogEvent::Passives);
    }
    if LOGIN_RE.is_match(line) {
        let mut s = status.lock().unwrap();
        s.passives.clear();
        s.levels.clear();
        return None;
    }
    let area = AREA_RE.captures(line).or_else(|| SCENE_RE.captures(line))?[1].trim().to_string();
    let mut s = status.lock().unwrap();
    if area.is_empty() || area == "(null)" || s.area.as_deref() == Some(&area) {
        return None;
    }
    s.area = Some(area.clone());
    Some(LogEvent::Area(area))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_log_lines() {
        let st = Mutex::new(LogStatus::default());
        let ev = |l: &str| parse(l, &st);
        assert!(matches!(ev("2026/12/21 10:00:00 123 abc [INFO Client 1] : AsTex (Mercenary) is now level 33"), Some(LogEvent::Level { level: 33, .. })));
        assert!(matches!(ev("2026/12/21 10:00:01 123 abc [INFO Client 1] : AsTex has been slain."), Some(LogEvent::Death(n)) if n == "AsTex"));
        assert!(matches!(ev("2026/12/21 10:00:02 123 abc [DEBUG Client 1] Generating level 23 area \"G1_4\" with seed 1"), Some(LogEvent::AreaLevel(23, ref code)) if code == "G1_4"));
        assert!(matches!(ev("2026/12/21 10:00:03 123 abc [INFO Client 1] : You have entered Clearfell."), Some(LogEvent::Area(a)) if a == "Clearfell"));
        assert!(ev("2026/12/21 10:00:04 123 abc [INFO Client 1] : You have entered Clearfell.").is_none());
        assert_eq!(st.lock().unwrap().area_level, Some(23));
        assert!(matches!(ev("2026/12/24 23:26:44 1 f [INFO Client 1] Successfully allocated passive skill id: ranged29_, name: Projectile Damage"), Some(LogEvent::Passives)));
        assert!(matches!(ev("2026/12/24 23:26:45 1 f [INFO Client 1] Successfully unallocated passive skill id: crossbow16, name: Crossbow Reload Speed"), Some(LogEvent::Passives)));
        assert!(ev("2026/12/24 23:26:46 1 f [INFO Client 1] #Someone: Successfully allocated passive skill id: x, name: y").is_none());
        let got: Vec<_> = st.lock().unwrap().passives.iter().map(|p| (p.id.clone(), p.on)).collect();
        assert_eq!(got, [("ranged29_".to_string(), true), ("crossbow16".to_string(), false)]);
        assert_eq!(st.lock().unwrap().levels.get("AsTex"), Some(&33));
        assert!(ev("2026/12/24 23:30:00 1 4 [INFO Client 1] Connected to fra.login.pathofexile2.com in 0ms.").is_none());
        assert!(st.lock().unwrap().passives.is_empty() && st.lock().unwrap().levels.is_empty());
        assert_eq!(st.lock().unwrap().area_code.as_deref(), Some("G1_4"));
    }
}
