//! Editor-style cutting: split points, removed pieces, undo, and the time math between the
//! original file and the edited timeline (the original minus the removed pieces).

use std::path::{Path, PathBuf};

/// A split this close to another split, to 0 or to the end is ignored (one frame at 25 fps).
pub const SPLIT_TOLERANCE: f64 = 0.04;

type State = (Vec<f64>, Vec<(f64, f64)>);

/// Split points and removed pieces of the playing file, in original file time, with the undo steps.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Edit {
    /// Sorted.
    pub splits: Vec<f64>,
    /// Sorted, merged; always made of whole pieces.
    pub removed: Vec<(f64, f64)>,
    /// Earlier states, the latest last.
    history: Vec<State>,
}

impl Edit {
    fn push_history(&mut self) {
        self.history.push((self.splits.clone(), self.removed.clone()));
    }

    /// Sets a split at `t` (original time); `false` when it is ignored (see `SPLIT_TOLERANCE`, or
    /// inside a removed piece, or before the duration is known).
    pub fn split(&mut self, t: f64, duration: f64) -> bool {
        let near = |a: f64| (a - t).abs() < SPLIT_TOLERANCE;
        if !t.is_finite()
            || duration <= 0.
            || t < SPLIT_TOLERANCE
            || t > duration - SPLIT_TOLERANCE
            || self.splits.iter().any(|&s| near(s))
            || skip_target(&self.removed, t).is_some()
        {
            return false;
        }
        self.push_history();
        let i = self.splits.partition_point(|&s| s < t);
        self.splits.insert(i, t);
        true
    }

    /// The pieces between 0, the splits and `duration` that are not removed.
    pub fn pieces(&self, duration: f64) -> Vec<(f64, f64)> {
        let mut bounds = vec![0.];
        bounds.extend(self.splits.iter().copied().filter(|&s| s > 0. && s < duration));
        bounds.push(duration);
        bounds
            .windows(2)
            .map(|w| (w[0], w[1]))
            // Removed ranges are whole pieces, so the middle tells.
            .filter(|&(a, b)| skip_target(&self.removed, (a + b) / 2.).is_none())
            .collect()
    }

    /// The remaining piece containing `t`: a split belongs to the piece starting there, the end
    /// of the video to the last piece.
    pub fn piece_at(&self, t: f64, duration: f64) -> Option<(f64, f64)> {
        let pieces = self.pieces(duration);
        pieces.iter().copied().find(|&(a, b)| a <= t && t < b).or(pieces.last().copied().filter(|p| p.1 == t))
    }

    /// Removes the piece containing `t` (see `piece_at`). `false` when there is none or it is the
    /// last remaining one.
    pub fn remove_piece_at(&mut self, t: f64, duration: f64) -> bool {
        let Some(piece) = self.piece_at(t, duration).filter(|_| self.pieces(duration).len() > 1) else { return false };
        self.push_history();
        self.removed.push(piece);
        self.removed.sort_by(|x, y| x.0.total_cmp(&y.0));
        let mut merged: Vec<(f64, f64)> = Vec::new();
        for (s, e) in self.removed.drain(..) {
            match merged.last_mut() {
                Some(l) if s <= l.1 => l.1 = l.1.max(e),
                _ => merged.push((s, e)),
            }
        }
        self.removed = merged;
        true
    }

    /// Start of the first remaining piece at or after `t`, else of the last remaining piece:
    /// where the playhead goes after a removal ending at `t`.
    pub fn next_start(&self, t: f64, duration: f64) -> f64 {
        let pieces = self.pieces(duration);
        pieces.iter().find(|p| p.0 >= t).or(pieces.last()).map_or(0., |p| p.0)
    }

