//! Persistent storage in a single SQLite database (FE-7).
//!
//! SQLite gives transactions and cross-process locking, so several terminals can
//! use notestack at the same time without corrupting data (SM-2). Every command
//! that writes runs inside one `BEGIN IMMEDIATE` transaction.

use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::{Connection, OptionalExtension, Row, Transaction, TransactionBehavior, params};

use crate::error::{AppError, Result};
use crate::model::{Action, HistoryEntry, Note, Priority, Reference, Session};

/// Schema version stored in `PRAGMA user_version`. Bump it and add a step to
/// `migrate` whenever the schema changes, so upgrades keep existing data.
const SCHEMA_VERSION: i64 = 2;

const DB_FILE: &str = "notestack.db";

pub struct Store {
    conn: Connection,
}

/// Directory that holds the database: `$NOTESTACK_HOME` if set, otherwise the
/// platform's user data directory (`~/.local/share/notestack` on Linux).
pub fn data_dir() -> Result<PathBuf> {
    if let Some(dir) = std::env::var_os("NOTESTACK_HOME").filter(|v| !v.is_empty()) {
        return Ok(PathBuf::from(dir));
    }
    directories::ProjectDirs::from("", "", "notestack")
        .map(|dirs| dirs.data_dir().to_path_buf())
        .ok_or_else(|| {
            AppError::with_hint(
                "could not determine a data directory",
                "set NOTESTACK_HOME to the directory notestack should use",
            )
        })
}

pub fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

impl Store {
    pub fn open_default() -> Result<Store> {
        Store::open(&data_dir()?)
    }

    pub fn open(dir: &Path) -> Result<Store> {
        std::fs::create_dir_all(dir)?;
        let conn = Connection::open(dir.join(DB_FILE))?;
        conn.busy_timeout(Duration::from_secs(10))?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        let mut store = Store { conn };
        store.migrate()?;
        Ok(store)
    }

    fn migrate(&mut self) -> Result<()> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let version: i64 = tx.pragma_query_value(None, "user_version", |r| r.get(0))?;
        if version > SCHEMA_VERSION {
            return Err(AppError::user(format!(
                "the data store was written by a newer notestack (schema {version}, this build knows {SCHEMA_VERSION})"
            )));
        }
        if version < 1 {
            tx.execute_batch(
                "CREATE TABLE sessions (
                     id          INTEGER PRIMARY KEY AUTOINCREMENT,
                     name        TEXT    NOT NULL,
                     name_key    TEXT    NOT NULL UNIQUE,
                     created_at  INTEGER NOT NULL,
                     last_active INTEGER NOT NULL,
                     archived_at INTEGER
                 );
                 CREATE TABLE notes (
                     id         INTEGER PRIMARY KEY AUTOINCREMENT,
                     session_id INTEGER NOT NULL REFERENCES sessions(id),
                     text       TEXT    NOT NULL,
                     priority   INTEGER NOT NULL,
                     created_at INTEGER NOT NULL,
                     popped_at  INTEGER
                 );
                 CREATE INDEX notes_stack ON notes(session_id, popped_at, priority DESC, id DESC);
                 CREATE TABLE history (
                     id         INTEGER PRIMARY KEY AUTOINCREMENT,
                     session_id INTEGER NOT NULL REFERENCES sessions(id),
                     ts         INTEGER NOT NULL,
                     action     TEXT    NOT NULL,
                     note_id    INTEGER REFERENCES notes(id),
                     text       TEXT    NOT NULL,
                     reverted   INTEGER NOT NULL DEFAULT 0
                 );
                 CREATE INDEX history_session ON history(session_id, id DESC);
                 CREATE TABLE state (
                     key   TEXT PRIMARY KEY,
                     value TEXT NOT NULL
                 );",
            )?;
        }
        if version < 2 {
            // 1.1: notes can refer to a file location.
            tx.execute_batch(
                "ALTER TABLE notes ADD COLUMN ref_path TEXT;
                 ALTER TABLE notes ADD COLUMN ref_line INTEGER;
                 ALTER TABLE notes ADD COLUMN ref_end  INTEGER;
                 ALTER TABLE notes ADD COLUMN ref_text TEXT;",
            )?;
        }
        tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
        tx.commit()?;
        Ok(())
    }

    /// Read-only access.
    pub fn conn(&self) -> &Connection {
        &self.conn
    }

    /// Runs `f` inside an immediate (write-locking) transaction and commits it.
    pub fn write<T>(&mut self, f: impl FnOnce(&Transaction) -> Result<T>) -> Result<T> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let value = f(&tx)?;
        tx.commit()?;
        Ok(value)
    }
}

