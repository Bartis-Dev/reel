//! Markers per file, in SQLite (WAL, so several reel instances can share it). Cuts are never stored:
//! a `cuts` table from an older reel is left as it is.
use crate::cuts::shift_time;
use anyhow::{Context, bail};
use rusqlite::{Connection, Transaction, TransactionBehavior, params};
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Clone, Debug, PartialEq)]
pub struct Marker {
    pub id: i64,
    pub t: f64,
    pub note: String,
}

pub struct Store {
    conn: Connection,
}

/// `%APPDATA%\reel\reel.db`
pub fn default_path() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join("reel").join("reel.db")
}

/// Windows paths are case-insensitive, accept both slashes and may carry a `\\?\` prefix
/// (`fs::canonicalize`), so key on absolute, prefix-free, lowercase, backslashes.
fn key(p: &Path) -> String {
    let abs = std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
    let s = abs.to_string_lossy().replace('/', "\\");
    let s = match s.strip_prefix(r"\\?\UNC\") {
        Some(rest) => format!(r"\\{rest}"),
        None => s.strip_prefix(r"\\?\").map(str::to_owned).unwrap_or(s),
    };
    s.to_lowercase()
}

fn markers_on(conn: &Connection, file: &str) -> rusqlite::Result<Vec<Marker>> {
    let mut st = conn.prepare("SELECT id, t, note FROM markers WHERE file = ?1 ORDER BY t, id")?;
    st.query_map([file], |r| Ok(Marker { id: r.get(0)?, t: r.get(1)?, note: r.get(2)? }))?.collect()
}

impl Store {
    pub fn open(path: &Path) -> anyhow::Result<Store> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).with_context(|| format!("create {}", dir.display()))?;
        }
        let conn = Connection::open(path).with_context(|| format!("open {}", path.display()))?;
        conn.busy_timeout(Duration::from_secs(2))?;
        conn.pragma_update(None, "journal_mode", "WAL").context("enable WAL")?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS markers (
                id INTEGER PRIMARY KEY, file TEXT NOT NULL, t REAL NOT NULL, note TEXT NOT NULL DEFAULT '');
             CREATE INDEX IF NOT EXISTS markers_file ON markers(file);",
        )
        .context("create tables")?;
        Ok(Store { conn })
    }

    /// Takes the write lock up front, so a busy database fails at `begin`, not midway.
    fn write_tx(&self) -> anyhow::Result<Transaction<'_>> {
        Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate).context("begin transaction")
    }

    pub fn markers(&self, file: &Path) -> anyhow::Result<Vec<Marker>> {
        markers_on(&self.conn, &key(file)).context("read markers")
    }

    pub fn add_marker(&self, file: &Path, t: f64) -> anyhow::Result<i64> {
        if !t.is_finite() {
            bail!("marker time {t} is not a finite number");
        }
        self.conn.execute("INSERT INTO markers (file, t) VALUES (?1, ?2)", params![key(file), t]).context("add marker")?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn set_note(&self, id: i64, note: &str) -> anyhow::Result<()> {
        self.conn.execute("UPDATE markers SET note = ?1 WHERE id = ?2", params![note, id]).context("save note")?;
        Ok(())
    }

    /// All markers of a file (it was deleted).
    pub fn delete_markers(&self, file: &Path) -> anyhow::Result<()> {
        self.conn.execute("DELETE FROM markers WHERE file = ?1", [key(file)]).context("delete markers")?;
        Ok(())
    }

    pub fn delete_marker(&self, id: i64) -> anyhow::Result<()> {
        self.conn.execute("DELETE FROM markers WHERE id = ?1", [id]).context("delete marker")?;
        Ok(())
    }

    /// Moves the markers to the new path, replacing whatever the target had. A case-only rename
    /// keeps the same key and changes nothing.
    pub fn rename(&self, old: &Path, new: &Path) -> anyhow::Result<()> {
        let (o, n) = (key(old), key(new));
        if o == n {
            return Ok(());
        }
        let tx = self.write_tx()?;
        tx.execute("DELETE FROM markers WHERE file = ?1", [&n])?;
        tx.execute("UPDATE markers SET file = ?1 WHERE file = ?2", [&n, &o])?;
        tx.commit().context("rename markers")
    }

    /// Replaces the markers of `to` with those of `from` at their shifted time; markers inside a removed piece are dropped.
    pub fn copy_markers_shifted(&self, from: &Path, to: &Path, removed: &[(f64, f64)]) -> anyhow::Result<()> {
        let to = key(to);
        let tx = self.write_tx()?;
        let src = markers_on(&tx, &key(from))?;
        tx.execute("DELETE FROM markers WHERE file = ?1", [&to])?;
        for m in src {
            if let Some(t) = shift_time(removed, m.t) {
                tx.execute("INSERT INTO markers (file, t, note) VALUES (?1, ?2, ?3)", params![to, t, m.note])?;
            }
        }
        tx.commit().context("copy markers")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("reel-store-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d.join("reel.db")
    }

    #[test]
    fn marker_lifecycle() {
        let s = Store::open(&db("marker")).unwrap();
        let f = Path::new(r"C:\a.mp4");
        let late = s.add_marker(f, 50.0).unwrap();
        let early = s.add_marker(f, 5.0).unwrap();
        s.set_note(early, "intro").unwrap();
        let m = s.markers(f).unwrap();
        assert_eq!(m, [Marker { id: early, t: 5.0, note: "intro".into() }, Marker { id: late, t: 50.0, note: String::new() }]);
        s.delete_marker(early).unwrap();
        assert_eq!(s.markers(f).unwrap().len(), 1);
        assert!(s.markers(Path::new(r"C:\other.mp4")).unwrap().is_empty());
        assert!(s.add_marker(f, f64::NAN).is_err());
    }

    #[test]
    fn new_database_has_no_cuts_table() {
        let s = Store::open(&db("nocuts")).unwrap();
        let n: i64 = s.conn.query_row("SELECT count(*) FROM sqlite_master WHERE name = 'cuts'", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 0);
    }

    #[test]
    fn old_cuts_table_is_left_alone() {
        let p = db("oldcuts");
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        let old = Connection::open(&p).unwrap();
        old.execute_batch("CREATE TABLE cuts (file TEXT PRIMARY KEY, ranges TEXT NOT NULL, open REAL);").unwrap();
        old.execute("INSERT INTO cuts (file, ranges) VALUES (?1, '1,2')", [key(Path::new(r"C:\a.mp4"))]).unwrap();
        drop(old);
        let s = Store::open(&p).unwrap();
        s.add_marker(Path::new(r"C:\a.mp4"), 1.0).unwrap();
        s.rename(Path::new(r"C:\a.mp4"), Path::new(r"C:\b.mp4")).unwrap();
        assert_eq!(s.markers(Path::new(r"C:\b.mp4")).unwrap().len(), 1);
        let row: (String, String) = s.conn.query_row("SELECT file, ranges FROM cuts", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!(row, (key(Path::new(r"C:\a.mp4")), "1,2".to_string()));
    }

    #[test]
    fn delete_markers_of_one_file() {
        let s = Store::open(&db("delete-file")).unwrap();
        let (a, b) = (Path::new(r"C:\a.mp4"), Path::new(r"C:\b.mp4"));
        s.add_marker(a, 1.0).unwrap();
        s.add_marker(a, 2.0).unwrap();
        s.add_marker(b, 3.0).unwrap();
        s.delete_markers(Path::new(r"c:/A.MP4")).unwrap();
        assert!(s.markers(a).unwrap().is_empty());
        assert_eq!(s.markers(b).unwrap().len(), 1);
    }

    #[test]
    fn rename_moves_and_ignores_case() {
        let s = Store::open(&db("rename")).unwrap();
        s.add_marker(Path::new(r"C:\A.mp4"), 1.0).unwrap();
        assert_eq!(s.markers(Path::new(r"c:\a.mp4")).unwrap().len(), 1);
        s.rename(Path::new(r"C:\A.mp4"), Path::new(r"C:\a.MP4")).unwrap(); // case only
        assert_eq!(s.markers(Path::new(r"C:\A.mp4")).unwrap().len(), 1);
        s.rename(Path::new(r"C:\A.mp4"), Path::new("C:/sub/B.mp4")).unwrap();
        assert!(s.markers(Path::new(r"C:\A.mp4")).unwrap().is_empty());
        assert_eq!(s.markers(Path::new(r"c:\sub\b.mp4")).unwrap().len(), 1);
    }

    #[test]
    fn rename_replaces_target_data() {
        let s = Store::open(&db("rename-over")).unwrap();
        let (a, b) = (Path::new(r"C:\a.mp4"), Path::new(r"C:\b.mp4"));
        s.add_marker(a, 1.0).unwrap();
        s.add_marker(b, 7.0).unwrap();
        s.add_marker(b, 8.0).unwrap();
        // B's stale markers must go.
        s.rename(a, b).unwrap();
        let m = s.markers(b).unwrap();
        assert_eq!(m.iter().map(|m| m.t).collect::<Vec<_>>(), [1.0]);
        assert!(s.markers(a).unwrap().is_empty());
    }

    #[test]
    fn key_strips_verbatim_prefix() {
        assert_eq!(key(Path::new(r"\\?\C:\Dir\A.mp4")), key(Path::new(r"c:/dir/a.mp4")));
        assert_eq!(key(Path::new(r"\\?\UNC\Srv\Share\A.mp4")), key(Path::new(r"\\srv\share\a.mp4")));
        let s = Store::open(&db("verbatim")).unwrap();
        s.add_marker(Path::new(r"C:\a.mp4"), 1.0).unwrap();
        assert_eq!(s.markers(Path::new(r"\\?\C:\a.mp4")).unwrap().len(), 1);
    }

    #[test]
    fn copy_shifted_owner_example() {
        let s = Store::open(&db("copy")).unwrap();
        let (a, b) = (Path::new(r"C:\a.mp4"), Path::new(r"C:\a_cut.mp4"));
        for t in [30.0, 90.0, 150.0, 250.0] {
            let id = s.add_marker(a, t).unwrap();
            s.set_note(id, &format!("n{t}")).unwrap();
        }
        let removed = [(60.0, 120.0), (180.0, 210.0)];
        let got = || s.markers(b).unwrap().into_iter().map(|m| (m.t, m.note)).collect::<Vec<_>>();
        s.copy_markers_shifted(a, b, &removed).unwrap();
        let expect = [(30.0, "n30".to_string()), (90.0, "n150".into()), (160.0, "n250".into())];
        assert_eq!(got(), expect);
        // A second call replaces instead of duplicating.
        s.copy_markers_shifted(a, b, &removed).unwrap();
        assert_eq!(got(), expect);
    }

    #[test]
    fn two_stores_contend_from_threads() {
        let p = db("two");
        Store::open(&p).unwrap();
        let f = Path::new(r"C:\a.mp4");
        let handles: Vec<_> = (0..2)
            .map(|n| {
                let p = p.clone();
                std::thread::spawn(move || {
                    let s = Store::open(&p).unwrap();
                    for i in 0..100 {
                        s.add_marker(f, (n * 1000 + i) as f64).unwrap();
                        s.rename(Path::new(r"C:\c.mp4"), Path::new(r"C:\d.mp4")).unwrap();
                    }
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap();
        }
        assert_eq!(Store::open(&p).unwrap().markers(f).unwrap().len(), 200);
    }
}