    /// Takes back the last split or removal.
    pub fn undo(&mut self) {
        if let Some((splits, removed)) = self.history.pop() {
            self.splits = splits;
            self.removed = removed;
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.history.is_empty()
    }

    /// Drops every split and removal, and the undo steps.
    pub fn discard(&mut self) {
        *self = Edit::default();
    }

    /// Any split or removal: switching to another video is blocked.
    pub fn is_dirty(&self) -> bool {
        !self.splits.is_empty() || !self.removed.is_empty()
    }

    pub fn can_save(&self) -> bool {
        !self.removed.is_empty()
    }

    /// Original time to edited time; inside a removed piece, where that piece was.
    pub fn to_edited(&self, t: f64) -> f64 {
        edited_pos(&self.removed, t)
    }

    /// Edited time to original time; a join maps to the start of the piece after it.
    pub fn to_original(&self, v: f64) -> f64 {
        let mut t = v;
        for &(s, e) in &self.removed {
            if s <= t {
                t += e - s;
            }
        }
        t
    }

    pub fn edited_duration(&self, duration: f64) -> f64 {
        self.to_edited(duration)
    }
}

/// Original time to edited time; inside a removed piece, where that piece was.
pub fn edited_pos(removed: &[(f64, f64)], t: f64) -> f64 {
    t - removed.iter().map(|&(s, e)| (e.min(t) - s).max(0.)).sum::<f64>()
}

/// Where a frame step that landed at `t` must go instead: forward out of a removed piece to its
/// end, back to just before its start (never into the removed piece before it). `None` if `t` is kept.
pub fn step_out(removed: &[(f64, f64)], t: f64, back: bool) -> Option<f64> {
    let (s, e) = *removed.iter().find(|&&(s, e)| s <= t && t < e)?;
    if !back {
        return Some(e);
    }
    let prev_end = removed.iter().filter(|&&(_, pe)| pe <= s).map(|&(_, pe)| pe).fold(0., f64::max);
    Some((s - 0.001).max(prev_end))
}

/// `Some(end)` when `t` lies in a removed piece (`start <= t < end`).
pub fn skip_target(removed: &[(f64, f64)], t: f64) -> Option<f64> {
    removed.iter().find(|&&(s, e)| s <= t && t < e).map(|&(_, e)| e)
}

/// The complement of `removed` within `0..duration`.
pub fn keep_segments(removed: &[(f64, f64)], duration: f64) -> Vec<(f64, f64)> {
    let mut out = Vec::new();
    let mut pos = 0.0;
    for &(s, e) in removed {
        if s > pos {
            out.push((pos, s));
        }
        pos = pos.max(e);
    }
    if pos < duration {
        out.push((pos, duration));
    }
    out
}

/// Position of `t` in the cut result: `None` inside a removed piece, else `t` minus the removed length before it.
pub fn shift_time(removed: &[(f64, f64)], t: f64) -> Option<f64> {
    if skip_target(removed, t).is_some() {
        return None;
    }
    Some(t - removed.iter().filter(|&&(_, e)| e <= t).map(|&(s, e)| e - s).sum::<f64>())
}

/// Extension of the saved cut: containers ffmpeg writes H.264/AAC or VP9/Opus into stay, anything else becomes mp4.
pub fn output_ext(input_ext: &str) -> &'static str {
    match input_ext.to_ascii_lowercase().as_str() {
        "mp4" => "mp4",
        "m4v" => "m4v",
        "mov" => "mov",
        "mkv" => "mkv",
        "webm" => "webm",
        _ => "mp4",
    }
}

/// `clip.mp4` -> `clip_cut.mp4`, `clip.avi` -> `clip_cut.mp4`.
pub fn default_cut_name(file: &Path) -> String {
    let stem = file.file_stem().map(|s| s.to_string_lossy()).unwrap_or_default();
    format!("{stem}_cut.{}", output_ext(file.extension().and_then(|e| e.to_str()).unwrap_or("")))
}

/// Where ffmpeg writes until it is done. No media extension, so the folder listing never shows a half-written file.
pub fn part_path(target: &Path) -> PathBuf {
    let mut s = target.as_os_str().to_owned();
    s.push(format!(".part-{}", std::process::id()));
    PathBuf::from(s)
}

