//! Output helpers: timestamps, truncation and optional colors.

use std::io::IsTerminal;
use std::path::Path;

use chrono::{Local, TimeZone};

use crate::model::{Action, Priority};

/// Longest note text shown in the stack view; longer notes are shortened
/// there only (Q-07).
pub const MAX_VIEW_CHARS: usize = 72;

/// Local time, `YYYY-MM-DD HH:MM` (Q-14).
pub fn timestamp(ms: i64) -> String {
    match Local.timestamp_millis_opt(ms).single() {
        Some(t) => t.format("%Y-%m-%d %H:%M").to_string(),
        None => "????-??-?? ??:??".to_string(),
    }
}

/// Shortens an absolute path for display: relative to the current directory
/// when inside it, otherwise with the home directory as `~`.
pub fn display_path(path: &str) -> String {
    let p = Path::new(path);
    if let Ok(cwd) = std::env::current_dir()
        && let Ok(rel) = p.strip_prefix(&cwd)
        && !rel.as_os_str().is_empty()
    {
        return rel.display().to_string();
    }
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"));
    if let Some(home) = home.filter(|h| !h.is_empty())
        && let Ok(rel) = p.strip_prefix(&home)
    {
        return Path::new("~").join(rel).display().to_string();
    }
    path.to_string()
}

pub fn truncate(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        text.to_string()
    } else {
        let mut s: String = text.chars().take(max_chars.saturating_sub(1)).collect();
        s.push('…');
        s
    }
}

pub fn plural(n: usize, singular: &str, plural: &str) -> String {
    format!("{n} {}", if n == 1 { singular } else { plural })
}

/// Adds ANSI colors when stdout is a terminal and `NO_COLOR` is not set (Q-13).
pub struct Painter {
    enabled: bool,
}

impl Painter {
    pub fn for_stdout() -> Painter {
        let no_color = std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty());
        Painter {
            enabled: !no_color && std::io::stdout().is_terminal(),
        }
    }

    fn paint(&self, code: &str, text: &str) -> String {
        if self.enabled {
            format!("\x1b[{code}m{text}\x1b[0m")
        } else {
            text.to_string()
        }
    }

    /// Priority name padded to a fixed width, then colored.
    pub fn priority(&self, p: Priority) -> String {
        let padded = format!("{p:<6}");
        match p {
            Priority::XHigh => self.paint("1;31", &padded),
            Priority::High => self.paint("33", &padded),
            Priority::Medium => padded,
            Priority::Low => self.paint("36", &padded),
            Priority::XLow => self.paint("2", &padded),
        }
    }

    pub fn action(&self, a: Action) -> String {
        match a {
            Action::Add => self.paint("32", a.code()),
            Action::Pop => self.paint("33", a.code()),
            Action::Revert => self.paint("35", a.code()),
            Action::Create | Action::Archive => self.paint("2", a.code()),
        }
    }

    pub fn dim(&self, text: &str) -> String {
        self.paint("2", text)
    }

    pub fn bold(&self, text: &str) -> String {
        self.paint("1", text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncates_by_characters() {
        assert_eq!(truncate("short", 10), "short");
        assert_eq!(truncate("abcdefghij", 10), "abcdefghij");
        assert_eq!(truncate("abcdefghijk", 10), "abcdefghi…");
        assert_eq!(truncate("äöüäöüäöüäöü", 5), "äöüä…");
    }

    #[test]
    fn plural_forms() {
        assert_eq!(plural(1, "note", "notes"), "1 note");
        assert_eq!(plural(0, "note", "notes"), "0 notes");
        assert_eq!(plural(3, "note", "notes"), "3 notes");
    }
}
