use std::collections::{HashMap, VecDeque};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, UNIX_EPOCH};

use anyhow::{Result, anyhow, bail};
use image::{RgbImage, codecs::jpeg::JpegEncoder};
use libmpv2::{Mpv, events::Event};
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC, DeleteObject,
    GetDIBits, GetObjectW, HBITMAP,
};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::Storage::EnhancedStorage::PKEY_Media_Duration;
use windows::Win32::UI::Shell::{
    IShellItem2, IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_THUMBNAILONLY,
};
use windows::core::HSTRING;

#[cfg(test)]
thread_local! {
    /// Headless mpv loads started by this thread; lets tests prove a cached answer skips the probe.
    static MPV_LOADS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

const MPV_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Clone, Debug, PartialEq)]
pub enum ThumbState {
    Pending,
    Ready(PathBuf),
    Failed,
}

#[derive(Default)]
struct Shared {
    queue: VecDeque<PathBuf>,
    /// `None` = no thumbnail possible.
    done: HashMap<PathBuf, Option<PathBuf>>,
    /// Filled together with `done`; `None` = unknown.
    durations: HashMap<PathBuf, Option<f64>>,
}

/// Background thumbnail generator: one worker thread, one file at a time.
pub struct Thumbs {
    shared: Arc<(Mutex<Shared>, Condvar)>,
    cache_dir: PathBuf,
}

impl Thumbs {
    pub fn new(cache_dir: PathBuf) -> Thumbs {
        let shared = Arc::new((Mutex::new(Shared::default()), Condvar::new()));
        let s = shared.clone();
        // ponytail: the worker lives as long as the process; each window is its own process.
        let dir = cache_dir.clone();
        std::thread::Builder::new().name("thumbs".into()).spawn(move || worker(s, dir)).expect("spawn thumbs");
        Thumbs { shared, cache_dir }
    }

    pub fn cache_dir(&self) -> &Path {
        &self.cache_dir
    }

    /// Drops what is known about a deleted file.
    pub fn forget(&self, path: &Path) {
        let mut s = self.shared.0.lock().unwrap();
        s.done.remove(path);
        s.durations.remove(path);
    }

    /// Replaces the pending queue, so the folder opened last is served first.
    pub fn request(&self, paths: Vec<PathBuf>) {
        let (lock, cv) = &*self.shared;
        lock.lock().unwrap().queue = paths.into();
        cv.notify_one();
    }

    /// Seconds; `None` while pending or unknown.
    pub fn duration(&self, path: &Path) -> Option<f64> {
        self.shared.0.lock().unwrap().durations.get(path).copied().flatten()
    }

    pub fn get(&self, path: &Path) -> ThumbState {
        match self.shared.0.lock().unwrap().done.get(path) {
            None => ThumbState::Pending,
            Some(Some(img)) => ThumbState::Ready(img.clone()),
            Some(None) => ThumbState::Failed,
        }
    }
}

/// `%LOCALAPPDATA%\reel\thumbs`.
pub fn default_cache_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA").map_or_else(std::env::temp_dir, PathBuf::from).join("reel").join("thumbs")
}

/// Changes whenever the file is replaced or modified, so stale thumbnails are never shown.
pub fn cache_key(path: &Path) -> io::Result<String> {
    let meta = std::fs::metadata(path)?;
    let mtime = meta.modified()?.duration_since(UNIX_EPOCH).unwrap_or_default();
    // ponytail: DefaultHasher may change between Rust releases; that only costs a cache rebuild.
    let mut h = DefaultHasher::new();
    path.hash(&mut h);
    meta.len().hash(&mut h);
    mtime.hash(&mut h);
    Ok(format!("{:016x}", h.finish()))
}

/// The thumbnail and duration files of `path` in the cache; read before the file goes, the key needs its metadata.
pub fn cache_files(cache_dir: &Path, path: &Path) -> Vec<PathBuf> {
    cache_key(path).map_or_else(|_| Vec::new(), |k| vec![cache_dir.join(format!("{k}.jpg")), cache_dir.join(format!("{k}.dur"))])
}

// Every window is its own reel process sharing the cache dir, so temp names carry the pid.
fn mpv_tmp_dir(cache_dir: &Path, pid: u32) -> PathBuf {
    cache_dir.join(format!("mpv-{pid}"))
}

