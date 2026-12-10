use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VolumeMode {
    Last,
    Fixed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavMode {
    List,
    Tree,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub volume_mode: VolumeMode,
    /// 0..=100
    pub fixed_volume: i64,
    pub last_volume: i64,
    /// Minimum tile width of the main grid in px, `GRID_TILE_MIN..=GRID_TILE_MAX`.
    pub grid_tile: i64,
    pub sidebar_collapsed: bool,
    pub folders_in_grid: bool,
    pub nav_mode: NavMode,
    pub auto_hide: bool,
    /// Order kept; compared ignoring ASCII case (see `same_dir`).
    pub favorites: Vec<PathBuf>,
    /// Share of the sidebar height for the navigation pane (folders, tree or favorites) above the media grid, `NAV_SPLIT_MIN..=NAV_SPLIT_MAX`.
    pub nav_split: f32,
    /// Seconds for A/D and the transport buttons, `SKIP_MIN..=SKIP_MAX`.
    pub skip_short: i64,
    /// Seconds for the arrow keys, `SKIP_MIN..=SKIP_MAX`.
    pub skip_long: i64,
}

pub const GRID_TILE_MIN: i64 = 140;
pub const GRID_TILE_MAX: i64 = 480;
pub const NAV_SPLIT_MIN: f32 = 0.15;
pub const NAV_SPLIT_MAX: f32 = 0.85;
pub const SKIP_MIN: i64 = 1;
pub const SKIP_MAX: i64 = 300;

pub fn same_dir(a: &Path, b: &Path) -> bool {
    let trim = |p: &Path| p.to_string_lossy().replace('/', "\\").trim_end_matches('\\').to_string();
    trim(a).eq_ignore_ascii_case(&trim(b))
}

pub fn is_favorite(favs: &[PathBuf], dir: &Path) -> bool {
    favs.iter().any(|f| same_dir(f, dir))
}

/// Makes `dir` a favorite (`on`) or not; never duplicates, and a stale view cannot flip it.
pub fn set_favorite(favs: &mut Vec<PathBuf>, dir: &Path, on: bool) {
    if on && !is_favorite(favs, dir) {
        favs.push(dir.to_path_buf());
    } else if !on {
        favs.retain(|f| !same_dir(f, dir));
    }
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            volume_mode: VolumeMode::Last,
            fixed_volume: 80,
            last_volume: 80,
            grid_tile: 220,
            sidebar_collapsed: false,
            folders_in_grid: false,
            nav_mode: NavMode::List,
            auto_hide: false,
            favorites: Vec::new(),
            nav_split: 1. / 3.,
            skip_short: 5,
            skip_long: 10,
        }
    }
}

impl Settings {
    /// Missing file, garbled lines or unknown keys fall back to the defaults.
    pub fn load(path: &Path) -> Settings {
        let mut s = Settings::default();
        let text = std::fs::read_to_string(path).unwrap_or_default();
        for (key, value) in text.lines().filter_map(|l| l.split_once('=')) {
            let value = value.trim();
            let flag = |old: bool| match value {
                "1" => true,
                "0" => false,
                _ => old,
            };
            let volume = || value.parse::<i64>().ok().map(|v| v.clamp(0, 100));
            let skip = || value.parse::<i64>().ok().map(|v| v.clamp(SKIP_MIN, SKIP_MAX));
            match key.trim() {
                "volume_mode" if value == "last" => s.volume_mode = VolumeMode::Last,
                "volume_mode" if value == "fixed" => s.volume_mode = VolumeMode::Fixed,
                "fixed_volume" => s.fixed_volume = volume().unwrap_or(s.fixed_volume),
                "last_volume" => s.last_volume = volume().unwrap_or(s.last_volume),
                "grid_tile" => {
                    let tile = value.parse::<i64>().ok().map(|v| v.clamp(GRID_TILE_MIN, GRID_TILE_MAX));
                    s.grid_tile = tile.unwrap_or(s.grid_tile);
                }
                "sidebar_collapsed" => s.sidebar_collapsed = flag(s.sidebar_collapsed),
                "folders_in_grid" => s.folders_in_grid = flag(s.folders_in_grid),
                "auto_hide" => s.auto_hide = flag(s.auto_hide),
                "nav_mode" if value == "list" => s.nav_mode = NavMode::List,
                "nav_mode" if value == "tree" => s.nav_mode = NavMode::Tree,
                "nav_split" => {
                    if let Some(v) = value.parse::<f32>().ok().filter(|v| v.is_finite()) {
                        s.nav_split = v.clamp(NAV_SPLIT_MIN, NAV_SPLIT_MAX);
                    }
                }
                "skip_short" => s.skip_short = skip().unwrap_or(s.skip_short),
                "skip_long" => s.skip_long = skip().unwrap_or(s.skip_long),
                "favorite" if !value.is_empty() => s.favorites.push(PathBuf::from(value)),
                _ => {}
            }
        }
        s
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mode = match self.volume_mode {
            VolumeMode::Last => "last",
            VolumeMode::Fixed => "fixed",
        };
        // Written under a temp name and renamed over the file, so another reel window (process)
        // reading meanwhile sees the old or the new file, never a truncated one.
        // The pid keeps two windows saving at once from sharing one temp file.
        let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
        let nav = match self.nav_mode {
            NavMode::List => "list",
            NavMode::Tree => "tree",
        };
        let mut out = format!(
            "volume_mode={mode}\nfixed_volume={}\nlast_volume={}\ngrid_tile={}\nsidebar_collapsed={}\nfolders_in_grid={}\nnav_mode={nav}\nauto_hide={}\nnav_split={}\nskip_short={}\nskip_long={}\n",
            self.fixed_volume,
            self.last_volume,
            self.grid_tile,
            u8::from(self.sidebar_collapsed),
            u8::from(self.folders_in_grid),
            u8::from(self.auto_hide),
            self.nav_split,
            self.skip_short,
            self.skip_long
        );
        for f in &self.favorites {
            out.push_str(&format!("favorite={}\n", f.display()));
        }
        std::fs::write(&tmp, out)?;
        std::fs::rename(&tmp, path).inspect_err(|_| {
            let _ = std::fs::remove_file(&tmp);
        })
    }

