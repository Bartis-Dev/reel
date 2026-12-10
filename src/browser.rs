use std::path::PathBuf;

use gpui::{
    AnyElement, Context, DispatchPhase, Div, ElementId, Entity, Hsla, MouseButton, MouseDownEvent, ObjectFit,
    RetainAllImageCache, ScrollEvent, SharedString, Stateful, WindowControlArea, canvas, div, img, prelude::*, px, relative, rgb, rgba, transparent_black, uniform_list,
};

use crate::app::{OpenFolder, Reel, SidebarTab, Slider, file_name};
use crate::settings::{NavMode, is_favorite, same_dir, set_favorite};
use crate::assets::icon;
use crate::library::{drives, format_duration, grid_columns, padded_lead};
use crate::theme::*;
use crate::thumbs::ThumbState;
use crate::tree::TreeRow;

pub const SIDEBAR_W: f32 = 280.;
pub const GRID_PAD: f32 = 16.;

/// Folder navigation; while a video plays, it takes the top part (`nav_split`) and the current
/// folder's media follow as a 2-column grid (in the overview the main grid already shows them).
pub fn sidebar(reel: &Reel, cx: &mut Context<Reel>) -> impl IntoElement {
    let playing = reel.is_playing();
    let this = cx.entity();
    // The area below the switcher is what the split divides.
    let measure = canvas(move |b, _, cx| this.update(cx, |r, _| r.side_bounds = b), |_, _, _, _| {})
        .absolute()
        .top_0()
        .left_0()
        .size_full();
    div()
        .flex()
        .flex_col()
        .w(px(SIDEBAR_W))
        .h_full()
        .flex_none()
        .bg(rgb(PANEL))
        .border_r_1()
        .border_color(rgb(BORDER))
        .child(switcher(reel.sidebar_tab, cx))
        .child(
            div()
                .relative()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .child(measure)
                .child(nav(reel, !playing, cx))
                .when(playing, |d| {
                    d.child(divider(reel.drag == Some(Slider::Split), cx)).child(
                        div()
                            .id("side-media")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .p_2()
                            .map(|d| match &reel.listing {
                                _ if reel.loading.is_some() => d,
                                Some(l) if !l.files.is_empty() => d.child(media_grid("side", &l.files, reel, 2, false, Vec::new(), cx)),
                                _ => d.child(div().p_2().text_xs().text_color(rgb(MUTED)).child("No media in this folder")),
                            }),
                    )
                }),
        )
}

/// Segmented `Folders | Favorites` switch.
fn switcher(active: SidebarTab, cx: &mut Context<Reel>) -> impl IntoElement {
    let seg = |id: &'static str, label: &'static str, tab: SidebarTab| {
        let on = active == tab;
        div()
            .id(id)
            .flex()
            .flex_1()
            .items_center()
            .justify_center()
            .h(px(24.))
            .rounded_sm()
            .text_xs()
            .cursor_pointer()
            .text_color(rgb(if on { TEXT } else { MUTED }))
            .when(on, |d| d.bg(rgb(BORDER)))
            .when(!on, |d| d.hover(|s| s.bg(rgb(HOVER)).text_color(rgb(TEXT))))
            .active(|s| s.bg(rgb(BORDER)))
            .child(label)
            .on_click(cx.listener(move |r, _, _, cx| {
                r.sidebar_tab = tab;
                cx.notify();
            }))
    };
    div()
        .flex()
        .flex_none()
        .gap_0p5()
        .p_1()
        .m_2()
        .rounded_md()
        .bg(rgb(BG))
        .child(seg("tab-folders", "Folders", SidebarTab::Folders))
        .child(seg("tab-favorites", "Favorites", SidebarTab::Favorites))
}

