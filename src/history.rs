//! Completed translations: a live in-memory view plus a durable SQLite archive.

use anyhow::{Context as _, Result};
use parking_lot::Mutex;
use rusqlite::{Connection, OpenFlags, params};
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, Sender},
    },
    thread,
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Debug, PartialEq)]
pub struct HistoryLine {
    pub id: i64,
    pub at: f64,
    pub clock: String,
    pub direction: String,
    pub original: String,
    pub translated: String,
    pub speaker: String,
}

struct Record {
    day: String,
    at: f64,
    clock: String,
    direction: String,
    original: String,
    translated: String,
    speaker: String,
}

pub struct TranslationHistory {
    path: PathBuf,
    lines: Mutex<VecDeque<HistoryLine>>,
    sequence: AtomicU64,
    writer: Mutex<Option<Sender<Record>>>,
    worker: Mutex<Option<thread::JoinHandle<()>>>,
    failed: Arc<AtomicBool>,
}
impl Default for TranslationHistory {
    fn default() -> Self {
        Self::open(default_path())
    }
}
impl TranslationHistory {
    pub fn open(path: PathBuf) -> Self {
        let (writer, rx) = mpsc::channel::<Record>();
        let failed = Arc::new(AtomicBool::new(false));
        let failed2 = failed.clone();
        let path2 = path.clone();
        let worker = thread::Builder::new()
            .name("vrclt-history".into())
            .spawn(move || write_archive(path2, rx, failed2))
            .ok();
        Self {
            path,
            lines: Mutex::new(VecDeque::with_capacity(1000)),
            sequence: AtomicU64::new(0),
            writer: Mutex::new(Some(writer)),
            worker: Mutex::new(worker),
            failed,
        }
    }
    pub fn failed(&self) -> bool {
        self.failed.load(Ordering::Acquire)
    }
    pub fn add(&self, direction: &str, original: &str, translated: &str, speaker: &str) {
        if translated.trim().is_empty() {
            return;
        }
        let at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0., |d| d.as_secs_f64());
        let (day, clock) = local_stamp(at);
        let id = self.sequence.fetch_add(1, Ordering::AcqRel) as i64 + 1;
        let line = HistoryLine {
            id,
            at,
            clock: clock.clone(),
            direction: direction.into(),
            original: original.into(),
            translated: translated.into(),
            speaker: speaker.into(),
        };
        let mut lines = self.lines.lock();
        lines.push_back(line);
        if lines.len() > 1000 {
            lines.pop_front();
        }
        drop(lines);
        if let Some(writer) = self.writer.lock().as_ref() {
            let _ = writer.send(Record {
                day,
                at,
                clock,
                direction: direction.into(),
                original: original.into(),
                translated: translated.into(),
                speaker: speaker.into(),
            });
        }
    }
    pub fn changes(&self, since: u64) -> Option<(u64, Vec<HistoryLine>)> {
        let sequence = self.sequence.load(Ordering::Acquire);
        if sequence == since {
            return None;
        }
        Some((sequence, self.lines.lock().iter().cloned().collect()))
    }
    pub fn recent(&self, limit: usize) -> Vec<HistoryLine> {
        let lines = self.lines.lock();
        lines
            .iter()
            .rev()
            .take(limit)
            .cloned()
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect()
    }
    pub fn days(&self) -> Result<Vec<String>> {
        let Some(conn) = self.reader()? else {
            return Ok(Vec::new());
        };
        let mut stmt = conn
            .prepare("SELECT day FROM history_days ORDER BY day DESC")
            .context("Could not read translation history dates")?;
        let rows = stmt
            .query_map([], |row| row.get::<_, String>(0))
            .context("Could not read translation history dates")?;
        let mut days = Vec::new();
        for row in rows {
            days.push(row.context("Could not read translation history dates")?);
        }
        Ok(days)
    }
    pub fn page(
        &self,
        day: &str,
        before: Option<i64>,
        after: Option<i64>,
    ) -> Result<(Vec<HistoryLine>, bool)> {
        let Some(conn) = self.reader()? else {
            return Ok((Vec::new(), false));
        };
        let mut sql = String::from(
            "SELECT id, at, clock, direction, original, translated, speaker \
             FROM translations WHERE day = ?",
        );
        let mut values: Vec<rusqlite::types::Value> = vec![day.to_owned().into()];
        if let Some(before) = before {
            sql.push_str(" AND id < ?");
            values.push(before.into());
        }
        if let Some(after) = after {
            sql.push_str(" AND id > ?");
            values.push(after.into());
        }
        sql.push_str(if after.is_some() {
            " ORDER BY id ASC LIMIT 101"
        } else {
            " ORDER BY id DESC LIMIT 101"
        });
        let mut stmt = conn
            .prepare(&sql)
            .context("Could not read translation history")?;
        let rows = stmt
            .query_map(rusqlite::params_from_iter(values), |row| {
                Ok(HistoryLine {
                    id: row.get(0)?,
                    at: row.get(1)?,
                    clock: row.get(2)?,
                    direction: row.get(3)?,
                    original: row.get(4)?,
                    translated: row.get(5)?,
                    speaker: row.get(6).unwrap_or_default(),
                })
            })
            .context("Could not read translation history")?;
        let mut lines = Vec::new();
        for row in rows {
            lines.push(row.context("Could not read translation history")?);
        }
        let more = lines.len() > 100;
        lines.truncate(100);
        if after.is_none() {
            lines.reverse();
        }
        Ok((lines, more))
    }
    fn reader(&self) -> Result<Option<Connection>> {
        if !self.path.exists() {
            return Ok(None);
        }
        let conn = Connection::open_with_flags(&self.path, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .context("Could not open translation history")?;
        Ok(Some(conn))
    }
    pub fn close(&self) {
        self.writer.lock().take();
        if let Some(worker) = self.worker.lock().take() {
            let _ = worker.join();
        }
    }
}
impl Drop for TranslationHistory {
    fn drop(&mut self) {
        self.close();
    }
}

