//! Path of Building (PoE2)'s Lua engine, run headless in a child process (this same exe with `--pob-host`).
//! The child loads PoB's own LuaJIT (`lua51.dll`) and runs HeadlessWrapper.lua + pob-bridge/bridge.lua; it must run with
//! cwd = vendor/pob/src because PoB loads its files relative to that. A crash or hang in PoB never takes the app down.
//!
//! Protocol: parent → child one JSON line per call `{"id":1,"fn":"load","args":{…}}` on stdin;
//! child → parent `\x1e<id>\t<json>\n` on stdout (PoB's own prints on stdout are ignored).
use anyhow::{anyhow, bail, Context, Result};
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use crate::paths;

pub const BRIDGE_LUA: &str = include_str!("../../pob-bridge/bridge.lua");
/// How many minions there are; loaded before the bridge, which uses it.
pub const ARMY_LUA: &str = include_str!("../../pob-bridge/army.lua");
/// Runs before PoB itself, to leave out loading only its window needs.
pub const BOOT_LUA: &str = include_str!("../../pob-bridge/boot.lua");
const MARK: u8 = 0x1e;

// ───────────────────────── child side ─────────────────────────

mod lua {
    use libloading::{Library, Symbol};
    use std::ffi::{c_char, c_int, c_void, CString};

    pub type L = *mut c_void;
    pub const GLOBALSINDEX: c_int = -10002;

    pub struct Lua {
        _lib: Library,
        l: L,
        loadbuffer: unsafe extern "C" fn(L, *const c_char, usize, *const c_char) -> c_int,
        pcall: unsafe extern "C" fn(L, c_int, c_int, c_int) -> c_int,
        tolstring: unsafe extern "C" fn(L, c_int, *mut usize) -> *const c_char,
        settop: unsafe extern "C" fn(L, c_int),
        pushlstring: unsafe extern "C" fn(L, *const c_char, usize),
        getfield: unsafe extern "C" fn(L, c_int, *const c_char),
        gc: unsafe extern "C" fn(L, c_int, c_int) -> c_int,
    }

    impl Lua {
        pub fn open(dll: &std::path::Path) -> anyhow::Result<Lua> {
            unsafe {
                let lib = Library::new(dll)?;
                let newstate: Symbol<unsafe extern "C" fn() -> L> = lib.get(b"luaL_newstate\0")?;
                let openlibs: Symbol<unsafe extern "C" fn(L)> = lib.get(b"luaL_openlibs\0")?;
                let l = newstate();
                if l.is_null() {
                    anyhow::bail!("luaL_newstate failed");
                }
                openlibs(l);
                Ok(Lua {
                    loadbuffer: *lib.get(b"luaL_loadbuffer\0")?,
                    pcall: *lib.get(b"lua_pcall\0")?,
                    tolstring: *lib.get(b"lua_tolstring\0")?,
                    settop: *lib.get(b"lua_settop\0")?,
                    pushlstring: *lib.get(b"lua_pushlstring\0")?,
                    getfield: *lib.get(b"lua_getfield\0")?,
                    gc: *lib.get(b"lua_gc\0")?,
                    l,
                    _lib: lib,
                })
            }
        }
        fn top_string(&self) -> String {
            unsafe {
                let mut len = 0usize;
                let p = (self.tolstring)(self.l, -1, &mut len);
                let s = if p.is_null() { String::new() } else { String::from_utf8_lossy(std::slice::from_raw_parts(p as *const u8, len)).into_owned() };
                (self.settop)(self.l, 0);
                s
            }
        }
        /// Run a chunk, returning its first result as a string.
        pub fn run(&self, code: &str, name: &str) -> anyhow::Result<String> {
            let cname = CString::new(name).unwrap();
            unsafe {
                let mut r = (self.loadbuffer)(self.l, code.as_ptr() as *const c_char, code.len(), cname.as_ptr());
                if r == 0 {
                    r = (self.pcall)(self.l, 0, 1, 0);
                }
                let s = self.top_string();
                if r != 0 {
                    anyhow::bail!(s);
                }
                Ok(s)
            }
        }
        /// Lua heap in MB.
        pub fn heap_mb(&self) -> i32 {
            unsafe { (self.gc)(self.l, 3, 0) / 1024 } // LUA_GCCOUNT
        }
        /// A slice of garbage collection (about a millisecond); true when a whole cycle has finished.
        pub fn gc_slice(&self) -> bool {
            unsafe { (self.gc)(self.l, 5, 1024) != 0 } // LUA_GCSTEP
        }
        /// Bridge.call(fn, json) with both passed as real Lua strings.
        pub fn call_bridge(&self, f: &str, args: &str) -> anyhow::Result<String> {
            unsafe {
                (self.getfield)(self.l, GLOBALSINDEX, b"Bridge\0".as_ptr() as *const c_char);
                (self.getfield)(self.l, -1, b"call\0".as_ptr() as *const c_char);
                (self.pushlstring)(self.l, f.as_ptr() as *const c_char, f.len());
                (self.pushlstring)(self.l, args.as_ptr() as *const c_char, args.len());
                let r = (self.pcall)(self.l, 2, 1, 0);
                let s = self.top_string();
                if r != 0 {
                    anyhow::bail!(s);
                }
                Ok(s)
            }
        }
    }
}

