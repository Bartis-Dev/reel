use gpui::{
    Action, Context, Div, MouseButton, Stateful, Window, WindowControlArea, div, prelude::*, px, rgb,
};

use crate::app::{OpenFolder, Reel, ToggleSidebar};
use crate::assets::icon;
use crate::library::Kind;
use crate::theme::*;

pub const TOPBAR_H: f32 = 30.;
const CAPTION_W: f32 = 44.;

/// Slim bar at the top: sidebar toggle, Open, Settings, Controls on the left, window buttons on the right,
/// empty space in between moves the window (there is no title bar).
pub fn render(kind: Kind, window: &Window, cx: &mut Context<Reel>) -> impl IntoElement {
    div()
        .flex()
        .flex_none()
        .items_center()
        .w_full()
        .h(px(TOPBAR_H))
        .bg(rgb(PANEL))
        .border_b_1()
        .border_color(rgb(BORDER))
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap_1()
                .px_1()
                .child(button("tb-sidebar", "panel-left", None).on_click(action(ToggleSidebar)))
                .child(button("tb-open", "folder-open", Some("Open")).on_click(action(OpenFolder)))
                .child(
                    button("tb-settings", "settings", Some("Settings"))
                        .on_click(cx.listener(|r, _, w, cx| r.open_settings_window(w, cx))),
                )
                .child(
                    button("tb-controls", "keyboard", Some("Controls"))
                        .on_click(cx.listener(|r, _, w, cx| r.open_help_window(w, cx))),
                )
                .child(kind_switch(kind, cx)),
        )
        .child(div().flex_1().h_full().min_w(px(8.)).window_control_area(WindowControlArea::Drag))
        .child(window_buttons(window))
}

/// Segmented switch for what the grid lists; the active segment carries the accent.
fn kind_switch(current: Kind, cx: &mut Context<Reel>) -> Div {
    let segment = |id: &'static str, label: &'static str, kind: Kind, cx: &mut Context<Reel>| {
        let active = kind == current;
        div()
            .id(id)
            .flex()
            .items_center()
            .h(px(20.))
            .px(px(8.))
            .rounded_sm()
            .text_xs()
            .cursor_pointer()
            .when(active, |d| d.bg(rgb(ACCENT)).text_color(rgb(TEXT)))
            .when(!active, |d| d.text_color(rgb(MUTED)).hover(|s| s.bg(rgb(HOVER)).text_color(rgb(TEXT))).active(|s| s.bg(rgb(BORDER))))
            .child(label)
            .on_click(cx.listener(move |r, _, w, cx| r.set_kind(kind, w, cx)))
    };
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(2.))
        .ml_2()
        .p(px(2.))
        .rounded_md()
        .border_1()
        .border_color(rgb(BORDER))
        .child(segment("kind-videos", "Videos", Kind::Videos, cx))
        .child(segment("kind-images", "Images", Kind::Images, cx))
        .child(segment("kind-both", "Both", Kind::Both, cx))
}

fn action(a: impl Action) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static {
    move |_, window, cx| window.dispatch_action(a.boxed_clone(), cx)
}

fn button(id: &'static str, name: &'static str, label: Option<&'static str>) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .gap_1p5()
        .h(px(24.))
        .min_w(px(24.))
        .px(px(if label.is_some() { 8. } else { 0. }))
        .rounded_md()
        .cursor_pointer()
        .group(id)
        .hover(|s| s.bg(rgb(HOVER)))
        .active(|s| s.bg(rgb(BORDER)))
        // Svg and text do not inherit hover color from the parent, so each is tinted itself.
        .child(icon(name).text_color(rgb(MUTED)).group_hover(id, |s| s.text_color(rgb(TEXT))))
        .children(label.map(|l| div().text_xs().text_color(rgb(MUTED)).group_hover(id, |s| s.text_color(rgb(TEXT))).child(l)))
}

fn window_buttons(window: &Window) -> Div {
    let max_icon = if window.is_maximized() { "copy" } else { "square" };
    div()
        .flex()
        .flex_none()
        .h(px(TOPBAR_H))
        .child(caption_button("win-min", "minus", WindowControlArea::Min, false))
        .child(caption_button("win-max", max_icon, WindowControlArea::Max, false))
        .child(caption_button("win-close", "x", WindowControlArea::Close, true))
}

/// Clicks arrive as non-client messages from the hit test, not as GPUI click events.
fn caption_button(id: &'static str, name: &'static str, area: WindowControlArea, close: bool) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .w(px(CAPTION_W))
        .h(px(TOPBAR_H))
        .cursor_pointer()
        .group(id)
        .window_control_area(area)
        .hover(move |s| s.bg(rgb(if close { CLOSE_HOVER } else { HOVER })))
        .active(move |s| if close { s.bg(rgb(CLOSE_HOVER)).opacity(0.8) } else { s.bg(rgb(BORDER)) })
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .child(icon(name).text_color(rgb(MUTED)).group_hover(id, move |s| s.text_color(rgb(TEXT))))
}
