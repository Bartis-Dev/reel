//! Runs ffmpeg for "Save cuts" in the background and moves files to the recycle bin.

use std::io::{BufRead, BufReader, Read};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread::JoinHandle;

use anyhow::{Context as _, Result, ensure};
use windows::Win32::UI::Shell::{
    FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FOF_WANTNUKEWARNING, SHFILEOPSTRUCTW, SHFileOperationW,
};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectExtendedLimitInformation, SetInformationJobObject,
};
use windows::core::PCWSTR;

use crate::cuts::part_path;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// One ffmpeg run writing `part_path(target)`. Dropping an unfinished job kills ffmpeg and deletes the part file.
pub struct CutJob {
    child: Child,
    part: PathBuf,
    total: f64,
    done_us: Arc<AtomicU64>,
    stderr: Option<JoinHandle<Vec<u8>>>,
    /// ffmpeg succeeded and the part file now belongs to the caller.
    handed_over: bool,
    /// Kill-on-close job holding ffmpeg: if reel dies without running Drop, Windows ends ffmpeg with it.
    _job: Job,
}

/// Encoded microseconds from a `-progress` line. `out_time_ms` is in microseconds too, despite the name.
fn progress_us(line: &str) -> Option<u64> {
    line.strip_prefix("out_time_us=").or_else(|| line.strip_prefix("out_time_ms="))?.trim().parse().ok()
}

impl CutJob {
    /// `args` from `cuts::ffmpeg_args` for `target`; `total` is the kept length in seconds.
    pub fn start(ffmpeg: &Path, args: &[String], target: &Path, total: f64) -> Result<CutJob> {
        ensure!(ffmpeg.is_file(), "Cutting needs ffmpeg.exe, which is missing: {}", ffmpeg.display());
        let mut child = Command::new(ffmpeg)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .with_context(|| format!("cannot start {}", ffmpeg.display()))?;
        let done_us = Arc::new(AtomicU64::new(0));
        let (out, mut err) = (child.stdout.take().context("ffmpeg stdout")?, child.stderr.take().context("ffmpeg stderr")?);
        let d = done_us.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                if let Some(us) = progress_us(&line) {
                    d.store(us, Ordering::Relaxed);
                }
            }
        });
        // Drained all the time: a full pipe would stall ffmpeg.
        let stderr = std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = err.read_to_end(&mut buf);
            buf
        });
        let job = Job::holding(&child);
        Ok(CutJob { child, part: part_path(target), total, done_us, stderr: Some(stderr), handed_over: false, _job: job })
    }

    /// 0 to 1.
    pub fn progress(&self) -> f32 {
        let secs = self.done_us.load(Ordering::Relaxed) as f64 / 1e6;
        if self.total > 0. { (secs / self.total).clamp(0., 1.) as f32 } else { 0. }
    }

    /// `None` while ffmpeg runs. Then the finished part file, or ffmpeg's error (the part file is deleted).
    pub fn poll(&mut self) -> Option<Result<PathBuf, String>> {
        let status = match self.child.try_wait() {
            Ok(None) => return None,
            Ok(Some(s)) => s,
            Err(e) => return Some(Err(format!("ffmpeg cannot be watched: {e}"))),
        };
        if status.success() {
            self.handed_over = true;
            return Some(Ok(self.part.clone()));
        }
        let _ = std::fs::remove_file(&self.part);
        let text = self.stderr.take().and_then(|h| h.join().ok()).unwrap_or_default();
        let text = String::from_utf8_lossy(&text);
        let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
        Some(Err(if lines.is_empty() {
            format!("ffmpeg failed ({status})")
        } else {
            lines[lines.len().saturating_sub(3)..].join(" / ")
        }))
    }
}

/// Job object that kills its processes when the last handle closes (when reel exits, however it exits).
struct Job(HANDLE);

impl Job {
    /// Best effort: without a job the cancel path still works, only a hard kill of reel leaves ffmpeg running.
    fn holding(child: &Child) -> Job {
        // SAFETY: plain Win32 calls on handles owned here; the process handle is borrowed from `child`.
        unsafe {
            let Ok(job) = CreateJobObjectW(None, PCWSTR::null()) else { return Job(HANDLE::default()) };
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let set = SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                (&raw const info).cast(),
                std::mem::size_of_val(&info) as u32,
            );
            if set.is_err() || AssignProcessToJobObject(job, HANDLE(child.as_raw_handle())).is_err() {
                let _ = CloseHandle(job);
                return Job(HANDLE::default());
            }
            Job(job)
        }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: the handle was created in `holding` and is closed once.
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

impl Drop for CutJob {
    fn drop(&mut self) {
        if !self.handed_over {
            let _ = self.child.kill();
            let _ = self.child.wait();
            let _ = std::fs::remove_file(&self.part);
        }
    }
}

/// Whether a delete on this path's drive goes to a recycle bin: local fixed or removable drives only
/// (network shares, UNC paths and everything unknown delete permanently).
pub fn has_recycle_bin(path: &Path) -> bool {
    use std::path::Component;
    use windows::Win32::Storage::FileSystem::GetDriveTypeW;
    use windows::core::HSTRING;
    let Some(Component::Prefix(p)) = path.components().next() else { return false };
    let (std::path::Prefix::Disk(letter) | std::path::Prefix::VerbatimDisk(letter)) = p.kind() else { return false };
    let root = format!("{}:\\", letter as char);
    // SAFETY: plain query with a valid wide string.
    let kind = unsafe { GetDriveTypeW(&HSTRING::from(root)) };
    drive_kind_has_bin(kind)
}

/// Only DRIVE_FIXED (3) has a recycle bin; removable drives (DRIVE_REMOVABLE, 2) delete permanently.
fn drive_kind_has_bin(kind: u32) -> bool {
    kind == 3
}

/// Moves a file to the recycle bin without any shell dialog.
pub fn recycle(path: &Path) -> Result<()> {
    ensure!(path.is_absolute(), "not an absolute path: {}", path.display());
    // pFrom is a list of paths, ended by an empty one.
    let from: Vec<u16> = path.as_os_str().encode_wide().chain([0, 0]).collect();
    let mut op = SHFILEOPSTRUCTW {
        wFunc: FO_DELETE,
        pFrom: PCWSTR(from.as_ptr()),
        fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI | FOF_WANTNUKEWARNING).0 as u16,
        ..Default::default()
    };
    // SAFETY: `from` is double-null-terminated and outlives the call.
    let code = unsafe { SHFileOperationW(&mut op) };
    // No path in the text: callers name the file, and a long path would push the reason out of the notice line.
    ensure!(code == 0 && !op.fAnyOperationsAborted.as_bool(), "cannot move it to the recycle bin (code {code:#x}; is it open in another program?)");
    Ok(())
}

