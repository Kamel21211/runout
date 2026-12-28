use crate::listenbrainz::Listen;
use crate::synced::{self, Seen};
use crate::model::{Play, Source};
use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension};
use std::{collections::HashMap, path::Path};

pub struct Db {
    conn: Connection,
}

pub struct Totals {
    pub ms: i64,
    pub today_ms: i64,
    pub plays: i64,
}

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS plays (
  started_at INTEGER NOT NULL, ms INTEGER NOT NULL, track TEXT NOT NULL,
  artist TEXT NOT NULL, album TEXT NOT NULL, source TEXT NOT NULL);
CREATE UNIQUE INDEX IF NOT EXISTS plays_live ON plays(started_at) WHERE source = 'live';
CREATE UNIQUE INDEX IF NOT EXISTS plays_file ON plays(source, started_at, ms, track, artist) WHERE source <> 'live';
CREATE TABLE IF NOT EXISTS listens (
  at INTEGER NOT NULL, track TEXT NOT NULL, artist TEXT NOT NULL, album TEXT NOT NULL,
  ms INTEGER NOT NULL, end_stamped INTEGER NOT NULL, PRIMARY KEY (at, track, artist));
-- Plays from Last.fm and CSV files, kept apart from the ListenBrainz copy.
CREATE TABLE IF NOT EXISTS extra (
  at INTEGER NOT NULL, track TEXT NOT NULL, artist TEXT NOT NULL, album TEXT NOT NULL,
  ms INTEGER NOT NULL, end_stamped INTEGER NOT NULL, origin TEXT NOT NULL, PRIMARY KEY (at, track, artist));
