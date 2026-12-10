use std::path::Path;

use anyhow::{Context as _, Result, anyhow};
use libmpv2::{Mpv, events::Event};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, SW_HIDE, SW_SHOWNA, SWP_NOACTIVATE, SWP_NOZORDER, SetWindowPos, ShowWindow,
    WINDOW_EX_STYLE, WINDOW_STYLE, WS_CHILD, WS_CLIPSIBLINGS, WS_DISABLED, WS_VISIBLE,
};
use windows::core::w;

use crate::library::View;

#[derive(Clone)]
pub struct Status {
    pub pos: f64,
    pub dur: f64,
    pub volume: i64,
    pub paused: bool,
    pub muted: bool,
    pub speed: f64,
    pub error: Option<String>,
}

impl Default for Status {
    fn default() -> Self {
        Status { pos: 0., dur: 0., volume: 0, paused: false, muted: false, speed: 1., error: None }
    }
}

/// Win32 child window that mpv renders into. Disabled so keyboard focus stays with GPUI.
pub(crate) struct ChildWindow(pub(crate) HWND);

impl ChildWindow {
    pub(crate) fn new(parent: HWND, visible: bool) -> Result<ChildWindow> {
        let style = WS_CHILD | WS_DISABLED | WS_CLIPSIBLINGS | if visible { WS_VISIBLE } else { WINDOW_STYLE(0) };
        let hwnd = unsafe {
            CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!(""), style, 0, 0, 1, 1, Some(parent), None, None, None)
        }
        .context("create video child window")?;
        Ok(ChildWindow(hwnd))
    }
}

impl Drop for ChildWindow {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.0);
        }
    }
}

pub struct Player {
    // mpv is declared first so it drops before the child window when Player is dropped while
    // the GPUI window still exists. On app exit Windows has already destroyed the child.
    mpv: Mpv,
    child: ChildWindow,
    bounds: (i32, i32, i32, i32),
    visible: bool,
    error: Option<String>,
}

impl Player {
    pub fn new(parent: HWND) -> Result<Player> {
        let child = ChildWindow::new(parent, true)?;

        let wid = child.0.0 as i64;
        let mpv = Mpv::with_initializer(|init| {
            init.set_option("wid", wid)?;
            init.set_option("input-default-bindings", "no")?;
            init.set_option("input-vo-keyboard", "no")?;
            init.set_option("osc", "no")?;
            init.set_option("keep-open", "yes")?;
            init.set_option("force-window", "yes")?;
            init.set_option("hwdec", "auto-safe")?;
            // An image stays up until the next file instead of ending after a second.
            init.set_option("image-display-duration", "inf")?;
            // mpv registers its own OLE drop target on its window; a drop over the video would
            // then load behind reel's back. With this off, drops are refused there instead.
            init.set_option("drag-and-drop", "no")?;
            Ok(())
        })
        .map_err(|e| anyhow!("init mpv: {e}"))?;

        Ok(Player { mpv, child, bounds: (0, 0, 0, 0), visible: true, error: None })
    }

