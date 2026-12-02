use gpui::{
    Action, AnyElement, Context, Div, MouseButton, MouseDownEvent, ScrollEvent, Stateful, Window, canvas, div, prelude::*,
    px, relative, rgb,
};

use crate::app::{AddMarker, Back5, CancelSave, CutPoint, DiscardCuts, Fwd5, Mute, Next, Pause, Prev, Reel, SaveCuts, Slider, UndoCut, clock};
use crate::assets::icon;
use crate::library::{SPEEDS, next_speed, speed_pos};
use crate::theme::*;

const BAR_H: f32 = 64.;
/// Row below the progress line for the hovered marker's label or its note field.
pub(crate) const LABEL_H: f32 = 24.;
/// The bar with a video loaded: progress line, label row, one row of controls.
const BAR_PLAYING_H: f32 = 76.;
const LABEL_W: f32 = 340.;
/// Space between controls, generous so neighbours are not misclicked.
const GAP: f32 = 12.;
const SLIDER_MIN_W: f32 = 40.;
const VOLUME_TEXT_W: f32 = 36.;
/// Mute button, gap, smallest slider, gap, percentage text.
const VOLUME_MIN_W: f32 = 32. + 4. + SLIDER_MIN_W + 4. + VOLUME_TEXT_W;
const SPEED_LABEL_W: f32 = 36.;
/// Fixed speed slider, gap, label: the group never shrinks, so every tick stays hittable.
const SPEED_W: f32 = 120. + 4. + SPEED_LABEL_W;
/// The speed slider collapsed to its label, which cycles through the speeds.
const SPEED_CYCLE_W: f32 = SPEED_LABEL_W + 8.;
/// Volume group without the slider: mute button, gap, percentage text.
const VOLUME_COMPACT_W: f32 = 32. + 4. + VOLUME_TEXT_W;
/// Room the time text needs in the left half, besides the gap before the cut buttons.
const TIME_W: f32 = 80.;
/// Height of the thin strip left at the window bottom while an auto-hide bar is hidden.
pub const REVEAL_H: f32 = 8.;
/// Which controls of the bar are collapsed, from the window width and whether a save runs.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Squeeze {
    speed: bool,
    volume: bool,
    save: bool,
}

/// Bar padding plus the transport with its gaps.
const CENTER_W: f32 = 24. + 2. * GAP + 5. * 32. + 4. * GAP;

impl Squeeze {
    /// Left half: the cut buttons (scissors plus undo, discard and save, or the save progress), gap, speed.
    fn left_w(self, saving: bool) -> f32 {
        let save = match (saving, self.save) {
            (false, _) => 3. * 32.,
            (true, false) => SAVE_PROGRESS_W,
            (true, true) => SAVE_COMPACT_W,
        };
        32. + save + GAP + if self.speed { SPEED_CYCLE_W } else { SPEED_W }
    }

    /// Right half: volume group, gap, marker and auto-hide buttons.
    fn right_w(self) -> f32 {
        (if self.volume { VOLUME_COMPACT_W } else { VOLUME_MIN_W }) + GAP + 2. * 32.
    }

    /// Window width the bar needs: padding, transport with its gaps, and the minimum of both halves.
    fn needed(self, saving: bool) -> f32 {
        CENTER_W + self.left_w(saving) + self.right_w()
    }

    /// The left half (half of what the transport leaves) has room for the time text; otherwise it
    /// would show clipped to a few pixels.
    fn time_fits(self, width: f32, saving: bool) -> bool {
        (width - CENTER_W) / 2. >= self.left_w(saving) + GAP + TIME_W
    }

    /// The least collapsed state that fits: speed slider first, then the volume slider, then the save progress.
    /// The speed slider also collapses when that makes room for the time text, which matters while cutting.
    fn for_width(width: f32, saving: bool) -> Squeeze {
        let steps = [(false, false, false), (true, false, false), (true, true, false), (true, true, true)];
        let all = steps.map(|(speed, volume, save)| Squeeze { speed, volume, save });
        let fit = all.into_iter().find(|s| width >= s.needed(saving)).unwrap_or(all[3]);
        if fit == all[0] && !fit.time_fits(width, saving) && all[1].time_fits(width, saving) {
            return all[1];
        }
        fit
    }
}

