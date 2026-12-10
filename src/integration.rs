//! Per-user (HKCU) shell registration: open-with and Default apps entry.

use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, WIN32_ERROR};
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegDeleteKeyW, RegDeleteTreeW, RegGetValueW,
    RegSetKeyValueW,
};
use windows::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};
use windows::core::{HSTRING, Result};

use crate::library::{IMAGE_EXTS, MEDIA_EXTS};

/// HKCU root used by the app; tests pass a sandbox instead.
pub const CLASSES: &str = "Software\\Classes";
const PROGID: &str = "reel.media";
const FOLDER_MENU: [&str; 2] = ["Directory\\shell\\reel", "Directory\\Background\\shell\\reel"];

/// Keys outside `Classes` (app capabilities, RegisteredApplications) live under the root's parent.
fn parent(root: &str) -> &str {
    root.rsplit_once('\\').map_or("", |(p, _)| p)
}

fn capabilities(root: &str) -> String {
    format!("{}\\reel\\Capabilities", parent(root))
}

fn open_command(exe: &Path, arg: &str) -> String {
    format!("\"{}\" \"{arg}\"", exe.display())
}

fn set(key: &str, name: &str, value: &str) -> Result<()> {
    let data: Vec<u16> = value.encode_utf16().chain([0]).collect();
    unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(key),
            &HSTRING::from(name),
            REG_SZ.0,
            Some(data.as_ptr().cast()),
            (data.len() * 2) as u32,
        )
    }
    .ok()
}

/// A missing key or value counts as already removed.
fn gone(err: WIN32_ERROR) -> Result<()> {
    if err == ERROR_FILE_NOT_FOUND { Ok(()) } else { err.ok() }
}

fn notify_shell() {
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
}

pub fn register(exe: &Path, root: &str) -> Result<()> {
    let icon = format!("\"{}\",0", exe.display());
    let open = open_command(exe, "%1");
    let caps = capabilities(root);
    set(&format!("{root}\\{PROGID}"), "", "Video (reel)")?;
    set(&format!("{root}\\{PROGID}\\DefaultIcon"), "", &icon)?;
    set(&format!("{root}\\{PROGID}\\shell\\open\\command"), "", &open)?;
    // Windows only lists an Applications entry under "Open with" when it knows how to start it.
    set(&format!("{root}\\Applications\\reel.exe\\shell\\open\\command"), "", &open)?;
    // Older versions added "Open in reel" to the folder context menu; the owner did not want it.
    for key in FOLDER_MENU {
        gone(unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(format!("{root}\\{key}"))) })?;
    }
    set(&caps, "ApplicationName", "reel")?;
    set(&caps, "ApplicationDescription", "Local video player")?;
    for ext in MEDIA_EXTS.iter().chain(IMAGE_EXTS) {
        set(&format!("{root}\\.{ext}\\OpenWithProgids"), PROGID, "")?;
        set(&format!("{root}\\Applications\\reel.exe\\SupportedTypes"), &format!(".{ext}"), "")?;
        set(&format!("{caps}\\FileAssociations"), &format!(".{ext}"), PROGID)?;
    }
    set(&format!("{}\\RegisteredApplications", parent(root)), "reel", &caps)?;
    notify_shell();
    Ok(())
}

/// Deletes exactly what `register` wrote; `.<ext>` keys stay, only our value goes.
pub fn unregister(root: &str) -> Result<()> {
    let tree = |key: String| gone(unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(key)) });
    let value =
        |key: String, name: &str| gone(unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(key), &HSTRING::from(name)) });
    let parent = parent(root);
    value(format!("{parent}\\RegisteredApplications"), "reel")?;
    for ext in MEDIA_EXTS.iter().chain(IMAGE_EXTS) {
        value(format!("{root}\\.{ext}\\OpenWithProgids"), PROGID)?;
    }
    for key in [PROGID, "Applications\\reel.exe", FOLDER_MENU[0], FOLDER_MENU[1]] {
        tree(format!("{root}\\{key}"))?;
    }
    tree(capabilities(root))?;
    // Removes `<parent>\reel` only if it has no other subkeys (RegDeleteKeyW refuses those).
    unsafe {
        let _ = RegDeleteKeyW(HKEY_CURRENT_USER, &HSTRING::from(format!("{parent}\\reel")));
    }
    notify_shell();
    Ok(())
}

