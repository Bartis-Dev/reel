# reel v7 - design: editor-style cutting

Builds on v6 (`2026-11-23-reel-v6-design.md`). Owner feedback 2026-11-26: the alternating "cut from here / until here" model is bad. Wanted: only set split points, delete pieces by hand, the rest closes up, undo until saved, no switching away from a video being cut.

## Behaviour

1. **Split points.** `c` (and the scissors button) set a split point at the current position (original file time). Nothing is removed by a split. Splits divide the video into pieces. A split is ignored when it is within 0.04 s of an existing split, of 0 or of the end, or inside a removed piece.
2. **Deleting pieces.**
   - With at least one split, hovering a piece on the progress bar highlights it and shows a delete (trash) icon on that piece (inside the control bar, never over the video); clicking the icon removes the piece.
   - `Delete` while a video plays removes the piece containing the playhead (in the overview `Delete` keeps deleting files, v6).
   - The last remaining piece can never be removed (notice instead).
   - After a removal the playhead moves to the start of the next remaining piece (or the previous one at the end).
3. **Closing up.** Removed pieces disappear from the timeline: the progress bar, the time display (`pos / duration`), seeking (click/drag on the bar), A/D/arrow seeks, markers and split ticks all use the *edited timeline* (original time minus removed pieces before it). Playback skips removed pieces (existing skip timer, now driven by the removed list). Speed-relative seeking stays (v6).
4. **Undo.** `Ctrl+Z` and an undo button revert the last action (split or removal), any number of steps, until saved or discarded.
5. **Discard.** A discard button (X) removes all splits and removals at once (no confirmation; undo is not kept after discard).
6. **No switching while cutting.** While the video has any split or removal, switching to another video is blocked: next/prev (keys, buttons), clicking another tile, Esc/close video, drag & drop of another file, opening another folder's file. The attempt shows a short notice ("Save or discard the cuts first") and the scissors button flashes red for about 1 s. Folder navigation in the sidebar, rename, settings and closing the window stay allowed (closing the window discards).
7. **Save.** Save cuts is enabled when at least one piece is removed; it keeps the remaining pieces (existing dialog: replace original / new file, ffmpeg exact re-encode, markers shifted). After saving the edit state is empty.
8. **Control bar.** Left of the speed slider: scissors (split), undo, discard, save. The eraser goes. Right side unchanged (volume, marker, eye). Narrow-width degradation keeps all of them visible at 640 px.
9. Cut state stays in memory only (v6). Markers stay persisted.
10. Controls window (`src/help.rs`) and README updated.

## Model (pure, `src/cuts.rs`, replaces the v5/v6 `Cuts`)
- `Edit { splits: Vec<f64> /* sorted */, removed: Vec<(f64, f64)> /* sorted, merged */ }` plus an undo stack of previous `Edit`s.
- `split(t, duration)`, `pieces(duration) -> Vec<(f64, f64)>` (all pieces between 0, splits, duration that are not removed), `remove_piece_at(t, duration) -> bool`, `undo()`, `discard()`, `is_dirty()`, `can_save()`.
- `to_edited(t)`, `to_original(v)`, `edited_duration(duration)`; `keep_segments` for saving = pieces.
- Tests for each, including: owner flow (splits at 60/120/180/210 on 300 s, remove 60-120 and 180-210 -> edited duration 210, keep `[(0,60),(120,180),(210,300)]`), undo order across splits and removals, last piece not removable, mapping round trips, split inside a removed piece ignored.

## Owner decisions (2026-11-26)
- Leave a video with unsaved cuts via a discard button (chosen) vs undo only vs a confirm prompt.
- `Delete` removes the piece at the playhead (chosen) vs mouse only.

## Calls made by Claude
- Split tolerance 0.04 s (one frame at 25 fps).
- Closing the window is not blocked (it simply discards).
- Discard has no confirmation (it is the explicit "throw away" action).