fn part_path(out: &Path, pid: u32) -> PathBuf {
    out.with_extension(format!("{pid}.part"))
}

fn worker(shared: Arc<(Mutex<Shared>, Condvar)>, cache_dir: PathBuf) {
    // STA: shell thumbnail providers are apartment-threaded COM objects.
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let mut mpv = None;
    let (lock, cv) = &*shared;
    loop {
        let path = {
            let mut s = lock.lock().unwrap();
            loop {
                if let Some(p) = s.queue.pop_front() {
                    break p;
                }
                s = cv.wait(s).unwrap();
            }
        };
        let (thumb, dur) = generate(&path, &cache_dir, &mut mpv);
        let mut s = lock.lock().unwrap();
        s.durations.insert(path.clone(), dur);
        s.done.insert(path, thumb);
    }
}

fn generate(path: &Path, cache_dir: &Path, mpv: &mut Option<Mpv>) -> (Option<PathBuf>, Option<f64>) {
    let Ok(key) = cache_key(path) else { return (None, None) };
    let out = cache_dir.join(format!("{key}.jpg"));
    let dur_file = cache_dir.join(format!("{key}.dur"));
    let pid = std::process::id();
    // `Some(None)` = probed before and nothing found; unreadable or corrupt counts as not probed.
    let cached = std::fs::read_to_string(&dur_file).ok().and_then(|t| parse_dur(&t));
    let mut dur = cached.flatten();
    let mut thumb = out.exists().then(|| out.clone());
    let mut mpv_loaded = false;
    if thumb.is_none() && std::fs::create_dir_all(cache_dir).is_ok() {
        match shell_thumb(path).and_then(|img| write_jpeg(&img, &out, pid)) {
            Ok(()) => thumb = Some(out.clone()),
            Err(_) => {
                // The worker never ends on its own, so the temp dir is removed after each use instead.
                let tmp = mpv_tmp_dir(cache_dir, pid);
                mpv_loaded = true;
                if let Ok(d) = mpv_thumb(mpv, path, &tmp, &out) {
                    thumb = Some(out.clone());
                    dur = dur.or(d);
                }
                let _ = std::fs::remove_dir_all(&tmp);
            }
        }
    }
    if cached.is_none() {
        dur = dur.or_else(|| shell_duration(path));
    }
    if cached.is_none() && dur.is_none() && thumb.is_some() && !mpv_loaded && !crate::library::is_image(path) {
        // Only mpv can read this one and it has not seen the file yet; the frame it writes is thrown away.
        let tmp = mpv_tmp_dir(cache_dir, pid);
        let scratch = cache_dir.join(format!("{key}.{pid}.scratch"));
        dur = mpv_thumb(mpv, path, &tmp, &scratch).ok().flatten();
        let _ = std::fs::remove_file(&scratch);
        let _ = std::fs::remove_dir_all(&tmp);
    }
    let dur = dur.filter(|d| *d > 0.);
    // "-" remembers that no duration exists, so such files are not probed on every folder visit.
    // The key changes with the file, so a replaced file is probed again. Without a thumbnail the
    // file is retried anyway, so nothing is cached then.
    if cached.is_none() && (dur.is_some() || thumb.is_some()) {
        let tmp = cache_dir.join(format!("{key}.dur.{pid}.part"));
        let text = dur.map_or("-".to_owned(), |d| d.to_string());
        if std::fs::write(&tmp, text).is_err() || std::fs::rename(&tmp, &dur_file).is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
    }
    (thumb, dur)
}

/// `Some(Some(secs))`, `Some(None)` for the "-" marker, `None` for anything unparsable.
fn parse_dur(text: &str) -> Option<Option<f64>> {
    let t = text.trim();
    if t == "-" {
        return Some(None);
    }
    t.parse::<f64>().ok().filter(|d| *d > 0. && d.is_finite()).map(Some)
}

/// Written under a temp name so a crash never leaves a truncated cache file behind.
fn write_jpeg(img: &RgbImage, out: &Path, pid: u32) -> Result<()> {
    let tmp = part_path(out, pid);
    JpegEncoder::new_with_quality(std::fs::File::create(&tmp)?, 85).encode_image(img)?;
    std::fs::rename(&tmp, out)?;
    Ok(())
}