fn host_write(out: &mut impl Write, id: &str, json: &str) {
    let mut buf = Vec::with_capacity(json.len() + 32);
    buf.push(b'\n');
    buf.push(MARK);
    buf.extend_from_slice(id.as_bytes());
    buf.push(b'\t');
    buf.extend_from_slice(json.as_bytes());
    buf.push(b'\n');
    let _ = out.write_all(&buf);
    let _ = out.flush();
}

/// Entry point of the `--pob-host` child process.
pub fn host_main() -> ! {
    // PoB recursion can be deep; give the Lua thread a big stack.
    let h = std::thread::Builder::new().stack_size(256 << 20).spawn(host_loop).expect("thread");
    let code = match h.join() {
        Ok(Ok(())) => 0,
        Ok(Err(e)) => {
            eprintln!("pob host: {e:#}");
            1
        }
        Err(_) => 2,
    };
    std::process::exit(code)
}

/// Garbage that may pile up before it is worth tidying while nobody is waiting for the engine.
const IDLE_GARBAGE_MB: i32 = 24;

/// Clean up while the engine has nothing to do, so calculations don't stop for it and the memory goes back down.
/// Stops as soon as a request arrives and returns it.
fn idle_gc(lua: &lua::Lua, rx: &mpsc::Receiver<String>, clean: &mut i32) -> Option<String> {
    // twice: the first cycle may have been under way already and miss what was thrown away since
    for _ in 0..2 {
        while !lua.gc_slice() {
            if let Ok(l) = rx.try_recv() {
                return Some(l);
            }
        }
        *clean = lua.heap_mb();
    }
    None
}

fn host_loop() -> Result<()> {
    let t0 = Instant::now();
    let lua = lua::Lua::open(&paths::lua_dll()).context("loading lua51.dll")?;
    let rt = paths::fwd(&paths::runtime_dir());
    let lua_dir = paths::fwd(&paths::pob_dir().join("runtime").join("lua"));
    lua.run(BOOT_LUA, "boot.lua")?;
    lua.run(
        &format!(
            "package.path = \"{lua_dir}/?.lua;{lua_dir}/?/init.lua;\" .. package.path\npackage.cpath = \"{rt}/?.dll;\" .. package.cpath\narg = {{}}\ndofile(\"HeadlessWrapper.lua\")\nreturn \"ok\""
        ),
        "boot",
    )?;
    lua.run(ARMY_LUA, "army")?;
    lua.run(BRIDGE_LUA, "bridge")?;
    let mut out = std::io::stdout().lock();
    host_write(&mut out, "READY", &t0.elapsed().as_millis().to_string());
    let (tx, rx) = mpsc::channel::<String>();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    let mut clean = 0; // heap after the last cleanup
    let mut next = None;
    loop {
        let line = match next.take() {
            Some(l) => l,
            None if lua.heap_mb() > clean + IDLE_GARBAGE_MB => match rx.recv_timeout(Duration::from_millis(150)) {
                Ok(l) => l,
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    next = idle_gc(&lua, &rx, &mut clean);
                    continue;
                }
                Err(_) => break,
            },
            None => match rx.recv() {
                Ok(l) => l,
                Err(_) => break, // the app closed
            },
        };
        if line.trim().is_empty() {
            continue;
        }
        let msg: Value = match serde_json::from_str(&line) {
            Ok(v) => v,
            Err(_) => continue,
        };
        let id = msg["id"].as_u64().unwrap_or(0).to_string();
        let f = msg["fn"].as_str().unwrap_or("");
        let args = serde_json::to_string(&msg["args"]).unwrap_or_else(|_| "{}".into());
        let res = match lua.call_bridge(f, &args) {
            Ok(s) => s,
            Err(e) => serde_json::json!({ "ok": false, "error": e.to_string() }).to_string(),
        };
        host_write(&mut out, &id, &res);
    }
    Ok(())
}

// ───────────────────────── parent side ─────────────────────────

type Pending = Arc<Mutex<HashMap<u64, mpsc::Sender<Result<Value>>>>>;

