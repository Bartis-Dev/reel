//! Locates libmpv and ffmpeg. With feature `bundle` both are embedded in reel.exe and extracted once to
//! `%LOCALAPPDATA%\reel\runtime\<content hash>\`; otherwise they sit next to the exe (dev builds).

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use windows::Win32::System::LibraryLoader::LoadLibraryW;
use windows::core::HSTRING;

#[cfg(feature = "bundle")]
static MPV: &[u8] = include_bytes!(env!("REEL_MPV_DLL"));
#[cfg(feature = "bundle")]
static FFMPEG: &[u8] = include_bytes!(env!("REEL_FFMPEG"));

pub struct Runtime {
    pub ffmpeg: PathBuf,
}

/// Must run before any mpv call: libmpv is delay-loaded and resolves to the module loaded here.
pub fn prepare() -> Result<Runtime> {
    let dir = runtime_dir()?;
    let dll = dir.join("libmpv-2.dll");
    // SAFETY: plain DLL load by full path; libmpv has no DllMain side effects we depend on.
    if let Err(e) = unsafe { LoadLibraryW(&HSTRING::from(dll.as_path())) } {
        // libmpv imports vulkan-1.dll, which comes with GPU drivers, not with Windows; the loader error
        // would only say "module not found" for a DLL that is right there.
        // SAFETY: as above.
        anyhow::ensure!(
            unsafe { LoadLibraryW(windows::core::w!("vulkan-1.dll")) }.is_ok(),
            "reel needs a graphics driver with Vulkan support (vulkan-1.dll missing)"
        );
        return Err(e).with_context(|| format!("cannot load {}", dll.display()));
    }
    // Not checked here: dev builds may lack ffmpeg.exe, which only cutting needs.
    Ok(Runtime { ffmpeg: dir.join("ffmpeg.exe") })
}

#[cfg(not(feature = "bundle"))]
fn runtime_dir() -> Result<PathBuf> {
    let exe = std::env::current_exe().context("cannot locate reel.exe")?;
    Ok(exe.parent().context("reel.exe has no folder")?.to_path_buf())
}

#[cfg(feature = "bundle")]
fn runtime_dir() -> Result<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA").context("LOCALAPPDATA is not set")?;
    // Named by build.rs: hashing the blobs here would page all ~230 MB in on every start.
    let dir = PathBuf::from(base).join("reel").join("runtime").join(env!("REEL_RUNTIME_DIR"));
    std::fs::create_dir_all(&dir).with_context(|| format!("cannot create {}", dir.display()))?;
    extract(&dir.join("libmpv-2.dll"), MPV)?;
    extract(&dir.join("ffmpeg.exe"), FFMPEG)?;
    // Leftovers of a process killed mid-write. Only after both files are complete: a concurrent writer whose
    // temp file vanishes then fails its rename, sees the complete file and carries on.
    for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
        if e.file_name().to_string_lossy().contains(".part-") {
            let _ = std::fs::remove_file(e.path());
        }
    }
    Ok(dir)
}

/// Writes to a per-process temp name and renames into place, so several reel processes starting at once
/// never see a half-written file; whoever renames last wins, or fails because the winner's DLL is loaded.
#[cfg_attr(not(feature = "bundle"), allow(dead_code))]
fn extract(path: &Path, bytes: &[u8]) -> Result<()> {
    let complete = || std::fs::metadata(path).is_ok_and(|m| m.len() == bytes.len() as u64);
    if complete() {
        return Ok(());
    }
    let tmp = path.with_extension(format!("part-{}", std::process::id()));
    if let Err(e) = std::fs::write(&tmp, bytes).and_then(|()| std::fs::rename(&tmp, path)) {
        let _ = std::fs::remove_file(&tmp);
        if !complete() {
            return Err(e).with_context(|| format!("cannot create {}", path.display()));
        }
    }
    Ok(())
}

include!("runtime_name.rs");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dir_name_is_stable_hex_and_content_dependent() {
        let a = runtime_dir_name(b"mpv bytes", b"ffmpeg bytes");
        // Pinned: a changed algorithm would silently re-extract ~230 MB per user.
        assert_eq!(a, "68ae63b6f0a608f8");
        assert_eq!(a.len(), 16);
        assert!(a.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
        assert_eq!(a, runtime_dir_name(b"mpv bytes", b"ffmpeg bytes"));
        assert_ne!(a, runtime_dir_name(b"mpv bytes", b"ffmpeg byteS"));
        assert_ne!(a, runtime_dir_name(b"mpv byte", b"sffmpeg bytes"));
        assert_ne!(a, runtime_dir_name(b"ffmpeg bytes", b"mpv bytes"));
    }
}