/// Control bar at the bottom of the window. With `auto_hide` it shrinks to the progress line until
/// revealed. Window buttons and the sidebar toggle live in the top bar.
pub fn render(reel: &Reel, width: f32, auto_hide: bool, cx: &mut Context<Reel>) -> impl IntoElement {
    let s = &reel.status;
    let playing = reel.is_playing();
    let time = div()
        .flex_none()
        .text_xs()
        .text_color(rgb(MUTED))
        .when(playing, |d| d.child(format!("{} / {}", clock(reel.cuts.to_edited(s.pos)), clock(reel.edited_dur()))));
    let bar = div()
        .id("control-bar")
        .flex_none()
        .flex()
        .flex_col()
        .w_full()
        .bg(rgb(PANEL))
        .relative()
        // Hover is decided from mouse moves over these bounds, not `on_hover`: that one ends on a
        // key press and never sees the mouse leave the window on Windows.
        .child(bar_probe(cx));

    if auto_hide && !reel.bar_shown {
        return bar.child(progress(reel, REVEAL_H, 2., 4., cx).w_full());
    }
    let bar = bar.border_t_1().border_color(rgb(BORDER));

    let saving = reel.saving.is_some();
    let squeeze = Squeeze::for_width(width, saving);
    let transport = div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(GAP))
        .child(transport_button("prev", "skip-back", Prev, playing))
        .child(transport_button("back5", "rewind", Back5, playing))
        .child(transport_button("play-pause", if s.paused || !playing { "play" } else { "pause" }, Pause, playing))
        .child(transport_button("fwd5", "fast-forward", Fwd5, playing))
        .child(transport_button("next", "skip-forward", Next, playing));

    // In a narrow window the sliders shrink to their minimum width.
    let volume = div()
        .id("volume")
        .flex()
        .min_w(px(if squeeze.volume { VOLUME_COMPACT_W } else { VOLUME_MIN_W }))
        .overflow_hidden()
        .items_center()
        .gap_1()
        .on_scroll(cx.listener(|r, ev: &ScrollEvent, _, cx| {
            let dy = f32::from(ev.delta.pixel_delta(px(16.)).y);
            if dy != 0. {
                r.change_volume(if dy > 0. { 5 } else { -5 }, cx);
            }
        }))
        .child(action_button("mute", if s.muted { "volume-x" } else { "volume-2" }, Mute))
        .children((!squeeze.volume).then(|| slider("volume-slider", s.volume as f32 / 100., Slider::Volume, 0, reel, cx)))
        .child(
            div()
                .flex_none()
                .w(px(VOLUME_TEXT_W))
                .text_xs()
                .text_color(rgb(MUTED))
                .child(format!("{}%", s.volume)),
        );

    let label = format!("{}x", s.speed);
    let speed = if squeeze.speed {
        div()
            .id("speed-cycle")
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .w(px(SPEED_CYCLE_W))
            .h(px(32.))
            .rounded_md()
            .text_xs()
            .text_color(rgb(MUTED))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(HOVER)).text_color(rgb(TEXT)))
            .active(|s| s.bg(rgb(BORDER)))
            .child(label)
            .on_click(cx.listener(|r, _, _, cx| r.set_speed(next_speed(r.status.speed), cx)))
            .into_any_element()
    } else {
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_1()
            .child(slider("speed-slider", speed_pos(s.speed), Slider::Speed, SPEEDS.len(), reel, cx))
            .child(div().flex_none().w(px(SPEED_LABEL_W)).text_xs().text_color(rgb(MUTED)).child(label))
            .into_any_element()
    };

    let auto_on = reel.settings.auto_hide;
    let auto_toggle = icon_button("auto-hide", if auto_on { "eye-off" } else { "eye" })
        .on_click(cx.listener(|r, _, _, cx| r.update_settings(|s| s.auto_hide = !s.auto_hide, cx)));

    let error = div().min_w_0().text_xs().text_color(rgb(WARN)).truncate().children(s.error.clone());

    // Both sides grow from zero width alike, so the transport sits in the true center as long as
    // the right side fits into half the bar; in a narrower window it shifts left instead of overlapping.
    // The left side holds the cut buttons and the speed slider at its end, directly beside the
    // transport, and clips the time text. The icon buttons sit flush: at the smallest window there is no room for gaps.
    // The scissors flash red after a refused switch away from the video being cut.
    let scissors = if reel.cut_flash.is_some() && playing {
        icon_button_tinted("cut-point", "scissors", CUT, CUT)
            .bg(rgb(HOVER))
            .on_click(|_, window, cx| window.dispatch_action(CutPoint.boxed_clone(), cx))
    } else {
        transport_button("cut-point", "scissors", CutPoint, playing)
    };
    let cut_group = div()
        .flex()
        .flex_none()
        .child(scissors)
        .map(|d| match &reel.saving {
            Some(s) => d.child(save_progress(s.progress, s.finishing, squeeze.save)),
            None => d
                .child(transport_button("cut-undo", "undo-2", UndoCut, reel.can_undo_cuts()))
                .child(transport_button("cut-discard", "x", DiscardCuts, reel.has_cuts()))
                .child(transport_button("cut-save", "save", SaveCuts, reel.can_save_cuts())),
        });
    let left = div()
        .flex()
        .flex_1()
        .min_w(px(squeeze.left_w(saving)))
        .overflow_hidden()
        .h_full()
        .items_center()
        .gap(px(GAP))
        .child(div().flex().flex_1().min_w_0().overflow_hidden().gap(px(GAP)).when(squeeze.time_fits(width, saving), |d| d.child(time)).child(error))
        .child(cut_group)
        .child(speed);
    // An explicit minimum: the automatic one would count the volume slider at full width and push
    // the auto-hide button off the edge.
    let right = div()
        .flex()
        .flex_1()
        .min_w(px(squeeze.right_w()))
        .h_full()
        .items_center()
        .justify_end()
        .gap(px(GAP))
        .child(volume)
        .child(
            div()
                .flex()
                .flex_none()
                .child(transport_button("marker", "bookmark-plus", AddMarker, playing))
                .child(auto_toggle),
        );

    bar.h(px(if playing { BAR_PLAYING_H } else { BAR_H }))
        .px_3()
        .child(div().pr_3().child(progress(reel, 16., 3., 6., cx).w_full()))
        .when(playing, |d| d.child(marker_row(reel, cx)))
        .child(div().flex().flex_1().items_center().child(left).child(div().px(px(GAP)).child(transport)).child(right))
}