/// The ProgID's open command as stored, if reel is registered.
fn registered_command(root: &str) -> Option<String> {
    let mut buf = [0u16; 2048];
    let mut len = (buf.len() * 2) as u32;
    let key = HSTRING::from(format!("{root}\\{PROGID}\\shell\\open\\command"));
    let err = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, &key, &HSTRING::new(), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr().cast()), Some(&mut len))
    };
    if err.is_err() {
        return None;
    }
    let chars = (len as usize / 2).saturating_sub(1);
    Some(String::from_utf16_lossy(&buf[..chars]))
}

/// True when the ProgID's open command points at this exe.
pub fn is_registered(exe: &Path, root: &str) -> bool {
    registered_command(root).is_some_and(|c| c.eq_ignore_ascii_case(&open_command(exe, "%1")))
}

/// The exe the registration currently starts (the quoted first part of the open command).
fn registered_exe(root: &str) -> Option<PathBuf> {
    let cmd = registered_command(root)?;
    let rest = cmd.strip_prefix('"')?;
    Some(PathBuf::from(&rest[..rest.find('"')?]))
}

/// When reel is registered for another exe that is gone or not newer than `exe`, points the
/// registration at `exe`, so a fresh build takes over "Open with" while an old copy started
/// by hand never steals it back. Returns whether it re-registered.
pub fn adopt(exe: &Path, root: &str) -> Result<bool> {
    let Some(old) = registered_exe(root) else { return Ok(false) };
    if old.to_string_lossy().eq_ignore_ascii_case(&exe.to_string_lossy()) {
        return Ok(false);
    }
    let modified = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    let take = match (modified(&old), modified(exe)) {
        (None, _) => true,
        (Some(old), Some(new)) => new >= old,
        (Some(_), None) => false,
    };
    if take {
        register(exe, root)?;
    }
    Ok(take)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RegDeleteTreeW};
    use windows::core::HSTRING;

    /// Throwaway HKCU subtree, deleted on drop so a failing test leaves nothing behind.
    struct Sandbox(String);

    impl Sandbox {
        fn new(name: &str) -> Sandbox {
            let s = Sandbox(format!("Software\\reel-test-{name}-{}", std::process::id()));
            s.delete();
            s
        }
        fn classes(&self) -> String {
            format!("{}\\Classes", self.0)
        }
        fn delete(&self) {
            unsafe {
                let _ = RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(self.0.as_str()));
            }
        }
        /// `reg query /s` dump with the sandbox prefix cut off, lowercased.
        fn dump(&self) -> String {
            let key = format!("HKCU\\{}", self.0);
            let out = std::process::Command::new("reg").args(["query", &key, "/s"]).output().unwrap();
            let prefix = format!("HKEY_CURRENT_USER\\{}", self.0).to_lowercase();
            String::from_utf8_lossy(&out.stdout).to_lowercase().replace("\r\n", "\n").replace(&prefix, "")
        }
    }

    impl Drop for Sandbox {
        fn drop(&mut self) {
            self.delete();
        }
    }

    #[test]
    fn register_quotes_exe_path_with_spaces() {
        let sb = Sandbox::new("register");
        let exe = PathBuf::from(r"C:\Program Files\reel dir\reel.exe");
        assert!(!is_registered(&exe, &sb.classes()));
        register(&exe, &sb.classes()).unwrap();
        assert!(is_registered(&exe, &sb.classes()));
        assert!(!is_registered(Path::new(r"C:\other\reel.exe"), &sb.classes()));

        let dump = sb.dump();
        let cmd = r#""c:\program files\reel dir\reel.exe" "%1""#;
        // reg.exe localizes the default value's name ("(Default)", "(Standard)"), so match around it.
        let has = |key: &str, value: &str| dump.contains(&format!("{key}\n    {value}"));
        assert!(has("\\classes\\reel.media\\shell\\open\\command", "("), "{dump}");
        assert!(dump.contains(&format!(")    reg_sz    {cmd}\n")), "{dump}");
        assert!(!dump.contains("\\directory\\"), "no folder context menu: {dump}");
        assert!(has("\\classes\\.mkv\\openwithprogids", "reel.media    reg_sz"), "{dump}");
        assert!(has("\\classes\\applications\\reel.exe\\supportedtypes", ".mp4"), "{dump}");
        assert!(has("\\reel\\capabilities\\fileassociations", ".mp4    reg_sz    reel.media"), "{dump}");
        let caps = format!("{}\\reel\\capabilities", sb.0).to_lowercase();
        assert!(has("\\registeredapplications", &format!("reel    reg_sz    {caps}")), "{dump}");
    }

    #[test]
    fn register_removes_the_folder_menu_of_older_versions() {
        let sb = Sandbox::new("oldmenu");
        let root = sb.classes();
        for key in ["Directory\\shell\\reel\\command", "Directory\\Background\\shell\\reel\\command"] {
            set(&format!("{root}\\{key}"), "", "old").unwrap();
        }
        register(Path::new(r"C:\reel\reel.exe"), &root).unwrap();
        let dump = sb.dump();
        assert!(!dump.contains("\\shell\\reel"), "{dump}");
    }

    #[test]
    fn unregister_keeps_foreign_values() {
        let sb = Sandbox::new("foreign");
        let root = sb.classes();
        set(&format!("{root}\\.mp4"), "", "other.video").unwrap();
        set(&format!("{root}\\.mp4\\OpenWithProgids"), "other.app", "").unwrap();
        set(&format!("{}\\RegisteredApplications", sb.0), "Other", "Software\\Other\\Capabilities").unwrap();
        register(Path::new(r"C:\reel\reel.exe"), &root).unwrap();
        unregister(&root).unwrap();
        let dump = sb.dump();
        assert!(dump.contains("\\classes\\.mp4\n    ("), "{dump}");
        assert!(dump.contains(")    reg_sz    other.video\n"), "{dump}");
        assert!(dump.contains("\\classes\\.mp4\\openwithprogids\n    other.app    reg_sz"), "{dump}");
        assert!(dump.contains("\\registeredapplications\n    other    reg_sz    software\\other\\capabilities"), "{dump}");
        assert!(!dump.contains("reel"), "{dump}");
    }

    #[test]
    fn unregister_removes_everything_written() {
        let sb = Sandbox::new("unregister");
        let exe = PathBuf::from(r"C:\Program Files\reel dir\reel.exe");
        register(&exe, &sb.classes()).unwrap();
        unregister(&sb.classes()).unwrap();
        assert!(!is_registered(&exe, &sb.classes()));
        let dump = sb.dump();
        // The emptied `.<ext>\OpenWithProgids` keys stay, which also proves the dump is not empty.
        assert!(dump.contains("\\classes\\.mp4\\openwithprogids"), "{dump}");
        assert!(!dump.contains("reel"), "{dump}");
        // Second run on a clean tree is a no-op, not an error.
        unregister(&sb.classes()).unwrap();
    }

    #[test]
    fn adopt_moves_registration_only_to_a_newer_exe() {
        let sb = Sandbox::new("adopt");
        let root = sb.classes();
        let dir = std::env::temp_dir().join(format!("reel-adopt-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (old, new) = (dir.join("old.exe"), dir.join("new.exe"));
        std::fs::write(&old, b"old").unwrap();
        std::fs::write(&new, b"new").unwrap();
        let t0 = std::time::SystemTime::now() - std::time::Duration::from_secs(60);
        std::fs::File::options().write(true).open(&old).unwrap().set_modified(t0).unwrap();

        // Not registered: nothing happens.
        assert!(!adopt(&new, &root).unwrap());
        assert!(!is_registered(&new, &root));
        // Registered for an older exe: the newer one takes over.
        register(&old, &root).unwrap();
        assert!(adopt(&new, &root).unwrap());
        assert!(is_registered(&new, &root));
        // The older exe started later does not take it back.
        assert!(!adopt(&old, &root).unwrap());
        assert!(is_registered(&new, &root));
        // A registered exe that no longer exists is replaced.
        std::fs::remove_file(&new).unwrap();
        assert!(adopt(&old, &root).unwrap());
        assert!(is_registered(&old, &root));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