/// Draggable edge between the nav and the media grid; the root's mouse handler follows the drag.
fn divider(dragging: bool, cx: &mut Context<Reel>) -> impl IntoElement {
    div()
        .id("split")
        .flex_none()
        .h(px(6.))
        .w_full()
        .cursor_row_resize()
        .bg(rgb(if dragging { ACCENT } else { BORDER }))
        .hover(|s| s.bg(rgb(ACCENT)))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|r, ev: &MouseDownEvent, _, cx| {
                r.drag = Some(Slider::Split);
                let split = r.settings.nav_split;
                let top = r.side_bounds.top() + r.side_bounds.size.height * split;
                r.split_grab = (ev.position.y - top, split);
                cx.notify();
            }),
        )
}

fn nav(reel: &Reel, full: bool, cx: &mut Context<Reel>) -> impl IntoElement {
    let header = reel.dir.as_deref().map(file_name).unwrap_or_else(|| "This PC".into());
    let favorite = reel.dir.as_deref().is_some_and(|d| is_favorite(&reel.settings.favorites, d));
    let star = div()
        .id("star")
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(24.))
        .mr_1()
        .rounded_md()
        .group("star")
        .map(|d| {
            if reel.dir.is_none() {
                return d.opacity(0.4);
            }
            d.cursor_pointer()
                .hover(|s| s.bg(rgb(HOVER)))
                .active(|s| s.bg(rgb(BORDER)))
                .on_click(cx.listener(|r, _, _, cx| {
                    if let Some(dir) = r.dir.clone() {
                        // Decided from what this window shows; another window may have changed the file.
                        let on = !is_favorite(&r.settings.favorites, &dir);
                        r.update_settings(|s| set_favorite(&mut s.favorites, &dir, on), cx);
                    }
                }))
        })
        .child(
            icon(if favorite { "star-filled" } else { "star" })
                .size(px(14.))
                .text_color(rgb(if favorite { ACCENT } else { MUTED }))
                .when(reel.dir.is_some() && !favorite, |i| i.group_hover("star", |s| s.text_color(rgb(TEXT)))),
        );
    let list = match reel.sidebar_tab {
        SidebarTab::Folders if reel.settings.nav_mode == NavMode::Tree => folder_tree(reel, cx),
        SidebarTab::Folders => folder_list(reel, cx),
        SidebarTab::Favorites => favorites_list(reel, cx),
    };

    div()
        .flex()
        .flex_col()
        .map(|d| if full { d.flex_1().min_h_0() } else { d.h(relative(reel.settings.nav_split)).flex_none() })
        .child(
            div()
                .flex()
                .items_center()
                .h(px(40.))
                .flex_none()
                .px_3()
                .border_y_1()
                .border_color(rgb(BORDER))
                .child(star)
                // Also a handle to move the window, which has no title bar. Not the whole header:
                // a control area would swallow the star's clicks.
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .flex()
                        .items_center()
                        .window_control_area(WindowControlArea::Drag)
                        .child(div().min_w_0().text_sm().text_color(rgb(TEXT)).truncate().child(header)),
                ),
        )
        .child(list)
}

fn folder_list(reel: &Reel, cx: &mut Context<Reel>) -> Stateful<Div> {
    let mut list = div().id("nav").flex().flex_col().flex_1().min_h_0().overflow_y_scroll().py_1();
    if reel.dir.is_some() {
        list = list.child(row("up", "arrow-up", "..".into()).on_click(cx.listener(|r, _, w, cx| r.go_up(w, cx))));
    }
    let (dirs, row_icon): (Vec<PathBuf>, _) = match (&reel.dir, &reel.listing) {
        _ if reel.loading.is_some() => (Vec::new(), "folder"),
        (None, _) => (drives(), "hard-drive"),
        (Some(_), Some(l)) => (l.dirs.clone(), "folder"),
        _ => (Vec::new(), "folder"),
    };
    for (i, d) in dirs.into_iter().enumerate() {
        list = list.child(
            row(("dir", i), row_icon, file_name(&d)).on_click(cx.listener(move |r, _, w, cx| r.open_path(d.clone(), w, cx))),
        );
    }
    if reel.loading.is_some() {
        list = list.child(div().p_3().text_xs().text_color(rgb(MUTED)).child("Loading..."));
    }
    if let Some(err) = &reel.list_error {
        list = list.child(div().p_3().text_xs().text_color(rgb(WARN)).child(err.clone()));
    }
    list
}