/// Container duration from the shell property system, in seconds.
fn shell_duration(path: &Path) -> Option<f64> {
    unsafe {
        let item: IShellItem2 = SHCreateItemFromParsingName(&HSTRING::from(path), None).ok()?;
        let units = item.GetUInt64(&PKEY_Media_Duration).ok()?;
        (units > 0).then(|| units as f64 / 1e7)
    }
}

/// Windows shell thumbnail (also used by Explorer and cached by Windows); fails when there is none.
fn shell_thumb(path: &Path) -> Result<RgbImage> {
    unsafe {
        let item: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(path), None)?;
        let bmp = item.GetImage(SIZE { cx: 320, cy: 180 }, SIIGBF_THUMBNAILONLY)?;
        let res = bitmap_to_rgb(bmp);
        let _ = DeleteObject(bmp.into());
        res
    }
}

unsafe fn bitmap_to_rgb(bmp: HBITMAP) -> Result<RgbImage> {
    let mut info = BITMAP::default();
    if unsafe { GetObjectW(bmp.into(), size_of::<BITMAP>() as i32, Some(&mut info as *mut _ as _)) } == 0 {
        bail!("GetObject failed");
    }
    let (w, h) = (info.bmWidth, info.bmHeight.abs());
    let mut bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h, // top-down rows
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bgra = vec![0u8; (w * h * 4) as usize];
    let dc = unsafe { CreateCompatibleDC(None) };
    let lines = unsafe { GetDIBits(dc, bmp, 0, h as u32, Some(bgra.as_mut_ptr() as _), &mut bmi, DIB_RGB_COLORS) };
    let _ = unsafe { DeleteDC(dc) };
    if lines != h {
        bail!("GetDIBits failed");
    }
    let rgb = bgra.as_chunks::<4>().0.iter().flat_map(|p| [p[2], p[1], p[0]]).collect();
    RgbImage::from_raw(w as u32, h as u32, rgb).ok_or_else(|| anyhow!("bad bitmap size"))
}

/// Fallback: a headless mpv (separate from the player) writes one frame into `tmp_dir`,
/// which is then moved to `out`. The instance is reused across files.
fn mpv_thumb(mpv: &mut Option<Mpv>, path: &Path, tmp_dir: &Path, out: &Path) -> Result<Option<f64>> {
    #[cfg(test)]
    MPV_LOADS.with(|c| c.set(c.get() + 1));
    let _ = std::fs::remove_dir_all(tmp_dir);
    std::fs::create_dir_all(tmp_dir)?;
    if mpv.is_none() {
        *mpv = Some(mpv_instance(tmp_dir)?);
    }
    let res = mpv_frame(mpv.as_ref().unwrap(), path, MPV_TIMEOUT);
    if res.is_err() {
        // A stuck or failed load may still deliver events later; a fresh instance avoids mixing them up.
        *mpv = None;
    }
    let dur = res?;
    let frame = std::fs::read_dir(tmp_dir)?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .next()
        .ok_or_else(|| anyhow!("mpv wrote no frame"))?;
    std::fs::rename(frame, out)?;
    Ok(dur)
}

fn mpv_instance(out_dir: &Path) -> Result<Mpv> {
    let dir = out_dir.to_str().ok_or_else(|| anyhow!("cache dir is not valid UTF-8"))?.to_owned();
    Mpv::with_initializer(|init| {
        init.set_option("vo", "image")?;
        init.set_option("vo-image-format", "jpg")?;
        init.set_option("vo-image-outdir", dir.as_str())?;
        init.set_option("frames", 1)?;
        init.set_option("start", "10%")?;
        init.set_option("aid", "no")?;
        init.set_option("sid", "no")?;
        init.set_option("hwdec", "no")?;
        init.set_option("vf", "scale=320:-2")?;
        Ok(())
    })
    .map_err(|e| anyhow!("init thumbnail mpv: {e}"))
}