/// Seek bar: click seeks, drag scrubs (continued by the root view's mouse move handler).
fn progress(reel: &Reel, hit_h: f32, track_h: f32, hover_h: f32, cx: &mut Context<Reel>) -> Stateful<Div> {
    let frac = reel.bar_frac(reel.status.pos);
    let dragging = reel.drag == Some(Slider::Progress);
    div()
        .id("progress")
        .group("progress")
        .relative()
        .flex()
        .items_center()
        .h(px(hit_h))
        .cursor_pointer()
        .child(bounds_probe(Slider::Progress, cx))
        .child(
            div()
                .w_full()
                .h(px(track_h))
                .rounded_full()
                .bg(rgb(BORDER))
                // Thick while a piece is lit, so its highlight reads with the pointer down at the trash button.
                .when(dragging || reel.piece_hover.is_some(), |d| d.h(px(hover_h)))
                .group_hover("progress", |st| st.h(px(hover_h)))
                .overflow_hidden()
                .child(div().h_full().w(relative(frac)).rounded_full().bg(rgb(ACCENT)))
                // Over the played part, so a piece already passed lights up too.
                .children(piece_highlight(reel)),
        )
        .children(overlays(reel, hit_h))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|r, ev: &MouseDownEvent, window, cx| {
                // A click on a tick edits its note instead of seeking; the root must not take focus then.
                if let Some(i) = r.marker_at(ev.position.x) {
                    window.prevent_default();
                    r.click_marker(i, window, cx);
                    return;
                }
                r.drag = Some(Slider::Progress);
                r.drag_to(ev.position, cx);
                cx.notify();
            }),
        )
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(|r, ev: &MouseDownEvent, window, cx| {
                if let Some(i) = r.marker_at(ev.position.x) {
                    window.prevent_default();
                    r.delete_marker(i, window, cx);
                }
            }),
        )
}