CREATE TABLE IF NOT EXISTS settings (name TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE INDEX IF NOT EXISTS plays_time ON plays(started_at);
CREATE TABLE IF NOT EXISTS art (artist TEXT, album TEXT, color TEXT NOT NULL, PRIMARY KEY (artist, album));
CREATE TABLE IF NOT EXISTS imported (path TEXT PRIMARY KEY, stamp TEXT NOT NULL);
";

impl Db {
    pub fn open(path: &Path) -> Result<Db> {
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.execute_batch(SCHEMA)?;
        Ok(Db { conn })
    }

    #[cfg(test)]
    pub fn memory() -> Db {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(SCHEMA).unwrap();
        Db { conn }
    }

    pub fn save_live(&self, p: &Play) -> Result<()> {
        self.conn.execute(
            "INSERT INTO plays VALUES (?1, ?2, ?3, ?4, ?5, 'live')
             ON CONFLICT(started_at) WHERE source = 'live' DO UPDATE SET ms = excluded.ms, album = excluded.album",
            params![p.started_at, p.ms, p.track, p.artist, p.album],
        )?;
        Ok(())
    }

    /// Adds file history and removes anything it supersedes. Returns rows added.
    pub fn import(&mut self, plays: &[Play]) -> Result<usize> {
        let tx = self.conn.transaction()?;
        let before: i64 = tx.query_row("SELECT COUNT(*) FROM plays WHERE source IN ('extended','basic')", [], |r| r.get(0))?;
        {
            let mut insert = tx.prepare("INSERT OR IGNORE INTO plays VALUES (?1, ?2, ?3, ?4, ?5, ?6)")?;
            for p in plays {
                insert.execute(params![p.started_at, p.ms, p.track, p.artist, p.album, p.source.as_str()])?;
            }
        }
        // The extended file is the richer record of the period it covers.
        tx.execute(
            "DELETE FROM plays WHERE source = 'basic' AND started_at BETWEEN
               (SELECT MIN(started_at) - 60000 FROM plays WHERE source = 'extended') AND
               (SELECT MAX(started_at) + 60000 FROM plays WHERE source = 'extended')",
            [],
        )?;
        let after: i64 = tx.query_row("SELECT COUNT(*) FROM plays WHERE source IN ('extended','basic')", [], |r| r.get(0))?;
        // Files include every device, so they replace what was watched live.
        tx.execute(
            "DELETE FROM plays WHERE source IN ('live','synced') AND started_at BETWEEN
               (SELECT MIN(started_at) FROM plays WHERE source IN ('extended','basic')) AND
               (SELECT MAX(started_at + ms) FROM plays WHERE source IN ('extended','basic'))",
            [],
        )?;
        tx.commit()?;
        Ok((after - before).max(0) as usize)
    }

    /// All plays, oldest first.
    pub fn plays(&self) -> Result<Vec<Play>> {
        let mut query = self
            .conn
            .prepare("SELECT started_at, ms, track, artist, album, source FROM plays ORDER BY started_at")?;
        let rows = query.query_map([], |r| {
            let source: String = r.get(5)?;
            Ok(Play {
                started_at: r.get(0)?,
                ms: r.get(1)?,
                track: r.get(2)?,
                artist: r.get(3)?,
                album: r.get(4)?,
                source: match source.as_str() {
                    "extended" => Source::Extended,
                    "basic" => Source::Basic,
                    "synced" => Source::Synced,
                    _ => Source::Live,
                },
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn totals(&self, today_start: i64) -> Result<Totals> {
        Ok(self.conn.query_row(
            "SELECT COALESCE(SUM(ms), 0),
                    COALESCE(SUM(CASE WHEN started_at >= ?1 THEN ms END), 0),
                    COUNT(CASE WHEN ms >= 30000 THEN 1 END)
             FROM plays",
            [today_start],
            |r| Ok(Totals { ms: r.get(0)?, today_ms: r.get(1)?, plays: r.get(2)? }),
        )?)
    }

    pub fn has_file_history(&self) -> Result<bool> {
        Ok(self
            .conn
            .query_row("SELECT EXISTS(SELECT 1 FROM plays WHERE source IN ('extended','basic'))", [], |r| r.get(0))?)
    }

    /// Stores raw synced listens. Returns how many were new.
    pub fn add_listens(&mut self, list: &[Listen]) -> Result<usize> {
        let tx = self.conn.transaction()?;
        let mut added = 0;
        {
            let mut insert = tx.prepare("INSERT OR IGNORE INTO listens VALUES (?1, ?2, ?3, ?4, ?5, ?6)")?;
            for l in list {
                added += insert.execute(params![l.at, l.track, l.artist, l.album, l.ms, l.end_stamped])?;
            }
        }
        tx.commit()?;
        Ok(added)
    }

    /// Re-derives every synced play from the raw listens.
    pub fn rebuild_synced(&mut self) -> Result<()> {
        let tx = self.conn.transaction()?;
        {
            let listens = tx
                .prepare(
                    "SELECT at, track, artist, album, ms, end_stamped FROM listens
                     UNION SELECT at, track, artist, album, ms, end_stamped FROM extra ORDER BY at, track",
                )?
                .query_map([], |r| {
                    Ok(Listen { at: r.get(0)?, track: r.get(1)?, artist: r.get(2)?, album: r.get(3)?, ms: r.get(4)?, end_stamped: r.get(5)? })
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let live = tx
                .prepare("SELECT started_at, ms, track FROM plays WHERE source = 'live' ORDER BY started_at")?
                .query_map([], |r| Ok(Seen { started_at: r.get(0)?, ms: r.get(1)?, track: r.get(2)? }))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let covered: (Option<i64>, Option<i64>) = tx.query_row(
                "SELECT MIN(started_at), MAX(started_at + ms) FROM plays WHERE source IN ('extended','basic')",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            // Only differences are written: most rebuilds change a row or two out of thousands.
            let mut old: HashMap<(i64, i64, String, String, String), i64> = tx
                .prepare("SELECT started_at, ms, track, artist, album, rowid FROM plays WHERE source = 'synced'")?
                .query_map([], |r| Ok(((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?), r.get(5)?)))?
                .collect::<rusqlite::Result<_>>()?;
            let fresh: Vec<_> = synced::derive(&listens, &live, covered.0.zip(covered.1))
                .into_iter()
                .filter(|p| old.remove(&(p.started_at, p.ms, p.track.clone(), p.artist.clone(), p.album.clone())).is_none())
                .collect();
            let mut delete = tx.prepare("DELETE FROM plays WHERE rowid = ?1")?;
            for row in old.values() {
                delete.execute([row])?;
            }
            let mut insert = tx.prepare("INSERT OR IGNORE INTO plays VALUES (?1, ?2, ?3, ?4, ?5, 'synced')")?;
            for p in fresh {
                insert.execute(params![p.started_at, p.ms, p.track, p.artist, p.album])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// The newest play watched on this PC, to carry on after a restart.
    pub fn last_live(&self) -> Result<Option<Play>> {
        Ok(self
            .conn
            .query_row(
                "SELECT started_at, ms, track, artist, album FROM plays WHERE source = 'live' ORDER BY started_at DESC LIMIT 1",
                [],
                |r| {
                    Ok(Play { started_at: r.get(0)?, ms: r.get(1)?, track: r.get(2)?, artist: r.get(3)?, album: r.get(4)?, source: Source::Live })
                },
            )
            .optional()?)
    }

    pub fn listen_count(&self) -> Result<i64> {
        Ok(self.conn.query_row("SELECT COUNT(*) FROM listens", [], |r| r.get(0))?)
    }

    pub fn newest_listen(&self) -> Result<Option<i64>> {
        Ok(self.conn.query_row("SELECT MAX(at) FROM listens", [], |r| r.get(0))?)
    }

    /// Stores plays from Last.fm or a CSV file. Returns how many were new.
    pub fn add_extra(&mut self, list: &[Listen], origin: &str) -> Result<usize> {
        let tx = self.conn.transaction()?;
        let mut added = 0;
        {
            let mut insert = tx.prepare("INSERT OR IGNORE INTO extra VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)")?;
            for l in list {
                added += insert.execute(params![l.at, l.track, l.artist, l.album, l.ms, l.end_stamped, origin])?;
            }
        }
        tx.commit()?;
        Ok(added)
    }

    pub fn newest_extra(&self, origin: &str) -> Result<Option<i64>> {
        Ok(self.conn.query_row("SELECT MAX(at) FROM extra WHERE origin = ?1", [origin], |r| r.get(0))?)
    }

    pub fn extra_count(&self, origin: &str) -> Result<i64> {
        Ok(self.conn.query_row("SELECT COUNT(*) FROM extra WHERE origin = ?1", [origin], |r| r.get(0))?)
    }

    /// Forgets one origin's plays; rebuild afterwards.
    pub fn clear_extra(&self, origin: &str) -> Result<()> {
        self.conn.execute("DELETE FROM extra WHERE origin = ?1", [origin])?;
        Ok(())
    }

    /// Forgets another account's listens before a new one connects.
    pub fn clear_listens(&self) -> Result<()> {
        self.conn.execute_batch("DELETE FROM listens; DELETE FROM plays WHERE source = 'synced';")?;
        Ok(())
    }

    pub fn setting(&self, name: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row("SELECT value FROM settings WHERE name = ?1", [name], |r| r.get(0))
            .optional()?)
    }

    pub fn set_setting(&self, name: &str, value: Option<&str>) -> Result<()> {
        match value {
            Some(v) => self.conn.execute("INSERT OR REPLACE INTO settings VALUES (?1, ?2)", params![name, v])?,
            None => self.conn.execute("DELETE FROM settings WHERE name = ?1", [name])?,
        };
        Ok(())
    }

    pub fn save_color(&self, artist: &str, album: &str, color: &str) -> Result<()> {
        self.conn
            .execute("INSERT OR REPLACE INTO art VALUES (?1, ?2, ?3)", params![artist, album, color])?;
        Ok(())
    }

    /// Cover colours keyed by (artist, album).
    pub fn colors(&self) -> Result<HashMap<(String, String), String>> {
        let mut query = self.conn.prepare("SELECT artist, album, color FROM art")?;
        let rows = query.query_map([], |r| Ok(((r.get(0)?, r.get(1)?), r.get(2)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn already_imported(&self, path: &str, stamp: &str) -> Result<bool> {
        let found: Option<String> = self
            .conn
            .query_row("SELECT stamp FROM imported WHERE path = ?1", [path], |r| r.get(0))
            .optional()?;
        Ok(found.as_deref() == Some(stamp))
    }

    pub fn mark_imported(&self, path: &str, stamp: &str) -> Result<()> {
        self.conn
            .execute("INSERT OR REPLACE INTO imported VALUES (?1, ?2)", params![path, stamp])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn play(at: i64, ms: i64, source: Source) -> Play {
        Play { started_at: at, ms, track: "t".into(), artist: "a".into(), album: "b".into(), source }
    }

    #[test]
    fn live_updates_one_row() {
        let db = Db::memory();
        db.save_live(&play(10, 1000, Source::Live)).unwrap();
        db.save_live(&play(10, 5000, Source::Live)).unwrap();
        assert_eq!(db.plays().unwrap(), vec![play(10, 5000, Source::Live)]);
    }

    #[test]
    fn reimporting_adds_nothing_and_replaces_covered_live_rows() {
        let mut db = Db::memory();
        db.save_live(&play(5_000, 1000, Source::Live)).unwrap();
        db.save_live(&play(900_000, 1000, Source::Live)).unwrap();
        let file = [play(1_000, 1000, Source::Extended), play(100_000, 1000, Source::Extended)];
        assert_eq!(db.import(&file).unwrap(), 2);
        assert_eq!(db.import(&file).unwrap(), 0);
        let starts: Vec<_> = db.plays().unwrap().iter().map(|p| p.started_at).collect();
        assert_eq!(starts, vec![1_000, 100_000, 900_000]);
    }

    #[test]
    fn synced_listens_are_stored_once_and_sit_beside_live_plays() {
        let mut db = Db::memory();
        db.save_live(&play(1_000_000, 150_000, Source::Live)).unwrap();
        let listen = |at| Listen { at, track: "T".into(), artist: "a".into(), album: String::new(), ms: 180_000, end_stamped: true };
        let page = [listen(1_150_000), listen(5_000_000)];
        assert_eq!(db.add_listens(&page).unwrap(), 2);
        assert_eq!(db.add_listens(&page).unwrap(), 0);
        db.rebuild_synced().unwrap();
        db.rebuild_synced().unwrap();
        let sources: Vec<_> = db.plays().unwrap().iter().map(|p| p.source).collect();
        assert_eq!(sources, vec![Source::Live, Source::Synced]);
    }

    #[test]
    fn extended_wins_over_basic_in_either_order() {
        let basic = [play(2_000, 900, Source::Basic)];
        let extended = [play(1_000, 1000, Source::Extended), play(3_000, 1000, Source::Extended)];
        for order in [[&basic[..], &extended[..]], [&extended[..], &basic[..]]] {
            let mut db = Db::memory();
            for file in order {
                db.import(file).unwrap();
            }
            assert_eq!(db.plays().unwrap().len(), 2);
        }
    }
}
