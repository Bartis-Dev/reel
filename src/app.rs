use std::path::{Path, PathBuf};
use std::io;
use std::time::Duration;

use gpui::{
    AnyWindowHandle, App, Bounds, Context, CursorStyle, Entity, ExternalPaths, FocusHandle, Focusable, KeyBinding, KeyDownEvent, KeyUpEvent, MouseButton, MouseMoveEvent,
    NoAction, PathPromptOptions, Pixels, Point, RetainAllImageCache, ScrollEvent, ScrollHandle, ScrollStrategy, SharedString, Subscription, Task, UniformListScrollHandle, Window,
    actions, canvas, div, point, prelude::*, px, rgb, size,
};

use crate::browser;
use crate::controls;
use crate::library::{self, Dir, Kind, Listing, Opened, View, ZOOM_NOTCH_PX, grid_step, index_of, reveal_offset, seek_step, step_index, zoom_at, zoom_steps};
use crate::menu::{self, Entry, Menu};
use crate::popup;
use crate::save_dialog::{self, ConfirmDelete, SaveDialog};
use crate::player::{Player, Status};
use crate::preview::Preview;
use crate::settings::{self, GRID_TILE_MAX, GRID_TILE_MIN, NAV_SPLIT_MAX, NAV_SPLIT_MIN, NavMode, Settings, same_dir};
use crate::tree::FolderTree;
use crate::cutter::{self, CutJob};
use crate::cuts::{Edit, edited_pos, ffmpeg_args, keep_segments, shift_time, skip_target, step_out};
use crate::store::{self, Marker, Store};
use crate::text_input::{self, InputEvent, TextInput};
use crate::theme::*;
use crate::topbar;
use crate::thumbs::{self, Thumbs};
use crate::hwnd;

actions!(
    reel,
    [
        OpenFolder, Next, Prev, Back5, Fwd5, Back10, Fwd10, VolUp, VolDown, Mute, Pause, Close, Up, ToggleSidebar,
        Fullscreen, NewWindow, SelectLeft, SelectRight, SelectUp, SelectDown, PlaySelected, RenameSelected,
        RenameClicked, DeleteSelected, DeleteClicked, ResetZoom, AddMarker, CutPoint, UndoCut, DiscardCuts, RemovePiece,
        SaveCuts, CancelSave, FrameStep, FrameBack, TrashCurrent
    ]
);

/// A folder that loads faster than this shows no loading state at all.
const LOADING_DELAY: Duration = Duration::from_millis(400);
/// Status polls (250 ms each) the bar keeps a released drag position while mpv's seek lands.
pub(crate) const SETTLE_POLLS: u8 = 4;
/// Hover time before a tile's preview starts, and time on each storyboard point.
const PREVIEW_DELAY: Duration = Duration::from_millis(400);
const PREVIEW_STEP: Duration = Duration::from_millis(600);
/// Checks for the preview's first frame; it is given up after `PREVIEW_POLLS` (about 3 s).
const PREVIEW_POLL: Duration = Duration::from_millis(50);
const PREVIEW_POLLS: u32 = 60;
/// A zoom is saved this long after the last Ctrl+wheel step, not on every step.
const ZOOM_SAVE_DELAY: Duration = Duration::from_millis(500);
/// How long the auto-hide control bar stays after the mouse left it.
const HIDE_DELAY: Duration = Duration::from_secs(3);
/// How long the scissors button stays red after a blocked switch.
const CUT_FLASH: Duration = Duration::from_secs(1);
/// How often the playing position is checked against the removed pieces.
const CUT_POLL: Duration = Duration::from_millis(50);
/// After a skip the position still reads old for a moment; the same range is not skipped again within this time.
const CUT_JUMP_SETTLE: Duration = Duration::from_secs(1);

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("ctrl-o", OpenFolder, None),
        KeyBinding::new("w", Next, None),
        KeyBinding::new("pagedown", Next, None),
        KeyBinding::new("s", Prev, None),
        KeyBinding::new("pageup", Prev, None),
        KeyBinding::new("a", Back5, None),
        KeyBinding::new("d", Fwd5, None),
        KeyBinding::new("left", Back10, None),
        KeyBinding::new("right", Fwd10, None),
        KeyBinding::new("e", VolUp, None),
        KeyBinding::new("up", VolUp, None),
        KeyBinding::new("q", VolDown, None),
        KeyBinding::new("down", VolDown, None),
        KeyBinding::new("x", Mute, None),
        KeyBinding::new("space", Pause, None),
        KeyBinding::new("escape", Close, None),
        // A lone Shift tap (pressed and released with no other key); Shift+letter does not fire it.
        KeyBinding::new("shift", Close, None),
        KeyBinding::new("backspace", Up, None),
        KeyBinding::new("b", ToggleSidebar, None),
        KeyBinding::new("f", Fullscreen, None),
        KeyBinding::new("f11", Fullscreen, None),
        KeyBinding::new("ctrl-n", NewWindow, None),
        KeyBinding::new("0", ResetZoom, None),
        KeyBinding::new("m", AddMarker, None),
        KeyBinding::new("c", CutPoint, None),
        KeyBinding::new("ctrl-z", UndoCut, None),
        // Outside the overview (a video open) Delete removes the piece at the playhead; the
        // Overview binding below wins there and deletes the selected file.
        KeyBinding::new("delete", RemovePiece, None),
        KeyBinding::new(".", FrameStep, None),
        KeyBinding::new(",", FrameBack, None),
        // The playing file, or the selected tile in the overview, into the folder's `.delete`.
        KeyBinding::new("v", TrashCurrent, None),
        // Bound after the global keys: same precedence, so the later (Overview) binding wins there,
        // and outside the overview (video open) these keys keep their playback meaning.
        KeyBinding::new("a", SelectLeft, Some("Overview")),
        KeyBinding::new("left", SelectLeft, Some("Overview")),
        KeyBinding::new("d", SelectRight, Some("Overview")),
        KeyBinding::new("right", SelectRight, Some("Overview")),
        KeyBinding::new("w", SelectUp, Some("Overview")),
        KeyBinding::new("up", SelectUp, Some("Overview")),
        KeyBinding::new("s", SelectDown, Some("Overview")),
        KeyBinding::new("down", SelectDown, Some("Overview")),
        KeyBinding::new("enter", PlaySelected, Some("Overview")),
        KeyBinding::new("space", PlaySelected, Some("Overview")),
        KeyBinding::new("f2", RenameSelected, Some("Overview")),
        KeyBinding::new("delete", DeleteSelected, Some("Overview")),
    ]);
    // While a name is edited these keys are typed (or ignored) instead of running app actions.
    // The field's own keys (enter, escape, backspace, delete, left, right) are bound by `text_input`.
    let typed = [
        "w", "s", "a", "d", "e", "q", "x", "b", "f", "c", "space", "pageup", "pagedown", "up", "down", "f2", "f11",
        "ctrl-o", "ctrl-n", "0", "m", ",", ".", "ctrl-z", "delete", "shift", "v",
    ];
    cx.bind_keys(typed.map(|k| KeyBinding::new(k, NoAction, Some(text_input::CONTEXT))));
    text_input::bind_keys(cx);
}

/// Inline name editing of one tile.
pub(crate) struct Rename {
    /// Tells this editor apart from a later one, so a slow commit only ever closes its own.
    id: u64,
    pub(crate) path: PathBuf,
    pub(crate) input: Entity<TextInput>,
    /// A commit is checking or renaming in the background; further commits wait for it.
    busy: bool,
    _events: Subscription,
}

/// Note editing of one marker, in the control bar.
pub(crate) struct MarkerEdit {
    pub(crate) id: i64,
    pub(crate) input: Entity<TextInput>,
    _events: Subscription,
}

/// A tick this close (px) to the pointer counts as hit.
const MARKER_HIT_PX: f32 = 6.;

/// Index of the tick nearest to `x` (px from the bar's left edge) within `MARKER_HIT_PX`. `ticks`
/// are (index, time on the bar's timeline) of the shown markers, `dur` that timeline's length.
fn nearest_marker(ticks: &[(usize, f64)], dur: f64, width: f32, x: f32) -> Option<usize> {
    if dur <= 0. || width <= 0. {
        return None;
    }
    let dist = |t: f64| (marker_frac(t, dur) * width - x).abs();
    let &(i, t) = ticks.iter().min_by(|a, b| dist(a.1).total_cmp(&dist(b.1)))?;
    (dist(t) <= MARKER_HIT_PX).then_some(i)
}

/// Position of a tick on the bar, 0 to 1.
pub(crate) fn marker_frac(t: f64, dur: f64) -> f32 {
    if dur > 0. { (t / dur).clamp(0., 1.) as f32 } else { 0. }
}

/// A bar control dragged with the left button: the seek bar or one of the sliders.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slider {
    Progress,
    Volume,
    Speed,
    /// The divider between the sidebar's folder list and the media grid.
    Split,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SidebarTab {
    Folders,
    Favorites,
}