/// Marks drawn over the seek bar's track, on the edited timeline: the split points (red) and the
/// markers. Those inside a removed piece are gone with it.
fn overlays(reel: &Reel, hit_h: f32) -> Vec<AnyElement> {
    // Before the duration is known every tick would sit at the left edge.
    if reel.status.dur <= 0. {
        return Vec::new();
    }
    let tick_h = (hit_h - 2.).max(4.);
    let editing = reel.marker_edit.as_ref().map(|e| e.id);
    let tick = |t: f64, color: u32| {
        div()
            .absolute()
            .top(px((hit_h - tick_h) / 2.))
            .left(relative(reel.bar_frac(t)))
            .ml(px(-1.))
            .w(px(2.))
            .h(px(tick_h))
            .rounded_full()
            .bg(rgb(color))
            .into_any_element()
    };
    let removed = &reel.cuts.removed;
    let splits = reel.cuts.splits.iter().filter(|&&t| !removed.iter().any(|&(a, b)| a < t && t < b)).map(|&t| tick(t, CUT));
    let markers = reel.markers.iter().filter(|m| reel.marker_shown(m.t)).map(|m| {
        let lit = reel.marker_hover == Some(m.id) || editing == Some(m.id);
        tick(m.t, if lit { WARN } else { TEXT })
    });
    splits.chain(markers).collect()
}

/// The hovered piece, lit inside the progress track.
fn piece_highlight(reel: &Reel) -> Option<AnyElement> {
    let (a, b) = reel.piece_hover?;
    let (fa, fb) = (reel.bar_frac(a), reel.bar_frac(b));
    Some(div().absolute().top_0().bottom_0().left(relative(fa)).w(relative(fb - fa)).bg(rgb(TEXT)).opacity(0.35).into_any_element())
}

/// Size of the trash button under a hovered piece; it fits the label row.
const TRASH_W: f32 = 24.;

const SAVE_BAR_W: f32 = 48.;
const SAVE_TEXT_W: f32 = 32.;
/// Save icon, bar, its percentage and the cancel button.
const SAVE_PROGRESS_W: f32 = 8. + 16. + 4. + SAVE_BAR_W + 4. + SAVE_TEXT_W + 32.;
/// Only the percentage and the cancel button.
const SAVE_COMPACT_W: f32 = 8. + SAVE_TEXT_W + 4. + 32.;

/// A running "Save cuts": its progress and a cancel button (inert once the files are being moved).
/// The save icon in front keeps it from reading as a second volume slider; a narrow bar drops it and the bar.
fn save_progress(frac: f32, finishing: bool, compact: bool) -> Div {
    let text = div().flex_none().w(px(SAVE_TEXT_W)).text_xs().text_color(rgb(MUTED)).child(format!("{}%", (frac * 100.).round()));
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap_1()
        .pl_2()
        .w(px(if compact { SAVE_COMPACT_W } else { SAVE_PROGRESS_W }))
        .when(!compact, |d| {
            d.child(icon("save").text_color(rgb(ACCENT))).child(
                div()
                    .flex_none()
                    .w(px(SAVE_BAR_W))
                    .h(px(4.))
                    .rounded_full()
                    .bg(rgb(BORDER))
                    .child(div().h_full().w(relative(frac.clamp(0., 1.))).rounded_full().bg(rgb(ACCENT))),
            )
        })
        .child(text)
        .child(transport_button("cut-save-cancel", "x", CancelSave, !finishing))
}

