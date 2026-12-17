//! Updates from this repo's GitHub releases. The same file lives in tube and reel.
//!
//! The newest version comes from the redirect of `<repo>/releases/latest` (no API, no rate
//! limit); downloads use the curl.exe that ships with Windows 10 1803 and later. An installed
//! copy (Inno Setup's unins000.exe next to the exe) runs the new setup, a portable exe replaces
//! itself and starts again.

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use windows::Win32::UI::WindowsAndMessaging::{
    IDYES, MB_ICONINFORMATION, MB_SETFOREGROUND, MB_TOPMOST, MB_YESNO, MessageBoxW,
};
use windows::core::HSTRING;

pub const APP: &str = env!("CARGO_PKG_NAME");
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");
const REPO: &str = env!("CARGO_PKG_REPOSITORY");
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const DAY: u64 = 24 * 60 * 60;

fn curl(args: &[&str]) -> Result<String, String> {
    let windir = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let out = Command::new(format!(r"{windir}\System32\curl.exe"))
        .args(["-sS", "--connect-timeout", "10"])
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("Cannot run curl.exe: {e}"))?;
    if !out.status.success() {
        return Err(format!("Update check failed: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The version in the `location: .../releases/tag/v1.2.3` header.
fn tag_from_headers(head: &str) -> Option<String> {
    head.lines().find_map(|l| {
        let (k, v) = l.split_once(':')?;
        if !k.trim().eq_ignore_ascii_case("location") {
            return None;
        }
        Some(v.trim().rsplit_once("/tag/v")?.1.to_string())
    })
}

fn newer(latest: &str, current: &str) -> bool {
    let parse = |v: &str| v.split('.').map(|p| p.parse::<u64>().unwrap_or(0)).collect::<Vec<_>>();
    parse(latest) > parse(current)
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// A newer released version, if there is one. Without `force` it asks GitHub at most once a day
/// (the time of the last check is kept in `<data>\update-check`).
pub fn check(data: &Path, force: bool) -> Result<Option<String>, String> {
    let stamp = data.join("update-check");
    let last = std::fs::read_to_string(&stamp).ok().and_then(|s| s.trim().parse::<u64>().ok()).unwrap_or(0);
    if !force && now().saturating_sub(last) < DAY {
        return Ok(None);
    }
    let latest = tag_from_headers(&curl(&["-I", &format!("{REPO}/releases/latest")])?).ok_or("No release found")?;
    let _ = std::fs::write(&stamp, now().to_string());
    Ok(newer(&latest, CURRENT).then_some(latest))
}

pub fn ask(text: &str) -> bool {
    let text = HSTRING::from(text);
    let title = HSTRING::from(APP);
    unsafe { MessageBoxW(None, &text, &title, MB_YESNO | MB_ICONINFORMATION | MB_SETFOREGROUND | MB_TOPMOST) == IDYES }
}

pub fn tell(text: &str) {
    let text = HSTRING::from(text);
    let title = HSTRING::from(APP);
    unsafe { MessageBoxW(None, &text, &title, MB_ICONINFORMATION | MB_SETFOREGROUND | MB_TOPMOST) };
}

fn installed(exe: &Path) -> bool {
    exe.with_file_name("unins000.exe").exists()
}

/// A downloaded update, ready to replace the running copy.
pub struct Staged {
    exe: PathBuf,
    file: PathBuf,
    setup: bool,
}

pub fn download(version: &str) -> Result<Staged, String> {
    let exe = std::env::current_exe().map_err(|e| format!("Cannot find {APP}.exe: {e}"))?;
    let setup = installed(&exe);
    let asset = format!("{APP}-{}-{version}.exe", if setup { "setup" } else { "portable" });
    let file = if setup { std::env::temp_dir().join(&asset) } else { exe.with_extension("exe.new") };
    let url = format!("{REPO}/releases/download/v{version}/{asset}");
    curl(&["-fL", "--retry", "2", "-o", &file.to_string_lossy(), &url]).inspect_err(|_| {
        let _ = std::fs::remove_file(&file);
    })?;
    Ok(Staged { exe, file, setup })
}

impl Staged {
    /// Starts the new version; the caller must quit right after.
    pub fn launch(self) -> Result<(), String> {
        if self.setup {
            // The setup closes what is left of the app and starts it again (/UPDATE=1, see installer.iss).
            Command::new(&self.file)
                .args(["/SILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/CLOSEAPPLICATIONS", "/UPDATE=1"])
                .spawn()
                .map_err(|e| format!("Cannot start the setup: {e}"))?;
            return Ok(());
        }
        // A running exe can be renamed, not overwritten.
        let old = self.exe.with_extension("exe.old");
        let _ = std::fs::remove_file(&old);
        std::fs::rename(&self.exe, &old).map_err(|e| format!("Cannot replace {}: {e}", self.exe.display()))?;
        if let Err(e) = std::fs::rename(&self.file, &self.exe) {
            let _ = std::fs::rename(&old, &self.exe);
            return Err(format!("Cannot replace {}: {e}", self.exe.display()));
        }
        Command::new(&self.exe)
            .env("UPDATE_WAIT_PID", std::process::id().to_string())
            .spawn()
            .map_err(|e| format!("Cannot restart {APP}: {e}"))?;
        Ok(())
    }
}

/// At start: waits (up to 10 s) for the copy that just updated itself to exit, and removes its
/// renamed exe.
pub fn after_update() {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};
    if let Some(pid) = std::env::var("UPDATE_WAIT_PID").ok().and_then(|p| p.parse::<u32>().ok()) {
        unsafe {
            if let Ok(h) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
                WaitForSingleObject(h, 10_000);
                let _ = CloseHandle(h);
            }
        }
        // Child processes (WebView2, mpv) inherit the environment; they must not wait again.
        unsafe { std::env::remove_var("UPDATE_WAIT_PID") };
    }
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::fs::remove_file(exe.with_extension("exe.old"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_tag_from_the_redirect() {
        let head = "HTTP/1.1 302 Found\r\nLocation: https://github.com/Bartis-Dev/tube/releases/tag/v0.10.2\r\n\r\n";
        assert_eq!(tag_from_headers(head).as_deref(), Some("0.10.2"));
        assert_eq!(tag_from_headers("HTTP/1.1 404 Not Found\r\n"), None);
    }

    #[test]
    fn compares_versions_numerically() {
        assert!(newer("0.10.0", "0.9.9"));
        assert!(newer("1.0.0", "0.4.0"));
        assert!(!newer("0.4.0", "0.4.0"));
        assert!(!newer("0.3.9", "0.4.0"));
    }
}