/// `recycle`, retried briefly: mpv (or the thumbnail worker) closes the file shortly after letting go.
pub fn recycle_when_free(path: &Path) -> std::result::Result<(), String> {
    let mut tries = 10;
    loop {
        match recycle(path) {
            Err(_) if tries > 1 => {
                tries -= 1;
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            res => return res.map_err(|e| format!("{e:#}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_lines() {
        assert_eq!(progress_us("out_time_us=11772517"), Some(11_772_517));
        assert_eq!(progress_us("out_time_ms=25000000"), Some(25_000_000));
        assert_eq!(progress_us("out_time_us=N/A"), None);
        assert_eq!(progress_us("out_time=00:00:25.000000"), None);
        assert_eq!(progress_us("frame=750"), None);
    }

    /// Real ffmpeg on a generated clip; skipped when the dev tree has no `vendor/ffmpeg/ffmpeg.exe`.
    #[test]
    fn job_runs_and_cancels() {
        let ffmpeg = Path::new(env!("CARGO_MANIFEST_DIR")).join("vendor/ffmpeg/ffmpeg.exe");
        if !ffmpeg.is_file() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("reel-cutjob-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("Ü src.mp4");
        let made = Command::new(&ffmpeg)
            .args(["-y", "-loglevel", "error", "-f", "lavfi", "-i", "testsrc=duration=4:size=320x240:rate=25"])
            .args(["-f", "lavfi", "-i", "sine=duration=4", "-shortest"])
            .arg(&src)
            .status()
            .unwrap();
        assert!(made.success());
        let target = dir.join("Ü src_cut.mp4");
        let keep = [(0.0, 1.0), (2.0, 4.0)];
        let args = crate::cuts::ffmpeg_args(&src, &target, &keep, true);
        let mut job = CutJob::start(&ffmpeg, &args, &target, 3.0).unwrap();
        let part = loop {
            if let Some(r) = job.poll() {
                break r.unwrap();
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        };
        assert_eq!(job.progress(), 1.0);
        drop(job);
        assert!(part.is_file(), "a finished part file stays for the caller");

        let mut job = CutJob::start(&ffmpeg, &args, &target, 3.0).unwrap();
        assert!(job.poll().is_none());
        drop(job);
        assert!(!part.exists(), "cancel deletes the part file");

        let bad = crate::cuts::ffmpeg_args(&dir.join("missing.mp4"), &target, &keep, true);
        let mut job = CutJob::start(&ffmpeg, &bad, &target, 3.0).unwrap();
        let err = loop {
            if let Some(r) = job.poll() {
                break r.unwrap_err();
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        };
        assert!(err.contains("missing.mp4"), "{err}");
        assert!(CutJob::start(&dir.join("no-ffmpeg.exe"), &args, &target, 3.0).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn recycle_bin_drives() {
        // DRIVE_UNKNOWN, NO_ROOT_DIR, REMOVABLE, FIXED, REMOTE, CDROM, RAMDISK
        let bins: Vec<bool> = (0..=6).map(drive_kind_has_bin).collect();
        assert_eq!(bins, [false, false, false, true, false, false, false]);
        assert!(has_recycle_bin(Path::new(r"C:\v\a.mp4")));
        assert!(!has_recycle_bin(Path::new(r"\\nas\share\a.mp4")));
        assert!(!has_recycle_bin(Path::new("relative.mp4")));
    }

    /// Puts a file into the real recycle bin, so only on request: `cargo test -- --ignored recycle`.
    #[test]
    #[ignore]
    fn recycle_temp_file() {
        let dir = std::env::temp_dir().join(format!("reel-recycle-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("Ü recycle me.txt");
        std::fs::write(&f, b"x").unwrap();
        recycle(&f).unwrap();
        assert!(!f.exists());
        assert!(recycle(&dir.join("missing.txt")).is_err());
        assert!(recycle(Path::new("relative.txt")).is_err());
        let _ = std::fs::remove_dir(&dir);
    }
}