/// Under the progress line: the hovered marker's `"{clock} {note}"`, the open note field, or the
/// trash button of the hovered piece. Inside the bar, so it never covers the video. A marker wins
/// over the piece: its label shows while the pointer is on its tick (on the bar line), the trash
/// once the pointer is down in this row, where no tick is hit.
fn marker_row(reel: &Reel, cx: &mut Context<Reel>) -> Div {
    let row = div().flex_none().flex().items_center().w_full().h(px(LABEL_H)).pr_3().text_xs();
    let at = |id| {
        let (x, w) = reel.marker_x(id)?;
        let m = reel.markers.iter().find(|m| m.id == id)?;
        Some((m, px(x.min(w - LABEL_W).max(0.))))
    };
    let edited = |t| clock(reel.cuts.to_edited(t));
    if let Some(edit) = &reel.marker_edit {
        let Some((m, left)) = at(edit.id) else { return row };
        return row.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .ml(left)
                .w(px(LABEL_W))
                .child(div().flex_none().text_color(rgb(MUTED)).child(edited(m.t)))
                .child(div().flex_1().min_w_0().child(edit.input.clone())),
        );
    }
    if let Some((m, left)) = reel.marker_hover.and_then(at) {
        let text = if m.note.is_empty() { edited(m.t) } else { format!("{} {}", edited(m.t), m.note) };
        return row.child(
            div().ml(left).max_w(px(LABEL_W)).px_2().py_0p5().rounded_sm().bg(rgb(HOVER)).text_color(rgb(TEXT)).truncate().child(text),
        );
    }
    let Some((a, b)) = reel.piece_hover else { return row };
    let w = reel.progress_width();
    let center = (reel.bar_frac(a) + reel.bar_frac(b)) / 2. * w;
    let trash = div()
        .id("piece-delete")
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .ml(px((center - TRASH_W / 2.).clamp(0., (w - TRASH_W).max(0.))))
        .size(px(TRASH_W))
        .rounded_md()
        .cursor_pointer()
        .group("piece-delete")
        .hover(|s| s.bg(rgb(HOVER)))
        .active(|s| s.bg(rgb(BORDER)))
        .child(icon("trash-2").text_color(rgb(MUTED)).group_hover("piece-delete", |s| s.text_color(rgb(CUT))))
        // Its own row below the seek bar, so the click never seeks.
        .on_click(cx.listener(move |r, _, _, cx| r.remove_piece((a + b) / 2., cx)));
    row.child(trash)
}

/// Horizontal slider: click jumps, drag follows; the value comes from `frac`. With `ticks` > 1 that many
/// evenly spaced marks are drawn on the track (the owner of the value snaps to them).
fn slider(id: &'static str, frac: f32, target: Slider, ticks: usize, reel: &Reel, cx: &mut Context<Reel>) -> Stateful<Div> {
    let frac = frac.clamp(0., 1.);
    let dragging = reel.drag == Some(target);
    let thumb = div()
        .absolute()
        .top(px(-4.))
        .left(relative(frac))
        .ml(px(-6.))
        .size(px(12.))
        .rounded_full()
        .bg(rgb(if dragging { TEXT } else { MUTED }))
        .group_hover(id, |s| s.bg(rgb(TEXT)));
    let track = div()
        .relative()
        .w_full()
        .h(px(4.))
        .rounded_full()
        .bg(rgb(BORDER))
        .child(bounds_probe(target, cx))
        .child(div().h_full().w(relative(frac)).rounded_full().bg(rgb(ACCENT)))
        .children((0..ticks).filter(|_| ticks > 1).map(|i| {
            div().absolute().top(px(-2.)).left(relative(i as f32 / (ticks - 1) as f32)).ml(px(-1.)).w(px(2.)).h(px(8.)).rounded_full().bg(rgb(MUTED))
        }))
        .child(thumb);
    div()
        .id(id)
        .group(id)
        .flex()
        .items_center()
        // Room for the ticks to be told apart and hit.
        .w(px(if ticks > 1 { 120. } else { 88. }))
        .min_w(px(SLIDER_MIN_W))
        .h(px(32.))
        .px_2()
        .rounded_md()
        .cursor_pointer()
        .hover(|s| s.bg(rgb(HOVER)))
        .active(|s| s.bg(rgb(BORDER)))
        .child(track)
        .on_mouse_down(MouseButton::Left, start_drag(target, cx))
}

