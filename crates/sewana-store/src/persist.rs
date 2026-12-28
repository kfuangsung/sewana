//! SQLite persistence.
//!
//! A thread is stored as its log: the user's messages and the agent's events, in order.
//! Loading replays the log through the reducer, so the stored form can never disagree
//! with what the UI showed, and reducer fixes apply to old threads too.

use std::path::Path;

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sewana_core::Event;

use crate::{
    attachment::{Attachment, UserInput},
    thread::Thread,
};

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
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        attachments: Vec<Attachment>,
    },
    Event {
        event: Event,
    },
}

impl LogEntry {
    pub fn user(id: impl Into<String>, input: impl Into<UserInput>) -> Self {
        let UserInput { text, attachments } = input.into();
        LogEntry::User { id: id.into(), text, attachments }
    }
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
    /// The first version of this chat. Edits and retries make new versions, which share it.
    pub root: String,
}

/// The versions of a chat that differ from one user message on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Variants {
    /// Which user message (0 is the first).
    pub user_message: usize,
    /// The thread to open for each version, oldest first.
    pub threads: Vec<String>,
    /// The version the asked-about thread belongs to.
    pub selected: usize,
}

/// Where a thread was split off another one.
#[derive(Debug, Clone)]
struct Origin {
    id: String,
    parent: Option<String>,
    fork_at: Option<usize>,
    updated_ms: u64,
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
        // Added in 0.3. An older app ignores these columns, and new threads it makes have none.
        for (column, kind) in [("root", "TEXT"), ("parent", "TEXT"), ("fork_at", "INTEGER")] {
            let known: bool = conn.query_row(
                "SELECT COUNT(*) FROM pragma_table_info('threads') WHERE name = ?1",
                params![column],
                |r| Ok(r.get::<_, i64>(0)? > 0),
            )?;
            if !known {
                conn.execute_batch(&format!("ALTER TABLE threads ADD COLUMN {column} {kind}"))?;
            }
        }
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

    /// Delete a chat, with all its versions.
    pub fn delete_thread(&self, id: &str) -> Result<(), PersistError> {
        self.conn.execute(
            "DELETE FROM threads WHERE COALESCE(root, id) =
                 (SELECT COALESCE(root, id) FROM threads WHERE id = ?1)",
            params![id],
        )?;
        Ok(())
    }

