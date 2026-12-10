use std::io;
use std::path::{Path, PathBuf};

pub struct Listing {
    pub dirs: Vec<PathBuf>,
    pub files: Vec<PathBuf>,
}

pub const MEDIA_EXTS: &[&str] = &["mp4", "mkv", "webm", "mov", "avi", "m4v", "wmv", "flv", "ts", "gif"];

/// Still images; gif stays a video (it is mostly animated).
pub const IMAGE_EXTS: &[&str] = &["jpg", "jpeg", "png", "webp", "bmp"];

fn has_ext(path: &Path, exts: &[&str]) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| exts.contains(&e.to_ascii_lowercase().as_str()))
}

pub fn is_video(path: &Path) -> bool {
    has_ext(path, MEDIA_EXTS)
}

pub fn is_image(path: &Path) -> bool {
    has_ext(path, IMAGE_EXTS)
}

pub fn is_media(path: &Path) -> bool {
    is_video(path) || is_image(path)
}

/// Which files the grid lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Videos,
    Images,
    Both,
}

impl Kind {
    pub fn accepts(self, path: &Path) -> bool {
        match self {
            Kind::Videos => is_video(path),
            Kind::Images => is_image(path),
            Kind::Both => is_media(path),
        }
    }

    /// Opening a file shows its own kind; a folder keeps `current`.
    pub fn for_open(path: &Path, current: Kind) -> Kind {
        if is_image(path) {
            Kind::Images
        } else if is_video(path) {
            Kind::Videos
        } else {
            current
        }
    }
}

/// Folder that V moves files into, next to them.
pub const TRASH_DIR: &str = ".delete";

/// Moves `path` into `.delete` in its folder (created on demand) without replacing anything
/// there: a taken name gets " (2)", " (3)", ... before the extension. Returns the new path.
pub fn move_to_trash_dir(path: &Path) -> io::Result<PathBuf> {
    let dir = path.parent().ok_or_else(|| io::Error::other("file has no folder"))?.join(TRASH_DIR);
    std::fs::create_dir_all(&dir)?;
    let name = path.file_name().ok_or_else(|| io::Error::other("file has no name"))?;
    let (stem, ext) = (path.file_stem().unwrap_or(name).to_string_lossy(), path.extension().map(|e| e.to_string_lossy()));
    for n in 1.. {
        let target = match (n, &ext) {
            (1, _) => dir.join(name),
            (_, Some(e)) => dir.join(format!("{stem} ({n}).{e}")),
            (_, None) => dir.join(format!("{stem} ({n})")),
        };
        // rename_file never overwrites, so a race with another window fails instead of replacing.
        match rename_file(path, &target) {
            Err(e) if target.exists() && e.kind() != io::ErrorKind::NotFound => continue,
            res => return res.map(|()| target),
        }
    }
    unreachable!()
}

/// What opening a path shows.
pub enum Opened {
    /// The folder to show, its listing, the file to play in it (for a media file) and the kind listed.
    Folder { dir: PathBuf, listing: io::Result<Listing>, play: Option<PathBuf>, kind: Kind },
    /// Nothing switches; the message says why.
    Rejected(String),
}

/// Makes a CLI/drop path absolute so `parent()` of a bare file name is a real folder.
pub fn absolute(path: &Path) -> PathBuf {
    // Explorer's `"%V"` for a drive root is `"C:\"`, which argv parsing turns into `C:"`.
    // `"` cannot occur in a Windows path, so a trailing one is always that artifact.
    let repaired = path.to_str().and_then(|s| s.strip_suffix('"')).map(|s| {
        let root = s.len() == 2 && s.ends_with(':');
        PathBuf::from(if root { format!("{s}\\") } else { s.to_string() })
    });
    let path = repaired.as_deref().unwrap_or(path);
    std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf())
}

/// Resolves a CLI/drop/click path. Blocks on the disk (a dead network drive can take the
/// whole SMB timeout), so it must run off the UI thread.
/// `current` is the kind listed now: a folder keeps it, a file switches to its own kind.
pub fn open(path: &Path, current: Kind) -> Opened {
    let path = absolute(path);
    match std::fs::metadata(&path) {
        Err(e) => Opened::Rejected(format!("Cannot open {}: {e}", path.display())),
        Ok(m) if m.is_dir() => Opened::Folder { listing: list_dir(&path, current), dir: path, play: None, kind: current },
        Ok(m) if m.is_file() && is_media(&path) => {
            let dir = path.parent().map_or_else(|| path.clone(), Path::to_path_buf);
            let kind = Kind::for_open(&path, current);
            Opened::Folder { listing: list_dir(&dir, kind), dir, play: Some(path), kind }
        }
        Ok(_) => Opened::Rejected(format!("Not a folder or supported video or image: {}", path.display())),
    }
}

