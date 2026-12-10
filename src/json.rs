//! Machine-readable output for `--json` (used by editor plugins and scripts).
//!
//! Every successful command prints exactly one JSON object on one line.
//! Errors still go to stderr as text with exit code 1.

use chrono::{Local, SecondsFormat, TimeZone};
use serde::Serialize;

use crate::error::{AppError, Result};
use crate::model::{HistoryEntry, Note, Session};

/// Local time in RFC 3339, e.g. `2026-12-09T08:55:12+01:00`.
pub fn rfc3339(ms: i64) -> String {
    Local
        .timestamp_millis_opt(ms)
        .single()
        .map(|t| t.to_rfc3339_opts(SecondsFormat::Secs, false))
        .unwrap_or_default()
}

#[derive(Serialize)]
pub struct SessionJson {
    pub id: i64,
    pub name: String,
    pub archived: bool,
    pub last_active: String,
    pub current: bool,
}

impl SessionJson {
    pub fn new(s: &Session, current_id: Option<i64>) -> SessionJson {
        SessionJson {
            id: s.id,
            name: s.name.clone(),
            archived: s.is_archived(),
            last_active: rfc3339(s.last_active),
            current: Some(s.id) == current_id,
        }
    }
}

#[derive(Serialize)]
pub struct RefJson {
    pub path: String,
    pub line: i64,
    pub end_line: Option<i64>,
    pub text: Option<String>,
}

#[derive(Serialize)]
pub struct NoteJson {
    pub id: i64,
    pub position: usize,
    pub text: String,
    pub priority: &'static str,
    pub created_at: String,
    #[serde(rename = "ref")]
    pub reference: Option<RefJson>,
}

impl NoteJson {
    pub fn new(n: &Note, position: usize) -> NoteJson {
        NoteJson {
            id: n.id,
            position,
            text: n.text.clone(),
            priority: n.priority.name(),
            created_at: rfc3339(n.created_at),
            reference: n.reference.as_ref().map(|r| RefJson {
                path: r.path.clone(),
                line: r.line,
                end_line: r.end_line,
                text: r.text.clone(),
            }),
        }
    }
}

#[derive(Serialize)]
pub struct HistoryJson {
    pub timestamp: String,
    pub action: &'static str,
    pub text: String,
}

impl HistoryJson {
    pub fn new(e: &HistoryEntry) -> HistoryJson {
        HistoryJson {
            timestamp: rfc3339(e.ts),
            action: e.action.code(),
            text: e.text.clone(),
        }
    }
}

pub fn print(value: &serde_json::Value) -> Result<()> {
    let text = serde_json::to_string(value)
        .map_err(|e| AppError::user(format!("could not write JSON: {e}")))?;
    println!("{text}");
    Ok(())
}