pub struct Reel {
    focus: FocusHandle,
    player: Player,
    /// `None` = drive overview.
    pub(crate) dir: Option<PathBuf>,
    pub(crate) listing: Option<Listing>,
    pub(crate) list_error: Option<String>,
    /// Which files the grid lists: set by what was opened, switched in the top bar.
    pub(crate) kind: Kind,
    /// Latest folder request and the latest one applied; an older, slower result is dropped.
    nav_gen: u64,
    /// Folder tree of the sidebar (tree mode); its state outlives folder changes.
    pub(crate) tree: FolderTree,
    /// Folders whose children are being read right now.
    tree_loading: Vec<PathBuf>,
    /// The current folder still has to be revealed (ancestors load one after another).
    tree_reveal: bool,
    pub(crate) tree_scroll: UniformListScrollHandle,
    nav_done: u64,
    /// Set when the latest folder request takes longer than `LOADING_DELAY`.
    pub(crate) loading: Option<SharedString>,
    /// Decoded thumbnails of the shown folder; replaced (and so freed) on every folder change.
    pub(crate) image_cache: Entity<RetainAllImageCache>,
    /// Transient warning shown above the grid; cleared by the next successful action or a click.
    pub(crate) notice: Option<String>,
    /// Last failed settings save, also shown in the settings window; cleared by the next save.
    pub(crate) save_error: Option<String>,
    playing: Option<PathBuf>,
    pub(crate) sidebar_open: bool,
    pub(crate) sidebar_tab: SidebarTab,
    /// Window-space bounds of the sidebar area the split divides, refreshed every frame.
    pub(crate) side_bounds: Bounds<Pixels>,
    /// Split drag: pointer offset below the divider's top at grab time, and the split then.
    pub(crate) split_grab: (Pixels, f32),
    /// This window's settings window, if one was opened (it may have been closed since).
    pub(crate) settings_window: Option<AnyWindowHandle>,
    pub(crate) help_window: Option<AnyWindowHandle>,
    pub(crate) settings: Settings,
    pub(crate) settings_path: PathBuf,
    /// Last Windows integration result; `None` until the first check finished.
    pub(crate) integration_status: Option<String>,
    pub(crate) integration_busy: bool,
    /// Outcome of the last "Check for updates" in this window.
    pub(crate) update_status: Option<String>,
    pub(crate) update_busy: bool,
    pub(crate) status: Status,
    /// Logical width of the main media grid area, measured every frame.
    pub(crate) grid_width: f32,
    /// Set by Close: the grid is not laid out while a video plays, so its measure pass scrolls to the selection once the width is current.
    pub(crate) reveal_pending: bool,
    /// Keyboard selection in the main grid; reset on every folder change.
    pub(crate) selected: Option<usize>,
    pub(crate) grid_scroll: ScrollHandle,
    /// Window-space bounds of the seek bar and sliders, refreshed every frame.
    progress_bounds: Bounds<Pixels>,
    volume_bounds: Bounds<Pixels>,
    speed_bounds: Bounds<Pixels>,
    /// Auto-hide: the bar is revealed (only meaningful while auto-hide is active, see `auto_was`).
    pub(crate) bar_shown: bool,
    /// Mouse is over the control bar, judged from mouse moves against `bar_bounds`.
    pub(crate) bar_hover: bool,
    /// Window-space bounds of the control bar, refreshed every frame.
    pub(crate) bar_bounds: Bounds<Pixels>,
    /// Auto-hide state at the last render, to notice it switching on.
    auto_was: bool,
    /// Pending hide; dropping it cancels.
    hide_task: Option<Task<()>>,
    /// Left button went down on this control and is still held.
    pub(crate) drag: Option<Slider>,
    /// Last drag target and polls left until it is released, see `shown_pos`.
    scrub_hold: Option<(f64, u8)>,
    pub(crate) thumbs: Thumbs,
    pub(crate) renaming: Option<Rename>,
    rename_seq: u64,
    /// Rename commits and deletes still in the background, also renames whose editor was closed (Esc,
    /// folder change); no preview starts meanwhile, so its mpv never holds the file being renamed or deleted.
    commits_running: u32,
    /// A delete is in flight: Delete (key repeat, double press) must not start another.
    deleting: bool,
    /// Delete went down and has not come up: key repeat must not delete the next file too.
    delete_key_held: bool,
    /// Tile the context menu was opened on.
    menu_target: Option<PathBuf>,
    /// Hover preview, created on first use.
    preview: Option<Preview>,
    /// Main-grid tile the preview belongs to, its thumbnail rect (device px) and its timer;
    /// dropping the task cancels the pending start or the storyboard stepping.
    preview_target: Option<usize>,
    preview_rect: Option<(i32, i32, i32, i32)>,
    preview_task: Option<Task<()>>,
    /// Ctrl+wheel distance not yet turned into a zoom step, see `zoom_steps`.
    zoom_acc: f32,
    /// Pending zoom save; replacing it restarts the delay.
    zoom_save: Option<Task<()>>,
    /// Zoom and pan of the playing video; mpv has the same values.
    view: View,
    /// Window-space bounds of the video area in logical px, refreshed every frame.
    video_bounds: Bounds<Pixels>,
    /// Left button went down on the zoomed video; the last pointer position of the pan.
    pan_drag: Option<Point<Pixels>>,
    /// `None` when the database could not be opened; `store_error` says why.
    store: Option<Store>,
    store_error: Option<String>,
    /// Markers of the playing file, ordered by time.
    pub(crate) markers: Vec<Marker>,
    /// Marker under the pointer on the bar (its label shows below the bar).
    pub(crate) marker_hover: Option<i64>,
    pub(crate) marker_edit: Option<MarkerEdit>,
    /// Splits and removed pieces of the playing file, in memory only. While it has any, switching
    /// to another video is blocked; closing the window discards it.
    pub(crate) cuts: Edit,
    /// Piece (original time) under the pointer on the expanded bar or its label row.
    pub(crate) piece_hover: Option<(f64, f64)>,
    /// Set while the scissors button flashes red after a blocked switch; dropping it cancels the reset.
    pub(crate) cut_flash: Option<Task<()>>,
    /// Runs only while a file with removed pieces plays; dropping it stops it.
    cut_task: Option<Task<()>>,
    /// End of the last skipped range and when it was skipped: until the position leaves that
    /// range (or a second has passed) the seek is still landing and the tick must not repeat it.
    last_jump: Option<(f64, std::time::Instant)>,
    /// Bundled or next to the exe; a dev build may lack it, which only matters for saving cuts.
    ffmpeg: PathBuf,
    pub(crate) saving: Option<Saving>,
}

/// A running "Save cuts": ffmpeg writes a part file next to the target, then the files are moved.
pub(crate) struct Saving {
    job: CutJob,
    source: PathBuf,
    target: PathBuf,
    replace: bool,
    /// The removed pieces the job was started with, for shifting the markers.
    removed: Vec<(f64, f64)>,
    pub(crate) progress: f32,
    /// ffmpeg is done and the files are being moved: too late to cancel.
    pub(crate) finishing: bool,
    _poll: Task<()>,
}

/// How often a running save is checked.
const SAVE_POLL: Duration = Duration::from_millis(200);