// ---------------------------------------------------------------------------
// Sessions
// ---------------------------------------------------------------------------

/// Key used for case-insensitive uniqueness of session names (Q-18).
pub fn name_key(name: &str) -> String {
    name.to_lowercase()
}

const SESSION_COLS: &str = "id, name, last_active, archived_at";

fn session_from_row(row: &Row) -> rusqlite::Result<Session> {
    Ok(Session {
        id: row.get(0)?,
        name: row.get(1)?,
        last_active: row.get(2)?,
        archived_at: row.get(3)?,
    })
}

pub fn session_by_id(conn: &Connection, id: i64) -> Result<Option<Session>> {
    Ok(conn
        .query_row(
            &format!("SELECT {SESSION_COLS} FROM sessions WHERE id = ?1"),
            [id],
            session_from_row,
        )
        .optional()?)
}

pub fn session_by_name(conn: &Connection, name: &str) -> Result<Option<Session>> {
    Ok(conn
        .query_row(
            &format!("SELECT {SESSION_COLS} FROM sessions WHERE name_key = ?1"),
            [name_key(name)],
            session_from_row,
        )
        .optional()?)
}

/// Creates a session and logs CRT as its first history entry.
pub fn create_session(tx: &Transaction, name: &str, now: i64) -> Result<Session> {
    let active = activity_ts(tx, now)?;
    tx.execute(
        "INSERT INTO sessions (name, name_key, created_at, last_active) VALUES (?1, ?2, ?3, ?4)",
        params![name, name_key(name), now, active],
    )?;
    let id = tx.last_insert_rowid();
    log(tx, id, now, Action::Create, None, "session created")?;
    Ok(Session {
        id,
        name: name.to_string(),
        last_active: active,
        archived_at: None,
    })
}

