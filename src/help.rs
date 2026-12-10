use gpui::{
    Bounds, Context, Div, FocusHandle, TitlebarOptions, Window, WindowBounds, WindowOptions, div, prelude::*, px, rgb,
    size,
};
use windows::Win32::UI::WindowsAndMessaging::{GWLP_HWNDPARENT, SetWindowLongPtrW};

use crate::app::{Close, Reel};
use crate::hwnd;
use crate::theme::*;

/// (keys, what they do); `/` separates alternative keys.
type Rows = &'static [(&'static str, &'static str)];

// Mirrors `app::bind_keys` and the mouse handlers; keep both in step.
const SECTIONS: &[(&str, Rows)] = &[
    (
        "Playback",
        &[
            ("Space", "Play / pause"),
            ("A / D", "Short skip back / forward (5 s default, see Settings; times the speed)"),
            ("Left / Right", "Long skip back / forward (10 s default, see Settings; times the speed)"),
            (", / .", "One frame back / forward (pauses)"),
            ("W / PageDown", "Next video"),
            ("S / PageUp", "Previous video"),
            ("E / Up", "Volume up"),
            ("Q / Down", "Volume down"),
            ("X", "Mute"),
            ("M", "Add a marker at the current position"),
            ("0", "Reset video zoom"),
            ("Esc / Shift", "Close the video (back to the overview)"),
            ("V", "Move the open file to .delete in its folder"),
        ],
    ),
    (
        "Overview",
        &[
            ("W A S D / Arrows", "Move the selection"),
            ("Enter / Space", "Play the selected video"),
            ("F2", "Rename the selected video"),
            ("Delete", "Move the selected video to the recycle bin"),
            ("V", "Move the selected file to .delete in its folder"),
            ("Backspace", "Folder up"),
        ],
    ),
    (
        "Cutting",
        &[
            ("C", "Split the video at the current position"),
            ("Delete", "Remove the piece at the current position"),
            ("Ctrl+Z", "Undo the last split or removal"),
        ],
    ),
    (
        "Window",
        &[
            ("F / F11", "Fullscreen"),
            ("B", "Show / hide the sidebar"),
            ("Ctrl+O", "Open a folder"),
            ("Ctrl+N", "New window"),
        ],
    ),
    (
        "Mouse",
        &[
            ("Wheel on video", "Zoom at the cursor"),
            ("Drag on video", "Pan while zoomed"),
            ("Ctrl+Wheel on grid", "Bigger / smaller tiles"),
            ("Wheel on volume", "Volume up / down"),
            ("Click marker", "Jump there and edit its note"),
            ("Right-click marker", "Delete the marker"),
            ("Hover piece > trash", "Remove that piece (with splits)"),
            ("Right-click tile", "Rename, Delete"),
        ],
    ),
];

impl Reel {
    /// Opens the controls overview, or brings it to the front if it is already open.
    pub(crate) fn open_help_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(h) = self.help_window
            && h.update(cx, |_, w, _| w.activate_window()).is_ok()
        {
            return;
        }
        let reel = cx.entity();
        let owner = hwnd(window);
        let screen = window.display(cx);
        let display = screen.as_ref().map(|d| d.id());
        let height = screen.map_or(760., |d| f32::from(d.visible_bounds().size.height) - 60.).clamp(360., 760.);
        // Deferred like the settings window: the new window must not open while this `Reel` is being updated.
        cx.defer(move |cx| {
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(display, size(px(520.), px(height)), cx))),
                titlebar: Some(TitlebarOptions { title: Some("reel controls".into()), ..Default::default() }),
                ..Default::default()
            };
            let opened = cx.open_window(options, |w, cx| cx.new(|cx| HelpWindow::new(w, cx)));
            reel.update(cx, |r, cx| {
                let Ok(handle) = opened else {
                    r.notice = Some("Cannot open the controls window".into());
                    cx.notify();
                    return;
                };
                let _ = handle.update(cx, |_, w, _| unsafe {
                    // Owned by the main window: stays above it and closes with it.
                    SetWindowLongPtrW(hwnd(w), GWLP_HWNDPARENT, owner.0 as isize);
                });
                r.help_window = Some(handle.into());
            });
        });
    }
}

pub struct HelpWindow {
    focus: FocusHandle,
}

impl HelpWindow {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        HelpWindow { focus }
    }
}

impl Render for HelpWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .track_focus(&self.focus)
            .on_action(cx.listener(|_, _: &Close, w, _| w.remove_window()))
            .size_full()
            .bg(rgb(BG))
            .font_family(".SystemUIFont")
            .child(
                div()
                    .id("help-scroll")
                    .size_full()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap_5()
                    .p_6()
                    .child(div().text_lg().text_color(rgb(TEXT)).child("Controls"))
                    .children(SECTIONS.iter().map(|(title, rows)| section(title, rows))),
            )
    }
}

fn section(title: &'static str, rows: Rows) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(div().text_xs().text_color(rgb(MUTED)).child(title.to_uppercase()))
        .children(rows.iter().map(|(keys, what)| {
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(div().flex().flex_none().w(px(190.)).gap_1().flex_wrap().children(keys.split(" / ").map(chip)))
                .child(div().flex_1().min_w_0().text_sm().text_color(rgb(TEXT)).child(*what))
        }))
}

fn chip(key: &'static str) -> Div {
    div()
        .px_1p5()
        .py(px(1.))
        .rounded_sm()
        .border_1()
        .border_color(rgb(BORDER))
        .bg(rgb(PANEL))
        .text_xs()
        .text_color(rgb(TEXT))
        .child(key)
}
