# reel Prototype Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Keyboard-driven local video player: folder sidebar plus embedded mpv video area.

**Architecture:** One Rust binary. GPUI draws the window, sidebar and status bar. libmpv renders video into a Win32 child window that sits over the video area; its position follows a GPUI canvas element. All input goes through GPUI actions; mpv's own input is off.

**Tech Stack:** Rust stable (MSVC), `gpui-pre` (exact pin), `libmpv2` 7.0.1, `windows` crate (Win32 child window), shinchiro `libmpv-2.dll`.

**Spec:** `docs/superpowers/specs/2026-11-19-reel-design.md`

## Global Constraints

- Windows x86_64, MSVC target only.
- Pin `gpui-pre` to an exact version (`=x.y.z`); do not bump.
- Media extensions (case-insensitive): mp4, mkv, webm, mov, avi, m4v, wmv, flv, ts, gif.
- Seek step toggles between 5 s and 10 s, default 5 s. Volume step 5. Not persisted.
- End of file: stop, no auto-advance.
- Keys exactly as in the spec table.
- Code, comments, docs, commits in English. No commits unless the owner asks (skip commit steps).

## Review Focus

1. Folder with no media files or unreadable folder: sidebar shows an empty state / error text, no panic.
2. File mpv cannot play: status bar shows an error, the app keeps running and N/P still work.
3. Window resize, DPI scale != 100 %, sidebar toggle, fullscreen: video follows the video area exactly.
4. Keys pressed with nothing loaded, or N at the last / P at the first file: no-op, no panic.
5. File names with spaces, umlauts, non-ASCII: listed and played correctly.

---

### Task 1: Toolchain, scaffold, mpv linking

**Files:**
- Create: `Cargo.toml`, `build.rs`, `src/main.rs`, `vendor/mpv/` (libmpv-2.dll, mpv.lib), `.gitignore` (`/target`), `README.md` (build + run steps)

**Interfaces:**
- Produces: `cargo run` opens an empty GPUI window titled "reel"; `libmpv2::Mpv::new()` succeeds at startup (prints mpv version to stderr).

- [ ] **Step 1:** Verify `rustc --version` (stable, `x86_64-pc-windows-msvc`) and MSVC VC tools via vswhere.
- [ ] **Step 2:** Extract `libmpv-2.dll` + headers from shinchiro `mpv-dev-x86_64` 20261111 (already at scratchpad `mpvdev/dev.7z`). Generate `mpv.def` from `dumpbin /exports libmpv-2.dll`, then `lib /def:mpv.def /name:libmpv-2.dll /out:mpv.lib /MACHINE:X64`. Store both in `vendor/mpv/`.
- [ ] **Step 3:** `build.rs`: `cargo:rustc-link-search=native=vendor/mpv` and copy `libmpv-2.dll` next to the built exe (`target/<profile>/`).
- [ ] **Step 4:** `main.rs`: GPUI app with one window, root view renders a dark background; create `Mpv` once to prove linking.
- [ ] **Step 5:** Run `cargo run`. Expected: window opens, mpv version printed, no linker or DLL-not-found error.

### Task 2: Folder listing and navigation logic (pure)

**Files:**
- Create: `src/library.rs` (with `#[cfg(test)] mod tests`)

**Interfaces:**
- Produces:
  - `pub struct Listing { pub dir: PathBuf, pub dirs: Vec<PathBuf>, pub files: Vec<PathBuf> }`
  - `pub fn list_dir(dir: &Path) -> std::io::Result<Listing>`: subfolders and media files, each sorted by file name case-insensitively; hidden entries included; non-media files dropped.
  - `pub fn is_media(path: &Path) -> bool`
  - `pub fn step_index(len: usize, current: Option<usize>, delta: isize) -> Option<usize>`: clamps, no wrap; `None` when `len == 0`; `current == None` with delta > 0 gives `Some(0)`.

- [ ] **Step 1: Write failing tests**

```rust
#[test] fn media_ext_case_insensitive() { assert!(is_media(Path::new("a.MKV"))); assert!(!is_media(Path::new("a.txt"))); assert!(!is_media(Path::new("mkv"))); }
#[test] fn step_index_clamps() {
    assert_eq!(step_index(0, None, 1), None);
    assert_eq!(step_index(3, None, 1), Some(0));
    assert_eq!(step_index(3, Some(2), 1), Some(2));
    assert_eq!(step_index(3, Some(0), -1), Some(0));
    assert_eq!(step_index(3, Some(1), 1), Some(2));
}
#[test] fn list_dir_filters_and_sorts() {
    // temp dir under std::env::temp_dir() with: "b.mp4", "A.mkv", "notes.txt", "Ü clip.webm", subfolder "Zed", subfolder "alpha"
    // expect files == ["A.mkv", "b.mp4", "Ü clip.webm"], dirs == ["alpha", "Zed"]
}
#[test] fn list_dir_empty_and_missing() { /* empty dir -> empty vecs; missing dir -> Err */ }
```

