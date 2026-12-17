use gpui::{
    App, Bounds, ClickEvent, Context, Div, Entity, FocusHandle, SharedString, Stateful, TitlebarOptions, WeakEntity,
    Window, WindowBounds, WindowOptions, div, prelude::*, px, rgb, size,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{GWLP_HWNDPARENT, SW_SHOWNORMAL, SetWindowLongPtrW};
use windows::core::w;

use crate::app::{Close, Reel};
use crate::browser::warning_line;
use crate::controls::icon_button;
use crate::hwnd;
use crate::integration::{self, CLASSES};
use crate::assets::icon;
use crate::settings::{NavMode, Settings, VolumeMode};
use crate::theme::*;

#[derive(Clone, Copy)]
pub enum Integration {
    Check,
    Register,
    Remove,
}

impl Reel {
    /// Opens this window's settings window, or brings it to the front if it is already open.
    pub(crate) fn open_settings_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(h) = self.settings_window
            && h.update(cx, |_, w, _| w.activate_window()).is_ok()
        {
            return;
        }
        let reel = cx.entity();
        let owner = hwnd(window);
        let screen = window.display(cx);
        let display = screen.as_ref().map(|d| d.id());
        // All sections fit at 880 px; on shorter screens (or high DPI) stay inside the work area and scroll.
        let height = screen.map_or(880., |d| f32::from(d.visible_bounds().size.height) - 60.).clamp(360., 880.);
        // Deferred: the new window renders at once and reads this `Reel`, which is still being updated here.
        cx.defer(move |cx| {
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(display, size(px(640.), px(height)), cx))),
                titlebar: Some(TitlebarOptions { title: Some("reel settings".into()), ..Default::default() }),
                ..Default::default()
            };
            let opened = cx.open_window(options, |w, cx| cx.new(|cx| SettingsWindow::new(&reel, w, cx)));
            reel.update(cx, |r, cx| {
                let Ok(handle) = opened else {
                    r.notice = Some("Cannot open the settings window".into());
                    cx.notify();
                    return;
                };
                let _ = handle.update(cx, |_, w, _| unsafe {
                    // Owned by the main window: stays above it, and Windows closes it together with the
                    // main window, so no settings window outlives the player it configures.
                    SetWindowLongPtrW(hwnd(w), GWLP_HWNDPARENT, owner.0 as isize);
                });
                r.settings_window = Some(handle.into());
                r.run_integration(Integration::Check, cx);
            });
        });
    }

    /// Applies a settings change and writes the file at once (it is a few bytes).
    pub(crate) fn update_settings(&mut self, f: impl FnOnce(&mut Settings), cx: &mut Context<Self>) {
        // This window's zoom wins over the file's: its own save may still be pending.
        let tile = self.settings.grid_tile;
        let mode = self.settings.nav_mode;
        let saved = self.settings.update(&self.settings_path, |s| {
            s.grid_tile = tile;
            f(s)
        });
        self.save_error = saved.err().map(|e| format!("Cannot save settings to {}: {e}", self.settings_path.display()));
        if self.save_error.is_some() {
            self.notice.clone_from(&self.save_error);
        }
        if mode != self.settings.nav_mode && self.settings.nav_mode == crate::settings::NavMode::Tree {
            self.reveal_current(cx);
        }
        cx.notify();
    }

    /// The check (and an accepted update) runs off the UI thread; the status line shows the outcome.
    pub(crate) fn check_updates(&mut self, cx: &mut Context<Self>) {
        if self.update_busy {
            return;
        }
        self.update_busy = true;
        let task = cx.background_spawn(async { crate::run_update(true) });
        cx.spawn(async move |this, cx| {
            let status = task.await;
            let _ = this.update(cx, |r, cx| {
                r.update_busy = false;
                r.update_status = Some(status);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Registry work runs off the UI thread; the status line shows the outcome.
    pub(crate) fn run_integration(&mut self, op: Integration, cx: &mut Context<Self>) {
        if self.integration_busy {
            return;
        }
        self.integration_busy = true;
        let task = cx.background_spawn(async move {
            let exe = std::env::current_exe().map_err(|e| format!("Cannot find reel.exe: {e}"))?;
            let done = match op {
                Integration::Check => None,
                Integration::Register => Some(
                    integration::register(&exe, CLASSES)
                        .map(|_| "Registered. Pick reel as the default player in Default apps.")
                        .map_err(|e| format!("Registering failed: {e}"))?,
                ),
                Integration::Remove => Some(
                    integration::unregister(CLASSES)
                        .map(|_| "Removed from Windows.")
                        .map_err(|e| format!("Removing failed: {e}"))?,
                ),
            };
            Ok::<_, String>(done.map(String::from).unwrap_or_else(|| {
                if integration::is_registered(&exe, CLASSES) {
                    "Registered in Windows for this reel.exe.".into()
                } else {
                    "Not registered.".into()
                }
            }))
        });
        cx.spawn(async move |this, cx| {
            let status = task.await.unwrap_or_else(|e| e);
            let _ = this.update(cx, |r, cx| {
                r.integration_busy = false;
                r.integration_status = Some(status);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

fn open_default_apps() -> Result<(), String> {
    let h = unsafe { ShellExecuteW(None, w!("open"), w!("ms-settings:defaultapps"), None, None, SW_SHOWNORMAL) };
    // ShellExecuteW reports success as a value above 32.
    if h.0 as usize > 32 { Ok(()) } else { Err(format!("Cannot open Default apps (code {})", h.0 as usize)) }
}

/// The settings window. It holds the main window's `Reel` weakly, so closing the main window
/// releases the player even while this window is still being torn down.
pub struct SettingsWindow {
    reel: WeakEntity<Reel>,
    focus: FocusHandle,
}

impl SettingsWindow {
    fn new(reel: &Entity<Reel>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        // Every change in the main window (settings, integration status) redraws this one.
        cx.observe(reel, |_, _, cx| cx.notify()).detach();
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        SettingsWindow { reel: reel.downgrade(), focus }
    }

    /// Click handler that runs `f` on the main window's `Reel`.
    fn on_reel<F: Fn(&mut Reel, &mut Context<Reel>) + 'static>(
        &self,
        f: F,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + use<F> {
        let reel = self.reel.clone();
        move |_, _, cx| {
            let _ = reel.update(cx, |r, cx| f(r, cx));
        }
    }
}

impl Render for SettingsWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = div()
            .track_focus(&self.focus)
            .on_action(cx.listener(|_, _: &Close, w, _| w.remove_window()))
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(BG))
            .font_family(".SystemUIFont");
        match self.reel.upgrade() {
            Some(reel) => root.child(self.page(reel.read(cx))),
            None => root,
        }
    }
}

impl SettingsWindow {
    fn page(&self, reel: &Reel) -> impl IntoElement + use<> {
        let s = &reel.settings;
        let fixed = s.volume_mode == VolumeMode::Fixed;
        let busy = reel.integration_busy;
        let status: SharedString = match (&reel.integration_status, busy) {
            (_, true) => "Working...".into(),
            (Some(t), false) => t.clone().into(),
            (None, false) => "".into(),
        };
        let stepper = |id, name, delta: i64| {
            icon_button(id, name).on_click(self.on_reel(move |r, cx| {
                r.update_settings(
                    |s| {
                        s.fixed_volume = (s.fixed_volume + delta).clamp(0, 100);
                        // Adjusting the value means the user wants it.
                        s.volume_mode = VolumeMode::Fixed;
                    },
                    cx,
                )
            }))
        };

        let volume = section("Start volume", "Volume every new video starts with.")
            .child(
                radio("vol-last", "Remember last volume", !fixed)
                    .on_click(self.on_reel(|r, cx| r.update_settings(|s| s.volume_mode = VolumeMode::Last, cx))),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_4()
                    .child(
                        radio("vol-fixed", "Fixed volume", fixed)
                            .on_click(self.on_reel(|r, cx| r.update_settings(|s| s.volume_mode = VolumeMode::Fixed, cx))),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(stepper("vol-minus", "minus", -5))
                            .child(
                                div()
                                    .w(px(44.))
                                    .text_center()
                                    .text_sm()
                                    .text_color(rgb(if fixed { TEXT } else { MUTED }))
                                    .child(format!("{} %", s.fixed_volume)),
                            )
                            .child(stepper("vol-plus", "plus", 5)),
                    ),
            );

        // (id, label, seconds); ids must be static, hence one table per row.
        const SHORT: [(&str, &str, i64); 4] =
            [("skip-s5", "5 s", 5), ("skip-s10", "10 s", 10), ("skip-s15", "15 s", 15), ("skip-s30", "30 s", 30)];
        const LONG: [(&str, &str, i64); 4] =
            [("skip-l5", "5 s", 5), ("skip-l10", "10 s", 10), ("skip-l15", "15 s", 15), ("skip-l30", "30 s", 30)];
        let skip_row = |title: &'static str, opts: [(&'static str, &'static str, i64); 4], current: i64, long: bool| {
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(div().w(px(150.)).text_sm().text_color(rgb(MUTED)).child(title))
                .children(opts.map(|(id, label, secs)| {
                    radio(id, label, current == secs).on_click(self.on_reel(move |r, cx| {
                        r.update_settings(|s| if long { s.skip_long = secs } else { s.skip_short = secs }, cx)
                    }))
                }))
        };
        let skip = section("Skip", "How far the skip keys jump (times the playback speed).")
            .child(skip_row("A / D and buttons", SHORT, s.skip_short, false))
            .child(skip_row("Left / Right arrows", LONG, s.skip_long, true));

        let tree = s.nav_mode == NavMode::Tree;
        let layout = section("Layout", "How the main window is arranged.")
            .child(
                toggle("lay-collapsed", "Sidebar collapsed at start", s.sidebar_collapsed)
                    .on_click(self.on_reel(|r, cx| r.update_settings(|s| s.sidebar_collapsed = !s.sidebar_collapsed, cx))),
            )
            .child(
                toggle("lay-grid-folders", "Show folders in the main grid", s.folders_in_grid)
                    .on_click(self.on_reel(|r, cx| r.update_settings(|s| s.folders_in_grid = !s.folders_in_grid, cx))),
            )
            .child(
                toggle("lay-auto-hide", "Auto-hide control bar (also outside fullscreen)", s.auto_hide)
                    .on_click(self.on_reel(|r, cx| r.update_settings(|s| s.auto_hide = !s.auto_hide, cx))),
            )
            .child(div().text_sm().text_color(rgb(MUTED)).child("Sidebar navigation"))
            .child(
                radio("nav-list", "List", !tree)
                    .on_click(self.on_reel(|r, cx| r.update_settings(|s| s.nav_mode = NavMode::List, cx))),
            )
            .child(
                radio("nav-tree", "Folder tree", tree)
                    .on_click(self.on_reel(|r, cx| r.update_settings(|s| s.nav_mode = NavMode::Tree, cx))),
            );

        let windows = section(
            "Windows integration",
            "Adds reel to \"Open with\" for videos. Current user only.",
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap_2()
                .child(button("int-register", "Register in Windows", true, busy).when(!busy, |b| {
                    b.on_click(self.on_reel(|r, cx| r.run_integration(Integration::Register, cx)))
                }))
                .child(button("int-remove", "Remove", false, busy).when(!busy, |b| {
                    b.on_click(self.on_reel(|r, cx| r.run_integration(Integration::Remove, cx)))
                }))
                .child(button("int-defaults", "Open Default apps", false, false).on_click(self.on_reel(|r, cx| {
                    if let Err(e) = open_default_apps() {
                        r.integration_status = Some(e);
                        cx.notify();
                    }
                }))),
        )
        .child(div().min_h(px(20.)).text_sm().text_color(rgb(MUTED)).child(status))
        .child(
            div()
                .text_xs()
                .text_color(rgb(MUTED))
                .child("Windows does not let apps make themselves the default. Choose reel in Default apps after registering."),
        );

        let updates = section("Updates", "Checked at start, once a day.")
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_4()
                    .child(div().text_sm().text_color(rgb(TEXT)).child(format!("reel {}", crate::update::CURRENT)))
                    .child(button("upd-check", "Check for updates", false, reel.update_busy).when(!reel.update_busy, |b| {
                        b.on_click(self.on_reel(|r, cx| r.check_updates(cx)))
                    })),
            )
            .child(div().min_h(px(20.)).text_sm().text_color(rgb(MUTED)).child(match (&reel.update_status, reel.update_busy) {
                (_, true) => SharedString::from("Checking..."),
                (Some(t), false) => t.clone().into(),
                (None, false) => "".into(),
            }));

        div()
            .id("settings-page")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            // Only a failed save shows here too, where the change was made; other notices are
            // about the main window.
            .children(reel.save_error.clone().map(warning_line))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_8()
                    .px_8()
                    .py_6()
                    .child(div().text_xl().text_color(rgb(TEXT)).child("Settings"))
                    .child(volume)
                    .child(skip)
                    .child(layout)
                    .child(windows)
                    .child(updates),
            )
    }
}

fn section(title: &'static str, hint: &'static str) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_3()
        .pt_6()
        .border_t_1()
        .border_color(rgb(BORDER))
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(div().text_color(rgb(TEXT)).child(title))
                .child(div().text_sm().text_color(rgb(MUTED)).child(hint)),
        )
}

pub(crate) fn radio(id: &'static str, label: &'static str, selected: bool) -> Stateful<Div> {
    let ring = div()
        .flex()
        .items_center()
        .justify_center()
        .size(px(16.))
        .rounded_full()
        .border_1()
        .border_color(rgb(if selected { ACCENT } else { MUTED }))
        .when(selected, |d| d.child(div().size(px(8.)).rounded_full().bg(rgb(ACCENT))));
    div()
        .id(id)
        .flex()
        .items_center()
        .gap_2()
        .px_2()
        .py_1()
        .rounded_md()
        .text_sm()
        .text_color(rgb(if selected { TEXT } else { MUTED }))
        .cursor_pointer()
        .hover(|s| s.bg(rgb(HOVER)).text_color(rgb(TEXT)))
        .active(|s| s.bg(rgb(BORDER)))
        .child(ring)
        .child(label)
}

/// Checkbox row; the caller toggles the setting in its click handler.
fn toggle(id: &'static str, label: &'static str, on: bool) -> Stateful<Div> {
    let boxed = div()
        .flex()
        .items_center()
        .justify_center()
        .size(px(16.))
        .rounded_sm()
        .border_1()
        .border_color(rgb(if on { ACCENT } else { MUTED }))
        .when(on, |d| d.bg(rgb(ACCENT)).child(icon("check").size_3().text_color(rgb(TEXT))));
    div()
        .id(id)
        .flex()
        .items_center()
        .gap_2()
        .px_2()
        .py_1()
        .rounded_md()
        .text_sm()
        .text_color(rgb(if on { TEXT } else { MUTED }))
        .cursor_pointer()
        .hover(|s| s.bg(rgb(HOVER)).text_color(rgb(TEXT)))
        .active(|s| s.bg(rgb(BORDER)))
        .child(boxed)
        .child(label)
}

pub(crate) fn button(id: &'static str, label: &'static str, primary: bool, disabled: bool) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .h(px(30.))
        .px_3()
        .rounded_md()
        .border_1()
        .text_sm()
        .map(|d| {
            if primary {
                d.bg(rgb(ACCENT)).border_color(rgb(ACCENT)).text_color(rgb(TEXT))
            } else {
                d.bg(rgb(PANEL)).border_color(rgb(BORDER)).text_color(rgb(TEXT))
            }
        })
        .when(disabled, |d| d.opacity(0.5))
        .when(!disabled, |d| {
            d.cursor_pointer()
                .hover(move |s| if primary { s.opacity(0.9) } else { s.bg(rgb(HOVER)) })
                .active(move |s| if primary { s.opacity(0.8) } else { s.bg(rgb(BORDER)) })
        })
        .child(label)
}