const TREE_INDENT: f32 = 14.;
/// Deeper rows stop indenting, so the name keeps at least ~80 px in the sidebar.
const TREE_MAX_INDENT_LEVELS: usize = 9;

/// Explorer-style tree, drives at the top. The chevron only toggles; the name opens the folder.
/// Virtualized: only the visible rows are built (a folder can have thousands of subfolders).
fn folder_tree(reel: &Reel, cx: &mut Context<Reel>) -> Stateful<Div> {
    let list = uniform_list(
        "tree-list",
        reel.tree.rows().len(),
        cx.processor(|reel: &mut Reel, range: std::ops::Range<usize>, _, cx| {
            let rows = reel.tree.rows();
            let end = range.end.min(rows.len());
            let start = range.start.min(end);
            rows[start..end].iter().enumerate().map(|(k, r)| tree_row(reel, start + k, r, cx)).collect::<Vec<_>>()
        }),
    )
    .track_scroll(&reel.tree_scroll)
    .size_full();
    div().id("tree").flex_1().min_h_0().py_1().px_1().child(list)
}

fn tree_row(reel: &Reel, i: usize, r: &TreeRow, cx: &mut Context<Reel>) -> Stateful<Div> {
    let current = reel.dir.as_deref().is_some_and(|d| same_dir(d, &r.path));
    let group: SharedString = format!("tree-{i}").into();
    let (open, toggle) = (r.path.clone(), r.path.clone());
    let chevron = div()
        .id(("tree-chev", i))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(20.))
        .rounded_md()
        .when(r.expandable, |d| {
            d.cursor_pointer()
                .hover(|s| s.bg(rgb(BORDER)))
                .active(|s| s.bg(rgb(HOVER)))
                .on_click(cx.listener(move |rl, _, _, cx| rl.tree_toggle(&toggle, cx)))
                .child(
                    icon(if r.expanded { "chevron-down" } else { "chevron-right" })
                        .size(px(12.))
                        .text_color(rgb(MUTED))
                        .group_hover(group.clone(), |s| s.text_color(rgb(TEXT))),
                )
        });
    let label = div()
        .id(("tree-name", i))
        .flex()
        .flex_1()
        .min_w_0()
        .items_center()
        .gap_2()
        .h_full()
        .cursor_pointer()
        .on_click(cx.listener(move |rl, _, w, cx| rl.open_path(open.clone(), w, cx)))
        .child(
            icon(if r.depth == 0 { "hard-drive" } else { "folder" })
                .size(px(14.))
                .text_color(rgb(if current { ACCENT } else { MUTED })),
        )
        .child(div().truncate().child(file_name(&r.path)));
    div()
        .id(("tree-row", i))
        .group(group)
        .flex()
        .flex_none()
        .items_center()
        .w_full()
        .pl(px(4. + TREE_INDENT * r.depth.min(TREE_MAX_INDENT_LEVELS) as f32))
        .pr_2()
        .h(px(28.))
        .rounded_md()
        .text_sm()
        .text_color(rgb(if current { ACCENT } else { MUTED }))
        .when(current, |d| d.bg(rgb(HOVER)))
        .hover(|s| s.bg(rgb(HOVER)).text_color(rgb(if current { ACCENT } else { TEXT })))
        .active(|s| s.bg(rgb(BORDER)))
        .child(chevron)
        .child(label)
}

