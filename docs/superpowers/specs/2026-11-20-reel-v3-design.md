# reel v3 - design

Builds on v2 (`2026-11-19-reel-v2-design.md`). Owner feedback after using v2: "looks good"; wants less chrome, explorer-like grid handling, renaming, durations and hover previews.

## Goals

### Chrome
- **No title bar.** Remove `src/titlebar.rs` and all title bar menus (File, View, Playback, Settings). The video area reaches the top edge of the window.
- **Window buttons** (minimize, maximize/restore, close) move to the right end of the control bar, after the settings gear. The window is dragged by empty space in the control bar and the sidebar header (`WindowControlArea::Drag`); double-click there maximizes. Windows snap must keep working.
- **Control bar layout** (expanded): left: sidebar toggle icon. Center (truly centered in the bar): previous, -5 s, play/pause, +5 s, next. Right: volume slider (0..100, with mute icon), speed slider (snaps to 0.25, 0.5, 0.75, 1, 1.25, 1.5, 2; label shows current value), collapse chevron, settings gear, window buttons. No close (X) button; Esc still closes the video. Generous spacing (>= 12 px between controls, hit targets >= 32 px) to avoid misclicks. Progress bar stays above the buttons.
- **Collapsed control bar:** thin strip with progress line, time, expand chevron, sidebar toggle and the window buttons.
- **Settings** open in a separate normal window (gear button), not in the main area. One settings window at a time; gear focuses it if already open.
- **Sidebar header:** no up arrow, no Open button. `..` in the list is enough. Ctrl+O and Ctrl+N stay as keys.
- **F11** toggles fullscreen (F stays too). Fullscreen hides sidebar and control bar as today's title bar logic did (video fills the screen); leaving restores them.
- **No console window:** `#![windows_subsystem = "windows"]`.

### Overview (main grid, no video open)
- Sidebar shows only folder navigation (full height) while the overview is shown; while a video plays it keeps nav 1/3 + small grid 2/3.
- **Ctrl + mouse wheel** zooms the main grid (bigger/smaller tiles, like Explorer). Tile min width steps e.g. 140..480 px. The last size is saved in settings and restored on start.
- **Duration** in small text on every tile (main grid and sidebar grid), e.g. `12:03`. Source: Windows shell property `System.Media.Duration` first, else mpv (the thumbnail worker already loads the file). Cached next to the thumbnail.
- **Keyboard selection** (overview only): WASD and arrow keys move a selection. If nothing is selected, the first key selects the first tile. Right/D: next tile in reading order (row end continues at the start of the next row). Left/A: previous tile (row start continues at the end of the previous row). Up/W and Down/S: same column one row up/down; no wrap at the top or bottom; Down into a shorter last row selects the last tile. Enter plays the selected tile. The selection is visible (accent outline) and scrolled into view. Mouse hover does not move the selection; clicking plays as today. While a video plays, WASD/arrows keep their playback meaning.
- **Hover preview (storyboard):** hovering a tile in the main grid for ~400 ms shows a muted preview over the tile: 10 evenly spaced positions in the video, ~0.6 s each, looping, via a second headless-rendering mpv instance in a child window placed over the tile. Leaving the tile stops it and hides the window. Files under ~10 s just play from the start muted.

### Renaming
- **F2** on the selected tile, or **right-click > Rename** (context menu as a popup window), turns the tile name into an inline text field. The base name is selected, the extension kept. Enter saves, Esc cancels, clicking elsewhere saves. Invalid names (empty, `\ / : * ? " < > |`, existing file) show a short error and keep editing.
- Renaming the currently playing file: stop, rename, reload at the same position.
- Thumbnail/duration cache follows the new name (regenerated or moved; cache key includes the path).
- Text input: adapt GPUI's `examples/input.rs` (Apache-2.0) into `src/text_input.rs`.

## Non-goals
- Delete/move files, multi-select, sorting options, recursive search.

## Approaches (owner decisions 2026-11-20)
- Window buttons: right end of control bar (chosen) vs sidebar header vs none.
- Hover preview: storyboard jumps (chosen) vs fast playback with speed curve vs later.
- Rename: F2 + right-click menu with inline edit (chosen) vs F2 only vs dialog window.
- Arrow keys in overview: navigate like WASD (chosen).

## Constraints
Same as v2 (pins, English, no commits unless asked, nothing drawn by GPUI over the video, UI thread never blocks).
