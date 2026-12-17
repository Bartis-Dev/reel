# reel

Keyboard-driven local video player for Windows. Rust + GPUI for the UI, libmpv for playback (hardware decoding, all common codecs).

A window without title bar: a slim top bar carries the sidebar toggle, Open, Settings, Controls and the window buttons, a sidebar holds folder navigation (Folders | Favorites) and thumbnails, a large media grid shows while no video is open, and one control bar at the bottom carries the playback controls. Every window is an independent process.

Media extensions: videos mp4, mkv, webm, mov, avi, m4v, wmv, flv, ts, gif; images jpg, jpeg, png, webp, bmp.

## Install

Download from the [latest release](https://github.com/Bartis-Dev/reel/releases/latest):

- **`reel-setup-<version>.exe`** (recommended): installs reel for your user only, no admin rights, into `%LOCALAPPDATA%\Programs\reel` (reel.exe with libmpv-2.dll and ffmpeg.exe next to it), with a Start menu entry (so Windows search finds it) and a desktop icon. It registers reel under "Open with" for all media types (see Settings, Windows integration). Uninstall it under Settings > Apps; it removes that registration and asks whether to delete your data as well.
- **`reel-portable-<version>.exe`**: one exe with libmpv and ffmpeg inside (bundle build, see Build). Put it anywhere and start it, nothing is installed.

Both keep their data in `%APPDATA%\reel` (settings.ini, reel.db) and `%LOCALAPPDATA%\reel` (thumbnails, the portable exe's runtime folder).

**Updates:** at start, at most once a day, reel asks GitHub for a newer release and offers to download it; once downloaded it asks again before it closes (unsaved cuts are lost). Settings > Updates checks by hand. The installed version runs the new setup, the portable exe replaces itself and starts again. The exes are not code-signed, so SmartScreen may warn on the first start ("More info" > "Run anyway").

## Videos, Images, Both

A switch in the top bar sets what the grid and the sidebar list: Videos, Images or Both. It follows what was opened: an image (command line, Explorer, drop, tile) switches to Images, a video to Videos, and a folder keeps the current choice; a new window starts with Both. Changing it by hand closes the open file and reads the folder again (refused while the video has cuts). Images open in the player like videos and stay up until the next file; W / S step through them. They get no duration badge and no hover preview.

## Keys

Playback keys (a video is open):

| Key | Action |
|---|---|
| W / PageDown | next file in folder |
| S / PageUp | previous file in folder |
| A / D | short skip back / forward, 5 s by default (Settings), times the speed (2x: 10 s, 0.25x: 1.25 s) |
| Left / Right | long skip back / forward, 10 s by default (Settings), times the speed |
| , / . | one frame back / forward (pauses) |
| E / Up | volume +5 |
| Q / Down | volume -5 |
| X | mute |
| Space | pause / play |
| V | move the open file into `.delete` in its folder (see Delete) |
| Esc / Shift | close the video (back to the grid, leaves fullscreen); Shift only as a lone tap, not with another key. Esc in the settings window: close it |
| Backspace | folder up (drive root -> drive list) |
| B | toggle sidebar |
| 0 | reset video zoom and pan |
| M | add a marker at the current position |
| C | split the video at the current position (see Cutting) |
| Delete | remove the piece at the current position (see Cutting); in the overview it deletes the selected file |
| Ctrl+Z | undo the last split or removal |
| F / F11 | fullscreen (no top bar or sidebar; the control bar auto-hides) |
| Ctrl+O | open folder dialog |
| Ctrl+N | new window (new reel process) |

Overview keys (no video open, main grid shown) replace the movement keys:

| Key | Action |
|---|---|
| A / D / Left / Right | select previous / next tile (row ends continue in the next / previous row) |
| W / S / Up / Down | select the tile above / below (no wrap-around) |
| Enter / Space | play the selected tile |
| F2 | rename the selected tile |
| Delete | move the selected tile's file to the recycle bin |
| V | move the selected tile's file into `.delete` in its folder |

All other keys keep their meaning; C, Ctrl+Z, `,` and `.` do nothing without a video. While a name is being edited, letters and the keys above are typed into the field instead (Enter saves, Esc cancels).

## Window

- **No title bar.** Drag the window by empty space in the top bar or by the sidebar header; double-click there maximizes, Windows snap works. Minimum window size is 640x360.
- **Top bar:** sidebar toggle, Open (folder dialog), Settings, Controls (a window listing all keys and mouse actions; Esc closes it) and the Videos | Images | Both switch on the left; minimize, maximize, close on the right. Hidden in fullscreen.
- **Sidebar:** a `Folders | Favorites` switch on top. While no video plays the navigation fills the sidebar; while a video plays the navigation takes the top part and the media of the current folder show below as a 2-column grid (click plays). The divider between them is draggable, and the ratio is saved (`nav_split`, 15 % to 85 %).
  - **Folders** starts at the drive list ("This PC"). Setting "Sidebar navigation": *List* (click into folders, `..` goes back) or *Folder tree* (Explorer-like: drives at the top, the chevron expands and collapses, a click on the name opens the folder; the current folder is expanded to and highlighted; children load in the background).
  - **Favorites:** the star in the sidebar header adds or removes the current folder. A favorite opens on click; its x (shown on hover) removes it. Stored in `settings.ini`.
- **Main area:** the video, or a large grid of the current folder while no video is open. With the setting "Show folders in the main grid" the subfolders (and `..`, or the drives in the overview) are tiles in front of the media; they open on click only. Folders load in the background; a folder that takes longer than 400 ms shows "Loading...", and a missing or dead network path only shows a notice. Ctrl+mouse wheel over the grid zooms the tiles (20 px per notch, 140 to 480 px; a touchpad needs about one notch worth of scrolling per step); the size is saved as `grid_tile` half a second after the last step, and new windows start with the last saved size. Each tile shows the video duration (`m:ss`, `h:mm:ss` from one hour) as a badge.
- **Video zoom and pan:** the mouse wheel over the playing video zooms at the cursor (1/4 octave per notch, up to 16x); dragging with the left button pans while zoomed. `0` resets. Ctrl+wheel is not used for this. Zoom resets when another video starts or the video closes.
- **Warning line:** problems (unreadable folder, failed rename, rejected drop) show in one line above the grid or the video; a click on it dismisses it.
- **Control bar** (full window width, also shown without a video): progress bar on top (click or drag to seek). Left: position / duration (on the edited timeline, see Cutting), then split (scissors, same as `C`), undo (same as Ctrl+Z), discard all cuts (X) and Save cuts, then the speed slider (see Speed). Center: previous, -5 s, play / pause, +5 s, next (dimmed without a video; -5 s / +5 s follow the speed like A / D). Right: mute button, volume slider and volume in % (mouse wheel over it changes the volume too), marker button, auto-hide toggle (eye). In a narrower window the bar gives way in this order: the speed slider becomes its label (a click cycles through the speeds), then the volume slider goes, then the save progress shrinks to the percentage and cancel button; the speed slider also collapses when that makes room for the time text (below about 1040 px), and the time text hides when the left half has no room for it even then (below about 808 px, 904 px while saving). At the minimum width of 640 px every button stays visible.
- **Auto-hide:** in fullscreen the control bar always hides; outside fullscreen it does when the eye button (which also sets the setting "Auto-hide control bar") is on. After 3 s without the mouse over it the bar shrinks to a thin progress line; moving the mouse to the bottom 8 px of the window or over the line brings it back. A slider drag that leaves the bar keeps it open until the button is released.

## Speed

A slider with seven ticks (0.25, 0.5, 0.75, 1, 1.25, 1.5, 2) left of the transport; click or drag snaps to a tick, a label shows the value (`1.25x`).

## Markers

`M` or the bookmark button puts a tick at the current position of the progress bar. Hovering a tick shows its time and note in a label below the bar (the video keeps playing). A left click on a tick seeks there and opens a note field (Enter saves, Esc cancels); a right click deletes the marker. Markers persist per file in `reel.db` and follow renames done in reel.

## Cutting

Cutting works like a video editor. While a video plays, `C` or the scissors button sets a split point at the current position; nothing is removed by a split. Splits divide the video into pieces and show as red ticks on the progress bar. A split within 0.04 s (one frame at 25 fps) of another split, of the start or of the end is ignored, as is one inside a removed piece. For an exact point, step with `,` / `.` first: the split lands on the shown frame.

To remove a piece, hover it on the progress bar (with at least one split, on the shown control bar only): it lights up and a trash button appears under it, in the row below the bar; a click on it removes the piece. `Delete` removes the piece the playhead is in. The last remaining piece can never be removed (a notice says so). After a removal the playhead jumps to the start of the next remaining piece (or of the previous one at the end). A marker tick keeps its hover label and click: while the pointer is on a tick, the row shows the marker's label instead of the trash button; move the pointer down into the row to reach the trash.

Removed pieces disappear from the timeline: the progress bar, the time text (`position / duration`), clicking and dragging on the bar, A / D, Left / Right and the -5 s / +5 s buttons, marker ticks and their labels and the split ticks all use the edited timeline (the video minus the removed pieces before a point); markers inside a removed piece are hidden. Playback runs through the original file and jumps over removed pieces. Ctrl+Z or the undo button takes back the last split or removal, any number of steps. The X button discards all splits and removals at once (no confirmation, no undo).

While the video has a split or a removal, reel does not switch away from it: next / previous (keys and buttons), a click on another tile, Esc, dropping a file or opening one from another folder show "Save or discard the cuts first" and the scissors button flashes red for a second. Browsing folders in the sidebar, rename, settings and closing the window still work; closing the window discards the cuts. Cuts live only in memory. The original file is not touched until you save.

**Save cuts** (enabled when at least one piece is removed) opens a dialog: *Replace original* (old file to the recycle bin; permanent deletion if the drive has none, the dialog says so) or *Save as new file* (name prefilled `<name>_cut.<ext>`). The file keeps exactly the remaining pieces (neighbouring ones are joined). The cut is exact: ffmpeg re-encodes the kept parts (H.264 CRF 18 + AAC 192k for mp4, m4v, mov, mkv; VP9 + Opus for webm; other sources such as avi become mp4; videos without audio work). Progress and a cancel button show in the control bar and the UI stays usable; splits and removals wait until the save is done. ffmpeg writes `<target>.part-<pid>`, which is renamed when done. Afterwards the cut file is loaded, markers are carried over with shifted positions (markers inside removed pieces are dropped), and it has no cuts.

## Rename

F2 (overview) or right-click on any tile > "Rename" turns the name into a text field with the base name selected. Enter or a click elsewhere in reel saves, Esc cancels. Switching to another window (Alt+Tab, a notification) keeps the field open and saves nothing. Names with `\ / : * ? " < > |`, control characters, a trailing dot or space, Windows device names (CON, NUL, COM1, ...) or an existing file name are refused with a notice and the field stays open. A rename never overwrites. If the file is playing, reel releases it, renames, and resumes at the same position (still paused if it was paused), with its cuts kept.

## Delete

Right-click on any tile > "Delete", or Delete on the selected tile in the overview, moves the file to the Windows recycle bin without asking (restore it from there). On a drive without a recycle bin (network share, USB drive) a popup asks first, because the file is then deleted permanently. Deleting the playing file (from the sidebar grid's menu) stops it and plays the file that follows it, or returns to the overview if there is none; while it has cuts this is refused like any other switch. The file's markers and its cached thumbnail and duration are removed. A file that cannot be deleted (locked by another program) stays and a notice says why.

**V** moves the file into a `.delete` subfolder of its own folder instead (created on demand, never replaces a file there: a taken name gets ` (2)`, ` (3)`, ...). Nothing is asked. On the open file it then plays the next one, like Delete; in the overview it takes the selected tile. To delete for good, empty `.delete` in Explorer; to keep a file, move it back.

## Hover preview

Hovering a tile of the main grid for 400 ms starts a muted storyboard preview inside the tile: 10 points at 5 %, 15 %, ..., 95 % of the video, 600 ms each (clips under 10 s just play from the start). It stops when the mouse leaves, a menu opens, or a video starts, and gives up after about 3 s without a first frame. It only starts while the window is active and no rename is being saved. It uses a second mpv in its own child window.

## Settings

Settings window (Settings in the top bar). One per main window: the gear brings an open one to the front, and it closes together with the main window. Changes apply at once; a failed save shows there and in the main window.

- **Layout:** "Sidebar collapsed at start", "Show folders in the main grid", "Auto-hide control bar (also outside fullscreen)", and "Sidebar navigation" (List or Folder tree).
- **Start volume:** "Remember last volume" or "Fixed volume" (0 to 100 %, steps of 5).
- **Skip:** 5, 10, 15 or 30 s, separately for A / D plus the transport buttons and for the arrow keys.
- **Windows integration:** "Register in Windows" adds reel for the current user (HKCU only, no admin): ProgID `reel.media`, "Open with" for all media extensions and capabilities (older versions also added an "Open in reel" folder context menu entry; registering again removes it) so reel is listed in Settings > Default apps. "Remove" deletes exactly these keys. Once registered, every start of a newer reel.exe (release build) moves the registration to itself, so opening a video always starts the latest build; an older copy started by hand never takes it back, and debug builds never touch it. Windows does not let apps make themselves the default: choose reel in Settings > Default apps ("Open Default apps" button).

Stored in `%APPDATA%\reel\settings.ini` (`key=value`). Markers are in SQLite, `%APPDATA%\reel\reel.db` (WAL, shared by all windows); a `cuts` table left there by reel v5 is not used. Several windows share the file; each change re-reads it first and writes atomically (temp file + rename).

## Thumbnails

One background thread per window makes thumbnails, current folder first: the Windows shell thumbnail first, a separate headless mpv (`vo=image`, frame at 10 %) as fallback. A film icon stays while pending or when no thumbnail is possible (broken file). Cached as JPEG in `%LOCALAPPDATA%\reel\thumbs`, keyed by path + size + mtime. The cache is never pruned. Decoded thumbnails in memory are freed when another folder is shown.

## Opening files

- **Command line:** `reel <folder>` opens the folder, `reel <file>` opens its folder and plays it. Relative paths work.
- **Drag & drop:** drop a folder to open it, or a media file to play it (several items: the first one). Other files only show a notice. mpv's own drop handling is turned off (`drag-and-drop=no`), so mpv never loads a drop behind reel's back; a drop onto the playing video itself may be refused.
- **Open with / default app:** after "Register in Windows", via Explorer.
- **Multiple windows:** every launch and Ctrl+N is its own process (no single-instance lock).

## Build

Requirements: Rust stable (MSVC target), Visual Studio C++ build tools.

1. Download `mpv-dev-x86_64-*.7z` from [shinchiro/mpv-winbuild-cmake releases](https://github.com/shinchiro/mpv-winbuild-cmake/releases) and extract `libmpv-2.dll` into `vendor/mpv/`. It is gitignored (121 MB).
2. `vendor/mpv/mpv.lib` (import library) is committed. To regenerate it for a newer DLL, from a VS developer shell:
   ```
   dumpbin /exports libmpv-2.dll   # turn the name column into mpv.def (LIBRARY libmpv-2.dll / EXPORTS ...)
   lib /def:mpv.def /name:libmpv-2.dll /out:mpv.lib /machine:X64
   ```
3. Download `ffmpeg-release-essentials.zip` from [gyan.dev](https://www.gyan.dev/ffmpeg/builds/) (static x64 build, currently 9.1; check it against the published `ffmpeg-release-essentials.zip.sha256`) and put only `bin/ffmpeg.exe` into `vendor/ffmpeg/`. It is gitignored (111 MB). The build is configured with `--enable-gpl --enable-version3`, so ffmpeg.exe is licensed GPLv3 (see the zip's `LICENSE`); reel runs it as a separate process for saving cuts and does not link it. When you pass on a bundled reel.exe, the ffmpeg source of that release (9.1) is available from [ffmpeg.org](https://ffmpeg.org/download.html#get-sources) and the build scripts from [gyan.dev](https://www.gyan.dev/ffmpeg/builds/).
4. `cargo run -- "C:\path\to\videos"` (path argument optional), or `cargo build --release`. `build.rs` copies the DLL and ffmpeg.exe next to the exe and embeds the app icon `assets/reel.ico` as icon resource 1 (GPUI loads it for the window and taskbar) using the Windows SDK `rc.exe`; without it the build warns and has no icon.
5. Portable release: `cargo build --release --features bundle` embeds `libmpv-2.dll` and `ffmpeg.exe` into `reel.exe` (about 235 MB). Copying only that exe to another PC is enough: on first start it extracts both to `%LOCALAPPDATA%\reel\runtime\<content hash>\` (temp name + rename, safe with several reel processes starting at once) and loads libmpv from there. `libmpv-2.dll` is delay-loaded (`/DELAYLOAD`) and `.cargo/config.toml` links the MSVC C runtime statically, so no VC++ redistributable is needed. Runtime folders of older builds are not deleted. Needs Windows 10 or newer and a GPU driver that provides `vulkan-1.dll` (imported by libmpv); without it reel shows a message and exits. Use `--target-dir target/bundle` to keep a running dev build's exe unlocked.

Checks: `cargo test`, `cargo clippy --all-targets`, `cargo build --release --features bundle`.

Release: bump `version` in `Cargo.toml`, commit, then push an annotated tag `v<version>` whose message holds the release notes. `.github/workflows/release.yml` downloads `libmpv-2.dll` and `ffmpeg.exe` from this repo's prerelease `deps` (replace those assets there to update them), tests, builds the installer from `installer.iss` (Inno Setup, normal release build) and the portable exe (`--features bundle`), and publishes both with their SHA-256. Locally: `ISCC /DAppVersion=<version> installer.iss` after `cargo build --release`, output in `dist\`. `reel.exe --register` / `--unregister` add or remove the Explorer registration and exit (the installer and uninstaller call them). `src/update.rs` is the same file in tube.

Tests: `cargo test`. They use the tiny clips in `tests/fixtures` and a throwaway `HKCU\Software\reel-test-*` registry sandbox, never the real `Software\Classes`.

## Source map

- `src/main.rs`: window setup, start path from the command line.
- `src/app.rs`: the `Reel` view: state, actions, key bindings, background folder loading, layout.
- `src/menu.rs`, `src/popup.rs`: the tile context menu as an owned Win32 popup window (it must cover the video).
- `src/text_input.rs`: single-line text field (selection, clipboard, own key context) used for rename, marker notes and the save dialog.
- `src/topbar.rs`: top bar (sidebar toggle, Open, Settings, Controls, window buttons, drag space).
- `src/help.rs`: the "reel controls" window listing all keys and mouse actions (opened by Controls in the top bar).
- `src/browser.rs`: sidebar (switcher, folder list, favorites, split), media grids, folder tiles.
- `src/tree.rs`: folder tree state (expand / collapse, lazy children, reveal of the current folder), no UI.
- `src/controls.rs`: control bar (cut buttons, speed slider, transport, volume, marker button, auto-hide), progress bar on the edited timeline with split and marker ticks, piece hover with its trash button, narrow-window collapse order.
- `src/cuts.rs`: the cut edit (splits, removed pieces, undo, discard), original / edited time mapping, skip and keep-segment math, ffmpeg command line, output names.
- `src/cutter.rs`: runs ffmpeg in the background (progress, cancel, kill-on-close job object) and moves files to the recycle bin (Save cuts, Delete).
- `src/save_dialog.rs`: the Save cuts dialog and the delete confirmation for drives without a recycle bin (popup windows).
- `src/store.rs`: SQLite store for markers (`reel.db`).
- `src/runtime.rs`, `src/runtime_name.rs`: locates libmpv and ffmpeg; with `bundle` extracts them to `%LOCALAPPDATA%\reel\runtime\<hash>` (the hash is also computed by `build.rs`).
- `src/player.rs`: mpv renders into a disabled Win32 child window of the GPUI window (`wid`). Disabled so keyboard focus stays in GPUI; mpv's own input is off.
- `src/preview.rs`: hover preview of a main-grid tile: a second, muted mpv in its own hidden child window, stepping through 10 storyboard points.
- `src/library.rs`: path resolving, folder listing, media filter, next / previous index, zoom / pan math.
- `src/thumbs.rs`: thumbnail worker and cache.
- `src/settings.rs`, `src/settings_page.rs`: settings file (incl. favorites, nav mode, split) and the settings window.
- `src/integration.rs`: Windows registry integration.
- `src/assets.rs`, `src/theme.rs`: embedded Lucide icons, design tokens.

Design and plan: `docs/superpowers/`.

## Known limits

- Windows only. GPUI cannot draw over the video (the child window covers it); the tile context menu is a popup window for that reason.
- Fullscreen shows only the video (no top bar, no sidebar); the control bar auto-hides there and everything comes back when leaving it.
- The folder tree reads the drives once at start; a drive connected later shows up in new windows only.
- Folder tiles in the grid are mouse-only: keyboard selection skips them.
- Skipping removed pieces polls the position every ~50 ms: a frame or two of a removed piece can flash before the jump (about 100 ms of video at 2x).
- Saving cuts is a re-encode: it takes time and the result is not bit-identical. A hard-killed reel leaves `<target>.part-<pid>` behind (no media extension, so it is not listed; delete it by hand). Cancel and normal exit remove it.
- reel needs `vulkan-1.dll`, which comes with GPU drivers: a VM without a GPU driver cannot run it.
- Old runtime folders in `%LOCALAPPDATA%\reel\runtime` are never pruned (about 235 MB per build).
- Markers of files deleted outside reel stay in `reel.db`; there is no cleanup.
- A favorite's remove x is hover-only.
- No auto-advance at the end of a file.
- The hover preview is a native child window and covers the duration badge of its tile while it runs.
- Zoom speed assumes the Windows default of 3 lines per wheel notch; another setting makes Ctrl+wheel zoom faster or slower.
- A zoom in the last half second before the window closes is not saved.
- A preview needs a hover that starts while the window is active: after switching back to reel, move the mouse to another tile.
- Caches on disk are never pruned: thumbnails (JPEG) and durations (`.dur` files) in `%LOCALAPPDATA%\reel\thumbs`.
- Grids are not virtualized; folders with thousands of files cost layout time.
- Backspace pressed twice while a slow folder is still loading goes up only once.