/// Reports the control bar's window-space bounds for the auto-hide hover test.
fn bar_probe(cx: &mut Context<Reel>) -> impl IntoElement {
    let this = cx.entity();
    canvas(
        move |b, window, cx| {
            this.update(cx, |r, cx| {
                r.bar_bounds = b;
                // The bar may have moved or resized under a resting mouse (fullscreen, a notice line), which sends no move.
                if window.is_window_hovered() {
                    let over = b.contains(&window.mouse_position());
                    if over != r.bar_hover {
                        r.bar_hovered(over, window, cx);
                    }
                }
            })
        },
        |_, _, _, _| {},
    )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
}

/// Reports an element's window-space bounds, so mouse x can be turned into a slider value.
fn bounds_probe(target: Slider, cx: &mut Context<Reel>) -> impl IntoElement {
    let this = cx.entity();
    canvas(move |b, _, cx| this.update(cx, |r, _| r.set_slider_bounds(target, b)), |_, _, _, _| {})
        // Without explicit insets an absolute child starts after the parent's padding.
        .absolute()
        .top_0()
        .left_0()
        .size_full()
}

fn start_drag(target: Slider, cx: &mut Context<Reel>) -> impl Fn(&MouseDownEvent, &mut Window, &mut gpui::App) + 'static {
    cx.listener(move |r, ev: &MouseDownEvent, _, cx| {
        r.drag = Some(target);
        r.drag_to(ev.position, cx);
        cx.notify();
    })
}

pub(crate) fn icon_button(id: &'static str, name: &'static str) -> Stateful<Div> {
    icon_button_tinted(id, name, MUTED, TEXT)
}

fn icon_button_tinted(id: &'static str, name: &'static str, rest: u32, hover: u32) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(32.))
        .rounded_md()
        .cursor_pointer()
        .group(id)
        .hover(|s| s.bg(rgb(HOVER)))
        .active(|s| s.bg(rgb(BORDER)))
        // Svg does not inherit the parent's text color, so the tint is set on the icon itself.
        .child(icon(name).text_color(rgb(rest)).group_hover(id, |s| s.text_color(rgb(hover))))
}

fn action_button(id: &'static str, name: &'static str, action: impl Action) -> Stateful<Div> {
    icon_button(id, name).on_click(move |_, window, cx| window.dispatch_action(action.boxed_clone(), cx))
}

/// Transport buttons stay in place without a video, only dimmed and inert.
fn transport_button(id: &'static str, name: &'static str, action: impl Action, enabled: bool) -> Stateful<Div> {
    if enabled {
        return action_button(id, name, action);
    }
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(32.))
        .opacity(0.4)
        .child(icon(name).text_color(rgb(MUTED)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collapses_in_order() {
        let at = |w, saving| Squeeze::for_width(w, saving);
        let none = Squeeze { speed: false, volume: false, save: false };
        let speed = Squeeze { speed: true, volume: false, save: false };
        assert_eq!(at(1280., true), none);
        assert_eq!(at(1040., false), none);
        assert_eq!(at(748., false), none);
        assert_eq!(at(747., false), speed);
        assert_eq!(at(640., false), speed);
        assert_eq!(at(796., true), none);
        assert!(at(795., true).speed && !at(795., true).volume);
        assert_eq!(at(640., true), Squeeze { speed: true, volume: true, save: false });
        assert!(at(635., true).save);
        for saving in [false, true] {
            assert!(Squeeze::for_width(640., saving).needed(saving) <= 640.);
        }
    }

    #[test]
    fn speed_collapses_for_the_time_text() {
        let at = |w, saving| Squeeze::for_width(w, saving);
        let speed = Squeeze { speed: true, volume: false, save: false };
        assert_eq!(at(1039., false), speed);
        assert_eq!(at(1000., false), speed);
        assert_eq!(at(808., false), speed);
        // No room for the time text either way: the slider stays.
        assert!(!at(807., false).speed);
        assert_eq!(at(1000., true), speed);
        assert!(!at(903., true).speed);
    }

    #[test]
    fn time_text_only_with_room() {
        let fits = |w, saving| Squeeze::for_width(w, saving).time_fits(w, saving);
        assert!(fits(1280., false) && fits(1280., true) && fits(1000., false) && fits(1000., true));
        assert!(!fits(640., false) && !fits(640., true));
        assert!(fits(808., false) && !fits(807., false));
    }
}