struct Proc {
    child: Child,
    stdin: ChildStdin,
}

pub struct PobEngine {
    proc_: Mutex<Option<Proc>>,
    /// calls are serialised: PoB holds one build at a time
    call_lock: Mutex<()>,
    pending: Pending,
    seq: AtomicU64,
    /// which start of the engine is up; it holds a character only until it dies
    runs: AtomicU64,
    ready: Mutex<Option<mpsc::Receiver<Result<u64>>>>,
    pub boot_ms: Mutex<Option<u64>>,
    pub last_error: Arc<Mutex<Option<String>>>,
    timeout: Duration,
}

impl Default for PobEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl PobEngine {
    pub fn new() -> Self {
        PobEngine {
            proc_: Mutex::new(None),
            call_lock: Mutex::new(()),
            pending: Arc::new(Mutex::new(HashMap::new())),
            seq: AtomicU64::new(0),
            runs: AtomicU64::new(0),
            ready: Mutex::new(None),
            boot_ms: Mutex::new(None),
            last_error: Arc::new(Mutex::new(None)),
            timeout: Duration::from_secs(90),
        }
    }

    pub fn running(&self) -> bool {
        self.boot_ms.lock().unwrap().is_some() && self.proc_.lock().unwrap().is_some()
    }

    /// The engine that is up now: another number after a restart, None when it isn't running. What was loaded into one run
    /// is gone in the next.
    pub fn run_id(&self) -> Option<u64> {
        let mut p = self.proc_.lock().unwrap();
        let up = p.as_mut().map_or(false, |p| matches!(p.child.try_wait(), Ok(None)));
        up.then(|| self.runs.load(Ordering::SeqCst))
    }