    /// Re-reads the file, applies `f` and saves, so changes made by other reel windows
    /// (separate processes) in the meantime are kept instead of overwritten.
    pub fn update(&mut self, path: &Path, f: impl FnOnce(&mut Settings)) -> io::Result<()> {
        // Within one process the delayed zoom save runs on another thread than the UI's saves.
        static WRITE: Mutex<()> = Mutex::new(());
        let _guard = WRITE.lock().unwrap_or_else(|e| e.into_inner());
        *self = Settings::load(path);
        f(self);
        self.save(path)
    }

    /// Volume to force on every newly loaded video; `None` in Last mode, where the player keeps its own.
    pub fn volume_for_new_video(&self) -> Option<i64> {
        match self.volume_mode {
            VolumeMode::Last => None,
            VolumeMode::Fixed => Some(self.fixed_volume),
        }
    }

    /// Volume the player starts with.
    pub fn start_volume(&self) -> i64 {
        match self.volume_mode {
            VolumeMode::Last => self.last_volume,
            VolumeMode::Fixed => self.fixed_volume,
        }
    }
}

/// `%APPDATA%\reel\settings.ini`
pub fn default_path() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join("reel").join("settings.ini")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn temp_file(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("reel-settings-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        d.join("settings.ini")
    }

    #[test]
    fn round_trip() {
        let p = temp_file("roundtrip");
        let s = Settings { volume_mode: VolumeMode::Fixed, fixed_volume: 35, last_volume: 60, grid_tile: 300, ..Settings::default() };
        s.save(&p).unwrap();
        assert_eq!(Settings::load(&p), s);
        fs::remove_dir_all(p.parent().unwrap()).unwrap();
    }

    #[test]
    fn update_keeps_changes_from_other_processes() {
        let p = temp_file("update");
        Settings::default().save(&p).unwrap();
        // Two windows (processes) that both loaded the file at startup.
        let mut a = Settings::load(&p);
        let mut b = Settings::load(&p);
        a.update(&p, |s| s.volume_mode = VolumeMode::Fixed).unwrap();
        b.update(&p, |s| s.last_volume = 33).unwrap();
        let want = Settings { volume_mode: VolumeMode::Fixed, fixed_volume: 80, last_volume: 33, ..Settings::default() };
        assert_eq!(Settings::load(&p), want);
        assert_eq!(b, want);
        fs::remove_dir_all(p.parent().unwrap()).unwrap();
    }

    /// Another window (process) reading while this one saves must never see a half-written
    /// file, or it would load the defaults and save them back.
    #[test]
    fn readers_never_see_a_partial_file() {
        let p = temp_file("atomic");
        let fixed = |v| Settings { volume_mode: VolumeMode::Fixed, fixed_volume: v, last_volume: 50, ..Settings::default() };
        fixed(10).save(&p).unwrap();
        let writer = std::thread::spawn({
            let p = p.clone();
            move || {
                for i in 0..2000 {
                    fixed(i % 100).save(&p).unwrap();
                }
            }
        });
        while !writer.is_finished() {
            assert_eq!(Settings::load(&p).volume_mode, VolumeMode::Fixed);
        }
        writer.join().unwrap();
        let left: Vec<_> = fs::read_dir(p.parent().unwrap()).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(left, ["settings.ini"], "temp files left behind");
        fs::remove_dir_all(p.parent().unwrap()).unwrap();
    }

    #[test]
    fn grid_tile_round_trip_and_clamp() {
        let p = temp_file("tile");
        let mut s = Settings::default();
        assert_eq!(s.grid_tile, 220);
        s.update(&p, |s| s.grid_tile = 300).unwrap();
        assert_eq!(Settings::load(&p).grid_tile, 300);
        for (raw, want) in [("100", 140), ("999", 480), ("abc", 220)] {
            fs::write(&p, format!("grid_tile={raw}\n")).unwrap();
            assert_eq!(Settings::load(&p).grid_tile, want, "grid_tile={raw}");
        }
        fs::remove_dir_all(p.parent().unwrap()).unwrap();
    }

    #[test]
    fn missing_file_gives_defaults() {
        assert_eq!(Settings::load(&temp_file("missing")), Settings::default());
    }

    #[test]
    fn garbage_lines_ignored() {
        let p = temp_file("garbage");
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, "nonsense\n=\nvolume_mode=sideways\nfixed_volume=abc\n last_volume = 42 \nfoo=bar\n").unwrap();
        assert_eq!(Settings::load(&p), Settings { last_volume: 42, ..Settings::default() });
        fs::remove_dir_all(p.parent().unwrap()).unwrap();
    }

    #[test]
    fn out_of_range_volume_clamped() {
        let p = temp_file("clamp");
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, "volume_mode=fixed\nfixed_volume=250\nlast_volume=-7\n").unwrap();
        assert_eq!(Settings::load(&p), Settings { volume_mode: VolumeMode::Fixed, fixed_volume: 100, last_volume: 0, ..Settings::default() });
        fs::remove_dir_all(p.parent().unwrap()).unwrap();
    }

    #[test]
    fn new_fields_round_trip() {
        let p = temp_file("newfields");
        let s = Settings {
            sidebar_collapsed: true,
            folders_in_grid: true,
            nav_mode: NavMode::Tree,
            auto_hide: true,
            favorites: vec![PathBuf::from(r"C:\Clips"), PathBuf::from(r"D:\a=b c\x")],
            nav_split: 0.5,
            skip_short: 15,
            skip_long: 30,
            ..Settings::default()
        };
        s.save(&p).unwrap();
        assert_eq!(Settings::load(&p), s);
        fs::remove_dir_all(p.parent().unwrap()).unwrap();
    }

    #[test]
    fn new_fields_garbled_keep_defaults() {
        let p = temp_file("newgarbled");
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, "nav_split=2\nnav_mode=xyz\nsidebar_collapsed=yes\n").unwrap();
        let s = Settings::load(&p);
        assert_eq!((s.nav_split, s.nav_mode, s.sidebar_collapsed), (0.85, NavMode::List, false));
        fs::write(&p, "nav_split=abc\nnav_split=NaN\nskip_short=0\nskip_long=abc\n").unwrap();
        let s = Settings::load(&p);
        assert_eq!((s.nav_split, s.skip_short, s.skip_long), (Settings::default().nav_split, 1, 10));
        fs::remove_dir_all(p.parent().unwrap()).unwrap();
    }

    #[test]
    fn volume_for_new_video_modes() {
        let last = Settings::default();
        let fixed = Settings { volume_mode: VolumeMode::Fixed, fixed_volume: 30, ..Settings::default() };
        assert_eq!((last.volume_for_new_video(), fixed.volume_for_new_video()), (None, Some(30)));
    }

    #[test]
    fn favorites_ignore_case() {
        let mut f = vec![PathBuf::from(r"C:\Clips")];
        assert!(is_favorite(&f, Path::new(r"c:\clips")));
        assert!(is_favorite(&f, Path::new(r"c:\clips\")));
        assert!(is_favorite(&[PathBuf::from(r"C:\")], Path::new(r"c:\")));
        assert!(!is_favorite(&f, Path::new(r"c:\clips2")));
        assert!(is_favorite(&f, Path::new("c:/clips/")));
        set_favorite(&mut f, Path::new(r"c:\clips"), false);
        assert!(f.is_empty());
        set_favorite(&mut f, Path::new(r"D:\x"), true);
        assert_eq!(f, [PathBuf::from(r"D:\x")]);
    }

    #[test]
    fn set_favorite_is_idempotent() {
        let mut f = vec![PathBuf::from(r"C:\Clips")];
        set_favorite(&mut f, Path::new(r"c:\clips"), true);
        assert_eq!(f, [PathBuf::from(r"C:\Clips")]);
        set_favorite(&mut f, Path::new(r"D:\x"), false);
        assert_eq!(f, [PathBuf::from(r"C:\Clips")]);
        set_favorite(&mut f, Path::new(r"D:\x"), true);
        set_favorite(&mut f, Path::new(r"c:\clips\"), false);
        assert_eq!(f, [PathBuf::from(r"D:\x")]);
    }

    #[test]
    fn update_keeps_favorite_from_other_instance() {
        let p = temp_file("updfav");
        Settings::default().save(&p).unwrap();
        let mut a = Settings::load(&p);
        let mut b = Settings::load(&p);
        a.update(&p, |s| {
            set_favorite(&mut s.favorites, Path::new(r"C:\A"), true);
        })
        .unwrap();
        b.update(&p, |s| s.auto_hide = true).unwrap();
        assert_eq!(Settings::load(&p).favorites, [PathBuf::from(r"C:\A")]);
        assert!(b.auto_hide);
        fs::remove_dir_all(p.parent().unwrap()).unwrap();
    }
}