/// ffmpeg command line that re-encodes the `keep` segments of `input` into `part_path(output)`; codecs and
/// container follow `output`'s extension (`-f`, since the part file has none).
pub fn ffmpeg_args(input: &Path, output: &Path, keep: &[(f64, f64)], has_audio: bool) -> Vec<String> {
    let mut graph = String::new();
    let mut pads = String::new();
    for (i, (s, e)) in keep.iter().enumerate() {
        graph += &format!("[0:v]trim=start={s}:end={e},setpts=PTS-STARTPTS[v{i}];");
        pads += &format!("[v{i}]");
        if has_audio {
            graph += &format!("[0:a]atrim=start={s}:end={e},asetpts=PTS-STARTPTS[a{i}];");
            pads += &format!("[a{i}]");
        }
    }
    let a = u8::from(has_audio);
    graph += &format!("{pads}concat=n={}:v=1:a={a}[v]{}", keep.len(), if has_audio { "[a]" } else { "" });
    // Errors only on stderr, so its last lines are the message to show.
    let mut args: Vec<&str> = vec!["-y", "-hide_banner", "-nostdin", "-loglevel", "error", "-progress", "pipe:1"];
    let input = input.to_string_lossy();
    args.extend(["-i", &input, "-filter_complex", &graph, "-map", "[v]"]);
    if has_audio {
        args.extend(["-map", "[a]"]);
    }
    let ext = output_ext(output.extension().and_then(|e| e.to_str()).unwrap_or(""));
    if ext == "webm" {
        args.extend(["-c:v", "libvpx-vp9", "-crf", "30", "-b:v", "0", "-row-mt", "1"]);
        if has_audio {
            args.extend(["-c:a", "libopus"]);
        }
    } else {
        args.extend(["-c:v", "libx264", "-crf", "18", "-preset", "medium", "-pix_fmt", "yuv420p"]);
        if has_audio {
            args.extend(["-c:a", "aac", "-b:a", "192k"]);
        }
    }
    if ext == "mp4" {
        args.extend(["-movflags", "+faststart"]);
    }
    let muxer = match ext {
        "mkv" => "matroska",
        "m4v" => "mp4",
        e => e,
    };
    let part = part_path(output);
    let part = part.to_string_lossy();
    args.extend(["-f", muxer, &part]);
    args.into_iter().map(String::from).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edit(splits: &[f64], dur: f64) -> Edit {
        let mut e = Edit::default();
        splits.iter().for_each(|&t| assert!(e.split(t, dur)));
        e
    }

    #[test]
    fn owner_flow() {
        let mut e = edit(&[60.0, 120.0, 180.0, 210.0], 300.0);
        assert_eq!(e.pieces(300.0), [(0.0, 60.0), (60.0, 120.0), (120.0, 180.0), (180.0, 210.0), (210.0, 300.0)]);
        assert!(e.is_dirty() && !e.can_save());
        assert!(e.remove_piece_at(90.0, 300.0));
        assert!(e.remove_piece_at(200.0, 300.0));
        assert!(e.can_save());
        assert_eq!(e.removed, [(60.0, 120.0), (180.0, 210.0)]);
        assert_eq!(e.edited_duration(300.0), 210.0);
        assert_eq!(e.pieces(300.0), [(0.0, 60.0), (120.0, 180.0), (210.0, 300.0)]);
        assert_eq!(keep_segments(&e.removed, 300.0), e.pieces(300.0));
    }

    #[test]
    fn split_ignores_near_edges_duplicates_and_bad_input() {
        let mut e = Edit::default();
        assert!(!e.split(0.03, 100.0));
        assert!(!e.split(99.97, 100.0));
        assert!(!e.split(f64::NAN, 100.0));
        assert!(!e.split(5.0, 0.0), "duration not known yet");
        assert!(e.split(50.0, 100.0));
        assert!(!e.split(50.03, 100.0));
        assert!(!e.split(49.97, 100.0));
        assert!(e.split(20.0, 100.0));
        assert_eq!(e.splits, [20.0, 50.0]);
        assert!(!e.can_save());
    }

    #[test]
    fn split_inside_removed_piece_ignored() {
        let mut e = edit(&[10.0, 20.0], 100.0);
        assert!(e.remove_piece_at(15.0, 100.0));
        assert!(!e.split(15.0, 100.0));
        assert_eq!(e.splits, [10.0, 20.0]);
    }

    #[test]
    fn remove_merges_neighbours_and_boundaries() {
        let mut e = edit(&[10.0, 20.0, 30.0], 100.0);
        assert!(e.remove_piece_at(25.0, 100.0));
        assert!(e.remove_piece_at(10.0, 100.0), "a split time belongs to the piece starting there");
        assert_eq!(e.removed, [(10.0, 30.0)]);
        assert!(!e.remove_piece_at(15.0, 100.0), "already removed");
        assert!(e.remove_piece_at(100.0, 100.0), "the end belongs to the last piece");
        assert_eq!(e.removed, [(10.0, 100.0)]);
        assert_eq!(e.pieces(100.0), [(0.0, 10.0)]);
    }

    #[test]
    fn last_piece_not_removable() {
        let mut e = Edit::default();
        assert!(!e.remove_piece_at(5.0, 100.0));
        let mut e = edit(&[50.0], 100.0);
        assert!(e.remove_piece_at(10.0, 100.0));
        assert!(!e.remove_piece_at(70.0, 100.0));
        assert_eq!(e.pieces(100.0), [(50.0, 100.0)]);
    }

    #[test]
    fn undo_order_across_splits_and_removals() {
        let mut e = Edit::default();
        assert!(!e.can_undo());
        e.split(10.0, 100.0);
        e.split(20.0, 100.0);
        e.remove_piece_at(15.0, 100.0);
        e.split(50.0, 100.0);
        e.remove_piece_at(60.0, 100.0);
        assert_eq!(e.removed, [(10.0, 20.0), (50.0, 100.0)]);
        e.undo();
        assert_eq!((e.splits.clone(), e.removed.clone()), (vec![10.0, 20.0, 50.0], vec![(10.0, 20.0)]));
        e.undo();
        assert_eq!((e.splits.clone(), e.removed.clone()), (vec![10.0, 20.0], vec![(10.0, 20.0)]));
        e.undo();
        assert_eq!((e.splits.clone(), e.removed.clone()), (vec![10.0, 20.0], vec![]));
        e.undo();
        assert_eq!(e.splits, [10.0]);
        e.undo();
        assert_eq!(e, Edit::default());
        e.undo();
        assert_eq!(e, Edit::default());
    }

    #[test]
    fn ignored_actions_add_no_undo_step() {
        let mut e = edit(&[50.0], 100.0);
        e.split(50.01, 100.0);
        e.remove_piece_at(10.0, 100.0);
        e.remove_piece_at(70.0, 100.0);
        e.undo();
        assert_eq!(e, edit(&[50.0], 100.0));
    }

    #[test]
    fn discard_clears_everything() {
        let mut e = edit(&[10.0, 20.0], 100.0);
        e.remove_piece_at(15.0, 100.0);
        e.discard();
        assert_eq!(e, Edit::default());
        assert!(!e.is_dirty() && !e.can_undo());
    }

    #[test]
    fn mapping_round_trips() {
        let mut e = edit(&[60.0, 120.0, 180.0, 210.0], 300.0);
        e.remove_piece_at(90.0, 300.0);
        e.remove_piece_at(200.0, 300.0);
        assert_eq!(e.to_edited(30.0), 30.0);
        assert_eq!(e.to_edited(90.0), 60.0, "inside a removed piece: where it was");
        assert_eq!(e.to_edited(150.0), 90.0);
        assert_eq!(e.to_edited(250.0), 160.0);
        assert_eq!(e.to_edited(300.0), 210.0);
        assert_eq!(e.to_original(60.0), 120.0, "a join is the start of the piece after it");
        assert_eq!(e.to_original(90.0), 150.0);
        assert_eq!(e.to_original(120.0), 210.0);
        assert_eq!(e.to_original(210.0), 300.0);
        for t in [0.0, 30.0, 59.5, 120.0, 150.0, 210.0, 250.0, 300.0] {
            assert_eq!(e.to_original(e.to_edited(t)), t);
        }
        for v in [0.0, 30.0, 60.0, 100.0, 160.0, 210.0] {
            assert_eq!(e.to_edited(e.to_original(v)), v);
        }
        let plain = Edit::default();
        assert_eq!((plain.to_edited(42.0), plain.to_original(42.0), plain.edited_duration(300.0)), (42.0, 42.0, 300.0));
    }

    #[test]
    fn removed_first_piece_maps_zero_to_its_end() {
        let mut e = edit(&[10.0], 100.0);
        e.remove_piece_at(5.0, 100.0);
        assert_eq!(e.to_original(0.0), 10.0);
        assert_eq!(e.to_edited(10.0), 0.0);
        assert_eq!(e.edited_duration(100.0), 90.0);
    }

    #[test]
    fn next_start_after_removal() {
        let mut e = edit(&[10.0, 20.0, 30.0], 100.0);
        e.remove_piece_at(15.0, 100.0);
        assert_eq!(e.next_start(20.0, 100.0), 20.0);
        e.remove_piece_at(50.0, 100.0);
        // Nothing after the removed end: the start of the previous remaining piece.
        assert_eq!(e.next_start(100.0, 100.0), 20.0);
        // The end no longer belongs to a piece once the last piece is removed.
        assert_eq!(e.piece_at(100.0, 100.0), None);
        assert!(!e.remove_piece_at(100.0, 100.0));
        assert_eq!(e.piece_at(25.0, 100.0), Some((20.0, 30.0)));
    }


    #[test]
    fn skip_target_edges() {
        let e = [(60.0, 120.0)];
        assert_eq!(skip_target(&e, 60.0), Some(120.0));
        assert_eq!(skip_target(&e, 120.0), None);
        assert_eq!(skip_target(&e, 59.9), None);
    }

    #[test]
    fn step_out_cases() {
        let r = [(60.0, 120.0), (120.5, 130.0)];
        assert_eq!(step_out(&r, 59.0, false), None);
        assert_eq!(step_out(&r, 60.0, false), Some(120.0));
        assert_eq!(step_out(&r, 119.9, false), Some(120.0));
        assert_eq!(step_out(&r, 120.0, true), None);
        assert_eq!(step_out(&r, 119.9, true), Some(59.999));
        assert_eq!(step_out(&r, 125.0, true), Some(120.499));
        assert_eq!(step_out(&[(0.0, 5.0)], 1.0, true), Some(0.0));
    }

    #[test]
    fn edited_pos_inside_removed() {
        assert_eq!(edited_pos(&[(60.0, 120.0)], 90.0), 60.0);
    }

    #[test]
    fn shift_time_cases() {
        let e = [(60.0, 120.0), (180.0, 210.0)];
        assert_eq!(shift_time(&e, 30.0), Some(30.0));
        assert_eq!(shift_time(&e, 90.0), None);
        assert_eq!(shift_time(&e, 150.0), Some(90.0));
        assert_eq!(shift_time(&e, 250.0), Some(160.0));
    }

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn ffmpeg_args_with_audio() {
        let out = Path::new(r"C:\v\Ü clip_cut.mp4");
        let a = ffmpeg_args(Path::new(r"C:\v\Ü clip.mp4"), out, &[(0.0, 5.0), (10.5, 30.0)], true);
        let graph = "[0:v]trim=start=0:end=5,setpts=PTS-STARTPTS[v0];[0:a]atrim=start=0:end=5,asetpts=PTS-STARTPTS[a0];\
            [0:v]trim=start=10.5:end=30,setpts=PTS-STARTPTS[v1];[0:a]atrim=start=10.5:end=30,asetpts=PTS-STARTPTS[a1];\
            [v0][a0][v1][a1]concat=n=2:v=1:a=1[v][a]";
        let mut want = s(&["-y", "-hide_banner", "-nostdin", "-loglevel", "error", "-progress", "pipe:1", "-i", r"C:\v\Ü clip.mp4"]);
        want.extend(s(&["-filter_complex", graph, "-map", "[v]", "-map", "[a]"]));
        want.extend(s(&["-c:v", "libx264", "-crf", "18", "-preset", "medium", "-pix_fmt", "yuv420p", "-c:a", "aac", "-b:a", "192k"]));
        want.extend(s(&["-movflags", "+faststart", "-f", "mp4"]));
        want.push(part_path(out).to_str().unwrap().to_string());
        assert_eq!(a, want);
        assert!(a.last().unwrap().ends_with(&format!("Ü clip_cut.mp4.part-{}", std::process::id())));
    }

    #[test]
    fn ffmpeg_args_without_audio() {
        let a = ffmpeg_args(Path::new("in.mkv"), Path::new("out.mkv"), &[(2.0, 4.0)], false);
        let joined = a.join(" ");
        assert!(!joined.contains("atrim") && !joined.contains("[a]") && !joined.contains("-c:a"));
        assert!(a.contains(&"[0:v]trim=start=2:end=4,setpts=PTS-STARTPTS[v0];[v0]concat=n=1:v=1:a=0[v]".to_string()));
        assert!(joined.contains("-f matroska") && !joined.contains("faststart"));
    }

    #[test]
    fn ffmpeg_args_webm() {
        let a = ffmpeg_args(Path::new("in.webm"), Path::new("out.webm"), &[(0.0, 1.0)], true).join(" ");
        assert!(a.contains("-c:v libvpx-vp9 -crf 30 -b:v 0 -row-mt 1 -c:a libopus -f webm"));
        assert!(!a.contains("libx264") && !a.contains("faststart"));
    }

    #[test]
    fn output_ext_cases() {
        for e in ["mp4", "m4v", "mov", "mkv", "webm"] {
            assert_eq!(output_ext(e), e);
        }
        assert_eq!(output_ext("MKV"), "mkv");
        for e in ["avi", "wmv", "flv", ""] {
            assert_eq!(output_ext(e), "mp4");
        }
    }

    #[test]
    fn default_cut_names() {
        assert_eq!(default_cut_name(Path::new(r"C:\v\clip.mp4")), "clip_cut.mp4");
        assert_eq!(default_cut_name(Path::new(r"C:\v\clip.avi")), "clip_cut.mp4");
        assert_eq!(default_cut_name(Path::new(r"C:\v\a.b.webm")), "a.b_cut.webm");
    }
}
