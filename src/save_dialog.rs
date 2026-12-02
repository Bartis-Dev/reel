//! "Save cuts" dialog (replace the original or save a new file next to it) and the delete
//! confirmation for drives without a recycle bin.

use std::path::{Path, PathBuf};

use gpui::{
    AnyWindowHandle, Context, Entity, FocusHandle, Focusable, Pixels, Size, Subscription, WeakEntity, Window, div,
    prelude::*, px, rgb,
};
use windows::Win32::UI::WindowsAndMessaging::SetForegroundWindow;

use crate::app::{Reel, file_name};
use crate::cuts::{default_cut_name, output_ext};
use crate::hwnd;
use crate::library;
use crate::menu::{self, Confirm, Dismiss};
use crate::settings_page::{button, radio};
use crate::text_input::{InputEvent, TextInput};
use crate::theme::*;

pub fn size(recycle_bin: bool) -> Size<Pixels> {
    gpui::size(px(440.), px(if recycle_bin { 250. } else { 272. }))
}

pub struct SaveDialog {
    reel: WeakEntity<Reel>,
    target: AnyWindowHandle,
    source: PathBuf,
    replace: bool,
    /// The original's drive has a recycle bin; if not, replacing deletes it for good.
    recycle_bin: bool,
    input: Entity<TextInput>,
    error: Option<String>,
    /// The name is being checked on disk.
    busy: bool,
    focus: FocusHandle,
    _events: Subscription,
}

/// Name the cut file gets when it replaces `source`: the same, with the output extension.
fn replace_name(source: &Path) -> String {
    let stem = source.file_stem().map(|s| s.to_string_lossy()).unwrap_or_default();
    format!("{stem}.{}", output_ext(source.extension().and_then(|e| e.to_str()).unwrap_or("")))
}

/// Target path for the dialog's choice, or why not. Touches the disk.
fn check(source: &Path, name: &str, replace: bool) -> Result<PathBuf, String> {
    let dir = source.parent().ok_or("The video has no folder")?;
    let target = library::validate_new_name(dir, source, name)?;
    if !replace {
        if source.file_name().is_some_and(|n| n.to_string_lossy().to_lowercase() == name.to_lowercase()) {
            return Err("That is the original's name: pick another one, or replace the original".into());
        }
        let ext = Path::new(name).extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
        if output_ext(&ext) != ext {
            return Err("The name must end in .mp4, .m4v, .mov, .mkv or .webm".into());
        }
    }
    Ok(target)
}

impl SaveDialog {
    pub fn new(reel: WeakEntity<Reel>, target: AnyWindowHandle, source: PathBuf, recycle_bin: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name = default_cut_name(&source);
        let stem = name.rfind('.').unwrap_or(name.len());
        let input = cx.new(|cx| TextInput::new(name, 0..stem, cx));
        let events = cx.subscribe_in(&input, window, |d, _, ev: &InputEvent, window, cx| match ev {
            InputEvent::Submit => d.save(window, cx),
            InputEvent::Cancel => d.close(window, cx),
        });
        window.focus(&input.read(cx).focus_handle(cx), cx);
        SaveDialog { reel, target, source, replace: false, recycle_bin, input, error: None, busy: false, focus: cx.focus_handle(), _events: events }
    }

    /// Hands activation back to the main window, as the menu does.
    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.remove_window();
        let _ = self.target.update(cx, |_, w, _| unsafe {
            let _ = SetForegroundWindow(hwnd(w));
        });
    }

    fn choose(&mut self, replace: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.replace = replace;
        self.error = None;
        if replace {
            window.focus(&self.focus, cx);
        } else {
            window.focus(&self.input.read(cx).focus_handle(cx), cx);
        }
        cx.notify();
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        let (source, replace) = (self.source.clone(), self.replace);
        let name = if replace { replace_name(&source) } else { self.input.read(cx).text().to_owned() };
        let check = cx.background_spawn(async move { check(&source, &name, replace) });
        cx.spawn_in(window, async move |this, cx| {
            let res = check.await;
            let _ = this.update_in(cx, |d, window, cx| match res {
                Err(msg) => {
                    d.busy = false;
                    d.error = Some(msg);
                    cx.notify();
                }
                Ok(target) => {
                    let (reel, source) = (d.reel.clone(), d.source.clone());
                    d.close(window, cx);
                    let _ = d.target.update(cx, |_, w, cx| {
                        let _ = reel.update(cx, |r, cx| r.start_save(source, target, replace, w, cx));
                    });
                }
            });
        })
        .detach();
    }
}