/// Sessions ordered by last activity, most recent first.
pub fn list_sessions(
    conn: &Connection,
    include_archived: bool,
    limit: Option<usize>,
) -> Result<Vec<Session>> {
    let filter = if include_archived {
        ""
    } else {
        "WHERE archived_at IS NULL"
    };
    let mut stmt = conn.prepare(&format!(
        "SELECT {SESSION_COLS} FROM sessions {filter}
         ORDER BY last_active DESC, id DESC LIMIT ?1"
    ))?;
    let rows = stmt.query_map([sql_limit(limit)], session_from_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Returns (total sessions, archived sessions).
pub fn count_sessions(conn: &Connection) -> Result<(usize, usize)> {
    Ok(conn.query_row(
        "SELECT COUNT(*), COUNT(archived_at) FROM sessions",
        [],
        |r| Ok((r.get::<_, i64>(0)? as usize, r.get::<_, i64>(1)? as usize)),
    )?)
}

/// Marks activity in a session: checkout or a stack change (Q-03).
pub fn touch_session(tx: &Transaction, session_id: i64, now: i64) -> Result<()> {
    let active = activity_ts(tx, now)?;
    tx.execute(
        "UPDATE sessions SET last_active = ?2 WHERE id = ?1",
        params![session_id, active],
    )?;
    Ok(())
}

/// Activity timestamp that is later than every recorded one, so the most
/// recently active session is unambiguous even within one millisecond.
fn activity_ts(tx: &Transaction, now: i64) -> Result<i64> {
    let latest: Option<i64> =
        tx.query_row("SELECT MAX(last_active) FROM sessions", [], |r| r.get(0))?;
    Ok(latest.map_or(now, |l| now.max(l + 1)))
}

/// Archives a session and logs ARC (Q-31).
pub fn archive_session(tx: &Transaction, session_id: i64, now: i64) -> Result<()> {
    tx.execute(
        "UPDATE sessions SET archived_at = ?2 WHERE id = ?1",
        params![session_id, now],
    )?;
    log(
        tx,
        session_id,
        now,
        Action::Archive,
        None,
        "session archived",
    )?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Current session (global across terminals, Q-01)
// ---------------------------------------------------------------------------

const CURRENT_KEY: &str = "current_session";

pub fn current_session_id(conn: &Connection) -> Result<Option<i64>> {
    let value: Option<String> = conn
        .query_row(
            "SELECT value FROM state WHERE key = ?1",
            [CURRENT_KEY],
            |r| r.get(0),
        )
        .optional()?;
    Ok(value.and_then(|v| v.parse().ok()))
}

pub fn set_current_session(tx: &Transaction, session_id: Option<i64>) -> Result<()> {
    match session_id {
        Some(id) => tx.execute(
            "INSERT INTO state (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![CURRENT_KEY, id.to_string()],
        )?,
        None => tx.execute("DELETE FROM state WHERE key = ?1", [CURRENT_KEY])?,
    };
    Ok(())
}

// ---------------------------------------------------------------------------
// Notes and the stack
// ---------------------------------------------------------------------------

// Stack order (FE-2): highest priority first, newest first within a priority.
// Note ids grow monotonically, so `id DESC` means newest first and keeps the
// order stable even when two notes share a timestamp.
const STACK_ORDER: &str = "priority DESC, id DESC";

const NOTE_COLS: &str = "id, text, priority, created_at, ref_path, ref_line, ref_end, ref_text";

/// Reads a note from `NOTE_COLS`, starting at column `at`.
fn note_from_row_at(row: &Row, at: usize) -> rusqlite::Result<Note> {
    let rank: i64 = row.get(at + 2)?;
    let path: Option<String> = row.get(at + 4)?;
    let line: Option<i64> = row.get(at + 5)?;
    let reference = match (path, line) {
        (Some(path), Some(line)) => Some(Reference {
            path,
            line,
            end_line: row.get(at + 6)?,
            text: row.get(at + 7)?,
        }),
        _ => None,
    };
    Ok(Note {
        id: row.get(at)?,
        text: row.get(at + 1)?,
        priority: Priority::from_rank(rank).unwrap_or_default(),
        created_at: row.get(at + 3)?,
        reference,
    })
}

fn note_from_row(row: &Row) -> rusqlite::Result<Note> {
    note_from_row_at(row, 0)
}

/// Open notes of a session in stack order; `limit` of `None` means all.
pub fn stack(conn: &Connection, session_id: i64, limit: Option<usize>) -> Result<Vec<Note>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {NOTE_COLS} FROM notes
         WHERE session_id = ?1 AND popped_at IS NULL
         ORDER BY {STACK_ORDER} LIMIT ?2"
    ))?;
    let rows = stmt.query_map(params![session_id, sql_limit(limit)], note_from_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn count_notes(conn: &Connection, session_id: i64) -> Result<usize> {
    let n: i64 = conn.query_row(
        "SELECT COUNT(*) FROM notes WHERE session_id = ?1 AND popped_at IS NULL",
        [session_id],
        |r| r.get(0),
    )?;
    Ok(n as usize)
}

/// The open note at a 1-based stack position (1 = top).
pub fn note_at(conn: &Connection, session_id: i64, position: usize) -> Result<Option<Note>> {
    if position == 0 {
        return Ok(None);
    }
    Ok(conn
        .query_row(
            &format!(
                "SELECT {NOTE_COLS} FROM notes
                 WHERE session_id = ?1 AND popped_at IS NULL
                 ORDER BY {STACK_ORDER} LIMIT 1 OFFSET ?2"
            ),
            params![session_id, (position - 1) as i64],
            note_from_row,
        )
        .optional()?)
}

/// An open note of a session by its ID.
pub fn open_note_by_id(conn: &Connection, session_id: i64, note_id: i64) -> Result<Option<Note>> {
    Ok(conn
        .query_row(
            &format!(
                "SELECT {NOTE_COLS} FROM notes
                 WHERE session_id = ?1 AND id = ?2 AND popped_at IS NULL"
            ),
            params![session_id, note_id],
            note_from_row,
        )
        .optional()?)
}

/// 1-based position of an open note in its session's stack.
pub fn position_of(conn: &Connection, session_id: i64, note: &Note) -> Result<usize> {
    let above: i64 = conn.query_row(
        "SELECT COUNT(*) FROM notes
         WHERE session_id = ?1 AND popped_at IS NULL
           AND (priority > ?2 OR (priority = ?2 AND id > ?3))",
        params![session_id, note.priority.rank(), note.id],
        |r| r.get(0),
    )?;
    Ok(above as usize + 1)
}

/// Adds a note and logs ADD.
pub fn add_note(
    tx: &Transaction,
    session_id: i64,
    text: &str,
    priority: Priority,
    reference: Option<&Reference>,
    now: i64,
) -> Result<Note> {
    tx.execute(
        "INSERT INTO notes (session_id, text, priority, created_at, ref_path, ref_line, ref_end, ref_text)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            session_id,
            text,
            priority.rank(),
            now,
            reference.map(|r| r.path.as_str()),
            reference.map(|r| r.line),
            reference.and_then(|r| r.end_line),
            reference.and_then(|r| r.text.as_deref()),
        ],
    )?;
    let id = tx.last_insert_rowid();
    log(tx, session_id, now, Action::Add, Some(id), text)?;
    touch_session(tx, session_id, now)?;
    Ok(Note {
        id,
        text: text.to_string(),
        priority,
        created_at: now,
        reference: reference.cloned(),
    })
}

/// Removes a note from the stack and logs POP. The note row is kept, so a
/// revert can put it back in its original place.
pub fn pop_note(tx: &Transaction, session_id: i64, note: &Note, now: i64) -> Result<()> {
    tx.execute(
        "UPDATE notes SET popped_at = ?2 WHERE id = ?1",
        params![note.id, now],
    )?;
    log(tx, session_id, now, Action::Pop, Some(note.id), &note.text)?;
    touch_session(tx, session_id, now)?;
    Ok(())
}

/// The most recent pop in a session that has not been reverted yet (Q-08).
pub fn last_unreverted_pop(conn: &Connection, session_id: i64) -> Result<Option<(i64, Note)>> {
    Ok(conn
        .query_row(
            &format!(
                "SELECT h.id, {} FROM history h JOIN notes n ON n.id = h.note_id
                 WHERE h.session_id = ?1 AND h.action = 'POP' AND h.reverted = 0
                   AND n.popped_at IS NOT NULL
                 ORDER BY h.id DESC LIMIT 1",
                NOTE_COLS
                    .split(", ")
                    .map(|c| format!("n.{c}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            [session_id],
            |r| Ok((r.get(0)?, note_from_row_at(r, 1)?)),
        )
        .optional()?)
}

/// Puts a popped note back on the stack and logs RVT.
pub fn revert_pop(
    tx: &Transaction,
    session_id: i64,
    pop_entry_id: i64,
    note: &Note,
    now: i64,
) -> Result<()> {
    tx.execute(
        "UPDATE history SET reverted = 1 WHERE id = ?1",
        [pop_entry_id],
    )?;
    tx.execute("UPDATE notes SET popped_at = NULL WHERE id = ?1", [note.id])?;
    log(
        tx,
        session_id,
        now,
        Action::Revert,
        Some(note.id),
        &note.text,
    )?;
    touch_session(tx, session_id, now)?;
    Ok(())
}

// ---------------------------------------------------------------------------
// History
// ---------------------------------------------------------------------------

fn log(
    tx: &Transaction,
    session_id: i64,
    ts: i64,
    action: Action,
    note_id: Option<i64>,
    text: &str,
) -> Result<()> {
    tx.execute(
        "INSERT INTO history (session_id, ts, action, note_id, text) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![session_id, ts, action.code(), note_id, text],
    )?;
    Ok(())
}

/// History entries of a session, newest first (Q-16).
pub fn history(
    conn: &Connection,
    session_id: i64,
    limit: Option<usize>,
) -> Result<Vec<HistoryEntry>> {
    let mut stmt = conn.prepare(
        "SELECT ts, action, text FROM history WHERE session_id = ?1
         ORDER BY id DESC LIMIT ?2",
    )?;
    let rows = stmt.query_map(params![session_id, sql_limit(limit)], |r| {
        let code: String = r.get(1)?;
        Ok((r.get::<_, i64>(0)?, code, r.get::<_, String>(2)?))
    })?;
    let mut entries = Vec::new();
    for row in rows {
        let (ts, code, text) = row?;
        if let Some(action) = Action::from_code(&code) {
            entries.push(HistoryEntry { ts, action, text });
        }
    }
    Ok(entries)
}

pub fn count_history(conn: &Connection, session_id: i64) -> Result<usize> {
    let n: i64 = conn.query_row(
        "SELECT COUNT(*) FROM history WHERE session_id = ?1",
        [session_id],
        |r| r.get(0),
    )?;
    Ok(n as usize)
}

/// SQLite treats a negative LIMIT as "no limit".
fn sql_limit(limit: Option<usize>) -> i64 {
    limit.map_or(-1, |n| n as i64)
}