    fn spawn(&self) -> Result<()> {
        let exe = std::env::current_exe()?;
        let mut cmd = Command::new(exe);
        cmd.arg("--pob-host").current_dir(paths::pob_src()).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // no window; and below normal priority: when the game needs the processor, it gets it first
            cmd.creation_flags(0x0800_0000 | 0x0000_4000);
        }
        let mut child = cmd.spawn().context("starting the Path of Building engine")?;
        let stdin = child.stdin.take().unwrap();
        let stdout = child.stdout.take().unwrap();
        let stderr = child.stderr.take().unwrap();
        let tail = Arc::new(Mutex::new(String::new()));
        {
            let tail = tail.clone();
            std::thread::spawn(move || {
                let mut r = BufReader::new(stderr);
                let mut buf = String::new();
                while r.read_line(&mut buf).unwrap_or(0) > 0 {
                    let mut t = tail.lock().unwrap();
                    t.push_str(&buf);
                    if t.len() > 4000 {
                        let cut = t.len() - 4000;
                        let cut = (cut..t.len()).find(|i| t.is_char_boundary(*i)).unwrap_or(0);
                        t.drain(..cut);
                    }
                    if std::env::var("DEBUG_POB").is_ok() {
                        eprint!("[pob] {buf}");
                    }
                    buf.clear();
                }
            });
        }
        let (ready_tx, ready_rx) = mpsc::channel();
        let pending = self.pending.clone();
        let last_error = self.last_error.clone();
        std::thread::spawn(move || {
            let mut r = BufReader::with_capacity(1 << 20, stdout);
            let mut ready_tx = Some(ready_tx);
            let mut buf = Vec::new();
            loop {
                buf.clear();
                // skip to the next marker; everything else is PoB console output
                match r.read_until(MARK, &mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {}
                }
                if buf.last() != Some(&MARK) {
                    break;
                }
                buf.clear();
                match r.read_until(b'\n', &mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {}
                }
                let line = String::from_utf8_lossy(&buf);
                let line = line.trim_end_matches(['\n', '\r']);
                let Some((id, json)) = line.split_once('\t') else { continue };
                if id == "READY" {
                    if let Some(tx) = ready_tx.take() {
                        let _ = tx.send(Ok(json.parse().unwrap_or(0)));
                    }
                    continue;
                }
                let Ok(id) = id.parse::<u64>() else { continue };
                let res = match serde_json::from_str::<Value>(json) {
                    Ok(v) if v["ok"].as_bool() == Some(true) => Ok(v.get("result").cloned().unwrap_or(Value::Null)),
                    Ok(v) => Err(anyhow!(v["error"].as_str().unwrap_or("Path of Building error").to_string())),
                    Err(e) => Err(anyhow!("bad reply from Path of Building: {e}")),
                };
                if let Some(tx) = pending.lock().unwrap().remove(&id) {
                    let _ = tx.send(res);
                }
            }
            // child exited
            let msg = {
                let t = tail.lock().unwrap();
                let last: Vec<&str> = t.lines().rev().take(6).collect();
                format!("PoB engine exited. {}", last.into_iter().rev().collect::<Vec<_>>().join(" "))
            };
            *last_error.lock().unwrap() = Some(msg.clone());
            if let Some(tx) = ready_tx.take() {
                let _ = tx.send(Err(anyhow!(msg.clone())));
            }
            for (_, tx) in pending.lock().unwrap().drain() {
                let _ = tx.send(Err(anyhow!(msg.clone())));
            }
        });
        self.runs.fetch_add(1, Ordering::SeqCst);
        *self.proc_.lock().unwrap() = Some(Proc { child, stdin });
        *self.ready.lock().unwrap() = Some(ready_rx);
        *self.boot_ms.lock().unwrap() = None;
        Ok(())
    }

    /// Start the engine in the background order of calls (used to warm it up at launch).
    pub fn start(&self) -> Result<()> {
        let _g = self.call_lock.lock().unwrap_or_else(|e| e.into_inner());
        self.ensure()
    }

    /// Start the engine (if not running) and wait until PoB has booted. Caller holds call_lock.
    fn ensure(&self) -> Result<()> {
        {
            let mut p = self.proc_.lock().unwrap();
            if let Some(pr) = p.as_mut() {
                if matches!(pr.child.try_wait(), Ok(Some(_))) {
                    *p = None;
                }
            }
            if p.is_none() {
                drop(p);
                if !paths::pob_installed() {
                    bail!("Path of Building isn't here yet. The app downloads it on its first start.");
                }
                self.spawn()?;
            }
        }
        let rx = self.ready.lock().unwrap().take();
        if let Some(rx) = rx {
            match rx.recv_timeout(Duration::from_secs(120)) {
                Ok(Ok(ms)) => *self.boot_ms.lock().unwrap() = Some(ms),
                Ok(Err(e)) => {
                    self.kill();
                    return Err(e);
                }
                Err(_) => {
                    self.kill();
                    bail!("Path of Building took too long to start.");
                }
            }
        }
        Ok(())
    }

    pub fn kill(&self) {
        if let Some(mut p) = self.proc_.lock().unwrap().take() {
            let _ = p.child.kill();
            let _ = p.child.wait();
        }
        *self.boot_ms.lock().unwrap() = None;
        *self.ready.lock().unwrap() = None;
    }

    /// Call a Bridge function and get its raw JSON result. POE2_TRACE=1 prints how long each call took.
    pub fn call_value(&self, f: &str, args: Value) -> Result<Value> {
        let t = Instant::now();
        let rec = std::env::var_os("POE2_RECORD").is_some().then(|| args.clone());
        let r = self.call_inner(f, args);
        if let (Some(a), Ok(v)) = (rec, &r) {
            crate::golden::record(f, &a, v);
        }
        if std::env::var_os("POE2_TRACE").is_some() {
            eprintln!("[pob] {f:<18} {:>8.1} ms", t.elapsed().as_secs_f64() * 1000.0);
        }
        r
    }

    fn call_inner(&self, f: &str, args: Value) -> Result<Value> {
        let _g = self.call_lock.lock().unwrap_or_else(|e| e.into_inner());
        self.ensure()?;
        let id = self.seq.fetch_add(1, Ordering::SeqCst) + 1;
        let (tx, rx) = mpsc::channel();
        self.pending.lock().unwrap().insert(id, tx);
        let line = serde_json::to_string(&serde_json::json!({ "id": id, "fn": f, "args": args }))? + "\n";
        {
            let mut p = self.proc_.lock().unwrap();
            let pr = p.as_mut().ok_or_else(|| anyhow!("Path of Building is not running"))?;
            if let Err(e) = pr.stdin.write_all(line.as_bytes()).and_then(|_| pr.stdin.flush()) {
                self.pending.lock().unwrap().remove(&id);
                drop(p);
                self.kill();
                bail!("Path of Building stopped: {e}");
            }
        }
        match rx.recv_timeout(self.timeout) {
            Ok(r) => r,
            Err(_) => {
                self.pending.lock().unwrap().remove(&id);
                self.kill();
                bail!("PoB call {f} timed out")
            }
        }
    }

    /// Call a Bridge function and decode the result.
    pub fn call<T: DeserializeOwned>(&self, f: &str, args: Value) -> Result<T> {
        let v = self.call_value(f, args)?;
        serde_json::from_value(v).with_context(|| format!("reading PoB {f} result"))
    }
}

impl Drop for PobEngine {
    fn drop(&mut self) {
        self.kill();
    }
}
