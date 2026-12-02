# reel v6 - design

Builds on v5 (`2026-11-23-reel-v5-design.md`). Owner feedback after using v5 (2026-11-23): the cut controls are awkward; wants simpler cutting, frame stepping, speed-relative seeking, deleting files, a cleaner control bar.

## Goals

1. **Eraser = undo last cut point.** The eraser button removes only the most recently set cut point (`Cuts::undo`), never all cuts. `Ctrl+Z` does the same. Right-click on a red range still removes that range.
2. **No stored cuts.** Cuts live only while the video is open (in memory). Closing the video, playing another one (next/prev, click) or closing the window discards them: the video is the full video again. The owner's rule: "either cut and save directly or not at all". No prompt on discard. Markers stay persisted in SQLite as before. Remove the cuts table use (store keeps markers only; drop `cuts`/`set_cuts` and their tests; leave an existing `cuts` table in old databases untouched).
3. **Frame stepping.** `.` steps one frame forward, `,` one frame back (mpv `frame-step` / `frame-back-step`; both pause playback). Cut points set after stepping land on that exact frame.
4. **Speed-relative seeking.** A/D seek `5 s * speed`, Left/Right `10 s * speed` (2x -> 10 s / 20 s, 0.25x -> 1.25 s / 2.5 s). The transport buttons -5 s / +5 s follow the same rule.
5. **Delete files.** "Delete" in the tile right-click menu (next to Rename) and the `Delete` key on the selected tile in the overview move the file to the recycle bin (no confirmation, it is undoable; on a drive without a recycle bin ask first). Deleting the playing file (from the sidebar grid menu) stops it and plays the next file (or returns to the overview if none). Thumbnail cache entries and markers of the file are removed. Errors (locked file) show as a notice.
6. **Control bar layout and keys.**
   - Left of the speed slider: cut point (scissors, same as `c`), eraser (undo last cut point, enabled when cuts exist), save cuts (save/floppy icon, enabled when cuts exist; opens the existing Save cuts dialog).
   - Right: mute + volume, marker button, auto-hide eye. No cut-mode toggle, no collapse button.
   - `c` always sets a cut point while a video plays (no cut mode). `c` no longer collapses the control bar; the collapsed strip and `ToggleControls` are removed.
   - Auto-hide: the eye toggles it (and the setting); when on, the bar hides and returns when the mouse reaches the bottom edge (as in v4). Fullscreen always auto-hides.
   - The open cut start (after an odd number of presses) is drawn red to the end; during playback it is not skipped until the range is closed (otherwise the first `c` would jump to the end); Save treats it as "cut until the end".
7. Update the Controls window (`src/help.rs`) and the README to the new keys and buttons.

## Non-goals
- Undo history beyond cut points, multi-file delete, permanent delete (Shift+Del).

## Calls made by Claude (correct if wrong)
- Delete without confirmation because it goes to the recycle bin; with a confirmation only where there is no recycle bin.
- `Ctrl+Z` as keyboard undo for cut points (Backspace stays "folder up").
- Frame stepping pauses (mpv behaviour).
- Discarding unsaved cuts happens silently.