fn favorites_list(reel: &Reel, cx: &mut Context<Reel>) -> Stateful<Div> {
    let mut list = div().id("favs").flex().flex_col().flex_1().min_h_0().overflow_y_scroll().py_1();
    if reel.settings.favorites.is_empty() {
        return list.child(
            div().p_3().text_xs().text_color(rgb(MUTED)).child("No favorites yet. Use the star to add the current folder."),
        );
    }
    for (i, f) in reel.settings.favorites.iter().enumerate() {
        let path = f.clone();
        let remove = f.clone();
        let group: SharedString = format!("fav-{i}").into();
        list = list.child(
            div()
                .id(("fav", i))
                .group(group.clone())
                .flex()
                .flex_none()
                .items_center()
                .gap_2()
                .mx_1()
                .px_2()
                .py_1()
                .rounded_md()
                .cursor_pointer()
                .hover(|s| s.bg(rgb(HOVER)))
                .active(|s| s.bg(rgb(BORDER)))
                .child(icon("folder").size(px(14.)).text_color(rgb(MUTED)).group_hover(group.clone(), |s| s.text_color(rgb(TEXT))))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(div().truncate().text_sm().text_color(rgb(MUTED)).group_hover(group.clone(), |s| s.text_color(rgb(TEXT))).child(file_name(f)))
                        .child(div().truncate().text_xs().text_color(rgb(MUTED)).child(f.display().to_string())),
                )
                .child(
                    // Removes exactly this stored entry, so a favorite whose folder is gone can still go.
                    div()
                        .id(("fav-x", i))
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_center()
                        .size(px(20.))
                        .rounded_md()
                        .invisible()
                        .group_hover(group.clone(), |s| s.visible())
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(BORDER)))
                        .active(|s| s.bg(rgb(HOVER)))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(move |r, _, _, cx| {
                            r.update_settings(|s| s.favorites.retain(|p| !same_dir(p, &remove)), cx);
                        }))
                        .child(icon("x").size(px(12.)).text_color(rgb(MUTED))),
                )
                .on_click(cx.listener(move |r, _, w, cx| r.open_path(path.clone(), w, cx))),
        );
    }
    list
}

/// Slim warning line.
pub fn warning_line(text: String) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap_2()
        .px_3()
        .py_1()
        .text_xs()
        .text_color(rgb(WARN))
        .bg(rgb(PANEL))
        .border_b_1()
        .border_color(rgb(BORDER))
        .child(div().flex_1().min_w_0().truncate().child(text))
}

/// The main window's notice above the grid or the video; a click dismisses it.
pub fn notice(text: String, cx: &mut Context<Reel>) -> impl IntoElement {
    warning_line(text)
        .id("notice")
        .cursor_pointer()
        .group("notice")
        .hover(|s| s.bg(rgb(HOVER)))
        .active(|s| s.bg(rgb(BORDER)))
        // Keeps the root from taking focus, which would save (and re-check) an open rename.
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .on_click(cx.listener(|r, _, _, cx| {
            r.notice = None;
            cx.notify();
        }))
        .child(icon("x").text_color(rgb(MUTED)).group_hover("notice", |s| s.text_color(rgb(TEXT))))
}

/// Column count of the main grid at its current width and zoom.
pub fn main_columns(reel: &Reel) -> usize {
    grid_columns(reel.grid_width - 2. * GRID_PAD, reel.settings.grid_tile as f32)
}

/// Folder tiles in front of the media tiles (`folders_in_grid`): `None` is the `..` tile, then
/// the subfolders, or the drives in the overview. Empty while loading or after an error.
fn lead_tiles(reel: &Reel) -> Vec<Option<PathBuf>> {
    if !reel.settings.folders_in_grid || reel.loading.is_some() || reel.list_error.is_some() {
        return Vec::new();
    }
    match (&reel.dir, &reel.listing) {
        (None, _) => drives().into_iter().map(Some).collect(),
        (Some(_), Some(l)) => std::iter::once(None).chain(l.dirs.iter().cloned().map(Some)).collect(),
        _ => Vec::new(),
    }
}