fn default_path() -> PathBuf {
    PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_else(|| ".".into()))
        .join("vrclt/translation-history.sqlite3")
}

fn local_stamp(at: f64) -> (String, String) {
    let fallback = time::OffsetDateTime::from_unix_timestamp(at as i64)
        .unwrap_or(time::OffsetDateTime::UNIX_EPOCH);
    let dt = time::OffsetDateTime::from_unix_timestamp(at as i64)
        .unwrap_or(fallback)
        .to_offset(time::UtcOffset::current_local_offset().unwrap_or(time::UtcOffset::UTC));
    let date = dt.date();
    (
        format!(
            "{:04}-{:02}-{:02}",
            date.year(),
            u8::from(date.month()),
            date.day()
        ),
        format!("{:02}:{:02}:{:02}", dt.hour(), dt.minute(), dt.second()),
    )
}

fn write_archive(path: PathBuf, rx: mpsc::Receiver<Record>, failed: Arc<AtomicBool>) {
    let open = || -> Result<Connection> {
        let dir = path.parent().unwrap_or(Path::new("."));
        std::fs::create_dir_all(dir)?;
        let conn = Connection::open(&path)?;
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;\
             PRAGMA synchronous=FULL;\
             CREATE TABLE IF NOT EXISTS history_days (day TEXT PRIMARY KEY);\
             CREATE TABLE IF NOT EXISTS translations (\
                id INTEGER PRIMARY KEY, day TEXT NOT NULL, at REAL NOT NULL,\
                clock TEXT NOT NULL, direction TEXT NOT NULL, original TEXT NOT NULL,\
                translated TEXT NOT NULL, speaker TEXT);\
             CREATE INDEX IF NOT EXISTS translations_day_id ON translations(day, id);",
        )?;
        Ok(conn)
    };
    let mut conn = match open() {
        Ok(conn) => Some(conn),
        Err(e) => {
            failed.store(true, Ordering::Release);
            eprintln!("Could not open translation history: {e:#}");
            None
        }
    };
    while let Ok(record) = rx.recv() {
        if conn.is_none() {
            conn = open().ok();
        }
        let Some(db) = conn.as_mut() else {
            failed.store(true, Ordering::Release);
            continue;
        };
        let result = (|| -> Result<()> {
            let tx = db.transaction()?;
            tx.execute(
                "INSERT OR IGNORE INTO history_days(day) VALUES (?)",
                params![record.day],
            )?;
            tx.execute(
                "INSERT INTO translations(day, at, clock, direction, original, translated, speaker)\
                 VALUES (?, ?, ?, ?, ?, ?, ?)",
                params![
                    record.day,
                    record.at,
                    record.clock,
                    record.direction,
                    record.original,
                    record.translated,
                    record.speaker
                ],
            )?;
            tx.commit()?;
            Ok(())
        })();
        if let Err(e) = result {
            failed.store(true, Ordering::Release);
            eprintln!("Could not save translation history: {e:#}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_history_and_sqlite_page_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history.sqlite3");
        let history = TranslationHistory::open(path);
        history.add("outbound", "안녕", "Hello", "");
        history.add("inbound", "Hi", "안녕", "2");
        let (_, lines) = history.changes(0).unwrap();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].direction, "outbound");
        assert!(history.changes(2).is_none());
        for _ in 0..50 {
            let days = history.days().unwrap();
            if !days.is_empty() {
                let (page, _) = history.page(&days[0], None, None).unwrap();
                assert_eq!(page.len(), 2);
                assert_eq!(page[1].translated, "안녕");
                assert_eq!(page[1].speaker, "2");
                history.close();
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        panic!("history writer did not create the database");
    }
}
