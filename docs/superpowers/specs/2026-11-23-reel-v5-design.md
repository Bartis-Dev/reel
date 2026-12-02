# reel v5 - design

Builds on v4 (`2026-11-20-reel-v4-design.md`). Owner feedback on v4: "sehr gut". Decisions below were taken by the owner on 2026-11-23.

## Goals

### Speed slider (replaces the speed buttons)
- A slider with 7 visible tick marks (0.25, 0.5, 0.75, 1, 1.25, 1.5, 2) that snaps to the ticks while dragging/clicking; the current value is shown as a small label (e.g. `1.25x`).
- Placed directly left of the centered transport (prev, -5 s, play/pause, +5 s, next), so the right side of the control bar gets room.
- Narrow bar, in this order: the slider becomes its label (click cycles the speeds), the volume slider goes, the save progress shrinks to percent + cancel; the time text hides below 760 px window width.

### Markers with notes
- Key `M` (and a marker button in the control bar) sets a marker at the current position. It is only a tick on the progress bar; no note is asked for (owner choice).
- Hovering a tick shows its time and note in a small label **below** the progress bar (inside the control bar, never over the video); the video keeps playing.
- Left-click on a tick jumps there and opens a small note field in the control bar (prefilled); Enter saves, Esc cancels. Right-click on a tick deletes the marker.

### Cuts (non-destructive, then optionally saved)
- A cut-mode toggle button in the control bar. While cut mode is on, `c` sets cut points alternately: 1st = "cut from here", 2nd = "until here", 3rd = "cut from here", 4th = "until here", ... (outside cut mode `c` keeps collapsing the bar).
- Example: 5 min video, `c` at 1:00, 2:00, 3:00, 3:30 -> 1:00-2:00 and 3:00-3:30 are cut. Cut ranges are drawn red on the progress bar. An unpaired last start means "cut until the end" (drawn red to the end always; playback skips it outside cut mode only, so setting the first point does not jump away).
- Playback skips cut ranges: playing into a range, seeking/scrubbing into it, next/prev seeks all land on the range end. The original file is untouched.
- Corrections: Backspace in cut mode removes the last cut point; right-click on a red range removes that range; a "Clear cuts" button removes all cuts of the file.
- Markers and cuts persist per file across restarts (no save needed) and follow renames done in reel.

### Save cuts
- "Save cuts" (visible in cut mode when the file has cuts) opens a dialog (popup window): replace the original or save as a new file next to it; file name field prefilled with `<name>_cut.<ext>`.
- Cutting is **exact** (re-encode) with ffmpeg: H.264 + AAC for mp4/m4v/mov/mkv, VP9 + Opus for webm, everything else written as `.mp4`. High quality (CRF ~18). Videos without audio are handled. Progress is shown; the operation can be cancelled; the UI never blocks.
- Replace: the original goes to the Windows recycle bin, the new file takes its name (if the extension changed, the old name's base with the new extension). After saving, the cut file is loaded; markers are carried over with positions shifted (markers inside removed ranges are dropped); cuts of the saved file are empty.

### Portable single exe
- Copying only `reel.exe` to a new Windows PC must give a fully working reel (playback, thumbnails, previews, cutting).
- The MSVC C runtime is linked statically. `libmpv-2.dll` and `ffmpeg.exe` are embedded in release builds and extracted once to `%LOCALAPPDATA%\reel\runtime\<content hash>\` on first start (atomic, safe with several reel processes starting at once). libmpv is delay-loaded from there. Dev builds keep using the files next to the exe.

### Storage
- Markers and cuts live in SQLite at `%APPDATA%\reel\reel.db` (owner suggested SQLite; also safe with two reel windows/processes). Settings stay in `settings.ini` (works, no need to migrate).

## Non-goals
- Editing beyond cutting (no crop, no merge of files), frame-exact stepping UI, marker export, sharing markers between PCs.

## Approaches (owner decisions 2026-11-23)
- Save method: exact re-encode (chosen) vs keyframe stream copy vs both.
- Save target: ask on every save (replace / new file, name prefilled `_cut`) (owner's own answer).
- Marker note: tick only, note via click (chosen) vs note field on M.
- Distribution: one self-contained reel.exe that extracts mpv/ffmpeg on first start (chosen) vs a folder with 3 files.

## Calls made by Claude (correct if wrong)
- SQLite via `rusqlite` (bundled SQLite) for markers and cuts only.
- Cut skipping is done by reel polling the position (about every 50 ms while a file with cuts plays), so up to ~50 ms of a cut range may flash before the jump.
- ffmpeg build: a static Windows GPL build (includes x264), stored like libmpv under `vendor/` and not committed.

## Constraints
Same as v4 (pins, English, no commits unless asked, nothing drawn by GPUI over the video, UI thread never blocks, settings via the atomic update path, screenshot driver safety rules).