impl Render for SaveDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let name = if self.replace {
            div().h(px(22.)).px_1().text_color(rgb(MUTED)).child(format!("Saved as {}", replace_name(&self.source)))
        } else {
            div().h(px(22.)).child(self.input.clone())
        };
        div()
            .track_focus(&self.focus)
            .key_context(menu::CONTEXT)
            .on_action(cx.listener(|d, _: &Dismiss, w, cx| d.close(w, cx)))
            .on_action(cx.listener(|d, _: &Confirm, w, cx| d.save(w, cx)))
            .size_full()
            .flex()
            .flex_col()
            .gap_2()
            .p_4()
            .bg(rgb(PANEL))
            .border_1()
            .border_color(rgb(BORDER))
            .font_family(".SystemUIFont")
            .text_sm()
            .text_color(rgb(TEXT))
            .child(div().text_color(rgb(TEXT)).child(format!("Save cuts of {}", file_name(&self.source))))
            .child(
                radio("save-replace", "Replace original (old file to recycle bin)", self.replace)
                    .on_click(cx.listener(|d, _, w, cx| d.choose(true, w, cx))),
            )
            .children((!self.recycle_bin).then(|| {
                div()
                    .pl(px(32.))
                    .text_xs()
                    .text_color(rgb(WARN))
                    .child("This drive has no recycle bin: the original will be deleted permanently.")
            }))
            .child(radio("save-new", "Save as new file", !self.replace).on_click(cx.listener(|d, _, w, cx| d.choose(false, w, cx))))
            .child(div().pl(px(32.)).child(name))
            .child(div().h(px(18.)).text_xs().text_color(rgb(WARN)).truncate().children(self.error.clone()))
            .child(div().flex_1())
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(button("save-cancel", "Cancel", false, false).on_click(cx.listener(|d, _, w, cx| d.close(w, cx))))
                    .child(button("save-ok", "Save", true, self.busy).on_click(cx.listener(|d, _, w, cx| d.save(w, cx)))),
            )
    }
}

pub const CONFIRM_SIZE: Size<Pixels> = gpui::size(px(400.), px(150.));

/// Asks before a file on a drive without a recycle bin is deleted for good.
pub struct ConfirmDelete {
    reel: WeakEntity<Reel>,
    target: AnyWindowHandle,
    path: PathBuf,
    focus: FocusHandle,
}

impl ConfirmDelete {
    pub fn new(reel: WeakEntity<Reel>, target: AnyWindowHandle, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        ConfirmDelete { reel, target, path, focus }
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.remove_window();
        let _ = self.target.update(cx, |_, w, _| unsafe {
            let _ = SetForegroundWindow(hwnd(w));
        });
    }

    fn delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (reel, path) = (self.reel.clone(), self.path.clone());
        self.close(window, cx);
        let _ = self.target.update(cx, |_, w, cx| {
            let _ = reel.update(cx, |r, cx| r.delete_file(path, w, cx));
        });
    }
}

impl Render for ConfirmDelete {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .track_focus(&self.focus)
            .key_context(menu::CONTEXT)
            .on_action(cx.listener(|d, _: &Dismiss, w, cx| d.close(w, cx)))
            .size_full()
            .flex()
            .flex_col()
            .gap_2()
            .p_4()
            .bg(rgb(PANEL))
            .border_1()
            .border_color(rgb(BORDER))
            .font_family(".SystemUIFont")
            .text_sm()
            .text_color(rgb(TEXT))
            .child(div().truncate().child(format!("Delete {} permanently?", file_name(&self.path))))
            .child(div().text_xs().text_color(rgb(WARN)).child("This drive has no recycle bin: the file cannot be restored."))
            .child(div().flex_1())
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(button("delete-cancel", "Cancel", false, false).on_click(cx.listener(|d, _, w, cx| d.close(w, cx))))
                    .child(button("delete-ok", "Delete", true, false).on_click(cx.listener(|d, _, w, cx| d.delete(w, cx)))),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_checks() {
        assert_eq!(replace_name(Path::new(r"C:\v\clip.avi")), "clip.mp4");
        assert_eq!(replace_name(Path::new(r"C:\v\Ü clip.mkv")), "Ü clip.mkv");
        let dir = std::env::temp_dir().join(format!("reel-save-check-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("Ü clip.avi");
        std::fs::write(&src, b"x").unwrap();
        std::fs::write(dir.join("taken.mp4"), b"x").unwrap();
        assert_eq!(check(&src, "Ü clip_cut.mp4", false), Ok(dir.join("Ü clip_cut.mp4")));
        assert!(check(&src, "taken.mp4", false).unwrap_err().contains("already exists"));
        assert!(check(&src, "ü CLIP.avi", false).unwrap_err().contains("original's name"));
        assert!(check(&src, "a.txt", false).unwrap_err().contains(".webm"));
        assert!(check(&src, "a", false).is_err());
        assert!(check(&src, "a:b.mp4", false).is_err());
        assert_eq!(check(&src, "Ü clip.mp4", true), Ok(dir.join("Ü clip.mp4")));
        // Replace with a changed extension must not land on another file.
        std::fs::write(dir.join("Ü clip.mp4"), b"x").unwrap();
        assert!(check(&src, "Ü clip.mp4", true).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
