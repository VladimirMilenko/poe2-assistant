//! Windows integration: start with Windows (in the tray), a Start-menu entry, showing / hiding the main window,
//! and noticing when Path of Exile 2 is running.
use anyhow::{bail, Result};
use std::path::PathBuf;

const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_NAME: &str = "PoE2 Assistant";

fn hidden(cmd: &mut std::process::Command) -> &mut std::process::Command {
    use std::os::windows::process::CommandExt;
    cmd.creation_flags(0x08000000) // CREATE_NO_WINDOW
}

static AUTOSTART: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(2); // 2 = not read yet

/// Is the app set to start with Windows? (read once, then cached)
pub fn autostart_enabled() -> bool {
    use std::sync::atomic::Ordering;
    match AUTOSTART.load(Ordering::Relaxed) {
        2 => {
            let on = hidden(std::process::Command::new("reg").args(["query", RUN_KEY, "/v", RUN_NAME])).output().map(|o| o.status.success()).unwrap_or(false);
            AUTOSTART.store(on as u8, Ordering::Relaxed);
            on
        }
        v => v == 1,
    }
}
/// Start with Windows, hidden in the tray (the overlay appears when the game starts).
pub fn set_autostart(on: bool) -> Result<()> {
    let ok = if on {
        let exe = std::env::current_exe()?;
        let val = format!("\"{}\" --tray", exe.display());
        hidden(std::process::Command::new("reg").args(["add", RUN_KEY, "/v", RUN_NAME, "/t", "REG_SZ", "/d", &val, "/f"])).status()?.success()
    } else {
        hidden(std::process::Command::new("reg").args(["delete", RUN_KEY, "/v", RUN_NAME, "/f"])).status()?.success()
    };
    if !ok {
        bail!("couldn't change the Windows startup setting");
    }
    AUTOSTART.store(on as u8, std::sync::atomic::Ordering::Relaxed);
    Ok(())
}

fn start_menu_link() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var("APPDATA").ok()?).join(r"Microsoft\Windows\Start Menu\Programs\PoE2 Assistant.lnk"))
}
pub fn start_menu_exists() -> bool {
    start_menu_link().map_or(false, |p| p.exists())
}
/// Add (or refresh) the Start-menu shortcut to this exe.
pub fn add_start_menu() -> Result<()> {
    let link = start_menu_link().ok_or_else(|| anyhow::anyhow!("no Start menu folder"))?;
    let exe = std::env::current_exe()?;
    let dir = exe.parent().unwrap().to_path_buf();
    let ps = format!(
        "$s=(New-Object -ComObject WScript.Shell).CreateShortcut('{}'); $s.TargetPath='{}'; $s.WorkingDirectory='{}'; $s.Description='Path of Exile 2 levelling assistant'; $s.Save()",
        link.display().to_string().replace('\'', "''"),
        exe.display().to_string().replace('\'', "''"),
        dir.display().to_string().replace('\'', "''")
    );
    if !hidden(std::process::Command::new("powershell").args(["-NoProfile", "-Command", &ps])).status()?.success() {
        bail!("couldn't create the Start-menu shortcut");
    }
    Ok(())
}
pub fn remove_start_menu() {
    if let Some(p) = start_menu_link() {
        let _ = std::fs::remove_file(p);
    }
}

/// Show (and bring forward) or hide a top-level window.
pub fn show_window(hwnd: isize, show: bool) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SetForegroundWindow, ShowWindow, SW_HIDE, SW_RESTORE};
    unsafe {
        ShowWindow(hwnd as _, if show { SW_RESTORE } else { SW_HIDE });
        if show {
            SetForegroundWindow(hwnd as _);
        }
    }
}

/// Short system chime (the "information" sound), for an upgrade found in game.
pub fn chime() {
    use windows_sys::Win32::{System::Diagnostics::Debug::MessageBeep, UI::WindowsAndMessaging::MB_ICONASTERISK};
    unsafe {
        MessageBeep(MB_ICONASTERISK);
    }
}

/// Is Path of Exile 2 running? (any PathOfExile*.exe)
/// Counts up with everything that is copied. None: not known here.
pub fn clipboard_no() -> Option<u32> {
    #[cfg(windows)]
    {
        let n = unsafe { windows_sys::Win32::System::DataExchange::GetClipboardSequenceNumber() };
        return (n != 0).then_some(n);
    }
    #[cfg(not(windows))]
    None
}
/// This thread gives way to others: to the game before anything else.
pub fn give_way() {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
    }
}
/// Processor time this process has used, in milliseconds: (all of it, in the system's code).
#[cfg(all(windows, feature = "shots"))]
pub fn cpu_ms() -> (f64, f64) {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
    let mut t = [FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 }; 4];
    let [a, b, k, u] = &mut t;
    unsafe { GetProcessTimes(GetCurrentProcess(), a, b, k, u) };
    let ms = |f: &FILETIME| ((f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64) as f64 / 10_000.0;
    (ms(k) + ms(u), ms(k))
}
pub fn game_running() -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS};
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return false;
        }
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut found = false;
        if Process32FirstW(snap, &mut e) != 0 {
            loop {
                let len = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
                let name = String::from_utf16_lossy(&e.szExeFile[..len]).to_lowercase();
                if name.starts_with("pathofexile") && name.ends_with(".exe") {
                    found = true;
                    break;
                }
                if Process32NextW(snap, &mut e) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snap);
        found
    }
}