- [ ] **Step 2:** `cargo test library` - Expected: FAIL (not defined).
- [ ] **Step 3:** Implement with `std::fs::read_dir`; sort key `file_name().to_string_lossy().to_lowercase()`.
- [ ] **Step 4:** `cargo test library` - Expected: PASS.

### Task 3: Embedded mpv player

**Files:**
- Create: `src/player.rs`

**Interfaces:**
- Consumes: parent HWND from the GPUI window via `raw_window_handle::HasWindowHandle` (`RawWindowHandle::Win32`).
- Produces:
  - `pub struct Player` (owns `libmpv2::Mpv` and the child HWND)
  - `pub fn Player::new(parent: HWND) -> anyhow::Result<Player>`: creates child window (`WS_CHILD | WS_VISIBLE | WS_DISABLED | WS_CLIPSIBLINGS`, black background), sets mpv options `wid`, `input-default-bindings=no`, `input-vo-keyboard=no`, `osc=no`, `keep-open=yes`, `hwdec=auto-safe`.
  - `pub fn set_bounds(&self, x: i32, y: i32, w: i32, h: i32)` in device pixels, `SetWindowPos` only when changed.
  - `pub fn load(&self, path: &Path) -> anyhow::Result<()>`
  - `pub fn seek(&self, secs: f64)` relative; `pub fn add_volume(&self, d: i64)` clamped 0..=100; `pub fn toggle_pause(&self)`; `pub fn toggle_mute(&self)`
  - `pub struct Status { pub pos: f64, pub dur: f64, pub volume: i64, pub paused: bool, pub muted: bool, pub error: Option<String> }`
  - `pub fn status(&self) -> Status`: reads properties (missing properties -> defaults, never panic); `error` set when the last `load` hit an mpv `EndFile` with an error (drain events non-blocking with `wait_event(0.0)`).

- [ ] **Step 1:** Implement `player.rs`.
- [ ] **Step 2:** Temporary wiring in `main.rs`: on startup load a test clip given as CLI arg, set bounds to the whole client area.
- [ ] **Step 3:** Generate test clips: `ffmpeg -f lavfi -i testsrc2=duration=30:size=1280x720:rate=30 -f lavfi -i sine=frequency=440:duration=30 -shortest "<tmp>/clips/Ü clip.mp4"` plus one `.mkv` and one corrupt file (`echo junk > bad.mp4`).
- [ ] **Step 4:** `cargo run -- "<tmp>/clips/Ü clip.mp4"`. Expected: video plays with sound inside the GPUI window. Screenshot to confirm. If the child window is invisible or flickers behind GPUI's DirectComposition surface, stop and report (spec fallback).

### Task 4: UI, actions, keybindings

**Files:**
- Create: `src/app.rs` (root view)
- Modify: `src/main.rs` (keybindings, window setup, remove Task 3 temp wiring)

**Interfaces:**
- Consumes: `library::{list_dir, step_index, Listing}`, `player::{Player, Status}`.
- Produces: `struct Reel { listing: Option<Listing>, current: Option<usize>, sidebar_open: bool, seek_step: f64, player: Player, status: Status, list_error: Option<String> }`.

- [ ] **Step 1:** Actions (`gpui::actions!`): `OpenFolder, Next, Prev, SeekBack, SeekFwd, ToggleStep, VolUp, VolDown, Mute, Pause, ToggleSidebar, Fullscreen`. Bind keys from the spec table (`ctrl-o`, `n`/`pagedown`, `p`/`pageup`, `left`, `right`, `s`, `up`, `down`, `m`, `space`, `b`, `f`). Root view holds focus on start.
- [ ] **Step 2:** Layout: row = sidebar (fixed ~280 px, hidden when collapsed) + column (video area canvas, flex-grow; status bar ~32 px). Canvas prepaint reports its bounds -> `player.set_bounds` scaled by `window.scale_factor()`.
- [ ] **Step 3:** Sidebar: header with folder name and open button; `..` row (if parent exists), dir rows (click = `list_dir` + reset `current`), file rows (click = load, highlight current). Empty state "No media in this folder", error text on `list_dir` Err. Scrollable (`overflow_y_scroll` with an id).
- [ ] **Step 4:** Status bar: file name, `mm:ss / mm:ss`, `Vol 80`, `Step 5s`, paused/muted marker, or the error text in a warning color.
- [ ] **Step 5:** Status polling: `cx.spawn` loop every 250 ms updates `status` and calls `cx.notify()`.
- [ ] **Step 6:** OpenFolder via `cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: false, .. })`. Next/Prev via `step_index`, load result; all actions no-op without a listing/current file.
- [ ] **Step 7:** Manual check against Review Focus 1 to 5 using the test clips folder (empty subfolder, corrupt file, umlaut name, resize, B, F, N past the end). Screenshot evidence.
- [ ] **Step 8:** Update `README.md` with keys and build steps; `cargo clippy` clean of errors, `cargo test` PASS.