impl Reel {
    pub fn new(player: Player, start_path: Option<PathBuf>, ffmpeg: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(250)).await;
                let alive = this.update(cx, |r, cx| r.refresh_status(cx));
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
        cx.observe_window_activation(window, |r, window, _| {
            if !window.is_window_active() {
                r.stop_preview();
            }
        })
        .detach();
        // The root gets focus from a click anywhere in reel outside the name field, which saves
        // an open rename. Deactivation (Alt+Tab, a toast, a popup or the settings window opening)
        // only blurs the field and keeps it open; the field's mouse-down never reaches the root.
        cx.on_focus(&focus, window, |r, window, cx| {
            r.commit_rename(window, cx);
            r.commit_marker_edit(window, cx);
        })
        .detach();
        let settings_path = settings::default_path();
        let settings = Settings::load(&settings_path);
        player.set_volume(settings.start_volume());
        let (store, store_error) = match Store::open(&store::default_path()) {
            Ok(s) => (Some(s), None),
            Err(e) => (None, Some(format!("Markers are disabled, the database cannot be opened: {e:#}"))),
        };
        let mut reel = Reel {
            focus,
            player,
            dir: None,
            listing: None,
            list_error: None,
            kind: Kind::Both,
            nav_gen: 0,
            tree: FolderTree::new(library::drives()),
            tree_loading: Vec::new(),
            tree_reveal: false,
            tree_scroll: UniformListScrollHandle::new(),
            nav_done: 0,
            loading: None,
            image_cache: RetainAllImageCache::new(cx),
            notice: None,
            save_error: None,
            playing: None,
            sidebar_open: !settings.sidebar_collapsed,
            sidebar_tab: SidebarTab::Folders,
            side_bounds: Bounds::default(),
            split_grab: (px(0.), 0.),
            settings_window: None,
            help_window: None,
            settings,
            settings_path,
            integration_status: None,
            integration_busy: false,
            update_status: None,
            update_busy: false,
            status: Status::default(),
            grid_width: 0.,
            reveal_pending: false,
            selected: None,
            grid_scroll: ScrollHandle::new(),
            progress_bounds: Bounds::default(),
            volume_bounds: Bounds::default(),
            speed_bounds: Bounds::default(),
            bar_shown: true,
            bar_hover: false,
            bar_bounds: Bounds::default(),
            view: View::default(),
            video_bounds: Bounds::default(),
            pan_drag: None,
            auto_was: false,
            hide_task: None,
            drag: None,
            scrub_hold: None,
            thumbs: Thumbs::new(thumbs::default_cache_dir()),
            renaming: None,
            rename_seq: 0,
            commits_running: 0,
            deleting: false,
            delete_key_held: false,
            menu_target: None,
            preview: None,
            preview_target: None,
            preview_rect: None,
            preview_task: None,
            zoom_acc: 0.,
            zoom_save: None,
            store,
            store_error,
            markers: Vec::new(),
            marker_hover: None,
            marker_edit: None,
            cuts: Edit::default(),
            piece_hover: None,
            cut_flash: None,
            cut_task: None,
            last_jump: None,
            ffmpeg,
            saving: None,
        };
        reel.notice = reel.store_error.clone();
        if let Some(p) = start_path {
            reel.open_path(p, window, cx);
        }
        reel
    }

    /// Opens a folder, or a media file's folder and plays the file. Anything else only sets a
    /// notice. The disk is read in the background, so a dead network drive never freezes the window.
    pub fn open_path(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.stop_preview();
        // A half-typed note survives a dropped file or folder.
        self.commit_marker_edit(window, cx);
        self.nav_gen += 1;
        let request = self.nav_gen;
        self.notice = None;
        let label: SharedString = path.display().to_string().into();
        let kind = self.kind;
        let task = cx.background_spawn(async move { library::open(&path, kind) });
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(LOADING_DELAY).await;
            let _ = this.update(cx, |r, cx| {
                if r.nav_gen == request && r.nav_done != request {
                    r.loading = Some(label);
                    cx.notify();
                }
            });
        })
        .detach();
        cx.spawn_in(window, async move |this, cx| {
            let opened = task.await;
            let _ = this.update_in(cx, |r, window, cx| {
                // The user navigated again meanwhile: that newer request wins.
                if r.nav_gen != request {
                    return;
                }
                r.nav_done = request;
                r.loading = None;
                match opened {
                    Opened::Rejected(msg) => r.notice = Some(msg),
                    // Opening a file would switch away from the video being cut; plain folders still open.
                    Opened::Folder { play: Some(_), .. } if r.blocked_by_cuts(cx) => {}
                    Opened::Folder { dir, listing, play, kind } => {
                        if r.playing.is_some() && kind != r.kind {
                            // The open file may not be of the new kind; a file to play replaces it anyway.
                            r.close_video(window);
                        }
                        r.kind = kind;
                        r.show_folder(Some(dir), Some(listing), window, cx);
                        if let Some(i) = r.listing.as_ref().and_then(|l| index_of(&l.files, play.as_deref())) {
                            r.play(i, window, cx);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn new_window(&mut self, _: &NewWindow, _: &mut Window, cx: &mut Context<Self>) {
        // A separate process, so every window is an independent instance.
        if let Err(e) = std::env::current_exe().and_then(|exe| std::process::Command::new(exe).spawn()) {
            self.notice = Some(format!("Cannot start a new window: {e}"));
            cx.notify();
        }
    }

    pub(crate) fn is_playing(&self) -> bool {
        self.playing.is_some()
    }

    /// Shows a loaded folder, or the drive overview for `None`.
    fn show_folder(
        &mut self,
        dir: Option<PathBuf>,
        listing: Option<io::Result<Listing>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.stop_preview();
        // The editor's tile goes with the old listing. A pending commit still finishes and
        // reports through the notice.
        if self.renaming.is_some() {
            self.end_rename(window, cx);
        }
        self.listing = None;
        self.list_error = None;
        self.notice = None;
        self.image_cache = RetainAllImageCache::new(cx);
        self.selected = None;
        self.grid_scroll.set_offset(point(px(0.), px(0.)));
        match listing {
            Some(Ok(l)) => {
                self.thumbs.request(l.files.clone());
                self.listing = Some(l);
            }
            Some(Err(e)) => {
                self.thumbs.request(Vec::new());
                let d = dir.as_deref().unwrap_or(Path::new(""));
                self.list_error = Some(format!("Cannot read {}: {e}", d.display()));
            }
            None => self.thumbs.request(Vec::new()),
        }
        self.dir = dir;
        if self.settings.nav_mode == NavMode::Tree {
            self.reveal_current(cx);
            if let (Some(d), Some(l)) = (&self.dir, &self.listing) {
                self.tree.set_children(d, l.dirs.clone());
            }
        }
    }

    /// Expands the tree down to the current folder, loading unknown ancestors one by one.
    pub(crate) fn reveal_current(&mut self, cx: &mut Context<Self>) {
        self.tree_reveal = true;
        self.continue_reveal(cx);
    }

    fn continue_reveal(&mut self, cx: &mut Context<Self>) {
        if !self.tree_reveal {
            return;
        }
        let next = self.dir.as_deref().and_then(|d| self.tree.reveal(d).into_iter().next());
        match next {
            Some(p) => self.load_tree_children(p, cx),
            None => {
                self.tree_reveal = false;
                let at = self.dir.as_deref().and_then(|d| self.tree.rows().iter().position(|r| same_dir(&r.path, d)));
                if let Some(i) = at {
                    self.tree_scroll.scroll_to_item(i, ScrollStrategy::Nearest);
                }
            }
        }
    }

    pub(crate) fn tree_toggle(&mut self, path: &Path, cx: &mut Context<Self>) {
        if let Some(p) = self.tree.toggle(path) {
            self.load_tree_children(p, cx);
        }
        cx.notify();
    }

    /// Reads the subfolders in the background. A failure collapses the node again (children
    /// stay unknown), so the next click retries.
    fn load_tree_children(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if self.tree_loading.iter().any(|p| same_dir(p, &path)) {
            return;
        }
        self.tree_loading.push(path.clone());
        let read = path.clone();
        let task = cx.background_spawn(async move { library::list_dir(&read, Kind::Both).map(|l| l.dirs) });
        cx.spawn(async move |this, cx| {
            let dirs = task.await;
            let _ = this.update(cx, |r, cx| {
                r.tree_loading.retain(|p| !same_dir(p, &path));
                match dirs {
                    Ok(dirs) => r.tree.set_children(&path, dirs),
                    Err(_) => {
                        r.tree.load_failed(&path);
                        // The reveal cannot get past this folder; asking again would loop.
                        r.tree_reveal = false;
                    }
                }
                r.continue_reveal(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Parent folder; from a drive root back to the drive overview.
    // ponytail: based on the folder shown, so two quick presses during a slow load go up once.
    pub(crate) fn go_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.dir.as_deref().map(Path::parent) {
            Some(Some(parent)) => self.open_path(parent.to_path_buf(), window, cx),
            Some(None) => {
                // The overview needs no disk access; it also cancels a pending folder load.
                self.nav_gen += 1;
                self.nav_done = self.nav_gen;
                self.loading = None;
                self.show_folder(None, None, window, cx);
            }
            None => {}
        }
        cx.notify();
    }

    fn close_video(&mut self, window: &mut Window) {
        self.player.stop();
        self.playing = None;
        self.marker_edit = None;
        self.marker_hover = None;
        self.markers.clear();
        self.cuts = Edit::default();
        self.piece_hover = None;
        self.cut_task = None;
        self.view = View::default();
        if window.is_fullscreen() {
            window.toggle_fullscreen();
        }
        window.set_window_title("reel");
    }

    /// Index of the playing file in the shown folder; `None` after browsing elsewhere.
    pub(crate) fn current(&self) -> Option<usize> {
        index_of(&self.listing.as_ref()?.files, self.playing.as_deref())
    }

    pub(crate) fn play(&mut self, idx: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.listing.as_ref().and_then(|l| l.files.get(idx)).cloned() else { return };
        if self.blocked_by_cuts(cx) {
            return;
        }
        self.commit_marker_edit(window, cx);
        self.stop_preview();
        self.scrub_hold = None;
        if let Some(v) = self.settings.volume_for_new_video() {
            self.player.set_volume(v);
        }
        let ok = self.player.load(&path);
        self.view = View::default();
        self.status = self.player.status();
        if ok {
            window.set_window_title(&format!("{} - reel", file_name(&path)));
            self.playing = Some(path);
            self.marker_hover = None;
            self.notice = None;
            self.reload_markers();
            self.cuts = Edit::default();
            self.piece_hover = None;
            self.ensure_cut_timer(cx);
        } else {
            // The control bar is hidden while the grid shows, so surface the error there.
            self.notice = self.status.error.clone();
        }
    }

    fn step(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        let len = self.listing.as_ref().map_or(0, |l| l.files.len());
        let current = self.current();
        if let Some(i) = step_index(len, current, delta)
            && Some(i) != current
        {
            self.play(i, window, cx);
        }
    }

    /// While a folder loads, `listing` and `selected` still belong to the previous folder.
    fn selection_live(&self) -> bool {
        self.nav_gen == self.nav_done
    }

    fn move_selection(&mut self, dir: Dir, cx: &mut Context<Self>) {
        if !self.selection_live() {
            return;
        }
        let len = self.listing.as_ref().map_or(0, |l| l.files.len());
        self.selected = grid_step(len, browser::main_columns(self), self.selected, dir);
        // The grid layout is unchanged, so last frame's cell bounds are current.
        let lead = browser::grid_lead(self);
        if let Some(b) = self.selected.and_then(|i| self.grid_scroll.bounds_for_item(lead + i)) {
            let (view, off) = (self.grid_scroll.bounds(), self.grid_scroll.offset());
            let pad = browser::GRID_PAD;
            let y = reveal_offset(off.y.into(), view.top().into(), view.bottom().into(), b.top().into(), b.bottom().into(), pad);
            self.grid_scroll.set_offset(point(off.x, px(y)));
        }
        cx.notify();
    }

    /// After a layout change (zoom) the cell bounds are only known in the next frame, which
    /// `scroll_to_item` waits for; it scrolls the cell flush to the edge.
    fn reveal_selection(&mut self, cx: &mut Context<Self>) {
        if let Some(i) = self.selected {
            self.grid_scroll.scroll_to_item(browser::grid_lead(self) + i);
        }
        cx.notify();
    }

    /// Tile context menu at the cursor (window coordinates), as a popup so it may cover the video.
    pub(crate) fn open_tile_menu(&mut self, path: PathBuf, pos: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        self.stop_preview();
        // A right-click is a click outside the field: it saves an open rename now, before the
        // popup deactivates the window (so the menu's "Rename" finds no editor in the way).
        self.commit_rename(window, cx);
        self.menu_target = Some(path);
        // F2 and Delete only work in the overview.
        let overview = !self.is_playing();
        let items = vec![
            Entry::item("Rename", overview.then_some("F2"), RenameClicked),
            Entry::item("Delete", overview.then_some("Del"), DeleteClicked),
        ];
        let menu_size = size(px(menu::WIDTH), menu::height(&items));
        let target = window.window_handle();
        let anchor = Bounds::new(pos, size(px(0.), px(0.)));
        popup::open(cx, window, anchor, menu_size, |w, cx| Menu::new(items, target, w, cx));
    }

    /// Turns the tile name into a text field with the base name selected.
    fn start_rename(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.stop_preview();
        let shown = self.listing.as_ref().is_some_and(|l| index_of(&l.files, Some(&path)).is_some());
        if self.renaming.is_some() || !self.selection_live() || !shown {
            return;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()).map(str::to_owned) else {
            self.notice = Some("This file name cannot be edited in reel".into());
            cx.notify();
            return;
        };
        let base = path.file_stem().and_then(|s| s.to_str()).map_or(name.len(), str::len);
        let input = cx.new(|cx| TextInput::new(name, 0..base, cx));
        let focus = input.read(cx).focus_handle(cx);
        let events = cx.subscribe_in(&input, window, |r, _, ev: &InputEvent, window, cx| match ev {
            InputEvent::Submit => r.commit_rename(window, cx),
            InputEvent::Cancel => r.end_rename(window, cx),
        });
        window.focus(&focus, cx);
        self.rename_seq += 1;
        self.renaming = Some(Rename { id: self.rename_seq, path, input, busy: false, _events: events });
        cx.notify();
    }

    fn end_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Dropped first, so the blur below does not commit.
        self.renaming = None;
        // An invalid-name warning is stale once editing ends; a failed rename sets its own after this.
        self.notice = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Checks the name and renames in the background; an invalid name keeps the field open.
    fn commit_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(r) = self.renaming.as_mut().filter(|r| !r.busy) else { return };
        let old = r.path.clone();
        let name = r.input.read(cx).text().to_owned();
        if old.file_name().and_then(|n| n.to_str()) == Some(name.as_str()) {
            self.end_rename(window, cx);
            return;
        }
        r.busy = true;
        let id = r.id;
        self.commits_running += 1;
        self.stop_preview();
        let dir = old.parent().map(Path::to_path_buf).unwrap_or_default();
        cx.spawn_in(window, async move |this, cx| {
            let check = cx.background_spawn({
                let old = old.clone();
                async move { library::validate_new_name(&dir, &old, &name) }
            });
            let target = match check.await {
                Ok(t) => t,
                Err(msg) => {
                    let _ = this.update_in(cx, |r, window, cx| r.keep_editing(id, &old, msg, window, cx));
                    return;
                }
            };
            // mpv holds the file open while playing, so it lets go first.
            let Ok(resume) = this.update(cx, |r, _| r.release_playing(&old)) else { return };
            let res = cx
                .background_spawn({
                    let (old, target) = (old.clone(), target.clone());
                    async move { library::rename_file(&old, &target) }
                })
                .await;
            let _ = this.update_in(cx, |r, window, cx| r.finish_rename(id, old, target, res, resume, window, cx));
        })
        .detach();
    }

    fn keep_editing(&mut self, id: u64, old: &Path, msg: String, window: &mut Window, cx: &mut Context<Self>) {
        self.commits_running -= 1;
        if let Some(r) = self.renaming.as_mut().filter(|r| r.id == id) {
            r.busy = false;
            let focus = r.input.read(cx).focus_handle(cx);
            window.focus(&focus, cx);
            self.notice = Some(msg);
        } else {
            // Its editor was closed meanwhile (Esc, folder change): nothing was renamed.
            self.notice = Some(format!("{} was not renamed: {msg}", file_name(old)));
        }
        cx.notify();
    }

    /// Stops `path` if it is the playing file and returns the position and pause state to
    /// continue with.
    fn release_playing(&mut self, path: &Path) -> Option<(f64, bool)> {
        (self.playing.as_deref() == Some(path)).then(|| {
            self.player.stop();
            (self.status.pos, self.status.paused)
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn finish_rename(
        &mut self,
        id: u64,
        old: PathBuf,
        target: PathBuf,
        res: io::Result<()>,
        resume: Option<(f64, bool)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.commits_running -= 1;
        // The listing is re-sorted below, so a preview's tile index would point at another file.
        self.stop_preview();
        // A newer editor (opened after Esc) stays open.
        if self.renaming.as_ref().is_some_and(|r| r.id == id) {
            self.end_rename(window, cx);
        }
        // Nothing to resume when another file was started meanwhile.
        let resume = resume.filter(|_| self.playing.as_deref() == Some(old.as_path()));
        let reload = match res {
            Ok(()) => {
                self.notice = None;
                if let Some(store) = &self.store
                    && let Err(e) = store.rename(&old, &target)
                {
                    self.notice = Some(format!("Markers of {} were not moved: {e:#}", file_name(&old)));
                }
                if self.listing.as_ref().is_some_and(|l| index_of(&l.files, Some(&old)).is_some()) {
                    self.swap_in_listing(Some(&old), &target);
                }
                target
            }
            Err(e) => {
                self.notice = Some(format!("Cannot rename {}: {e}", file_name(&old)));
                old
            }
        };
        if let Some((pos, paused)) = resume {
            if self.player.load_at(&reload, pos, paused) {
                window.set_window_title(&format!("{} - reel", file_name(&reload)));
                self.view = View::default();
                self.playing = Some(reload);
            } else {
                self.status = self.player.status();
                self.notice = self.status.error.clone();
            }
        }
        // Cuts stay: it is still the same video.
        self.reload_markers();
        cx.notify();
    }

    /// "Delete" in the tile menu and the Delete key: to the recycle bin at once (it is undoable);
    /// on a drive without one a popup asks first.
    /// True when the delete started at once.
    fn request_delete(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.deleting {
            return false;
        }
        if cutter::has_recycle_bin(&path) {
            self.delete_file(path, window, cx);
            return true;
        }
        self.stop_preview();
        let size = save_dialog::CONFIRM_SIZE;
        let view = window.viewport_size();
        let corner = point((view.width - size.width) / 2., (view.height - size.height) / 2.);
        let (reel, target) = (cx.entity().downgrade(), window.window_handle());
        popup::open(cx, window, Bounds::new(corner, gpui::size(px(0.), px(0.))), size, |w, cx| {
            ConfirmDelete::new(reel, target, path, w, cx)
        });
        false
    }

    /// Moves `path` to the recycle bin in the background; mpv lets go of it first.
    pub(crate) fn delete_file(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.discard_file(path, false, window, cx);
    }

    /// V: the playing file, else the selected tile of the overview, into `.delete` in its folder.
    fn trash_current(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let path = match &self.playing {
            Some(p) => Some(p.clone()),
            None => self.selected.filter(|_| self.selection_live()).and_then(|i| self.listing.as_ref()?.files.get(i).cloned()),
        };
        if let Some(p) = path {
            self.discard_file(p, true, window, cx);
        }
    }

    /// Takes `path` out of the folder, to the recycle bin or (`to_trash_dir`) into `.delete`
    /// next to it, in the background; mpv lets go of it first.
    fn discard_file(&mut self, path: PathBuf, to_trash_dir: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.deleting {
            return;
        }
        // Deleting the playing file would switch to the next one.
        if self.playing.as_ref() == Some(&path) && self.blocked_by_cuts(cx) {
            return;
        }
        if self.saving.as_ref().is_some_and(|s| s.source == path) {
            self.notice = Some(format!("{} is being cut: wait for the save or cancel it", file_name(&path)));
            cx.notify();
            return;
        }
        if self.renaming.as_ref().is_some_and(|r| r.path == path) {
            self.end_rename(window, cx);
        }
        // mpv stops the preview asynchronously: retry while it lets go.
        let previewing = self.preview_target.is_some();
        self.stop_preview();
        self.deleting = true;
        self.commits_running += 1;
        let resume = self.release_playing(&path);
        let (cache, file, was_playing) = (self.thumbs.cache_dir().to_path_buf(), path.clone(), resume.is_some() || previewing);
        let task = cx.background_spawn(async move {
            // Before the file goes: the cache key needs its size and time.
            let cached = thumbs::cache_files(&cache, &file);
            // Retried only while mpv lets go: a file locked elsewhere fails in one try (the shell itself takes
            // seconds per try on a locked file).
            if to_trash_dir {
                // The markers stay with the path; a moved file is gone from reel like a deleted one.
                let mut tries = if was_playing { 10 } else { 1 };
                while let Err(e) = library::move_to_trash_dir(&file) {
                    tries -= 1;
                    if tries == 0 || e.raw_os_error() != Some(32) {
                        return Err(format!("cannot move it to {}: {e}", library::TRASH_DIR));
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
            } else if was_playing {
                cutter::recycle_when_free(&file)?;
            } else {
                cutter::recycle(&file).map_err(|e| format!("{e:#}"))?;
            }
            for f in cached {
                let _ = std::fs::remove_file(f);
            }
            Ok(())
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |r, window, cx| r.deleted(path, res, resume, window, cx));
        })
        .detach();
    }

    fn deleted(&mut self, path: PathBuf, res: Result<(), String>, resume: Option<(f64, bool)>, window: &mut Window, cx: &mut Context<Self>) {
        self.commits_running -= 1;
        self.deleting = false;
        cx.notify();
        // Only while the user is still on it: a video picked meanwhile stays.
        let resume = resume.filter(|_| self.playing.as_deref() == Some(path.as_path()));
        if let Err(e) = res {
            self.notice = Some(format!("Cannot delete {}: {e}", file_name(&path)));
            if let Some((pos, paused)) = resume
                && !self.player.load_at(&path, pos, paused)
            {
                self.status = self.player.status();
                self.notice = self.status.error.clone();
            }
            return;
        }
        self.notice = None;
        if let Some(store) = &self.store
            && let Err(e) = store.delete_markers(&path)
        {
            self.notice = Some(format!("Deleted {}, but its markers were not removed: {e:#}", file_name(&path)));
        }
        self.thumbs.forget(&path);
        let at = self.remove_from_listing(&path);
        if resume.is_some() {
            // The next file now sits where the deleted one was.
            match at.filter(|&i| self.listing.as_ref().is_some_and(|l| i < l.files.len())) {
                Some(i) => self.play(i, window, cx),
                None => self.close_video(window),
            }
        }
    }

    /// Takes `path` out of the shown listing; the selection stays on the same place. Its old index.
    fn remove_from_listing(&mut self, path: &Path) -> Option<usize> {
        let l = self.listing.as_mut()?;
        let i = index_of(&l.files, Some(path))?;
        l.files.remove(i);
        self.selected = match self.selected {
            Some(s) if s > i => Some(s - 1),
            Some(s) if s == i => (!l.files.is_empty()).then(|| s.min(l.files.len() - 1)),
            other => other,
        };
        self.thumbs.request(l.files.clone());
        Some(i)
    }

    /// Replaces `old` (if given and listed) with `new` in the shown folder's listing, when `new` is in that folder.
    fn swap_in_listing(&mut self, old: Option<&Path>, new: &Path) {
        let kind = self.kind;
        let Some(l) = &mut self.listing else { return };
        let selected = self.selected.and_then(|s| l.files.get(s).cloned());
        if let Some(i) = old.and_then(|o| index_of(&l.files, Some(o))) {
            l.files.remove(i);
        }
        let here = self.dir.as_deref().is_some_and(|d| new.parent().is_some_and(|p| same_dir(p, d)));
        if here && kind.accepts(new) && index_of(&l.files, Some(new)).is_none() {
            l.files.push(new.to_path_buf());
            library::sort_by_name(&mut l.files);
        }
        let selected = selected.map(|p| if Some(p.as_path()) == old { new.to_path_buf() } else { p });
        self.selected = index_of(&l.files, selected.as_deref());
        // The cache key includes the path, so the new name gets its thumbnail and duration anew.
        self.thumbs.request(l.files.clone());
    }

    /// Markers of the playing file from the database; a read error shows as a notice.
    fn reload_markers(&mut self) {
        self.markers = match (&self.store, &self.playing) {
            (Some(store), Some(path)) => store.markers(path).unwrap_or_else(|e| {
                self.notice = Some(format!("Markers not loaded: {e:#}"));
                Vec::new()
            }),
            _ => Vec::new(),
        };
    }

    /// While the playing video has splits or removed pieces, switching away is refused: a notice
    /// and the scissors button flashes red for `CUT_FLASH`. True when blocked.
    pub(crate) fn blocked_by_cuts(&mut self, cx: &mut Context<Self>) -> bool {
        if self.playing.is_none() || !self.cuts.is_dirty() {
            return false;
        }
        self.notice = Some("Save or discard the cuts first".into());
        self.cut_flash = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(CUT_FLASH).await;
            let _ = this.update(cx, |r, cx| {
                r.cut_flash = None;
                cx.notify();
            });
        }));
        cx.notify();
        true
    }

    /// Cut edits wait for a running save: it works from the state it was started with and the
    /// saved file replaces that state.
    fn can_edit_cuts(&mut self, cx: &mut Context<Self>) -> bool {
        if self.playing.is_none() {
            return false;
        }
        if self.saving.is_some() {
            self.notice = Some("A save is running: wait for it or cancel it".into());
            cx.notify();
            return false;
        }
        true
    }

    fn cuts_changed(&mut self, cx: &mut Context<Self>) {
        self.piece_hover = None;
        self.ensure_cut_timer(cx);
        cx.notify();
    }

    /// The playhead in original time. While scrubbing or right after a seek the owner sees
    /// `status.pos`, mpv may still lag.
    fn playhead(&self) -> f64 {
        if self.drag == Some(Slider::Progress) || self.scrub_hold.is_some() {
            self.status.pos
        } else {
            self.player.time_pos().unwrap_or(self.status.pos)
        }
    }

    /// Scissors and `C`: a split point at the playhead.
    fn cut_point(&mut self, cx: &mut Context<Self>) {
        if !self.can_edit_cuts(cx) {
            return;
        }
        let t = self.playhead();
        if self.cuts.split(t, self.status.dur) {
            self.cuts_changed(cx);
        }
    }

    /// Undo button and Ctrl+Z: takes back the last split or removal.
    fn undo_cut(&mut self, cx: &mut Context<Self>) {
        if self.can_edit_cuts(cx) && self.cuts.can_undo() {
            self.cuts.undo();
            self.cuts_changed(cx);
        }
    }

    /// Discard button: all splits and removals go at once, without the undo steps.
    fn discard_cuts(&mut self, cx: &mut Context<Self>) {
        if self.can_edit_cuts(cx) && self.cuts.is_dirty() {
            self.cuts.discard();
            self.notice = None;
            self.cuts_changed(cx);
        }
    }

    /// Removes the piece containing `t` (original time); the playhead goes to the start of the
    /// next remaining piece, or of the previous one at the end.
    pub(crate) fn remove_piece(&mut self, t: f64, cx: &mut Context<Self>) {
        if !self.can_edit_cuts(cx) {
            return;
        }
        let dur = self.status.dur;
        // The playhead may sit in a removed piece for a moment, until the skip timer moves it.
        let Some((start, end)) = self.cuts.piece_at(t, dur) else { return };
        if !self.cuts.remove_piece_at(t, dur) {
            self.notice = Some(if self.cuts.splits.is_empty() {
                "Set split points first (C or the scissors)".into()
            } else {
                "The last remaining piece cannot be removed".into()
            });
            cx.notify();
            return;
        }
        // Away from the playhead, it stays where it is.
        let head = self.playhead();
        if start <= head && head < end {
            let at = self.cuts.next_start(end, dur);
            self.seek_abs(at);
        }
        self.notice = None;
        self.cuts_changed(cx);
    }

    /// Undo is possible: the undo button is enabled.
    pub(crate) fn can_undo_cuts(&self) -> bool {
        self.playing.is_some() && self.cuts.can_undo()
    }

    /// Splits or removals exist: the discard button is enabled.
    pub(crate) fn has_cuts(&self) -> bool {
        self.playing.is_some() && self.cuts.is_dirty()
    }

    /// At least one piece is removed: "Save cuts" is enabled.
    pub(crate) fn can_save_cuts(&self) -> bool {
        self.playing.is_some() && self.cuts.can_save()
    }

    /// Edited-timeline duration: the bar's length and the time text's total.
    pub(crate) fn edited_dur(&self) -> f64 {
        self.cuts.edited_duration(self.status.dur)
    }

    /// Bar fraction of original time `t`.
    pub(crate) fn bar_frac(&self, t: f64) -> f32 {
        marker_frac(self.cuts.to_edited(t), self.edited_dur())
    }

    /// Original time under window x on the seek bar.
    fn time_at_x(&self, x: Pixels) -> Option<f64> {
        let b = self.progress_bounds;
        if self.status.dur <= 0. || b.size.width <= px(0.) {
            return None;
        }
        let frac = f64::from(((x - b.left()) / b.size.width).clamp(0., 1.));
        Some(self.cuts.to_original(frac * self.edited_dur()))
    }

    /// Width of the seek bar in logical px, from the last frame.
    pub(crate) fn progress_width(&self) -> f32 {
        f32::from(self.progress_bounds.size.width)
    }

    /// Pointer moved: which piece the bar highlights (only with splits, only on the expanded bar
    /// and its label row, where the trash button sits).
    fn hover_piece(&mut self, pos: Point<Pixels>, cx: &mut Context<Self>) {
        let b = self.progress_bounds;
        let zone = Bounds::new(b.origin, size(b.size.width, b.size.height + px(controls::LABEL_H)));
        let expanded = self.is_playing() && self.bar_visible() && !self.cuts.splits.is_empty();
        let hit = expanded
            .then(|| zone.contains(&pos).then(|| self.time_at_x(pos.x)).flatten())
            .flatten()
            .and_then(|t| self.cuts.piece_at(t, self.status.dur));
        if hit != self.piece_hover {
            self.piece_hover = hit;
            cx.notify();
        }
    }

    /// One frame forward or back (pauses). The next split lands on that frame.
    fn frame_step(&mut self, back: bool, cx: &mut Context<Self>) {
        if self.playing.is_none() {
            return;
        }
        // A seek still settling would make the next split use its target instead of this frame.
        self.scrub_hold = None;
        self.player.frame_step(back);
        // Paused, so the skip timer is idle: a step into a removed piece must not show its frames.
        if let Some(t) = self.player.time_pos().and_then(|t| step_out(&self.cuts.removed, t, back)) {
            self.seek_abs(t);
        }
        self.refresh_status(cx);
    }

    /// The save dialog, centered over the window.
    fn open_save_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving.is_some() {
            self.notice = Some("A save is already running".into());
            cx.notify();
            return;
        }
        let Some(source) = self.playing.clone().filter(|_| self.can_save_cuts()) else { return };
        self.commit_marker_edit(window, cx);
        let recycle_bin = cutter::has_recycle_bin(&source);
        let size = save_dialog::size(recycle_bin);
        let view = window.viewport_size();
        let corner = point((view.width - size.width) / 2., (view.height - size.height) / 2.);
        let (reel, target) = (cx.entity().downgrade(), window.window_handle());
        popup::open(cx, window, Bounds::new(corner, gpui::size(px(0.), px(0.))), size, |w, cx| {
            SaveDialog::new(reel, target, source, recycle_bin, w, cx)
        });
    }

    /// Starts ffmpeg for the dialog's choice; `target` is validated already.
    pub(crate) fn start_save(&mut self, source: PathBuf, target: PathBuf, replace: bool, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        if self.saving.is_some() || self.playing.as_ref() != Some(&source) {
            self.notice = Some("Cuts not saved: another video was opened meanwhile".into());
            return;
        }
        let dur = self.status.dur;
        let removed = self.cuts.removed.clone();
        // The remaining pieces, adjacent ones joined: fewer parts for ffmpeg to concatenate.
        let keep = keep_segments(&removed, dur);
        if keep.is_empty() {
            self.notice = Some("Cuts not saved: they cover the whole video".into());
            return;
        }
        let total = keep.iter().map(|(s, e)| e - s).sum();
        let args = ffmpeg_args(&source, &target, &keep, self.player.has_audio());
        let job = match CutJob::start(&self.ffmpeg, &args, &target, total) {
            Ok(j) => j,
            Err(e) => {
                self.notice = Some(format!("Cuts not saved: {e:#}"));
                return;
            }
        };
        let poll = cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(SAVE_POLL).await;
                if !matches!(this.update_in(cx, |r, window, cx| r.save_tick(window, cx)), Ok(true)) {
                    break;
                }
            }
        });
        self.notice = None;
        self.saving = Some(Saving { job, source, target, replace, removed, progress: 0., finishing: false, _poll: poll });
    }

    /// Dropping the job kills ffmpeg and deletes its part file.
    fn cancel_save(&mut self, cx: &mut Context<Self>) {
        if self.saving.as_ref().is_some_and(|s| !s.finishing) {
            self.saving = None;
            cx.notify();
        }
    }

    /// One check of the running save; `false` once polling can stop.
    fn save_tick(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        cx.notify();
        let Some(s) = self.saving.as_mut().filter(|s| !s.finishing) else { return false };
        s.progress = s.job.progress();
        match s.job.poll() {
            None => true,
            Some(Err(msg)) => {
                self.notice = Some(format!("Cuts not saved: {msg}"));
                self.saving = None;
                false
            }
            Some(Ok(part)) => {
                s.finishing = true;
                self.move_saved(part, window, cx);
                false
            }
        }
    }

    /// ffmpeg is done: for a replace the original goes to the recycle bin (mpv lets go of it first),
    /// then the part file takes the target name. Off the UI thread, both may wait for a file lock.
    fn move_saved(&mut self, part: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = &self.saving else { return };
        let (source, target, replace) = (s.source.clone(), s.target.clone(), s.replace);
        self.stop_preview();
        let resume = if replace { self.release_playing(&source) } else { None };
        // A changed extension means another name: the part takes it first, so a file that appeared
        // meanwhile cannot fail the rename after the original is already gone.
        let same_name = source.to_string_lossy().to_lowercase() == target.to_string_lossy().to_lowercase();
        let task = cx.background_spawn(async move {
            let recycle = cutter::recycle_when_free;
            let rename = |part: &Path| library::rename_file(part, &target).map_err(|e| format!("cannot create {}: {e}", target.display()));
            if !replace {
                return rename(&part).inspect_err(|_| drop(std::fs::remove_file(&part))).map(|()| None).map_err(|e| (e, false));
            }
            if same_name {
                recycle(&source).inspect_err(|_| drop(std::fs::remove_file(&part))).map_err(|e| (e, false))?;
                // The original is in the recycle bin now: the cut must not be lost too.
                return rename(&part)
                    .map(|()| None)
                    .map_err(|e| (format!("{e}; the cut is kept as {} and the original is in the recycle bin", part.display()), true));
            }
            rename(&part).inspect_err(|_| drop(std::fs::remove_file(&part))).map_err(|e| (e, false))?;
            Ok(recycle(&source).err().map(|e| format!("the original could not be moved to the recycle bin: {e}")))
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |r, window, cx| r.saved(res, resume, window, cx));
        })
        .detach();
    }

    /// Carries the markers over, refreshes the listing and plays the cut file where the original was.
    fn saved(&mut self, res: Result<Option<String>, (String, bool)>, resume: Option<(f64, bool)>, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        let Some(s) = self.saving.take() else { return };
        // A replace stopped the original; a new file continues only if the original is still playing.
        // Both only while the user is still on the original: a video picked meanwhile stays.
        let on_source = self.playing.as_ref() == Some(&s.source);
        let resume = resume.filter(|_| on_source);
        let at = resume.or_else(|| on_source.then_some((self.status.pos, self.status.paused)));
        let kept_original = match res {
            Ok(warn) => warn,
            Err((msg, recycled)) => {
                self.notice = Some(format!("Cuts not saved: {msg}"));
                if recycled {
                    // The original is gone from its path: nothing to play again.
                    self.close_video(window);
                } else if let Some((pos, paused)) = resume {
                    // Nothing else holds the cuts: a failed save must not lose them.
                    let cuts = std::mem::take(&mut self.cuts);
                    self.load_again(s.source, pos, paused, window, cx);
                    if self.playing.is_some() {
                        self.cuts = cuts;
                        self.ensure_cut_timer(cx);
                    }
                }
                return;
            }
        };
        self.notice = Some(match &kept_original {
            Some(w) => format!("Saved {}, but {w}", file_name(&s.target)),
            None => format!("Saved {}", file_name(&s.target)),
        });
        if let Some(store) = &self.store
            && let Err(e) = store.copy_markers_shifted(&s.source, &s.target, &s.removed)
        {
            self.notice = Some(format!("Saved {}, but its markers were not carried over: {e:#}", file_name(&s.target)));
        }
        self.swap_in_listing((s.replace && kept_original.is_none()).then_some(s.source.as_path()), &s.target);
        if let Some((pos, paused)) = at {
            self.load_again(s.target, shift_time(&s.removed, pos).unwrap_or_else(|| edited_pos(&s.removed, pos)), paused, window, cx);
        }
    }

    /// Plays `path` in place of the current file, as after a rename or a save.
    fn load_again(&mut self, path: PathBuf, pos: f64, paused: bool, window: &mut Window, cx: &mut Context<Self>) {
        // A note being typed belongs to the old file's markers: save it before they reload.
        self.commit_marker_edit(window, cx);
        if self.player.load_at(&path, pos, paused) {
            window.set_window_title(&format!("{} - reel", file_name(&path)));
            self.view = View::default();
            self.playing = Some(path);
        } else {
            self.status = self.player.status();
            self.notice = self.status.error.clone();
            self.playing = None;
        }
        self.marker_hover = None;
        self.marker_edit = None;
        self.reload_markers();
        self.cuts = Edit::default();
        self.piece_hover = None;
        self.ensure_cut_timer(cx);
    }

    /// Removed pieces, which playback jumps over.
    pub(crate) fn skip_ranges(&self) -> &[(f64, f64)] {
        &self.cuts.removed
    }

    /// `t`, or the end of the removed piece containing it.
    fn skip_to(&self, t: f64) -> f64 {
        skip_target(self.skip_ranges(), t).unwrap_or(t)
    }

    /// Relative seek of `d` seconds of the edited timeline, so it steps over removed pieces as if
    /// they were not there.
    fn seek_rel(&mut self, d: f64) {
        if self.cuts.removed.is_empty() {
            self.player.seek(d);
            return;
        }
        let v = self.cuts.to_edited(self.playhead()) + d;
        self.seek_abs(self.cuts.to_original(v.clamp(0., self.edited_dur())));
    }

    fn cut_wanted(&self) -> bool {
        self.playing.is_some() && !self.cuts.removed.is_empty() && !self.player.is_paused()
    }

    /// Starts the skip timer when a file with removed pieces plays; it ends itself when that stops.
    fn ensure_cut_timer(&mut self, cx: &mut Context<Self>) {
        if self.cut_task.is_some() || !self.cut_wanted() {
            return;
        }
        self.cut_task = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(CUT_POLL).await;
                let go = this.update(cx, |r, cx| {
                    let go = r.cut_tick(cx);
                    if !go {
                        r.cut_task = None;
                    }
                    go
                });
                if !matches!(go, Ok(true)) {
                    break;
                }
            }
        }));
    }

    /// One check of the position; `false` once the timer is no longer needed.
    fn cut_tick(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.cut_wanted() {
            return false;
        }
        // A scrub skips through `seek_abs` itself; mpv's position still lags behind it here.
        if self.drag == Some(Slider::Progress) {
            return true;
        }
        let Some(t) = self.player.time_pos() else { return true };
        let target = skip_target(self.skip_ranges(), t);
        let settling = target.is_some() && self.last_jump.is_some_and(|(end, at)| Some(end) == target && at.elapsed() < CUT_JUMP_SETTLE);
        if target.is_some() && !settling {
            self.seek_abs(t);
            cx.notify();
        }
        true
    }

    fn marker_failed(&mut self, what: &str, e: anyhow::Error) {
        self.notice = Some(format!("{what}: {e:#}"));
    }

    fn add_marker(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.playing.clone() else { return };
        // The polled position is up to 250 ms old, and frozen while paused.
        self.refresh_status(cx);
        match &self.store {
            None => self.notice = self.store_error.clone(),
            Some(store) => match store.add_marker(&path, self.status.pos) {
                Ok(_) => self.reload_markers(),
                Err(e) => self.marker_failed("Marker not saved", e),
            },
        }
        cx.notify();
    }

    /// Marker under window x on the seek bar, `None` away from every tick.
    pub(crate) fn marker_at(&self, x: Pixels) -> Option<usize> {
        // Only the shown bar has the label row the note field lives in.
        if !self.bar_visible() {
            return None;
        }
        let b = self.progress_bounds;
        let ticks: Vec<(usize, f64)> = self.markers.iter().enumerate().filter(|(_, m)| self.marker_shown(m.t)).map(|(i, m)| (i, self.cuts.to_edited(m.t))).collect();
        nearest_marker(&ticks, self.edited_dur(), f32::from(b.size.width), f32::from(x - b.left()))
    }

    /// Markers inside a removed piece are gone from the timeline (and from a saved cut).
    pub(crate) fn marker_shown(&self, t: f64) -> bool {
        skip_target(self.skip_ranges(), t).is_none()
    }

    /// Tick position (px from the progress bar's left edge) and width of the bar, for the label.
    pub(crate) fn marker_x(&self, id: i64) -> Option<(f32, f32)> {
        let m = self.markers.iter().find(|m| m.id == id)?;
        let w = f32::from(self.progress_bounds.size.width);
        Some((self.bar_frac(m.t) * w, w))
    }

    fn bar_visible(&self) -> bool {
        !(self.auto_was && !self.bar_shown)
    }

    /// An auto-hide bar that was kept open for a note edit hides again once the edit ends.
    fn rearm_hide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.auto_was && self.bar_shown && !self.bar_hover {
            self.start_hide_timer(window, cx);
        }
    }

    /// Pointer moved: which tick (if any) the bar labels. The label row only exists while the bar is visible.
    fn hover_marker(&mut self, pos: Point<Pixels>, cx: &mut Context<Self>) {
        let hit = (self.is_playing() && self.progress_bounds.contains(&pos))
            .then(|| self.marker_at(pos.x).map(|i| self.markers[i].id))
            .flatten();
        if hit != self.marker_hover {
            self.marker_hover = hit;
            cx.notify();
        }
    }

    /// Left click on a tick: seek there and edit its note.
    pub(crate) fn click_marker(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(m) = self.markers.get(i).cloned() else { return };
        self.commit_marker_edit(window, cx);
        self.seek_abs(m.t);
        let input = cx.new(|cx| TextInput::new(m.note.clone(), 0..m.note.len(), cx));
        let focus = input.read(cx).focus_handle(cx);
        let events = cx.subscribe_in(&input, window, |r, _, ev: &InputEvent, window, cx| match ev {
            InputEvent::Submit => r.commit_marker_edit(window, cx),
            InputEvent::Cancel => r.end_marker_edit(window, cx),
        });
        window.focus(&focus, cx);
        self.marker_edit = Some(MarkerEdit { id: m.id, input, _events: events });
        cx.notify();
    }

    fn end_marker_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Dropped first, so the blur below does not save.
        self.marker_edit = None;
        window.focus(&self.focus, cx);
        self.rearm_hide(window, cx);
        cx.notify();
    }

    /// Saves the open note (also on a click elsewhere) and closes the field.
    fn commit_marker_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(edit) = self.marker_edit.take() else { return };
        let note = edit.input.read(cx).text().trim().to_owned();
        if let Some(store) = &self.store {
            match store.set_note(edit.id, &note) {
                Ok(()) => self.reload_markers(),
                Err(e) => self.marker_failed("Note not saved", e),
            }
        }
        window.focus(&self.focus, cx);
        self.rearm_hide(window, cx);
        cx.notify();
    }

    /// Right click on a tick.
    pub(crate) fn delete_marker(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.markers.get(i).map(|m| m.id) else { return };
        if self.marker_edit.as_ref().is_some_and(|e| e.id == id) {
            self.end_marker_edit(window, cx);
        }
        if let Some(store) = &self.store {
            match store.delete_marker(id) {
                Ok(()) => self.reload_markers(),
                Err(e) => self.marker_failed("Marker not deleted", e),
            }
        }
        self.marker_hover = None;
        cx.notify();
    }

    /// Seeks to `t`; shown at once and kept by the status poll until the seek has landed.
    fn seek_abs(&mut self, t: f64) {
        let target = self.skip_to(t);
        if target != t {
            self.last_jump = Some((target, std::time::Instant::now()));
        }
        // A cut reaching the end of the file behaves like reaching the end: mpv shows the last frame and pauses.
        let t = if self.status.dur > 0. { target.min(self.status.dur) } else { target };
        self.player.seek_to(t);
        self.status.pos = t;
        self.scrub_hold = Some((t, SETTLE_POLLS));
    }

    /// An inactive window starts no preview: the mouse often rests over reel while the owner
    /// types elsewhere.
    fn preview_allowed(&self, window: &Window) -> bool {
        !self.is_playing()
            && self.renaming.is_none()
            && self.commits_running == 0
            && self.selection_live()
            && self.loading.is_none()
            && window.is_window_active()
    }

    /// Hover on main-grid tile `i` started or ended. After `PREVIEW_DELAY` the preview loads
    /// hidden, shows over the tile once its first frame is up, then steps through the storyboard.
    pub(crate) fn hover_tile(&mut self, i: usize, hovered: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !hovered {
            // Moving between tiles, the next tile's hover start may arrive first.
            if self.preview_target == Some(i) {
                self.stop_preview();
            }
            return;
        }
        self.stop_preview();
        let Some(path) = self.listing.as_ref().and_then(|l| l.files.get(i)).cloned() else { return };
        // The thumbnail already shows a still image.
        if !self.preview_allowed(window) || library::is_image(&path) {
            return;
        }
        let duration = self.thumbs.duration(&path);
        self.preview_target = Some(i);
        self.preview_task = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(PREVIEW_DELAY).await;
            let begun = this.update_in(cx, |r, window, cx| r.begin_preview(&path, duration, window, cx));
            if !matches!(begun, Ok(true)) {
                return;
            }
            let mut shown = false;
            for _ in 0..PREVIEW_POLLS {
                cx.background_executor().timer(PREVIEW_POLL).await;
                match this.update(cx, |r, _| r.reveal_preview()) {
                    Ok(true) => {
                        shown = true;
                        break;
                    }
                    Ok(false) => {}
                    Err(_) => return,
                }
            }
            if !shown {
                // No first frame: stop the hidden mpv, it would otherwise loop the file unseen.
                let _ = this.update(cx, |r, _| r.stop_preview());
            }
            while shown {
                cx.background_executor().timer(PREVIEW_STEP).await;
                shown = this.update(cx, |r, _| r.preview.as_mut().map(Preview::step).is_some()).unwrap_or(false);
            }
        }));
        // Next frame the tile's probe reports its thumbnail rect.
        cx.notify();
    }

    fn begin_preview(&mut self, path: &Path, duration: Option<f64>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.preview_allowed(window) {
            return false;
        }
        if self.preview.is_none() {
            match Preview::new(hwnd(window)) {
                Ok(p) => self.preview = Some(p),
                Err(e) => {
                    self.notice = Some(format!("Hover preview unavailable: {e}"));
                    cx.notify();
                    return false;
                }
            }
        }
        self.preview.as_mut().is_some_and(|p| p.start(path, duration))
    }

    fn reveal_preview(&mut self) -> bool {
        let (Some(p), Some(rect)) = (self.preview.as_mut(), self.preview_rect) else { return false };
        if !p.poll_started() {
            return false;
        }
        p.show_at(rect);
        true
    }

    /// Called every frame by tile `i`'s thumbnail with its window bounds (logical px).
    pub(crate) fn place_preview(&mut self, i: usize, b: Bounds<Pixels>, scale: f32) {
        if self.preview_target != Some(i) {
            return;
        }
        // Clipped to the grid viewport, so a partly scrolled-out tile never covers the
        // notice line or the control bar.
        let b = b.intersect(&self.grid_scroll.bounds());
        let d = |v: Pixels| (f32::from(v) * scale).round() as i32;
        let rect = (d(b.origin.x), d(b.origin.y), d(b.size.width), d(b.size.height));
        if rect.2 <= 0 || rect.3 <= 0 {
            self.stop_preview();
            return;
        }
        self.preview_rect = Some(rect);
        if let Some(p) = self.preview.as_mut().filter(|p| p.is_shown()) {
            p.show_at(rect);
        }
    }

    /// Hides and stops the preview at once; every path that leaves a tile ends here.
    pub(crate) fn stop_preview(&mut self) {
        self.preview_task = None;
        self.preview_target = None;
        self.preview_rect = None;
        if let Some(p) = &mut self.preview {
            p.hide();
        }
    }

    /// Top bar switch: lists another kind, closing the open file and reading the folder again.
    pub(crate) fn set_kind(&mut self, kind: Kind, window: &mut Window, cx: &mut Context<Self>) {
        if kind == self.kind || self.blocked_by_cuts(cx) {
            return;
        }
        if self.playing.is_some() {
            self.stop_preview();
            self.commit_marker_edit(window, cx);
            self.close_video(window);
        }
        self.kind = kind;
        match self.dir.clone() {
            Some(d) => self.open_path(d, window, cx),
            None => cx.notify(),
        }
    }

    /// Ctrl+wheel over the main grid, `dy` in px: 20 px tile width per notch. Applied at once,
    /// saved off the UI thread `ZOOM_SAVE_DELAY` after the last step.
    pub(crate) fn zoom_grid(&mut self, dy: f32, cx: &mut Context<Self>) {
        let notches = zoom_steps(&mut self.zoom_acc, dy);
        let tile = (self.settings.grid_tile + 20 * notches).clamp(GRID_TILE_MIN, GRID_TILE_MAX);
        if tile == self.settings.grid_tile {
            return;
        }
        self.settings.grid_tile = tile;
        let path = self.settings_path.clone();
        self.zoom_save = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(ZOOM_SAVE_DELAY).await;
            let saved = cx.background_spawn(async move { Settings::default().update(&path, |s| s.grid_tile = tile) }).await;
            if let Err(e) = saved {
                let _ = this.update(cx, |r, cx| {
                    r.notice = Some(format!("Cannot save settings to {}: {e}", r.settings_path.display()));
                    cx.notify();
                });
            }
        }));
        self.reveal_selection(cx);
    }

    pub(crate) fn open_folder(&mut self, _: &OpenFolder, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Open folder".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await
                && let Some(dir) = paths.into_iter().next()
            {
                let _ = this.update_in(cx, |r, window, cx| r.open_path(dir, window, cx));
            }
        })
        .detach();
    }

    pub(crate) fn set_slider_bounds(&mut self, target: Slider, b: Bounds<Pixels>) {
        match target {
            Slider::Progress => self.progress_bounds = b,
            Slider::Volume => self.volume_bounds = b,
            Slider::Speed => self.speed_bounds = b,
            Slider::Split => {}
        }
    }

    /// Wheel over the video: zooms towards the cursor, `dy` in px.
    fn zoom_video(&mut self, ev: &ScrollEvent, cx: &mut Context<Self>) {
        let dy = f64::from(f32::from(ev.delta.pixel_delta(px(16.)).y));
        let Some(video) = self.player.video_size() else { return };
        let b = self.video_bounds;
        if dy == 0. || b.size.width <= px(0.) || b.size.height <= px(0.) {
            return;
        }
        let rel = ev.position - b.origin;
        let cursor = (f64::from(f32::from(rel.x)), f64::from(f32::from(rel.y)));
        let area = (f64::from(f32::from(b.size.width)), f64::from(f32::from(b.size.height)));
        self.view = zoom_at(self.view, cursor, area, video, dy / f64::from(ZOOM_NOTCH_PX));
        self.player.set_view(self.view);
        cx.notify();
    }

    /// Moves a zoomed video with the dragging pointer.
    fn pan_video(&mut self, pos: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(last) = self.pan_drag.replace(pos) else { return };
        let Some(video) = self.player.video_size() else { return };
        let (d, s) = (pos - last, self.video_bounds.size);
        let f = |p: Pixels| f64::from(f32::from(p));
        self.view = library::pan_by(self.view, (f(d.x), f(d.y)), (f(s.width), f(s.height)), video);
        self.player.set_view(self.view);
        cx.notify();
    }

    /// Applies the dragged control's value under the window position.
    pub(crate) fn drag_to(&mut self, pos: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(target) = self.drag else { return };
        let x = pos.x;
        let b = match target {
            Slider::Progress => self.progress_bounds,
            Slider::Volume => self.volume_bounds,
            Slider::Speed => self.speed_bounds,
            Slider::Split => {
                let h = self.side_bounds.size.height;
                if h > px(0.) {
                    // Live in memory; saved once on release. The grab offset keeps the divider under the pointer.
                    let top = pos.y - self.split_grab.0 - self.side_bounds.top();
                    self.settings.nav_split = (top / h).clamp(NAV_SPLIT_MIN, NAV_SPLIT_MAX);
                }
                return;
            }
        };
        if b.size.width <= px(0.) {
            return;
        }
        let frac = ((x - b.left()) / b.size.width).clamp(0., 1.);
        match target {
            Slider::Progress => {
                if let Some(t) = self.time_at_x(x) {
                    self.seek_abs(t);
                }
            }
            Slider::Volume => {
                self.player.set_volume((frac * 100.).round() as i64);
                self.refresh_status(cx);
            }
            Slider::Speed => {
                let speed = library::snap_speed(frac);
                if speed != self.status.speed {
                    self.set_speed(speed, cx);
                }
            }
            Slider::Split => {}
        }
    }

    /// Releases the dragged control. The volume is saved once here, not on every mouse move.
    fn end_drag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pan_drag = None;
        match self.drag.take() {
            Some(Slider::Volume) if self.status.volume != self.settings.last_volume => {
                let volume = self.status.volume;
                self.update_settings(|s| s.last_volume = volume, cx);
            }
            Some(Slider::Split) if self.settings.nav_split != self.split_grab.1 => {
                let split = self.settings.nav_split;
                self.update_settings(|s| s.nav_split = split, cx);
            }
            _ => {}
        }
        // A drag may have left the bar, whose hide was held back meanwhile.
        if self.auto_was && self.bar_shown && !self.bar_hover {
            self.start_hide_timer(window, cx);
        }
        cx.notify();
    }

    pub(crate) fn set_speed(&mut self, speed: f64, cx: &mut Context<Self>) {
        self.player.set_speed(speed);
        self.status.speed = speed;
        cx.notify();
    }

    /// Hides the auto-hide bar after `HIDE_DELAY`; starting again restarts the delay.
    fn start_hide_timer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.hide_task = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(HIDE_DELAY).await;
            let _ = this.update(cx, |r, cx| {
                r.hide_task = None;
                // A slider drag that left the bar goes on; `end_drag` restarts the timer.
                if !r.bar_hover && r.drag.is_none() && r.marker_edit.is_none() {
                    r.bar_shown = false;
                    r.piece_hover = None;
                    cx.notify();
                }
            });
        }));
    }

    pub(crate) fn bar_hovered(&mut self, hovered: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.bar_hover = hovered;
        if hovered {
            self.hide_task = None;
        } else if self.auto_was && self.bar_shown {
            self.start_hide_timer(window, cx);
        }
    }

    pub(crate) fn change_volume(&mut self, delta: i64, cx: &mut Context<Self>) {
        self.player.add_volume(delta);
        self.refresh_status(cx);
        let volume = self.status.volume;
        if volume != self.settings.last_volume {
            self.update_settings(|s| s.last_volume = volume, cx);
        }
    }

    fn refresh_status(&mut self, cx: &mut Context<Self>) {
        let mut status = self.player.status();
        status.pos = shown_pos(&mut self.scrub_hold, status.pos, self.drag == Some(Slider::Progress));
        self.status = status;
        self.ensure_cut_timer(cx);
        cx.notify();
    }
}