/// Loads `path` and waits for its end; `Ok` only for a clean end within `timeout`.
/// Carries the duration read right after the load (it is gone once the file ends).
fn mpv_frame(mpv: &Mpv, path: &Path, timeout: Duration) -> Result<Option<f64>> {
    let p = path.to_str().ok_or_else(|| anyhow!("path is not valid UTF-8"))?;
    mpv.command("loadfile", &[p]).map_err(|e| anyhow!("loadfile: {e}"))?;
    let deadline = Instant::now() + timeout;
    let mut dur = None;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            bail!("timed out");
        }
        match mpv.wait_event(left.as_secs_f64()) {
            Some(Ok(Event::FileLoaded)) => dur = mpv.get_property::<f64>("duration").ok(),
            Some(Ok(Event::EndFile(_))) => return Ok(dur),
            Some(Err(e)) => bail!("mpv: {e}"),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clips() -> PathBuf {
        // Tiny checked-in clips (2 s, 160x90, with audio), a broken file and an umlaut name.
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("fixtures")
    }

    fn fresh_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("reel-thumbs-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// Every reel window is its own process sharing one cache dir, so temp files must not collide.
    #[test]
    fn temp_paths_differ_per_process() {
        let cache = Path::new(r"C:\cache");
        assert_ne!(mpv_tmp_dir(cache, 1), mpv_tmp_dir(cache, 2));
        assert!(mpv_tmp_dir(cache, 1).starts_with(cache));
        let out = cache.join("abc.jpg");
        assert_ne!(part_path(&out, 1), part_path(&out, 2));
        assert_ne!(part_path(&out, 1), out);
    }

    #[test]
    fn cache_key_follows_content_and_mtime() {
        let d = fresh_dir("key");
        let f = d.join("a.mp4");
        std::fs::write(&f, b"one").unwrap();
        let k1 = cache_key(&f).unwrap();
        assert_eq!(k1, cache_key(&f).unwrap());
        assert!(!k1.is_empty());
        std::fs::write(&f, b"longer").unwrap();
        let k2 = cache_key(&f).unwrap();
        assert_ne!(k1, k2);
        // Same size, only the mtime moves.
        let t = std::fs::metadata(&f).unwrap().modified().unwrap() + Duration::from_secs(60);
        std::fs::File::options().write(true).open(&f).unwrap().set_modified(t).unwrap();
        assert_ne!(k2, cache_key(&f).unwrap());
        assert!(cache_key(&d.join("missing.mp4")).is_err());
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn thumbs_end_to_end() {
        let cache = fresh_dir("e2e");
        let clips = clips();
        let ok = [clips.join("Ü clip.mp4"), clips.join("b second.mkv")];
        let broken = clips.join("c broken.mp4");
        let missing = clips.join("missing.mp4");
        let thumbs = Thumbs::new(cache.clone());
        let mut all = ok.to_vec();
        all.extend([broken.clone(), missing.clone()]);
        thumbs.request(all.clone());
        let deadline = Instant::now() + Duration::from_secs(20);
        while all.iter().any(|p| matches!(thumbs.get(p), ThumbState::Pending)) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(100));
        }
        for p in &ok {
            match thumbs.get(p) {
                ThumbState::Ready(img) => {
                    assert!(img.starts_with(&cache), "{img:?}");
                    assert!(std::fs::metadata(&img).unwrap().len() > 0);
                }
                s => panic!("no thumbnail for {p:?}: {s:?}"),
            }
        }
        assert_eq!(thumbs.get(&broken), ThumbState::Failed);
        assert_eq!(thumbs.get(&missing), ThumbState::Failed);
        std::fs::remove_dir_all(&cache).unwrap();
    }

    #[test]
    fn durations_of_fixtures() {
        let cache = fresh_dir("dur");
        let clips = clips();
        let ok = [clips.join("Ü clip.mp4"), clips.join("b second.mkv")];
        let broken = clips.join("c broken.mp4");
        let thumbs = Thumbs::new(cache.clone());
        let mut all = ok.to_vec();
        all.push(broken.clone());
        thumbs.request(all.clone());
        let deadline = Instant::now() + Duration::from_secs(20);
        while all.iter().any(|p| matches!(thumbs.get(p), ThumbState::Pending)) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(100));
        }
        for p in &ok {
            let d = thumbs.duration(p).unwrap_or_else(|| panic!("no duration for {p:?}"));
            assert!((d - 2.).abs() <= 0.5, "{p:?}: {d}");
            // Cached as text next to the thumbnail.
            let f = cache.join(format!("{}.dur", cache_key(p).unwrap()));
            assert!((std::fs::read_to_string(f).unwrap().parse::<f64>().unwrap() - d).abs() < 1e-9);
        }
        assert_eq!(thumbs.duration(&broken), None);
        // A missing .dur must not regenerate the thumbnail, and the value is rebuilt.
        let p = &ok[0];
        let key = cache_key(p).unwrap();
        let jpg = cache.join(format!("{key}.jpg"));
        let before = std::fs::metadata(&jpg).unwrap().modified().unwrap();
        std::fs::remove_file(cache.join(format!("{key}.dur"))).unwrap();
        let (t, d) = generate(p, &cache, &mut None);
        assert_eq!(t, Some(jpg.clone()));
        assert!((d.unwrap() - 2.).abs() <= 0.5);
        assert_eq!(std::fs::metadata(&jpg).unwrap().modified().unwrap(), before);
        assert!(cache.join(format!("{key}.dur")).exists());
        std::fs::remove_dir_all(&cache).unwrap();
    }

    #[test]
    fn unknown_duration_is_cached_and_not_probed_again() {
        let d = fresh_dir("nodur");
        let cache = d.join("cache");
        let f = d.join("x.mp4");
        std::fs::copy(clips().join("c broken.mp4"), &f).unwrap();
        std::fs::create_dir_all(&cache).unwrap();
        let key = cache_key(&f).unwrap();
        std::fs::write(cache.join(format!("{key}.jpg")), b"jpg").unwrap();
        let loads = || MPV_LOADS.with(|c| c.get());
        let mut mpv = None;
        assert_eq!(generate(&f, &cache, &mut mpv).1, None);
        let first = loads();
        assert_eq!(first, 1);
        assert_eq!(std::fs::read_to_string(cache.join(format!("{key}.dur"))).unwrap(), "-");
        assert_eq!(generate(&f, &cache, &mut mpv).1, None);
        assert_eq!(loads(), first, "second visit probed mpv again");
        // A changed file gets a new key, so it is probed again.
        std::fs::write(&f, b"different content").unwrap();
        let key2 = cache_key(&f).unwrap();
        std::fs::write(cache.join(format!("{key2}.jpg")), b"jpg").unwrap();
        generate(&f, &cache, &mut mpv);
        assert_eq!(loads(), first + 1);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn corrupt_dur_file_is_rewritten() {
        let cache = fresh_dir("corrupt");
        let p = clips().join("Ü clip.mp4");
        let key = cache_key(&p).unwrap();
        let dur_file = cache.join(format!("{key}.dur"));
        std::fs::write(&dur_file, "garbage").unwrap();
        let (_, d) = generate(&p, &cache, &mut None);
        assert!((d.unwrap() - 2.).abs() <= 0.5);
        let t = std::fs::read_to_string(&dur_file).unwrap();
        assert!((t.parse::<f64>().unwrap() - 2.).abs() <= 0.5, "{t}");
        std::fs::remove_dir_all(&cache).unwrap();
    }

    #[test]
    fn mpv_reports_duration() {
        let d = fresh_dir("mpvdur");
        let dur = mpv_thumb(&mut None, &clips().join("Ü clip.mp4"), &d.join("tmp"), &d.join("a.jpg")).unwrap();
        assert!((dur.unwrap() - 2.).abs() <= 0.5, "{dur:?}");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn shell_thumb_reads_mp4_and_rejects_broken() {
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let img = shell_thumb(&clips().join("Ü clip.mp4")).unwrap();
        assert!(img.width() <= 320 && img.height() <= 180 && img.width() > 0, "{}x{}", img.width(), img.height());
        assert!(shell_thumb(&clips().join("c broken.mp4")).is_err());
    }

    /// The shell usually handles the test clips, so the mpv fallback gets its own test.
    #[test]
    fn mpv_fallback_writes_frame_and_fails_on_broken() {
        let d = fresh_dir("mpv");
        let mut mpv = None;
        let out = d.join("a.jpg");
        mpv_thumb(&mut mpv, &clips().join("Ü clip.mp4"), &d.join("tmp"), &out).unwrap();
        // 320 px wide proves the scale filter ran on a real frame.
        assert_eq!(image::open(&out).unwrap().width(), 320);
        assert!(mpv_thumb(&mut mpv, &clips().join("c broken.mp4"), &d.join("tmp"), &d.join("b.jpg")).is_err());
        // The instance is replaced after a failure and keeps working.
        mpv_thumb(&mut mpv, &clips().join("b second.mkv"), &d.join("tmp"), &d.join("c.jpg")).unwrap();
        std::fs::remove_dir_all(&d).unwrap();
    }
}