/// Grid children in front of media tile 0: the folder tiles plus blanks that end their last row,
/// so the media tiles keep their own rows. Keyboard selection and scrolling add this to a media index.
pub fn grid_lead(reel: &Reel) -> usize {
    padded_lead(lead_tiles(reel).len(), main_columns(reel))
}

/// Large grid of the current folder, shown while no video plays.
pub fn main_grid(reel: &Reel, cx: &mut Context<Reel>) -> impl IntoElement {
    let this = cx.entity();
    let zoom = this.clone();
    // Reports the available width so the column count follows window resizes, and turns
    // Ctrl+wheel into zoom. Capture phase, so the grid does not also scroll.
    let measure = canvas(
        move |b, _, cx| {
            this.update(cx, |r, cx| {
                let w = f32::from(b.size.width);
                if r.grid_width != w {
                    r.grid_width = w;
                    cx.notify();
                // GPUI applies the scroll against this frame's layout, so only once that layout used the current width.
                } else if r.reveal_pending {
                    r.reveal_pending = false;
                    if let Some(i) = r.selected {
                        r.grid_scroll.scroll_to_item(grid_lead(r) + i);
                    }
                    cx.notify();
                }
            })
        },
        move |b, _, window, _| {
            window.on_mouse_event(move |ev: &ScrollEvent, phase, _, cx| {
                if phase != DispatchPhase::Capture || !b.contains(&ev.position) {
                    return;
                }
                // Scrolling and zooming move the tiles away under the preview.
                zoom.update(cx, |r, _| r.stop_preview());
                if !ev.modifiers.control {
                    return;
                }
                // 16 px per line, as for the volume wheel. ponytail: a notch is taken as 3 lines (the
                // Windows default); read SPI_GETWHEELSCROLLLINES if other settings feel off.
                let y = f32::from(ev.delta.pixel_delta(px(16.)).y);
                if y != 0. {
                    zoom.update(cx, |r, cx| r.zoom_grid(y, cx));
                }
                cx.stop_propagation();
            });
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full();

    let outer = div().relative().flex_1().min_h_0().child(measure);
    let files = reel.listing.as_ref().map(|l| l.files.as_slice()).unwrap_or_default();
    let content = if let Some(target) = &reel.loading {
        div().pt(px(120.)).flex().justify_center().px_6().text_sm().text_color(rgb(MUTED)).child(format!("Loading {target}..."))
    } else if let Some(err) = &reel.list_error {
        empty_state("Cannot open this folder", err.clone().into(), cx)
    } else if files.is_empty() && lead_tiles(reel).is_empty() {
        let title = if reel.dir.is_some() { "No media in this folder" } else { "No folder open" };
        empty_state(title, "Open a folder with Ctrl+O or pick one in the sidebar.".into(), cx)
    } else {
        // The cells are direct children of the scroll container, so the scroll handle can
        // bring the selected one into view.
        let lead = lead_cells(reel, cx);
        let grid = media_grid("main", files, reel, main_columns(reel), true, lead, cx).content_start().p(px(GRID_PAD));
        if files.is_empty() {
            let hint = div().px(px(GRID_PAD)).text_sm().text_color(rgb(MUTED)).child("No media in this folder");
            let scroll = div().id("main-media").size_full().overflow_y_scroll().track_scroll(&reel.grid_scroll);
            return outer.child(scroll.child(grid).child(hint));
        }
        return outer.child(grid.id("main-media").size_full().overflow_y_scroll().track_scroll(&reel.grid_scroll));
    };
    outer.child(div().id("main-media").size_full().overflow_y_scroll().child(content))
}

/// Folder tiles plus blank cells that end their row (see `grid_lead`).
fn lead_cells(reel: &Reel, cx: &mut Context<Reel>) -> Vec<AnyElement> {
    let tiles = lead_tiles(reel);
    let blanks = grid_lead(reel) - tiles.len();
    let mut cells: Vec<AnyElement> = tiles
        .into_iter()
        .enumerate()
        .map(|(i, target)| {
            let (row_icon, name) = match &target {
                None => ("arrow-up", "..".into()),
                Some(d) if reel.dir.is_none() => ("hard-drive", file_name(d)),
                Some(d) => ("folder", file_name(d)),
            };
            folder_tile(i, row_icon, name)
                .on_click(cx.listener(move |r, _, w, cx| match &target {
                    Some(d) => r.open_path(d.clone(), w, cx),
                    None => r.go_up(w, cx),
                }))
                .into_any_element()
        })
        .collect();
    cells.extend((0..blanks).map(|_| div().into_any_element()));
    cells
}

/// Same box as a media tile, so folders and media line up.
fn folder_tile(i: usize, row_icon: &'static str, name: SharedString) -> Stateful<Div> {
    div()
        .id(("folder-tile", i))
        .flex()
        .flex_col()
        .gap_1()
        .min_w_0()
        .p_1()
        .rounded_md()
        .border_2()
        .border_color(transparent_black())
        .cursor_pointer()
        .hover(|s| s.bg(rgb(HOVER)))
        .active(|s| s.bg(rgb(BORDER)))
        .child(
            div()
                .w_full()
                .aspect_ratio(16. / 9.)
                .flex()
                .items_center()
                .justify_center()
                .rounded_sm()
                .bg(rgb(PANEL))
                .child(icon(row_icon).size(px(28.)).text_color(rgb(MUTED))),
        )
        .child(div().px_0p5().text_sm().text_color(rgb(TEXT_SOFT)).truncate().child(name))
}

fn empty_state(title: &'static str, hint: SharedString, cx: &mut Context<Reel>) -> Div {
    div()
        .flex()
        .flex_col()
        .items_center()
        .gap_2()
        .pt(px(120.))
        .px_6()
        .child(icon("folder").size(px(32.)).text_color(rgb(MUTED)))
        .child(div().text_color(rgb(TEXT)).child(title))
        .child(div().text_sm().text_color(rgb(MUTED)).child(hint))
        .child(
            header_button("empty-open", "Open folder...")
                .mt_2()
                .on_click(cx.listener(|r, _, window, cx| r.open_folder(&OpenFolder, window, cx))),
        )
}

fn media_grid(
    id: &'static str,
    files: &[PathBuf],
    reel: &Reel,
    cols: usize,
    large: bool,
    lead: Vec<AnyElement>,
    cx: &mut Context<Reel>,
) -> Div {
    // The main grid only shows while nothing plays, so it marks the keyboard selection instead.
    let current = if large { reel.selected } else { reel.current() };
    let mut grid = div().grid().grid_cols(cols as u16).gap(px(if large { 12. } else { 6. })).children(lead);
    for (i, f) in files.iter().enumerate() {
        let thumb = reel.thumbs.get(f);
        let name = match reel.renaming.as_ref().filter(|r| &r.path == f) {
            Some(r) => r.input.clone().into_any_element(),
            None => div().truncate().child(file_name(f)).into_any_element(),
        };
        let path = f.clone();
        // Main grid: reports the thumbnail rect for the hover preview window.
        let probe = large.then(|| {
            let this = cx.entity();
            canvas(
                move |b, window, cx| {
                    let s = window.scale_factor();
                    this.update(cx, |r, _| r.place_preview(i, b, s));
                },
                |_, _, _, _| {},
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .into_any_element()
        });
        let c = cell((id, i), name, thumb, reel.thumbs.duration(f).filter(|_| !crate::library::is_image(f)), &reel.image_cache, current == Some(i), large, probe)
            .when(large, |c| c.on_hover(cx.listener(move |r, hovered: &bool, window, cx| r.hover_tile(i, *hovered, window, cx))))
            .on_click(cx.listener(move |r, _, window, cx| {
                r.play(i, window, cx);
                cx.notify();
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |r, ev: &MouseDownEvent, window, cx| r.open_tile_menu(path.clone(), ev.position, window, cx)),
            );
        grid = grid.child(c);
    }
    grid
}

#[allow(clippy::too_many_arguments)]
fn cell(
    id: (&'static str, usize),
    name: AnyElement,
    thumb: ThumbState,
    dur: Option<f64>,
    cache: &Entity<RetainAllImageCache>,
    active: bool,
    large: bool,
    probe: Option<AnyElement>,
) -> Stateful<Div> {
    let border: Hsla = if active { rgb(ACCENT).into() } else { transparent_black() };
    // Main grid: the keyboard selection gets a 2 px ring (reserved on every tile, so nothing
    // shifts) and no fill, so it reads differently from mouse hover.
    div()
        .id(id)
        .flex()
        .flex_col()
        .gap_1()
        .min_w_0()
        .p_1()
        .rounded_md()
        .map(|d| if large { d.border_2() } else { d.border_1() })
        .border_color(border)
        .cursor_pointer()
        .when(active && !large, |d| d.bg(rgb(HOVER)))
        .hover(|s| s.bg(rgb(HOVER)))
        .active(|s| s.bg(rgb(BORDER)))
        .child(
            // The film icon stays while the thumbnail is pending or impossible.
            div()
                .relative()
                .w_full()
                .aspect_ratio(16. / 9.)
                .flex()
                .items_center()
                .justify_center()
                .rounded_sm()
                .bg(rgb(if large { PANEL } else { BG }))
                .map(|d| match thumb {
                    // Without an explicit cache, GPUI keeps every decoded image for the process lifetime.
                    ThumbState::Ready(p) => {
                        d.child(img(p).image_cache(cache).size_full().rounded_sm().object_fit(ObjectFit::Cover))
                    }
                    _ => d.child(icon("film").size(px(if large { 28. } else { 18. })).text_color(rgb(MUTED))),
                })
                .children(dur.map(|secs| {
                    div()
                        .absolute()
                        .right_1()
                        .bottom_1()
                        .px_1()
                        .rounded_sm()
                        .bg(rgba(BG << 8 | 0xcc))
                        .text_xs()
                        .text_color(rgb(TEXT))
                        .child(format_duration(secs))
                }))
                .children(probe),
        )
        .child(
            div()
                .px_0p5()
                .when(large, |d| d.text_sm())
                .when(!large, |d| d.text_xs())
                .text_color(rgb(if active { TEXT } else { TEXT_SOFT }))
                .child(name),
        )
}

fn row(id: impl Into<ElementId>, row_icon: &'static str, label: SharedString) -> Stateful<Div> {
    let group: SharedString = "nav-row".into();
    div()
        .id(id.into())
        .group(group.clone())
        .flex()
        .flex_none()
        .items_center()
        .gap_2()
        .mx_1()
        .px_2()
        .h(px(28.))
        .rounded_md()
        .text_sm()
        .text_color(rgb(MUTED))
        .cursor_pointer()
        .hover(|s| s.bg(rgb(HOVER)).text_color(rgb(TEXT)))
        .active(|s| s.bg(rgb(BORDER)))
        .child(icon(row_icon).size(px(14.)).text_color(rgb(MUTED)).group_hover(group, |s| s.text_color(rgb(TEXT))))
        .child(div().truncate().child(label))
}

pub fn header_button(id: &'static str, label: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .px_2()
        .py_0p5()
        .rounded_md()
        .text_xs()
        .text_color(rgb(MUTED))
        .cursor_pointer()
        .hover(|s| s.bg(rgb(HOVER)).text_color(rgb(TEXT)))
        .active(|s| s.bg(rgb(BORDER)))
        .child(label)
}