pub fn list_dir(dir: &Path, kind: Kind) -> io::Result<Listing> {
    let mut dirs = Vec::new();
    let mut files = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            dirs.push(path);
        } else if kind.accepts(&path) {
            files.push(path);
        }
    }
    sort_by_name(&mut dirs);
    sort_by_name(&mut files);
    Ok(Listing { dirs, files })
}

pub fn sort_by_name(paths: &mut [PathBuf]) {
    paths.sort_by_key(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase()));
}

/// Target path for renaming `old` (in `dir`) to `new_name`, or a short reason why not.
/// Touches the disk (collision check), so it runs off the UI thread.
pub fn validate_new_name(dir: &Path, old: &Path, new_name: &str) -> Result<PathBuf, String> {
    if new_name.trim().is_empty() {
        return Err("The name cannot be empty".into());
    }
    if new_name.chars().any(|c| c.is_control() || r#"\/:*?"<>|"#.contains(c)) {
        return Err(r#"A name cannot contain \ / : * ? " < > |"#.into());
    }
    if new_name.ends_with(['.', ' ']) {
        return Err("A name cannot end with a dot or a space".into());
    }
    // Windows maps these to devices regardless of the extension ("con.mp4" is CON).
    let device = new_name.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
    let numbered = |p: &str| device.strip_prefix(p).is_some_and(|n| n.len() == 1 && matches!(n.as_bytes()[0], b'1'..=b'9'));
    if ["CON", "PRN", "AUX", "NUL"].contains(&device.as_str()) || numbered("COM") || numbered("LPT") {
        return Err(format!("{device} is a reserved name on Windows"));
    }
    let target = dir.join(new_name);
    // A case-only change finds the file itself, which the canonical paths tell apart from another file.
    let same_file = |a: &Path, b: &Path| matches!((std::fs::canonicalize(a), std::fs::canonicalize(b)), (Ok(x), Ok(y)) if x == y);
    if target.symlink_metadata().is_ok() && !same_file(&target, old) {
        return Err(format!("{new_name} already exists"));
    }
    Ok(target)
}

/// Renames without ever replacing an existing file (`fs::rename` would overwrite). A file mpv
/// was just told to stop may still be open for a moment, so a sharing violation is retried briefly.
pub fn rename_file(old: &Path, new: &Path) -> io::Result<()> {
    use windows::Win32::Storage::FileSystem::{MOVE_FILE_FLAGS, MoveFileExW};
    use windows::core::HSTRING;
    const SHARING_VIOLATION: i32 = 32;
    let mut tries = 10;
    loop {
        let res = unsafe { MoveFileExW(&HSTRING::from(old), &HSTRING::from(new), MOVE_FILE_FLAGS(0)) }
            .map_err(|e| io::Error::from_raw_os_error(e.code().0 & 0xffff));
        match res {
            Err(e) if e.raw_os_error() == Some(SHARING_VIOLATION) && tries > 0 => {
                tries -= 1;
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            res => return res,
        }
    }
}

/// Next/previous index without wrap-around; `None` only for an empty list.
pub fn step_index(len: usize, current: Option<usize>, delta: isize) -> Option<usize> {
    if len == 0 {
        return None;
    }
    let Some(cur) = current else { return Some(0) };
    Some(cur.saturating_add_signed(delta).min(len - 1))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    Left,
    Right,
    Up,
    Down,
}

/// Keyboard selection in a grid of `cols` columns. Left/Right follow reading order (row ends
/// continue in the next/previous row), Up/Down keep the column and never wrap; Down into a
/// shorter last row lands on its last item. `None` only for an empty grid.
pub fn grid_step(len: usize, cols: usize, current: Option<usize>, dir: Dir) -> Option<usize> {
    if len == 0 {
        return None;
    }
    let Some(cur) = current else { return Some(0) };
    let (cur, cols, last) = (cur.min(len - 1), cols.max(1), len - 1);
    Some(match dir {
        Dir::Right => (cur + 1).min(last),
        Dir::Left => cur.saturating_sub(1),
        Dir::Up => cur.checked_sub(cols).unwrap_or(cur),
        Dir::Down if cur / cols == last / cols => cur,
        Dir::Down => (cur + cols).min(last),
    })
}

/// Vertical scroll offset (0 or negative) that shows an item, given unscrolled `top..bottom`,
/// inside the viewport `view_top..view_bottom` with `pad` space left, moving as little as possible.
pub fn reveal_offset(offset: f32, view_top: f32, view_bottom: f32, top: f32, bottom: f32, pad: f32) -> f32 {
    if top + offset < view_top + pad {
        view_top + pad - top
    } else if bottom + offset > view_bottom - pad {
        view_bottom - pad - bottom
    } else {
        offset
    }
}

/// Grid children in front of the media tiles: `tiles` folder tiles, padded to a full row.
pub fn padded_lead(tiles: usize, cols: usize) -> usize {
    tiles.next_multiple_of(cols.max(1))
}

/// How many cells of at least `min_cell_px` fit into `width_px`; always at least one.
pub fn grid_columns(width_px: f32, min_cell_px: f32) -> usize {
    ((width_px / min_cell_px) as usize).max(1)
}

/// `m:ss`, or `h:mm:ss` from one hour on; fractions are cut off.
pub fn format_duration(secs: f64) -> String {
    let t = secs.max(0.) as u64;
    match (t / 3600, t / 60 % 60, t % 60) {
        (0, m, s) => format!("{m}:{s:02}"),
        (h, m, s) => format!("{h}:{m:02}:{s:02}"),
    }
}

/// Hover preview stops: 5 %, 15 %, ..., 95 % of `duration`. Empty below 10 s (and for an
/// unknown/NaN duration), where the preview just plays from the start.
pub fn storyboard_points(duration: f64) -> Vec<f64> {
    if duration.is_nan() || duration < 10. {
        return Vec::new();
    }
    (0..10).map(|i| duration * (0.05 + 0.1 * i as f64)).collect()
}

pub const SPEEDS: [f64; 7] = [0.25, 0.5, 0.75, 1., 1.25, 1.5, 2.];

/// Speed slider position (0..1, evenly spaced by index) to the nearest `SPEEDS` step.
pub fn snap_speed(x: f32) -> f64 {
    SPEEDS[(x.clamp(0., 1.) * (SPEEDS.len() - 1) as f32).round() as usize]
}

/// The step after the nearest one, wrapping from the fastest to the slowest (the collapsed speed control).
pub fn next_speed(speed: f64) -> f64 {
    let i = (speed_pos(speed) * (SPEEDS.len() - 1) as f32).round() as usize;
    SPEEDS[(i + 1) % SPEEDS.len()]
}

/// Slider position (0..1) of a speed; the closest step if it is not exactly one.
pub fn speed_pos(speed: f64) -> f32 {
    let i = SPEEDS.iter().enumerate().min_by(|a, b| (a.1 - speed).abs().total_cmp(&(b.1 - speed).abs())).map_or(0, |(i, _)| i);
    i as f32 / (SPEEDS.len() - 1) as f32
}

/// Seek distance at the playback speed: `base` seconds of what is seen, not of the file.
pub fn seek_step(base: f64, speed: f64) -> f64 {
    if speed > 0. { base * speed } else { base }
}

/// Scroll distance (px, 16 px per line) that makes one zoom step: one wheel notch at the
/// Windows default of 3 lines.
pub const ZOOM_NOTCH_PX: f32 = 48.;

/// Ctrl+wheel zoom: adds `dy` to `acc` and returns the whole steps it makes; the rest carries
/// over, so a touchpad's many small deltas zoom as fast as the same distance on a wheel.
pub fn zoom_steps(acc: &mut f32, dy: f32) -> i64 {
    // Turning the wheel around starts over instead of first undoing the collected rest.
    if *acc * dy < 0. {
        *acc = 0.;
    }
    *acc += dy;
    let steps = (*acc / ZOOM_NOTCH_PX).trunc();
    *acc -= steps * ZOOM_NOTCH_PX;
    steps as i64
}

/// Video zoom and pan as mpv takes them: `zoom` is log2 scale, `pan_*` are fractions of the
/// scaled video size.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct View {
    pub zoom: f64,
    pub pan_x: f64,
    pub pan_y: f64,
}

/// Zoom (log2) per wheel notch, and the most the video can be zoomed.
pub const ZOOM_STEP: f64 = 0.25;
pub const ZOOM_MAX: f64 = 4.;

/// `video` scaled to fit `area`, aspect kept.
pub fn fit(video: (f64, f64), area: (f64, f64)) -> (f64, f64) {
    // The limiting axis takes the area's size as is, so it is exact.
    if area.0 * video.1 <= area.1 * video.0 {
        (area.0, video.1 * area.0 / video.0)
    } else {
        (video.0 * area.1 / video.1, area.1)
    }
}

/// False when a zero size would turn the view into NaN.
fn has_size(area: (f64, f64), video: (f64, f64)) -> bool {
    area.0 > 0. && area.1 > 0. && video.0 > 0. && video.1 > 0.
}

/// Size of the video as shown at `zoom`.
fn scaled(zoom: f64, area: (f64, f64), video: (f64, f64)) -> (f64, f64) {
    let (w, h) = fit(video, area);
    let k = 2f64.powf(zoom);
    (w * k, h * k)
}

/// Zooms by `steps` notches keeping the video point under `cursor` (relative to the area's
/// top-left) in place.
pub fn zoom_at(v: View, cursor: (f64, f64), area: (f64, f64), video: (f64, f64), steps: f64) -> View {
    if !has_size(area, video) {
        return v;
    }
    let zoom = (v.zoom + steps * ZOOM_STEP).clamp(0., ZOOM_MAX);
    if zoom == 0. {
        return View::default();
    }
    let (s, n) = (scaled(v.zoom, area, video), scaled(zoom, area, video));
    let (cx, cy) = (cursor.0 - area.0 / 2., cursor.1 - area.1 / 2.);
    let (ux, uy) = ((cx - v.pan_x * s.0) / s.0, (cy - v.pan_y * s.1) / s.1);
    // Clamped so a cursor over the black bars cannot push the video out of reach.
    View { zoom, pan_x: (cx / n.0 - ux).clamp(-0.5, 0.5), pan_y: (cy / n.1 - uy).clamp(-0.5, 0.5) }
}

/// Moves the video by `delta` px; only a zoomed video can be moved.
pub fn pan_by(v: View, delta: (f64, f64), area: (f64, f64), video: (f64, f64)) -> View {
    if v.zoom <= 0. || !has_size(area, video) {
        return v;
    }
    let s = scaled(v.zoom, area, video);
    View { pan_x: (v.pan_x + delta.0 / s.0).clamp(-0.5, 0.5), pan_y: (v.pan_y + delta.1 / s.1).clamp(-0.5, 0.5), ..v }
}

pub fn index_of(files: &[PathBuf], path: Option<&Path>) -> Option<usize> {
    let path = path?;
    files.iter().position(|f| f == path)
}

/// Root paths of all mounted drives (C:\, D:\, ...).
pub fn drives() -> Vec<PathBuf> {
    let mask = unsafe { windows::Win32::Storage::FileSystem::GetLogicalDrives() };
    (0..26u8)
        .filter(|i| mask & (1 << i) != 0)
        .map(|i| PathBuf::from(format!("{}:\\", (b'A' + i) as char)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lead_pads_to_full_rows() {
        assert_eq!(padded_lead(0, 4), 0);
        assert_eq!(padded_lead(1, 4), 4);
        assert_eq!(padded_lead(4, 4), 4);
        assert_eq!(padded_lead(5, 4), 8);
        assert_eq!(padded_lead(5, 0), 5);
    }
    use std::fs;

    fn names(paths: &[PathBuf]) -> Vec<String> {
        paths.iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect()
    }

    fn fresh_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("reel-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn zoom_steps_accumulate_small_deltas() {
        let mut acc = 0.;
        // One wheel notch (3 lines of 16 px) is one step, either way.
        assert_eq!(zoom_steps(&mut acc, 48.), 1);
        assert_eq!(zoom_steps(&mut acc, -48.), -1);
        // A touchpad's small deltas add up; the rest carries over.
        assert_eq!(zoom_steps(&mut acc, 20.), 0);
        assert_eq!(zoom_steps(&mut acc, 20.), 0);
        assert_eq!(zoom_steps(&mut acc, 20.), 1);
        assert_eq!(zoom_steps(&mut acc, 40.), 1);
        // Turning around drops what was collected the other way.
        assert_eq!(zoom_steps(&mut acc, -10.), 0);
        assert_eq!(zoom_steps(&mut acc, -38.), -1);
        // Two notches in one event (fast wheel).
        assert_eq!(zoom_steps(&mut acc, 96.), 2);
        assert_eq!(zoom_steps(&mut acc, 0.), 0);
    }

    #[test]
    fn storyboard_points_spread_evenly() {
        let p = storyboard_points(100.);
        assert_eq!(p.len(), 10);
        for (i, t) in p.iter().enumerate() {
            assert!((t - (5. + 10. * i as f64)).abs() < 1e-9, "{t}");
        }
        assert_eq!(storyboard_points(10.).len(), 10);
        assert!(storyboard_points(9.99).is_empty());
        assert!(storyboard_points(0.).is_empty());
        assert!(storyboard_points(f64::NAN).is_empty());
    }

    #[test]
    fn format_duration_shapes() {
        assert_eq!(format_duration(59.4), "0:59");
        assert_eq!(format_duration(600.), "10:00");
        assert_eq!(format_duration(3725.), "1:02:05");
        assert_eq!(format_duration(3599.6), "59:59");
        assert_eq!(format_duration(3600.), "1:00:00");
        assert_eq!(format_duration(0.), "0:00");
        assert_eq!(format_duration(-3.), "0:00");
    }

    #[test]
    fn media_ext_case_insensitive() {
        assert!(is_media(Path::new("a.MKV")));
        assert!(is_media(Path::new("clip.gif")));
        assert!(!is_media(Path::new("a.txt")));
        assert!(!is_media(Path::new("mkv")));
    }

    #[test]
    fn open_resolves_folder_media_and_rejects_the_rest() {
        let d = fresh_dir("open");
        fs::create_dir(d.join("sub")).unwrap();
        for f in ["Ü clip.MP4", "notes.txt"] {
            fs::write(d.join(f), b"x").unwrap();
        }
        match open(&d, Kind::Both) {
            Opened::Folder { dir, listing, play, .. } => {
                assert_eq!(dir, d);
                assert_eq!(names(&listing.unwrap().dirs), ["sub"]);
                assert_eq!(play, None);
            }
            Opened::Rejected(m) => panic!("{m}"),
        }
        match open(&d.join("Ü clip.MP4"), Kind::Both) {
            Opened::Folder { dir, listing, play, .. } => {
                assert_eq!(dir, d);
                assert_eq!(names(&listing.unwrap().files), ["Ü clip.MP4"]);
                assert_eq!(play, Some(d.join("Ü clip.MP4")));
            }
            Opened::Rejected(m) => panic!("{m}"),
        }
        assert!(matches!(open(&d.join("notes.txt"), Kind::Both), Opened::Rejected(m) if m.contains("Not a folder")));
        assert!(matches!(open(&d.join("missing"), Kind::Both), Opened::Rejected(m) if m.contains("Cannot open")));
        fs::remove_dir_all(&d).unwrap();
    }

    /// `open` runs on a background thread, so its result must cross threads.
    #[test]
    fn open_runs_off_the_ui_thread() {
        let d = fresh_dir("open-thread");
        let opened = std::thread::spawn({
            let d = d.clone();
            move || open(&d, Kind::Both)
        })
        .join()
        .unwrap();
        assert!(matches!(opened, Opened::Folder { .. }));
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn absolute_gives_non_empty_parent() {
        let p = absolute(Path::new("clip.mp4"));
        assert!(p.is_absolute());
        assert_eq!(p.parent(), Some(std::env::current_dir().unwrap().as_path()));
        let q = absolute(Path::new(r"C:\x\a.mp4"));
        assert_eq!(q, PathBuf::from(r"C:\x\a.mp4"));
    }

    #[test]
    fn absolute_repairs_quoted_drive_root() {
        // Explorer passes `"C:\"` for %V on a drive root; argv parsing turns `\"` into `"`.
        assert_eq!(absolute(Path::new("C:\"")), PathBuf::from(r"C:\"));
        assert_eq!(absolute(Path::new(r#"D:\videos""#)), PathBuf::from(r"D:\videos"));
    }

    #[test]
    fn kinds_filter_and_follow_the_opened_file() {
        let d = fresh_dir("kinds");
        for f in ["a.mp4", "b.JPG", "c.png", "d.gif", "e.txt"] {
            fs::write(d.join(f), b"x").unwrap();
        }
        let files = |k| names(&list_dir(&d, k).unwrap().files);
        assert_eq!(files(Kind::Videos), ["a.mp4", "d.gif"]);
        assert_eq!(files(Kind::Images), ["b.JPG", "c.png"]);
        assert_eq!(files(Kind::Both), ["a.mp4", "b.JPG", "c.png", "d.gif"]);
        let kind_of = |p: &str, cur| match open(&d.join(p), cur) {
            Opened::Folder { kind, listing, .. } => (kind, listing.unwrap().files.len()),
            Opened::Rejected(m) => panic!("{m}"),
        };
        assert_eq!(kind_of("b.JPG", Kind::Videos), (Kind::Images, 2));
        assert_eq!(kind_of("a.mp4", Kind::Both), (Kind::Videos, 2));
        assert_eq!(kind_of("", Kind::Images), (Kind::Images, 2));
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn trash_dir_never_overwrites() {
        let d = fresh_dir("trash");
        for _ in 0..3 {
            fs::write(d.join("a.mp4"), b"x").unwrap();
            move_to_trash_dir(&d.join("a.mp4")).unwrap();
        }
        fs::write(d.join("noext"), b"x").unwrap();
        fs::write(d.join(TRASH_DIR).join("noext"), b"old").unwrap();
        assert_eq!(move_to_trash_dir(&d.join("noext")).unwrap(), d.join(TRASH_DIR).join("noext (2)"));
        let mut got: Vec<_> = fs::read_dir(d.join(TRASH_DIR)).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        got.sort();
        assert_eq!(got, ["a (2).mp4", "a (3).mp4", "a.mp4", "noext", "noext (2)"]);
        assert_eq!(fs::read(d.join(TRASH_DIR).join("noext")).unwrap(), b"old");
        assert!(move_to_trash_dir(&d.join("missing.mp4")).is_err());
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn index_of_finds_playing_file() {
        let files = vec![PathBuf::from("d/a.mp4"), PathBuf::from("d/b.mp4")];
        assert_eq!(index_of(&files, Some(Path::new("d/b.mp4"))), Some(1));
        assert_eq!(index_of(&files, Some(Path::new("other/a.mp4"))), None);
        assert_eq!(index_of(&files, None), None);
    }

    #[test]
    fn drives_include_system_drive() {
        let sys = std::env::var("SystemDrive").unwrap_or("C:".into());
        assert!(drives().contains(&PathBuf::from(format!("{sys}\\"))));
    }

    #[test]
    fn grid_columns_fit_width() {
        assert_eq!(grid_columns(1000., 220.), 4);
        assert_eq!(grid_columns(100., 220.), 1);
        assert_eq!(grid_columns(0., 220.), 1);
    }

    #[test]
    fn speed_slider_snaps_to_steps() {
        assert_eq!(snap_speed(0.0), 0.25);
        assert_eq!(snap_speed(1.0), 2.0);
        assert_eq!(snap_speed(0.5), 1.0);
        assert_eq!(snap_speed(0.1), 0.5);
        assert_eq!(snap_speed(-1.0), 0.25);
        assert_eq!(speed_pos(1.0), 0.5);
        assert_eq!(speed_pos(0.25), 0.0);
        assert_eq!(speed_pos(2.0), 1.0);
        assert_eq!(speed_pos(1.1), 0.5);
        assert_eq!(next_speed(1.0), 1.25);
        assert_eq!(next_speed(2.0), 0.25);
        assert_eq!(next_speed(0.3), 0.5);
    }

    #[test]
    fn seek_steps_follow_speed() {
        assert_eq!(seek_step(5., 1.), 5.);
        assert_eq!(seek_step(5., 2.), 10.);
        assert_eq!(seek_step(10., 2.), 20.);
        assert_eq!(seek_step(5., 0.25), 1.25);
        assert_eq!(seek_step(-10., 0.25), -2.5);
        // A speed mpv never reports falls back to the plain step.
        assert_eq!(seek_step(5., 0.), 5.);
        assert_eq!(seek_step(5., f64::NAN), 5.);
    }

    #[test]
    fn grid_step_moves_in_reading_order_and_columns() {
        use Dir::*;
        assert_eq!(grid_step(0, 3, None, Right), None);
        assert_eq!(grid_step(0, 3, Some(0), Down), None);
        for d in [Left, Right, Up, Down] {
            assert_eq!(grid_step(1, 3, None, d), Some(0));
            assert_eq!(grid_step(1, 3, Some(0), d), Some(0));
            assert_eq!(grid_step(7, 3, None, d), Some(0));
        }
        // 3 columns, 7 items: rows [0 1 2] [3 4 5] [6].
        assert_eq!(grid_step(7, 3, Some(2), Right), Some(3));
        assert_eq!(grid_step(7, 3, Some(3), Left), Some(2));
        assert_eq!(grid_step(7, 3, Some(6), Right), Some(6));
        assert_eq!(grid_step(7, 3, Some(0), Left), Some(0));
        assert_eq!(grid_step(7, 3, Some(1), Up), Some(1));
        assert_eq!(grid_step(7, 3, Some(4), Up), Some(1));
        assert_eq!(grid_step(7, 3, Some(4), Down), Some(6));
        assert_eq!(grid_step(7, 3, Some(6), Down), Some(6));
        assert_eq!(grid_step(7, 3, Some(2), Down), Some(5));
    }

    #[test]
    fn reveal_offset_keeps_padding() {
        // Viewport 0..100, 10 px padding.
        assert_eq!(reveal_offset(0., 0., 100., 50., 80., 10.), 0.);
        assert_eq!(reveal_offset(0., 0., 100., 150., 190., 10.), -100.);
        assert_eq!(reveal_offset(-50., 0., 100., 20., 40., 10.), -10.);
        assert_eq!(reveal_offset(-50., 0., 100., 70., 120., 10.), -50.);
    }

    #[test]
    fn grid_step_clamps_stale_input() {
        assert_eq!(grid_step(3, 2, Some(9), Dir::Left), Some(1));
        assert_eq!(grid_step(3, 0, Some(0), Dir::Down), Some(1));
    }

    #[test]
    fn step_index_clamps() {
        assert_eq!(step_index(0, None, 1), None);
        assert_eq!(step_index(3, None, 1), Some(0));
        assert_eq!(step_index(3, Some(2), 1), Some(2));
        assert_eq!(step_index(3, Some(0), -1), Some(0));
        assert_eq!(step_index(3, Some(1), 1), Some(2));
    }

    #[test]
    fn list_dir_filters_and_sorts() {
        let d = fresh_dir("sort");
        for f in ["b.mp4", "A.mkv", "notes.txt", "Ü clip.webm"] {
            fs::write(d.join(f), b"x").unwrap();
        }
        for sub in ["Zed", "alpha"] {
            fs::create_dir(d.join(sub)).unwrap();
        }
        let l = list_dir(&d, Kind::Both).unwrap();
        assert_eq!(names(&l.files), ["A.mkv", "b.mp4", "Ü clip.webm"]);
        assert_eq!(names(&l.dirs), ["alpha", "Zed"]);
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn validate_rejects_bad_names() {
        let d = fresh_dir("validate");
        let old = d.join("a.mp4");
        fs::write(&old, b"x").unwrap();
        fs::write(d.join("taken.mp4"), b"y").unwrap();
        let err = |n: &str| validate_new_name(&d, &old, n).unwrap_err();
        for n in ["", "   "] {
            assert!(err(n).contains("empty"), "{n:?}");
        }
        for n in ["a\\b.mp4", "a/b.mp4", "a:b.mp4", "a*.mp4", "a?.mp4", "a\"b.mp4", "a<.mp4", "a>.mp4", "a|.mp4", "a\tb.mp4"] {
            assert!(err(n).contains("cannot contain"), "{n:?}");
        }
        for n in ["a.mp4.", "a.mp4 "] {
            assert!(err(n).contains("end with"), "{n:?}");
        }
        for n in ["CON", "con.mp4", "Nul.mkv", "aux", "PRN.mp4", "COM1.mp4", "com9", "LPT1.mp4", "lpt9.x.mp4"] {
            assert!(err(n).contains("reserved"), "{n:?}");
        }
        assert!(err("taken.mp4").contains("already exists"));
        assert!(err("TAKEN.mp4").contains("already exists"));
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn validate_accepts_good_names() {
        let d = fresh_dir("validate-ok");
        let old = d.join("a.mp4");
        fs::write(&old, b"x").unwrap();
        assert_eq!(validate_new_name(&d, &old, "b c.mp4"), Ok(d.join("b c.mp4")));
        assert_eq!(validate_new_name(&d, &old, "Ü clip.mkv"), Ok(d.join("Ü clip.mkv")));
        // Not reserved: the device name is only a prefix, or a number outside 1-9.
        for n in ["console.mp4", "COM10.mp4", "COM0.mp4", "nul2.mp4", ".mp4"] {
            assert_eq!(validate_new_name(&d, &old, n), Ok(d.join(n)), "{n:?}");
        }
        // Case-only change of the same file.
        assert_eq!(validate_new_name(&d, &old, "A.mp4"), Ok(d.join("A.mp4")));
        assert_eq!(validate_new_name(&d, &old, "a.MP4"), Ok(d.join("a.MP4")));
        fs::remove_dir_all(&d).unwrap();
    }

    /// Full rename on a temp copy of a fixture: other name, case-only, collision refused.
    #[test]
    fn rename_fixture_copy() {
        let d = fresh_dir("rename");
        let a = d.join("Ü clip.mp4");
        fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/Ü clip.mp4"), &a).unwrap();
        fs::write(d.join("other.mp4"), b"keep").unwrap();
        let b = validate_new_name(&d, &a, "renamed.mp4").unwrap();
        rename_file(&a, &b).unwrap();
        assert!(!a.exists());
        assert_eq!(names(&list_dir(&d, Kind::Both).unwrap().files), ["other.mp4", "renamed.mp4"]);
        let upper = validate_new_name(&d, &b, "RENAMED.mp4").unwrap();
        rename_file(&b, &upper).unwrap();
        assert_eq!(names(&list_dir(&d, Kind::Both).unwrap().files), ["other.mp4", "RENAMED.mp4"]);
        // Never overwrites, even when the collision check was skipped or raced.
        assert!(rename_file(&upper, &d.join("other.mp4")).is_err());
        assert_eq!(fs::read(d.join("other.mp4")).unwrap(), b"keep");
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn list_dir_empty_and_missing() {
        let d = fresh_dir("empty");
        let l = list_dir(&d, Kind::Both).unwrap();
        assert!(l.files.is_empty() && l.dirs.is_empty());
        fs::remove_dir_all(&d).unwrap();
        assert!(list_dir(&d, Kind::Both).is_err());
    }

    #[test]
    fn fit_keeps_aspect() {
        assert_eq!(fit((1920., 1080.), (1000., 1000.)), (1000., 562.5));
        assert_eq!(fit((1000., 2000.), (1000., 1000.)), (500., 1000.));
    }

    const AREA: (f64, f64) = (1000., 1000.);
    const VIDEO: (f64, f64) = (1920., 1080.);

    /// Video point (fractions of the scaled video) under `cursor`.
    fn point_under(v: View, cursor: (f64, f64)) -> (f64, f64) {
        let f = fit(VIDEO, AREA);
        let s = (f.0 * 2f64.powf(v.zoom), f.1 * 2f64.powf(v.zoom));
        ((cursor.0 - AREA.0 / 2. - v.pan_x * s.0) / s.0, (cursor.1 - AREA.1 / 2. - v.pan_y * s.1) / s.1)
    }

    #[test]
    fn zoom_at_center_keeps_pan_zero() {
        let v = zoom_at(View::default(), (500., 500.), AREA, VIDEO, 3.);
        assert_eq!(v.zoom, 0.75);
        assert!(v.pan_x.abs() < 1e-12 && v.pan_y.abs() < 1e-12);
    }

    #[test]
    fn zoom_at_keeps_point_under_cursor() {
        let c = (800., 300.);
        let mut v = View::default();
        let u0 = point_under(v, c);
        for steps in [3., 2., -1.] {
            v = zoom_at(v, c, AREA, VIDEO, steps);
            let u = point_under(v, c);
            assert!((u.0 - u0.0).abs() < 1e-9 && (u.1 - u0.1).abs() < 1e-9, "{u:?} vs {u0:?}");
        }
    }

    #[test]
    fn zoom_out_to_zero_resets_pan() {
        let v = zoom_at(View::default(), (800., 300.), AREA, VIDEO, 4.);
        assert!(v.pan_x != 0.);
        assert_eq!(zoom_at(v, (800., 300.), AREA, VIDEO, -10.), View::default());
    }

    #[test]
    fn zoom_clamps_at_max() {
        let v = zoom_at(View::default(), (500., 500.), AREA, VIDEO, 100.);
        assert_eq!(v.zoom, ZOOM_MAX);
    }

    #[test]
    fn pan_by_scales_clamps_and_needs_zoom() {
        // Square video in a 500 px area: S = 1000 at zoom 1.
        let (area, sq) = ((500., 500.), (1., 1.));
        let z0 = View::default();
        assert_eq!(pan_by(z0, (100., 0.), area, sq), z0);
        let v = pan_by(View { zoom: 1., ..z0 }, (100., -50.), area, sq);
        assert!((v.pan_x - 0.1).abs() < 1e-12 && (v.pan_y + 0.05).abs() < 1e-12);
        let v = pan_by(v, (1e6, -1e6), area, sq);
        assert_eq!((v.pan_x, v.pan_y), (0.5, -0.5));
    }

    #[test]
    fn zero_area_or_video_keeps_view_finite() {
        let v = View { zoom: 1., pan_x: 0.1, pan_y: -0.2 };
        for (area, video) in [((0., 0.), VIDEO), ((0., 500.), VIDEO), (AREA, (0., 0.)), (AREA, (1920., 0.))] {
            assert_eq!(pan_by(v, (10., 10.), area, video), v);
            assert_eq!(zoom_at(v, (5., 5.), area, video, 1.), v);
        }
    }
}