    /// Device pixels, relative to the parent window's client area.
    pub fn set_bounds(&mut self, x: i32, y: i32, w: i32, h: i32) {
        let b = (x, y, w.max(1), h.max(1));
        if b == self.bounds {
            return;
        }
        self.bounds = b;
        unsafe {
            let _ = SetWindowPos(self.child.0, None, b.0, b.1, b.2, b.3, SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }

    /// On failure the error is kept and reported through `status()`.
    pub fn load(&mut self, path: &Path) -> bool {
        self.load_at(path, 0., false)
    }

    /// Like `load`, starting at `start` seconds, paused or playing. A seek right after
    /// `loadfile` would be lost while the file is still opening, so the position goes in as a
    /// per-file option.
    pub fn load_at(&mut self, path: &Path, start: f64, paused: bool) -> bool {
        let opts = format!("start={start}");
        let res = path.to_str().ok_or_else(|| anyhow!("path is not valid UTF-8")).and_then(|p| {
            let args: &[&str] = if start > 0. { &[p, "replace", "-1", &opts] } else { &[p] };
            self.mpv.command("loadfile", args).map_err(|e| anyhow!("loadfile: {e}"))
        });
        match res {
            Ok(()) => {
                self.error = None;
                // `pause` outlives `loadfile`, so a new file would otherwise inherit it.
                let _ = self.mpv.set_property("pause", paused);
                // Same for the zoom and pan.
                self.set_view(View::default());
                true
            }
            Err(e) => {
                // The app resets its view after every load attempt, so mpv must agree.
                self.set_view(View::default());
                self.error = Some(format!("Cannot open {}: {e}", path.display()));
                false
            }
        }
    }

    pub fn set_view(&self, v: View) {
        let _ = self.mpv.set_property("video-zoom", v.zoom);
        let _ = self.mpv.set_property("video-pan-x", v.pan_x);
        let _ = self.mpv.set_property("video-pan-y", v.pan_y);
    }

    /// Display size of the video (after aspect scaling); `None` until a file is loaded.
    pub fn video_size(&self) -> Option<(f64, f64)> {
        let w = self.mpv.get_property::<i64>("dwidth").ok()?;
        let h = self.mpv.get_property::<i64>("dheight").ok()?;
        (w > 0 && h > 0).then_some((w as f64, h as f64))
    }

    pub fn seek(&self, secs: f64) {
        // "exact": default relative seeks snap to keyframes, which can be many seconds off.
        let _ = self.mpv.command("seek", &[&secs.to_string(), "relative+exact"]);
    }

    pub fn seek_to(&self, secs: f64) {
        let _ = self.mpv.command("seek", &[&secs.max(0.).to_string(), "absolute+exact"]);
    }

    /// One frame forward or back; mpv pauses for it.
    pub fn frame_step(&self, back: bool) {
        let _ = self.mpv.command(if back { "frame-back-step" } else { "frame-step" }, &[]);
    }

    /// Live playback position, unlike the 250 ms old `Status`.
    pub fn time_pos(&self) -> Option<f64> {
        self.mpv.get_property("time-pos").ok()
    }

    /// The loaded file has an audio track (from mpv's `track-list`).
    pub fn has_audio(&self) -> bool {
        let n = self.mpv.get_property::<i64>("track-list/count").unwrap_or(0);
        (0..n).any(|i| self.mpv.get_property::<String>(&format!("track-list/{i}/type")).is_ok_and(|t| t == "audio"))
    }

    pub fn is_paused(&self) -> bool {
        self.mpv.get_property("pause").unwrap_or(false)
    }

    pub fn add_volume(&self, d: i64) {
        let v = self.mpv.get_property::<f64>("volume").unwrap_or(100.0) as i64;
        let _ = self.mpv.set_property("volume", (v + d).clamp(0, 100));
    }

    pub fn set_volume(&self, v: i64) {
        let _ = self.mpv.set_property("volume", v.clamp(0, 100));
    }

    pub fn stop(&mut self) {
        self.error = None;
        let _ = self.mpv.command("stop", &[]);
    }

    pub fn toggle_pause(&self) {
        let _ = self.mpv.command("cycle", &["pause"]);
    }

    pub fn set_speed(&self, speed: f64) {
        let _ = self.mpv.set_property("speed", speed);
    }

    /// Hides the video so GPUI content (grid, settings page) can use its area.
    pub fn set_visible(&mut self, visible: bool) {
        if visible == self.visible {
            return;
        }
        self.visible = visible;
        unsafe {
            let _ = ShowWindow(self.child.0, if visible { SW_SHOWNA } else { SW_HIDE });
        }
    }

    pub fn toggle_mute(&self) {
        let _ = self.mpv.command("cycle", &["mute"]);
    }

    pub fn status(&mut self) -> Status {
        while let Some(ev) = self.mpv.wait_event(0.0) {
            match ev {
                Err(e) => self.error = Some(format!("Cannot play this file (unsupported or damaged, mpv: {e})")),
                Ok(Event::FileLoaded) => self.error = None,
                Ok(_) => {}
            }
        }
        Status {
            pos: self.mpv.get_property("time-pos").unwrap_or(0.0),
            dur: self.mpv.get_property("duration").unwrap_or(0.0),
            volume: self.mpv.get_property::<f64>("volume").unwrap_or(0.0).round() as i64,
            paused: self.mpv.get_property("pause").unwrap_or(false),
            muted: self.mpv.get_property("mute").unwrap_or(false),
            speed: self.mpv.get_property("speed").unwrap_or(1.0),
            error: self.error.clone(),
        }
    }
}
