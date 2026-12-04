//! SQLite persistence.
//!
//! A thread is stored as its log: the user's messages and the agent's events, in order.
//! Loading replays the log through the reducer, so the stored form can never disagree
//! with what the UI showed, and reducer fixes apply to old threads too.

use std::path::Path;

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sewana_core::Event;

use crate::thread::Thread;

#[derive(Debug, thiserror::Error)]
pub enum PersistError {
    #[error("database error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("corrupt log entry {seq} in thread {thread}: {source}")]
    Corrupt { thread: String, seq: i64, source: serde_json::Error },
    #[error("no thread {0}")]
    NotFound(String),
}

/// One entry of a thread's log.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LogEntry {
    /// A message the user typed (local; agents never echo it as an event).
    User {
        id: String,
        text: String,
    },
    Event {
        event: Event,
    },
}

/// A row of the thread list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadSummary {
    pub id: String,
    pub title: Option<String>,
    /// Which agent connection the thread belongs to (an app-defined key).
    pub connection: String,
    pub created_ms: u64,
    pub updated_ms: u64,
}

pub struct Store {
    conn: Connection,
}

const SCHEMA: &str = r#"
PRAGMA journal_mode = WAL;
PRAGMA foreign_keys = ON;
CREATE TABLE IF NOT EXISTS threads (
    id          TEXT PRIMARY KEY,
    title       TEXT,
    connection  TEXT NOT NULL,
    created_ms  INTEGER NOT NULL,
    updated_ms  INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS log (
    thread_id   TEXT NOT NULL REFERENCES threads(id) ON DELETE CASCADE,
    seq         INTEGER NOT NULL,
    at_ms       INTEGER,
    entry       TEXT NOT NULL,
    PRIMARY KEY (thread_id, seq)
);
CREATE INDEX IF NOT EXISTS threads_by_update ON threads(updated_ms DESC);
"#;

impl Store {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, PersistError> {
        Self::init(Connection::open(path)?)
    }

    pub fn open_in_memory() -> Result<Self, PersistError> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Self, PersistError> {
        conn.execute_batch(SCHEMA)?;
        Ok(Store { conn })
    }

    pub fn create_thread(
        &self,
        id: &str,
        title: Option<&str>,
        connection: &str,
        now_ms: u64,
    ) -> Result<(), PersistError> {
        self.conn.execute(
            "INSERT INTO threads (id, title, connection, created_ms, updated_ms) VALUES (?1, ?2, ?3, ?4, ?4)
             ON CONFLICT(id) DO NOTHING",
            params![id, title, connection, now_ms as i64],
        )?;
        Ok(())
    }

    pub fn rename_thread(&self, id: &str, title: &str) -> Result<(), PersistError> {
        let n = self.conn.execute("UPDATE threads SET title = ?2 WHERE id = ?1", params![id, title])?;
        if n == 0 { Err(PersistError::NotFound(id.into())) } else { Ok(()) }
    }

    pub fn delete_thread(&self, id: &str) -> Result<(), PersistError> {
        self.conn.execute("DELETE FROM threads WHERE id = ?1", params![id])?;
        Ok(())
    }

    /// Threads, most recently updated first; optionally only one connection's.
    pub fn list_threads(&self, connection: Option<&str>) -> Result<Vec<ThreadSummary>, PersistError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, title, connection, created_ms, updated_ms FROM threads
             WHERE ?1 IS NULL OR connection = ?1 ORDER BY updated_ms DESC, id",
        )?;
        let rows = stmt.query_map(params![connection], |r| {
            Ok(ThreadSummary {
                id: r.get(0)?,
                title: r.get(1)?,
                connection: r.get(2)?,
                created_ms: r.get::<_, i64>(3)? as u64,
                updated_ms: r.get::<_, i64>(4)? as u64,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Append entries in one transaction (batch the events of a streaming run).
    pub fn append(
        &mut self,
        thread_id: &str,
        entries: &[(LogEntry, Option<u64>)],
    ) -> Result<(), PersistError> {
        if entries.is_empty() {
            return Ok(());
        }
        let tx = self.conn.transaction()?;
        let mut seq: i64 = tx.query_row(
            "SELECT COALESCE(MAX(seq), 0) FROM log WHERE thread_id = ?1",
            params![thread_id],
            |r| r.get(0),
        )?;
        let mut last_at = None;
        {
            let mut insert =
                tx.prepare("INSERT INTO log (thread_id, seq, at_ms, entry) VALUES (?1, ?2, ?3, ?4)")?;
            for (entry, at_ms) in entries {
                seq += 1;
                let json = serde_json::to_string(entry).map_err(|source| PersistError::Corrupt {
                    thread: thread_id.into(),
                    seq,
                    source,
                })?;
                insert.execute(params![thread_id, seq, at_ms.map(|v| v as i64), json])?;
                last_at = at_ms.or(last_at);
            }
        }
        if let Some(at) = last_at {
            tx.execute(
                "UPDATE threads SET updated_ms = MAX(updated_ms, ?2) WHERE id = ?1",
                params![thread_id, at as i64],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn log(&self, thread_id: &str) -> Result<Vec<(LogEntry, Option<u64>)>, PersistError> {
        let mut stmt =
            self.conn.prepare("SELECT seq, at_ms, entry FROM log WHERE thread_id = ?1 ORDER BY seq")?;
        let rows = stmt.query_map(params![thread_id], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, Option<i64>>(1)?, r.get::<_, String>(2)?))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (seq, at, json) = row?;
            let entry = serde_json::from_str(&json).map_err(|source| PersistError::Corrupt {
                thread: thread_id.into(),
                seq,
                source,
            })?;
            out.push((entry, at.map(|v| v as u64)));
        }
        Ok(out)
    }

    /// Rebuild a thread by replaying its log.
    pub fn load_thread(&self, thread_id: &str) -> Result<Thread, PersistError> {
        let exists: Option<String> = self
            .conn
            .query_row("SELECT id FROM threads WHERE id = ?1", params![thread_id], |r| r.get(0))
            .optional()?;
        if exists.is_none() {
            return Err(PersistError::NotFound(thread_id.into()));
        }
        let mut thread = Thread::new(thread_id);
        for (entry, at) in self.log(thread_id)? {
            thread.apply_entry(&entry, at);
        }
        Ok(thread)
    }
}

impl Thread {
    /// Apply one persisted log entry.
    pub fn apply_entry(&mut self, entry: &LogEntry, at_ms: Option<u64>) {
        match entry {
            LogEntry::User { id, text } => self.add_user_message(id.clone(), text.clone()),
            LogEntry::Event { event } => {
                self.apply_at(event, at_ms);
            }
        }
    }
}
