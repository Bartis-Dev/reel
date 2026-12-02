# reel v2 - design

Builds on `2026-11-19-reel-design.md` (prototype). Owner tested the prototype: "very smooth and fast". v2 turns it into a daily-use player.

## Intent
A VS Code-like video player: own title bar with logo and menus, a browser for folders and media with thumbnails, a big media grid when no video is open, and a slim control bar. Integrates with Windows (open with, folder context menu, drag & drop) and runs as several independent windows.

## Goals

### Layout
```
+---------------------------------------------------------------+
| [logo] File  View  Playback  Settings      title     _  []  X |  title bar 32 px (own, draggable)
+--------+------------------------------------------------------+
| [<<]   |                                                      |
| folder |          video  (or media grid when no video)        |
| nav    |                                                      |
| 1/3    |                                                      |
|--------|                                                      |
| media  |                                                      |
| 2-col  |                                                      |
| grid   +------------------------------------------------------+
| 2/3    | ====progress=========o--------------  12:03 / 45:10  |  control bar
|        | |< <<5 || 5>> >|   0.25..2x   vol   [X close]  [v]  |
+--------+------------------------------------------------------+
```
- **Title bar (own, VS Code style):** logo (placeholder mark in the accent color), menus File / View / Playback / Settings, centered title (file name or folder), window buttons min/max/close. Drag to move, double-click to maximize, Windows snap must keep working (GPUI `WindowControlArea`).
- **Sidebar toggle** sits top left in the title bar (next to the logo). Sidebar collapses fully (0 px).
- **Sidebar, expanded:** top third is folder navigation (drive list "This PC", `..`, subfolders, up button). Bottom two thirds are the media of the current folder as a 2-column grid of thumbnails with the file name below. Click plays.
- **Main area without a video:** large media grid of the current folder (thumbnail, name, duration if known). Click plays. Shown at start, after Esc and after the close button.
- **Control bar, expanded:** progress bar (click or drag to seek), position / duration, buttons previous, -5 s, pause/play, +5 s, next, speed selector (0.25, 0.5, 0.75, 1, 1.25, 1.5, 2), volume (value + mute toggle), close video (X), collapse.
- **Control bar, collapsed:** a thin strip with only the progress line and time, a small expand icon bottom right.
- **Icons:** one set (Lucide SVGs, embedded via a GPUI AssetSource).

### Menus and popups
- Menus and dropdowns (title bar menus, speed selector) are **separate borderless GPUI windows** (`WindowKind::PopUp`), so they render above the mpv video. Owned by the main window, not topmost over other apps, close on focus loss, Esc or selection.
- Menu content (owner can change later):
  - File: Open folder... (Ctrl+O), Open file... , New window (Ctrl+N), Exit
  - View: Toggle sidebar (B), Toggle control bar, Fullscreen (F)
  - Playback: Play/Pause, Next, Previous, Speed submenu as items, Mute
  - Settings: opens the settings page

### Settings
- Shown as a page in the main area (video closed while open is not required: page replaces the video area and the video keeps playing hidden or is paused, builder's call: pause).
- Default volume: "remember last" or "fixed X %" (X 0..100).
- Windows integration: "Register in Windows" / "Remove" buttons (see below), with status text.
- Stored in `%APPDATA%\reel\settings.ini` (simple key=value, no new dependency).

### Thumbnails
- First try the Windows shell thumbnail (IShellItemImageFactory, thumbnail only, cached by Windows).
- Fallback when the shell has none: headless mpv instance renders one frame at ~10 % with `vo=image` into `%LOCALAPPDATA%\reel\thumbs\<hash>.jpg` (hash of path + size + mtime). Feasibility is checked first in a spike; if `vo=image` does not work via libmpv, fallback is "no thumbnail" placeholder and the owner is told.
- Generated in a background thread, one at a time, visible folder first. Placeholder (film icon) until ready. UI never blocks.

### Input and window behaviour
- Keys from the current version stay (W/S next/prev, A/D 5 s, arrows 10 s / volume, Q/E volume, X mute, Space pause, Esc close video, Backspace folder up, B sidebar, F fullscreen, Ctrl+O). New: Ctrl+N new window, C toggle control bar.
- **Drag & drop:** dropping a media file onto the window plays it immediately and switches the browser to its folder. Dropping a folder opens the folder. Several files: play the first.
- **Command line:** `reel <file>` plays the file, `reel <folder>` opens the folder (needed for open-with and the context menu).
- **Multiple instances:** every launch is an independent window/process (no single-instance lock). Ctrl+N starts a new process.

### Windows integration (button in settings, current user only, no admin)
- Registers reel under HKCU: ProgID `reel.media` with open command `"<exe>" "%1"`, `OpenWithProgids` for every supported extension, `Applications\reel.exe` with `SupportedTypes`, and app capabilities so reel appears in Settings > Default apps.
- Folder context menu: HKCU `Software\Classes\Directory\shell\reel` "Open in reel" and the same for `Directory\Background\shell` (right-click inside a folder).
- "Remove" deletes exactly these keys.
- Windows does not allow apps to set themselves as default; after registering, the settings page links to Settings > Default apps.

## Non-goals
- Playlists, subtitles UI, audio track selection, persisting window layout, recursive search, installer, auto-update.

## Anti-goals
- UI must stay as fast as now: no blocking on thumbnails or folder reads of large folders.
- No overlays drawn over the video by GPUI (not possible); nothing may be hidden behind the video.

## Approaches considered
- Popups: own popup windows (chosen by owner), vs hiding the video while a menu is open, vs native Win32 menus.
- Thumbnails: Windows shell first with mpv fallback (chosen by owner), vs mpv only, vs external ffmpeg.exe.
- Integration: settings button writing HKCU for the current exe path (chosen), vs a real installer.
- Delivery: all at once (chosen by owner), not phased.

## Constraints
- Same stack and pins as v1 (`gpui-pre`/`gpui-pre-platform` =0.3.13, `libmpv2` 7.0.1, windows 0.62).
- Code, comments and docs in English. No commits unless the owner asks.

## Left to the builder
- Exact sizes, spacing, icon choice per button, menu item order.
- Thumbnail size (~320 px wide source), cache eviction (none for now).
