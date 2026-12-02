# Local video player prototype - design

## Intent
Watch local videos/clips from a folder with a keyboard-driven player: pick a folder,
browse its media in a collapsible sidebar, flip through files and seek without the mouse.
Prototype to test feel and feasibility, not a release.

## Goals
- Pick a folder (native dialog, Ctrl+O). Sidebar lists subfolders (click to enter, `..` to go up) and media files.
- Click a file to play. Current file highlighted.
- Keys: next/prev file, seek back/forward by step (5 or 10 s, toggle), volume up/down, pause, mute, toggle sidebar, fullscreen.
- Status bar under the video: file name, position/duration, volume, current seek step.

## Non-goals (prototype)
- Thumbnails, metadata, sorting options, recursive search, playlists, subtitles UI.
- Persisting settings (seek step resets on restart).
- Installer, CI, Docker (desktop app, local only).

## Approaches
- **GPUI + libmpv (chosen):** mpv engine with hardware decoding and all codecs. Video renders into a Win32 child window inside the GPUI window. Tradeoff: no GPUI overlays on top of the video, so controls sit below it.
- GPUI + gpui-video-player (GStreamer): video drawn inside GPUI, but needs the GStreamer SDK, CPU rendering, single-maintainer 0.1 crate.
- mpv + uosc config: no code, but no own app.

## How
- Rust stable (rustup via winget), MSVC target. Single crate, few files.
- `gpui-pre` pinned exact (current snapshot, Longbridge-published GPUI), no gpui-component (sidebar is plain divs).
- `libmpv2` crate. `libmpv-2.dll` from shinchiro mpv-dev build. Import lib `mpv.lib` generated from the DLL exports with MSVC `lib.exe`. DLL copied next to the exe.
- Embedding: get the GPUI window HWND (raw-window-handle), create a child HWND, pass it to mpv as `wid`. A canvas element in the video area reports its bounds each frame and the child window is moved with SetWindowPos (scaled for DPI).
- mpv own input disabled (`input-default-bindings=no`, `input-vo-keyboard=no`), child window disabled so keyboard focus stays in GPUI. All keys are GPUI actions.
- mpv events (time-pos, duration, volume, end-file) polled from a background task and pushed into GPUI state. At end of a file: stop (no auto-advance). Builder's call, easy to flip.

## Default keys (builder's call)
| Key | Action |
|---|---|
| Ctrl+O | open folder |
| N / P (also PageDown/PageUp) | next / previous file |
| Left / Right | seek -step / +step |
| S | toggle step 5 s / 10 s |
| Up / Down | volume +5 / -5 |
| M | mute |
| Space | pause |
| B | toggle sidebar |
| F | fullscreen |

## Media extensions
mp4, mkv, webm, mov, avi, m4v, wmv, flv, ts, gif

## Risks
- Child-window embedding into GPUI's DirectComposition window is untested; it may flicker or sit behind GPUI content. Fallback: let mpv own a separate borderless window synced to the video area, or switch to the GStreamer approach.
- gpui-pre snapshots change often; pin exact.
