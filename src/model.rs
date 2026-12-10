//! Domain types: priorities, notes, sessions and history entries.

use std::fmt;
use std::str::FromStr;

/// Note priority. Higher priorities float to the top of the stack (FE-2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum Priority {
    XLow = 1,
    Low = 2,
    #[default]
    Medium = 3,
    High = 4,
    XHigh = 5,
}

impl Priority {
    pub const ALL: [Priority; 5] = [
        Priority::XLow,
        Priority::Low,
        Priority::Medium,
        Priority::High,
        Priority::XHigh,
    ];

    /// Value stored in the database; larger means higher priority.
    pub fn rank(self) -> i64 {
        self as i64
    }

    pub fn from_rank(rank: i64) -> Option<Priority> {
        Priority::ALL.into_iter().find(|p| p.rank() == rank)
    }

    /// Display name as used in the requirements: XLow, Low, Medium, High, XHigh.
    pub fn name(self) -> &'static str {
        match self {
            Priority::XLow => "XLow",
            Priority::Low => "Low",
            Priority::Medium => "Medium",
            Priority::High => "High",
            Priority::XHigh => "XHigh",
        }
    }
}

impl fmt::Display for Priority {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // `pad` so that width specifiers like `{:<6}` work.
        f.pad(self.name())
    }
}

impl FromStr for Priority {
    type Err = String;

    /// Case-insensitive names plus short forms xl, l, m, h, xh (Q-05).
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "xlow" | "xl" => Ok(Priority::XLow),
            "low" | "l" => Ok(Priority::Low),
            "medium" | "m" => Ok(Priority::Medium),
            "high" | "h" => Ok(Priority::High),
            "xhigh" | "xh" => Ok(Priority::XHigh),
            other => Err(format!(
                "unknown priority '{other}' (use XLow, Low, Medium, High, XHigh or xl, l, m, h, xh)"
            )),
        }
    }
}

/// Kind of a history entry (FE-8).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Session created; always the first entry of a session.
    Create,
    Add,
    Pop,
    Revert,
    Archive,
}

impl Action {
    pub fn code(self) -> &'static str {
        match self {
            Action::Create => "CRT",
            Action::Add => "ADD",
            Action::Pop => "POP",
            Action::Revert => "RVT",
            Action::Archive => "ARC",
        }
    }

    pub fn from_code(code: &str) -> Option<Action> {
        match code {
            "CRT" => Some(Action::Create),
            "ADD" => Some(Action::Add),
            "POP" => Some(Action::Pop),
            "RVT" => Some(Action::Revert),
            "ARC" => Some(Action::Archive),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Session {
    pub id: i64,
    pub name: String,
    pub last_active: i64,
    pub archived_at: Option<i64>,
}

impl Session {
    pub fn is_archived(&self) -> bool {
        self.archived_at.is_some()
    }

    /// Human-readable label used in messages: `'work' (#3)`.
    pub fn label(&self) -> String {
        format!("'{}' (#{})", self.name, self.id)
    }
}

/// Location a note refers to: a file and a line or line range, plus the text
/// of the first referenced line so tools can find it again after edits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reference {
    /// Absolute path.
    pub path: String,
    pub line: i64,
    pub end_line: Option<i64>,
    pub text: Option<String>,
}

impl Reference {
    /// `path:line` or `path:line-end`.
    pub fn location(&self, path: &str) -> String {
        match self.end_line {
            Some(end) if end != self.line => format!("{path}:{}-{end}", self.line),
            _ => format!("{path}:{}", self.line),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Note {
    pub id: i64,
    pub text: String,
    pub priority: Priority,
    pub created_at: i64,
    pub reference: Option<Reference>,
}

#[derive(Debug, Clone)]
pub struct HistoryEntry {
    pub ts: i64,
    pub action: Action,
    pub text: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_names_and_short_forms_case_insensitively() {
        assert_eq!("XHigh".parse::<Priority>(), Ok(Priority::XHigh));
        assert_eq!("xhigh".parse::<Priority>(), Ok(Priority::XHigh));
        assert_eq!("XH".parse::<Priority>(), Ok(Priority::XHigh));
        assert_eq!("h".parse::<Priority>(), Ok(Priority::High));
        assert_eq!("Medium".parse::<Priority>(), Ok(Priority::Medium));
        assert_eq!("m".parse::<Priority>(), Ok(Priority::Medium));
        assert_eq!("LOW".parse::<Priority>(), Ok(Priority::Low));
        assert_eq!("xl".parse::<Priority>(), Ok(Priority::XLow));
        assert!("urgent".parse::<Priority>().is_err());
    }

    #[test]
    fn rank_round_trips_and_orders() {
        for p in Priority::ALL {
            assert_eq!(Priority::from_rank(p.rank()), Some(p));
        }
        assert!(Priority::XHigh > Priority::High);
        assert!(Priority::Low > Priority::XLow);
        assert_eq!(Priority::default(), Priority::Medium);
    }

    #[test]
    fn action_codes_round_trip() {
        for a in [
            Action::Create,
            Action::Add,
            Action::Pop,
            Action::Revert,
            Action::Archive,
        ] {
            assert_eq!(Action::from_code(a.code()), Some(a));
        }
    }
}
