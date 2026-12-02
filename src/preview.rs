use std::path::Path;

use anyhow::{Result, anyhow};
use libmpv2::{Mpv, events::Event};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{HWND_TOP, SW_HIDE, SW_SHOWNA, SWP_NOACTIVATE, SetWindowPos, ShowWindow};

use crate::library::storyboard_points;
use crate::player::ChildWindow;

/// Muted storyboard preview of a hovered tile: a second mpv in its own hidden child window.
pub struct Preview {
    // Dropped before the child window, see `Player`.
    mpv: Mpv,
    child: ChildWindow,
    points: Vec<f64>,
    next: usize,
    /// Duration was unknown at `start`; it is read from mpv once the file is open.
    probe_duration: bool,
    started: bool,
    /// Where the window is shown; `None` while hidden.
    shown: Option<(i32, i32, i32, i32)>,
}

impl Preview {
    pub fn new(parent: HWND) -> Result<Preview> {
        let child = ChildWindow::new(parent, false)?;
        let wid = child.0.0 as i64;
        let mpv = Mpv::with_initializer(|init| {
            init.set_option("wid", wid)?;
            init.set_option("input-default-bindings", "no")?;
            init.set_option("input-vo-keyboard", "no")?;
            init.set_option("osc", "no")?;
            init.set_option("osd-level", 0)?;
            init.set_option("keep-open", "yes")?;
            init.set_option("hwdec", "auto-safe")?;
            init.set_option("drag-and-drop", "no")?;
            init.set_option("ao", "null")?;
            init.set_option("sid", "no")?;
            // Fill the tile like the cover-fit thumbnail instead of letterboxing.
            init.set_option("panscan", 1.0)?;
            Ok(())
        })
        .map_err(|e| anyhow!("init preview mpv: {e}"))?;
        Ok(Preview { mpv, child, points: Vec::new(), next: 0, probe_duration: false, started: false, shown: None })
    }

    /// Loads `path` (still hidden) at the first storyboard point, or at 0 for short or not yet
    /// measured files. Looping covers the short files; the storyboard seeks past the end anyway.
    pub fn start(&mut self, path: &Path, duration: Option<f64>) -> bool {
        self.points = duration.map(storyboard_points).unwrap_or_default();
        self.probe_duration = duration.is_none();
        self.next = 1;
        self.started = false;
        let start = self.points.first().copied().unwrap_or(0.);
        let opts = format!("start={start},loop-file=inf");
        let Some(p) = path.to_str() else { return false };
        // A playback restart left over from the previous file must not count as this one's.
        while self.mpv.wait_event(0.0).is_some() {}
        self.mpv.command("loadfile", &[p, "replace", "-1", &opts]).is_ok()
    }

    /// True once the first frame is up, so showing the window never flashes an empty one.
    pub fn poll_started(&mut self) -> bool {
        while let Some(ev) = self.mpv.wait_event(0.0) {
            if let Ok(Event::PlaybackRestart) = ev {
                self.started = true;
            }
        }
        self.started
    }

    /// Jumps to the next storyboard point, wrapping around.
    pub fn step(&mut self) {
        // Drained so mpv's event queue never fills up.
        while self.mpv.wait_event(0.0).is_some() {}
        if self.probe_duration
            && let Ok(d) = self.mpv.get_property::<f64>("duration")
        {
            self.probe_duration = false;
            self.points = storyboard_points(d);
        }
        if self.points.is_empty() {
            return;
        }
        let t = self.points[self.next % self.points.len()];
        self.next = (self.next + 1) % self.points.len();
        let _ = self.mpv.command("seek", &[&t.to_string(), "absolute+keyframes"]);
    }

    pub fn is_shown(&self) -> bool {
        self.shown.is_some()
    }

    /// Device pixels relative to the parent's client area; shows the window there.
    pub fn show_at(&mut self, rect: (i32, i32, i32, i32)) {
        if self.shown == Some(rect) {
            return;
        }
        self.shown = Some(rect);
        let (x, y, w, h) = rect;
        unsafe {
            // Top of the sibling order, above the (hidden) playback window.
            let _ = SetWindowPos(self.child.0, Some(HWND_TOP), x, y, w.max(1), h.max(1), SWP_NOACTIVATE);
            let _ = ShowWindow(self.child.0, SW_SHOWNA);
        }
    }

    pub fn hide(&mut self) {
        unsafe {
            let _ = ShowWindow(self.child.0, SW_HIDE);
        }
        self.shown = None;
        let _ = self.mpv.command("stop", &[]);
        self.points.clear();
        self.probe_duration = false;
        self.started = false;
    }
}