    /// Chats, most recently updated first; optionally only one connection's. A chat with
    /// several versions appears once, as the version updated last.
    pub fn list_threads(&self, connection: Option<&str>) -> Result<Vec<ThreadSummary>, PersistError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, title, connection, created_ms, updated_ms, root FROM (
                 SELECT id, title, connection, created_ms, updated_ms, COALESCE(root, id) AS root,
                        ROW_NUMBER() OVER (
                            PARTITION BY COALESCE(root, id) ORDER BY updated_ms DESC, rowid DESC
                        ) AS nth
                 FROM threads WHERE ?1 IS NULL OR connection = ?1
             ) WHERE nth = 1 ORDER BY updated_ms DESC, id",
        )?;
        let rows = stmt.query_map(params![connection], |r| {
            Ok(ThreadSummary {
                id: r.get(0)?,
                title: r.get(1)?,
                connection: r.get(2)?,
                created_ms: r.get::<_, i64>(3)? as u64,
                updated_ms: r.get::<_, i64>(4)? as u64,
                root: r.get(5)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Copy `from` up to its user message number `before` (0 is the first) into the new thread
    /// `id`, as another version of the same chat.
    pub fn add_variant(
        &mut self,
        from: &str,
        id: &str,
        before: usize,
        now_ms: u64,
    ) -> Result<(), PersistError> {
        // Hang the version on the thread that owns that message, so that editing a message twice
        // gives three versions side by side and not a version of a version.
        let family = self.family(from)?;
        let owner = owner_of(&family, from, before).0.to_string();
        self.copy_thread(from, id, Some(before), now_ms)?;
        self.conn.execute(
            "UPDATE threads SET parent = ?2, fork_at = ?3,
                 root = (SELECT COALESCE(root, id) FROM threads WHERE id = ?2)
             WHERE id = ?1",
            params![id, owner, before as i64],
        )?;
        Ok(())
    }

    /// Copy `from` up to its user message number `before` (`None` copies all of it) into the new
    /// thread `id`, as a chat of its own.
    pub fn copy_thread(
        &mut self,
        from: &str,
        id: &str,
        before: Option<usize>,
        now_ms: u64,
    ) -> Result<(), PersistError> {
        let mut users = 0;
        let mut end = None;
        for (at, (entry, _)) in self.log(from)?.iter().enumerate() {
            if matches!(entry, LogEntry::User { .. }) {
                if Some(users) == before {
                    end = Some(at);
                    break;
                }
                users += 1;
            }
        }
        let tx = self.conn.transaction()?;
        let made = tx.execute(
            "INSERT INTO threads (id, title, connection, created_ms, updated_ms)
             SELECT ?2, title, connection, ?3, ?3 FROM threads WHERE id = ?1",
            params![from, id, now_ms as i64],
        )?;
        if made == 0 {
            return Err(PersistError::NotFound(from.into()));
        }
        tx.execute(
            "INSERT INTO log (thread_id, seq, at_ms, entry)
             SELECT ?2, seq, at_ms, entry FROM log WHERE thread_id = ?1 ORDER BY seq LIMIT ?3",
            params![from, id, end.map_or(-1, |n| n as i64)],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// The places where `id` has other versions to switch to, by user message.
    pub fn variants(&self, id: &str) -> Result<Vec<Variants>, PersistError> {
        let family = self.family(id)?;
        let mut forks: Vec<usize> = family.iter().filter_map(|t| t.fork_at).collect();
        forks.sort_unstable();
        forks.dedup();
        let mut out = Vec::new();
        for at in forks {
            let (owner, version) = owner_of(&family, id, at);
            let mut members = vec![owner];
            members.extend(
                family
                    .iter()
                    .filter(|t| t.parent.as_deref() == Some(owner) && t.fork_at == Some(at))
                    .map(|t| t.id.as_str()),
            );
            if members.len() > 1 {
                out.push(Variants {
                    user_message: at,
                    selected: members.iter().position(|m| *m == version).unwrap_or(0),
                    threads: members.iter().map(|m| latest_from(&family, m, at).id.clone()).collect(),
                });
            }
        }
        Ok(out)
    }

    /// The first version of the chat `id` belongs to.
    pub fn root(&self, id: &str) -> Result<String, PersistError> {
        let root =
            self.conn
                .query_row("SELECT COALESCE(root, id) FROM threads WHERE id = ?1", params![id], |r| r.get(0));
        root.optional()?.ok_or_else(|| PersistError::NotFound(id.into()))
    }

    /// Every version of the chat `id` belongs to, oldest first.
    fn family(&self, id: &str) -> Result<Vec<Origin>, PersistError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, parent, fork_at, updated_ms FROM threads WHERE COALESCE(root, id) =
                 (SELECT COALESCE(root, id) FROM threads WHERE id = ?1) ORDER BY rowid",
        )?;
        let rows = stmt.query_map(params![id], |r| {
            Ok(Origin {
                id: r.get(0)?,
                parent: r.get(1)?,
                fork_at: r.get::<_, Option<i64>>(2)?.map(|n| n as usize),
                updated_ms: r.get::<_, i64>(3)? as u64,
            })
        })?;
        let family: Vec<Origin> = rows.collect::<Result<_, _>>()?;
        if family.is_empty() { Err(PersistError::NotFound(id.into())) } else { Ok(family) }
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
        Ok(Thread::from_log(thread_id, &self.log(thread_id)?))
    }
}

/// The thread that user message `at` of `id` was split from (or `id` itself when it is its own),
/// and the version of that message `id` shows: the owner's, or a split at exactly `at`.
fn owner_of<'a>(family: &'a [Origin], id: &'a str, at: usize) -> (&'a str, &'a str) {
    let (mut owner, mut version) = (id, id);
    // Bounded, so that a damaged database cannot loop forever.
    for _ in 0..family.len() {
        let Some(origin) = family.iter().find(|t| t.id == owner) else { break };
        match (&origin.parent, origin.fork_at) {
            (Some(parent), Some(fork)) if at <= fork => {
                version = if at == fork { owner } else { parent };
                owner = parent;
            }
            _ => break,
        }
    }
    (owner, version)
}

/// The version updated last among `id` and what was split from it after user message `at`.
fn latest_from<'a>(family: &'a [Origin], id: &'a str, at: usize) -> &'a Origin {
    let mut seen = vec![id];
    let mut next = 0;
    while next < seen.len() {
        let parent = seen[next];
        for t in family {
            if t.parent.as_deref() == Some(parent)
                && t.fork_at.is_some_and(|f| f > at)
                && !seen.contains(&t.id.as_str())
            {
                seen.push(&t.id);
            }
        }
        next += 1;
    }
    // `max_by_key` keeps the last of equals: the newest.
    let latest = family.iter().filter(|t| seen.contains(&t.id.as_str())).max_by_key(|t| t.updated_ms);
    latest.unwrap_or(&family[0])
}

impl Thread {
    /// Build a thread by applying its whole log.
    pub fn from_log(id: impl Into<String>, log: &[(LogEntry, Option<u64>)]) -> Self {
        let mut thread = Thread::new(id);
        for (entry, at) in log {
            thread.apply_entry(entry, *at);
        }
        thread
    }

    /// Apply one persisted log entry.
    pub fn apply_entry(&mut self, entry: &LogEntry, at_ms: Option<u64>) {
        match entry {
            LogEntry::User { id, text, attachments } => {
                let input = UserInput { text: text.clone(), attachments: attachments.clone() };
                self.add_user_message(id.clone(), input)
            }
            LogEntry::Event { event } => {
                self.apply_at(event, at_ms);
            }
        }
    }
}
