use gpui::{
    Action, AnyWindowHandle, App, Context, FocusHandle, KeyBinding, Pixels, SharedString, Window, actions, div,
    prelude::*, px, rgb,
};

use windows::Win32::UI::WindowsAndMessaging::SetForegroundWindow;

use crate::assets::icon;
use crate::hwnd;
use crate::theme::*;

actions!(menu, [Dismiss, SelectPrev, SelectNext, Confirm]);

pub(crate) const CONTEXT: &str = "Menu";
pub const WIDTH: f32 = 240.;
const ITEM_H: f32 = 28.;
const SEPARATOR_H: f32 = 9.;
const PAD: f32 = 4.;

pub fn bind_keys(cx: &mut App) {
    // Scoped to the menu so they win over the player's global Esc/Up/Down bindings.
    cx.bind_keys([
        KeyBinding::new("escape", Dismiss, Some(CONTEXT)),
        KeyBinding::new("up", SelectPrev, Some(CONTEXT)),
        KeyBinding::new("down", SelectNext, Some(CONTEXT)),
        KeyBinding::new("enter", Confirm, Some(CONTEXT)),
    ]);
}

pub struct MenuItem {
    pub label: SharedString,
    /// Key hint shown on the right.
    pub hint: Option<SharedString>,
    pub action: Box<dyn Action>,
    pub checked: bool,
}

pub enum Entry {
    Item(MenuItem),
    #[expect(dead_code, reason = "the tile context menu has one item; kept for the next menu")]
    Separator,
}

impl Entry {
    pub fn item(label: &'static str, hint: Option<&'static str>, action: impl Action) -> Entry {
        Entry::Item(MenuItem { label: label.into(), hint: hint.map(Into::into), action: Box::new(action), checked: false })
    }

    #[expect(dead_code, reason = "the tile context menu has no toggles; kept for the next menu")]
    pub fn checked(mut self, checked: bool) -> Self {
        if let Entry::Item(i) = &mut self {
            i.checked = checked;
        }
        self
    }
}

/// Logical height of a menu with these entries, for sizing its popup window.
pub fn height(items: &[Entry]) -> Pixels {
    let h: f32 = items.iter().map(|e| if matches!(e, Entry::Item(_)) { ITEM_H } else { SEPARATOR_H }).sum();
    // +2 for the 1 px border on both sides.
    px(h + 2. * PAD + 2.)
}

pub struct Menu {
    items: Vec<Entry>,
    target: AnyWindowHandle,
    selected: Option<usize>,
    focus: FocusHandle,
}

impl Menu {
    pub fn new(items: Vec<Entry>, target: AnyWindowHandle, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Menu { items, target, selected: None, focus }
    }

    /// Hands activation back synchronously: otherwise Windows may activate another app's window,
    /// and a file dialog opened by the action would get the closing popup as its owner.
    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.remove_window();
        let _ = self.target.update(cx, |_, w, _| unsafe {
            let _ = SetForegroundWindow(hwnd(w));
        });
    }

    fn run(&mut self, idx: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Entry::Item(item)) = self.items.get(idx) else { return };
        let action = item.action.boxed_clone();
        self.close(window, cx);
        let _ = self.target.update(cx, |_, w, cx| w.dispatch_action(action, cx));
    }

    fn step(&mut self, delta: isize, cx: &mut Context<Self>) {
        let items: Vec<usize> =
            self.items.iter().enumerate().filter(|(_, e)| matches!(e, Entry::Item(_))).map(|(i, _)| i).collect();
        if items.is_empty() {
            return;
        }
        let pos = self.selected.and_then(|s| items.iter().position(|&i| i == s));
        let next = match pos {
            None if delta > 0 => 0,
            None => items.len() - 1,
            Some(p) => (p as isize + delta).rem_euclid(items.len() as isize) as usize,
        };
        self.selected = Some(items[next]);
        cx.notify();
    }
}

impl Render for Menu {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut list = div()
            .track_focus(&self.focus)
            .key_context(CONTEXT)
            .on_action(cx.listener(|m, _: &Dismiss, w, cx| m.close(w, cx)))
            .on_action(cx.listener(|m, _: &SelectPrev, _, cx| m.step(-1, cx)))
            .on_action(cx.listener(|m, _: &SelectNext, _, cx| m.step(1, cx)))
            .on_action(cx.listener(|m, _: &Confirm, w, cx| {
                if let Some(i) = m.selected {
                    m.run(i, w, cx);
                }
            }))
            .size_full()
            .flex()
            .flex_col()
            .p(px(PAD))
            .bg(rgb(PANEL))
            .border_1()
            .border_color(rgb(BORDER))
            .font_family(".SystemUIFont")
            .text_xs();
        for (i, entry) in self.items.iter().enumerate() {
            list = list.child(match entry {
                Entry::Separator => div().h(px(SEPARATOR_H)).flex().items_center().child(div().h(px(1.)).w_full().bg(rgb(BORDER)))
                    .into_any_element(),
                Entry::Item(item) => div()
                    .id(i)
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap_2()
                    .h(px(ITEM_H))
                    .px_2()
                    .rounded_md()
                    .text_color(rgb(TEXT))
                    .cursor_pointer()
                    .when(self.selected == Some(i), |d| d.bg(rgb(HOVER)))
                    .hover(|s| s.bg(rgb(HOVER)))
                    .active(|s| s.bg(rgb(BORDER)))
                    .child(div().w(px(16.)).flex_none().when(item.checked, |d| {
                        d.child(icon("check").size(px(14.)).text_color(rgb(ACCENT)))
                    }))
                    .child(div().flex_1().truncate().child(item.label.clone()))
                    .children(item.hint.clone().map(|h| div().text_color(rgb(MUTED)).child(h)))
                    .on_click(cx.listener(move |m, _, w, cx| m.run(i, w, cx)))
                    .into_any_element(),
            });
        }
        list
    }
}
