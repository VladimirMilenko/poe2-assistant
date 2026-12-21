//! A small log file (.cache/poe2-helper.log): errors, crashes and notable events, so problems in a windowed release
//! build (no console) can be looked at afterwards.
use std::io::Write;
use std::sync::Mutex;

static LOCK: Mutex<()> = Mutex::new(());

fn path() -> std::path::PathBuf {
    crate::paths::state_dir().join("poe2-helper.log")
}

pub fn log(msg: impl AsRef<str>) {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let p = path();
    let _ = std::fs::create_dir_all(p.parent().unwrap());
    if std::fs::metadata(&p).map_or(false, |m| m.len() > 1_000_000) {
        let _ = std::fs::rename(&p, p.with_extension("log.old"));
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&p) {
        let _ = writeln!(f, "{} {}", chrono::Local::now().format("%Y-%m-%d %H:%M:%S"), msg.as_ref());
    }
    if cfg!(debug_assertions) {
        eprintln!("{}", msg.as_ref());
    }
}

/// Log panics (with location) before the default handler runs.
pub fn init() {
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        log(format!("PANIC: {info}"));
        prev(info);
    }));
}
