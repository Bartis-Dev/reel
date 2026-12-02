# reel v4 - design

Builds on v3 (`2026-11-20-reel-v3-design.md`). Owner tested v3: "looks good". Decisions below were taken by the owner on 2026-11-20.

## Goals

### Top bar (back, thin)
- A thin top bar (~30 px). Left: sidebar toggle icon (moves here from the control bar), "Open" (opens the Windows folder dialog, `prompt_for_paths` directories), "Settings" (opens the existing settings window). Right: minimize, maximize/restore, close (move them out of the control bar). Empty space = window drag area, double-click maximizes. Hidden in fullscreen.

### Control bar
- Speed: a row of small buttons `0.25 0.5 0.75 1 1.25 1.5 2`, active one highlighted (accent). Replaces the speed slider so it is clearly different from volume. In narrow windows it collapses to one button that cycles through the speeds.
- Volume slider shows the value as a number with `%` next to it.
- **Auto-hide:** in fullscreen the control bar always auto-hides. Outside fullscreen auto-hide is off by default and can be turned on via a toggle button in the control bar and a setting (both the same persisted value). Auto-hidden = only the thin progress/time line stays. The full bar appears **only when the mouse reaches the bottom edge zone** (owner: showing on any mouse move would resize the video constantly, because nothing can overlay the video), and hides again 3 s after the mouse left the bar. Mouse position is detected by polling the cursor (works over the mpv child window).

### Sidebar
- Switcher at the top: `Folders | Favorites`.
- A small star button at the top left of the navigation area toggles the current folder as favorite (filled when it is one). Favorites list: click opens the folder; persisted in settings.
- Navigation mode (setting): current list (`..` + subfolders) or **folder tree from the drives** (like Explorer's left pane: drives at the top, expand arrows, children loaded in the background, current folder auto-expanded and highlighted, click opens the folder).
- The split between navigation (top) and media (bottom, while a video plays) is a draggable divider; the ratio is persisted.

### Video zoom and pan
- Mouse wheel over the playing video zooms in/out **at the mouse position**; dragging with the left mouse button pans, only while zoomed. Key `0` resets zoom. Implemented with mpv `video-zoom`, `video-pan-x`, `video-pan-y` (GPU, no re-render in GPUI).
- Mouse input over the video is the risky part (the mpv window sits there): spike first. Options: mpv forwards wheel/button bindings and `mouse-pos` to reel (custom input bindings + client messages), or make the video windows transparent to mouse input so the parent receives it. Pick what works, record the result.
- **Spike result:** mouse wheel and left click over the playing video reach GPUI handlers unchanged because the mpv child window is disabled; no mpv input forwarding needed.

### Settings (additions)
- Sidebar collapsed at start (on/off).
- Fixed volume applies **to every newly loaded video** (e.g. fixed 30 %: raise it during a clip, the next clip starts at 30 % again). "Remember last" stays as the other mode.
- Show folders in the main grid too (on/off); folder tiles navigate into the folder.
- Sidebar navigation mode: list / tree.
- Control bar auto-hide outside fullscreen (on/off), mirrored by the control bar toggle.

## Non-goals
- Overlaying controls on the video, favorites of single files, drag-reordering favorites.

## Constraints
Same as v3 (pins, English, no commits unless asked, nothing drawn by GPUI over the video, UI thread never blocks, settings via the atomic update path, screenshot driver safety rules).