impl Render for Reel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The video child window covers GPUI content, so it is hidden whenever the grid uses the
        // area. The canvas below only exists (and repositions it) while shown.
        let show_video = self.playing.is_some();
        let files = self.listing.as_ref().map_or(0, |l| l.files.len());
        if self.preview_target.is_some_and(|i| show_video || i >= files) {
            self.stop_preview();
        }
        let fullscreen = window.is_fullscreen();
        let auto = fullscreen || self.settings.auto_hide;
        if auto != self.auto_was {
            self.auto_was = auto;
            self.hide_task = None;
            if auto {
                self.bar_shown = true;
                if !self.bar_hover {
                    self.start_hide_timer(window, cx);
                }
            }
        }
        // Leaving the window from the bar sends no mouse move, so the bar's hover end never comes;
        // GPUI redraws on the window's hover change, which is noticed here instead.
        // The same for the piece under the pointer: its trash button must not stay behind.
        if !window.is_window_hovered() {
            self.piece_hover = None;
        }
        if auto && self.bar_shown && !window.is_window_hovered() && self.hide_task.is_none() {
            self.bar_hover = false;
            self.start_hide_timer(window, cx);
        }
        self.player.set_visible(show_video);
        let this = cx.entity();
        let video = canvas(
            move |b, window, cx| {
                let s = window.scale_factor();
                let d = |v: gpui::Pixels| (f32::from(v) * s).round() as i32;
                this.update(cx, |r, _| {
                    r.video_bounds = b;
                    r.player.set_bounds(d(b.origin.x), d(b.origin.y), d(b.size.width), d(b.size.height))
                });
            },
            |_, _, _, _| {},
        )
        .size_full();

        div()
            .track_focus(&self.focus)
            .when(!show_video, |d| d.key_context("Overview"))
            .drag_over::<ExternalPaths>(|s, _, _, _| s.border_1().border_color(rgb(ACCENT)))
            .on_drop(cx.listener(|r, paths: &ExternalPaths, w, cx| {
                if let Some(p) = paths.paths().first() {
                    r.open_path(p.clone(), w, cx);
                }
            }))
            .capture_key_down(cx.listener(|r, e: &KeyDownEvent, _, _| {
                if e.keystroke.key != "delete" && e.keystroke.key != "v" {
                    r.delete_key_held = false;
                }
            }))
            .on_key_up(cx.listener(|r, e: &KeyUpEvent, _, _| {
                if e.keystroke.key == "delete" || e.keystroke.key == "v" {
                    r.delete_key_held = false;
                }
            }))
            .on_action(cx.listener(Self::open_folder))
            .on_action(cx.listener(|r, _: &Next, w, cx| {
                r.step(1, w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|r, _: &Prev, w, cx| {
                r.step(-1, w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|r, _: &Back5, _, _| r.seek_rel(seek_step(-(r.settings.skip_short as f64), r.status.speed))))
            .on_action(cx.listener(|r, _: &Fwd5, _, _| r.seek_rel(seek_step(r.settings.skip_short as f64, r.status.speed))))
            .on_action(cx.listener(|r, _: &Back10, _, _| r.seek_rel(seek_step(-(r.settings.skip_long as f64), r.status.speed))))
            .on_action(cx.listener(|r, _: &Fwd10, _, _| r.seek_rel(seek_step(r.settings.skip_long as f64, r.status.speed))))
            .on_action(cx.listener(|r, _: &Close, w, cx| {
                if r.blocked_by_cuts(cx) {
                    return;
                }
                // Back in the overview, the selection sits on the video that was open.
                if let Some(i) = r.current() {
                    r.selected = Some(i);
                    r.reveal_pending = true;
                }
                r.stop_preview();
                r.commit_marker_edit(w, cx);
                r.close_video(w);
                cx.notify();
            }))
            .on_action(cx.listener(|r, _: &SelectLeft, _, cx| r.move_selection(Dir::Left, cx)))
            .on_action(cx.listener(|r, _: &SelectRight, _, cx| r.move_selection(Dir::Right, cx)))
            .on_action(cx.listener(|r, _: &SelectUp, _, cx| r.move_selection(Dir::Up, cx)))
            .on_action(cx.listener(|r, _: &SelectDown, _, cx| r.move_selection(Dir::Down, cx)))
            .on_action(cx.listener(|r, _: &PlaySelected, w, cx| {
                if let Some(i) = r.selected.filter(|_| r.selection_live()) {
                    r.play(i, w, cx);
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|r, _: &RenameSelected, w, cx| {
                let path = r.selected.filter(|_| r.selection_live()).and_then(|i| r.listing.as_ref()?.files.get(i).cloned());
                if let Some(p) = path {
                    r.start_rename(p, w, cx);
                }
            }))
            .on_action(cx.listener(|r, _: &RenameClicked, w, cx| {
                if let Some(p) = r.menu_target.take() {
                    r.start_rename(p, w, cx);
                }
            }))
            .on_action(cx.listener(|r, _: &DeleteSelected, w, cx| {
                let path = r.selected.filter(|_| r.selection_live()).and_then(|i| r.listing.as_ref()?.files.get(i).cloned());
                if let Some(p) = path.filter(|_| !r.delete_key_held) {
                    r.delete_key_held = r.request_delete(p, w, cx);
                }
            }))
            .on_action(cx.listener(|r, _: &TrashCurrent, w, cx| {
                // Key repeat must not move the following files too.
                if !r.delete_key_held {
                    r.delete_key_held = true;
                    r.trash_current(w, cx);
                }
            }))
            .on_action(cx.listener(|r, _: &DeleteClicked, w, cx| {
                if let Some(p) = r.menu_target.take() {
                    r.request_delete(p, w, cx);
                }
            }))
            .on_action(cx.listener(|r, _: &Up, w, cx| r.go_up(w, cx)))
            .on_action(cx.listener(|r, _: &VolUp, _, cx| r.change_volume(5, cx)))
            .on_action(cx.listener(|r, _: &VolDown, _, cx| r.change_volume(-5, cx)))
            .on_action(cx.listener(|r, _: &Mute, _, cx| {
                r.player.toggle_mute();
                r.refresh_status(cx);
            }))
            .on_action(cx.listener(|r, _: &Pause, _, cx| {
                r.player.toggle_pause();
                r.refresh_status(cx);
            }))
            .on_action(cx.listener(|r, _: &ToggleSidebar, _, cx| {
                r.sidebar_open = !r.sidebar_open;
                cx.notify();
            }))
            .on_action(cx.listener(|_, _: &Fullscreen, w, _| w.toggle_fullscreen()))
            .on_action(cx.listener(Self::new_window))
            .on_action(cx.listener(|r, _: &ResetZoom, _, cx| {
                r.view = View::default();
                r.player.set_view(r.view);
                cx.notify();
            }))
            .on_action(cx.listener(|r, _: &AddMarker, _, cx| r.add_marker(cx)))
            .on_action(cx.listener(|r, _: &CutPoint, _, cx| r.cut_point(cx)))
            .on_action(cx.listener(|r, _: &UndoCut, _, cx| r.undo_cut(cx)))
            .on_action(cx.listener(|r, _: &DiscardCuts, _, cx| r.discard_cuts(cx)))
            .on_action(cx.listener(|r, _: &RemovePiece, _, cx| {
                // Key repeat must not remove the following pieces too.
                if !r.delete_key_held {
                    r.delete_key_held = true;
                    let t = r.playhead();
                    r.remove_piece(t, cx);
                }
            }))
            .on_action(cx.listener(|r, _: &FrameStep, _, cx| r.frame_step(false, cx)))
            .on_action(cx.listener(|r, _: &FrameBack, _, cx| r.frame_step(true, cx)))
            .on_action(cx.listener(|r, _: &SaveCuts, w, cx| r.open_save_dialog(w, cx)))
            .on_action(cx.listener(|r, _: &CancelSave, _, cx| r.cancel_save(cx)))
            .on_mouse_move(cx.listener(|r, ev: &MouseMoveEvent, w, cx| {
                r.hover_marker(ev.position, cx);
                r.hover_piece(ev.position, cx);
                // Only the bottom edge reveals the bar: it takes space from the video, so plain
                // moves over the video must not. The timer also covers a mouse that never enters the bar.
                // Not mid-drag: the bar would take space from the video under the pointer.
                if r.auto_was && !r.bar_shown && r.pan_drag.is_none() && r.drag.is_none() && ev.position.y >= w.viewport_size().height - px(controls::REVEAL_H) {
                    r.bar_shown = true;
                    r.start_hide_timer(w, cx);
                    cx.notify();
                }
                let over = r.bar_bounds.contains(&ev.position);
                if over != r.bar_hover {
                    r.bar_hovered(over, w, cx);
                }
                if r.pan_drag.is_some() {
                    if ev.pressed_button == Some(MouseButton::Left) {
                        r.pan_video(ev.position, cx);
                    } else {
                        r.pan_drag = None;
                    }
                }
                if r.drag.is_some() {
                    // A release outside the window can be missed; a move without the button ends it.
                    if ev.pressed_button == Some(MouseButton::Left) {
                        r.drag_to(ev.position, cx);
                        cx.notify();
                    } else {
                        r.end_drag(w, cx);
                    }
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|r, _, w, cx| r.end_drag(w, cx)))
            .flex()
            .flex_col()
            .size_full()
            .bg(rgb(BG))
            .font_family(".SystemUIFont")
            .when(!fullscreen, |d| d.child(topbar::render(self.kind, window, cx)))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    // Fullscreen is video only, as the platform has no window control hit test there.
                    .when(self.sidebar_open && !fullscreen, |d| d.child(browser::sidebar(self, cx)))
                    // The warning line sits above the video too (not over it), e.g. for a failed rename.
                    .child(div().flex().flex_col().flex_1().min_w_0().h_full().children(self.notice.clone().map(|n| browser::notice(n, cx))).map(|d| {
                        if show_video {
                            d.child(
                                div()
                                    .id("video")
                                    .flex_1()
                                    .min_h_0()
                                    .bg(rgb(0x000000))
                                    .when(self.view.zoom > 0., |d| d.cursor(CursorStyle::OpenHand))
                                    // Ctrl+wheel is the grid's zoom, not the video's.
                                    .on_scroll(cx.listener(|r, ev: &ScrollEvent, _, cx| {
                                        if !ev.modifiers.modified() {
                                            r.zoom_video(ev, cx);
                                        }
                                    }))
                                    .on_mouse_down(MouseButton::Left, cx.listener(|r, ev: &gpui::MouseDownEvent, _, _| {
                                        if r.view.zoom > 0. {
                                            r.pan_drag = Some(ev.position);
                                        }
                                    }))
                                    .child(video),
                            )
                        } else {
                            d.child(browser::main_grid(self, cx))
                        }
                    })),
            )
            .child(controls::render(self, window.viewport_size().width.into(), auto, cx))
    }
}

/// Bar position after a status poll. mpv reports the old position until an exact seek has
/// landed, so while dragging, and after the release until mpv is near the target (at most
/// `SETTLE_POLLS` polls, in case the seek never lands), the drag target is shown instead.
pub(crate) fn shown_pos(hold: &mut Option<(f64, u8)>, polled: f64, scrubbing: bool) -> f64 {
    let Some((target, left)) = *hold else { return polled };
    if scrubbing {
        *hold = Some((target, SETTLE_POLLS));
        return target;
    }
    if (polled - target).abs() < 1. || left == 0 {
        *hold = None;
        return polled;
    }
    *hold = Some((target, left - 1));
    target
}

pub(crate) fn file_name(p: &Path) -> SharedString {
    p.file_name().map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into_owned()).into()
}

pub(crate) fn clock(secs: f64) -> String {
    let s = secs.max(0.) as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{:02}:{:02}", s / 60, s % 60)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn nearest_marker_picks_closest_within_reach() {
        use super::nearest_marker;
        let ms = [(0, 10.), (1, 10.4), (2, 50.)];
        // 100 s on 1000 px: one px per 0.1 s.
        assert_eq!(nearest_marker(&ms, 100., 1000., 100.), Some(0));
        assert_eq!(nearest_marker(&ms, 100., 1000., 102.), Some(0));
        assert_eq!(nearest_marker(&ms, 100., 1000., 103.), Some(1));
        assert_eq!(nearest_marker(&ms, 100., 1000., 507.), None);
        assert_eq!(nearest_marker(&ms, 100., 1000., 495.), Some(2));
        assert_eq!(nearest_marker(&ms, 0., 1000., 100.), None);
        assert_eq!(nearest_marker(&[], 100., 1000., 100.), None);
        // A marker at 0 and one at the end are hit at the edges.
        let edges = [(0, 0.), (1, 100.)];
        assert_eq!(nearest_marker(&edges, 100., 1000., 3.), Some(0));
        assert_eq!(nearest_marker(&edges, 100., 1000., 1000.), Some(1));
    }

    #[test]
    fn clock_formats() {
        assert_eq!(super::clock(0.), "00:00");
        assert_eq!(super::clock(65.9), "01:05");
        assert_eq!(super::clock(3725.), "1:02:05");
        assert_eq!(super::clock(-3.), "00:00");
    }

    #[test]
    fn scrub_position_holds_until_seek_settles() {
        use super::{SETTLE_POLLS, shown_pos};
        let mut hold = None;
        assert_eq!(shown_pos(&mut hold, 7., false), 7.);
        hold = Some((30., SETTLE_POLLS));
        // While dragging, the stale mpv position never wins.
        assert_eq!(shown_pos(&mut hold, 7., true), 30.);
        // After release the target stays until mpv reports a position near it.
        assert_eq!(shown_pos(&mut hold, 7., false), 30.);
        assert_eq!(shown_pos(&mut hold, 30.3, false), 30.3);
        assert_eq!(hold, None);
        assert_eq!(shown_pos(&mut hold, 31., false), 31.);
        // A seek that never lands releases the bar after SETTLE_POLLS polls.
        hold = Some((30., SETTLE_POLLS));
        for _ in 0..SETTLE_POLLS {
            assert_eq!(shown_pos(&mut hold, 7., false), 30.);
        }
        assert_eq!(shown_pos(&mut hold, 7., false), 7.);
    }
}
