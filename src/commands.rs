//! Command implementations (FE-1 to FE-8).

use std::io::{BufRead, BufReader, IsTerminal, Read, Write};
use std::path::Path;

use rusqlite::Connection;
use serde_json::json;

use crate::cli::{Cli, Command, Listing, SessionArgs, SessionCommand};
use crate::error::{AppError, Result};
use crate::json::{self, HistoryJson, NoteJson, SessionJson};
use crate::model::{Priority, Reference, Session};
use crate::output::{MAX_VIEW_CHARS, Painter, display_path, plural, timestamp, truncate};
use crate::store::{self, Store, now_ms};

const DEFAULT_STACK_LIMIT: usize = 10;
const DEFAULT_SESSION_LIMIT: usize = 10;
const DEFAULT_HISTORY_LIMIT: usize = 20;
const RECENT_IN_HINT: usize = 3;

/// Words that are subcommands of `session` and therefore cannot be session
/// names (Q-30).
const RESERVED_NAMES: [&str; 2] = ["close", "archive"];

/// Environment variable that pins one terminal to a session (Q-01).
pub const PIN_VAR: &str = "NOTESTACK_SESSION";

const HINT_NO_SESSION: &str = "create one with `notestack session -c <name>` or check one out with `notestack session <name>`";

pub fn run(cli: Cli) -> Result<()> {
    let json = cli.json;
    match cli.command {
        Some(Command::Pop {
            position,
            id,
            revert,
            verbose,
        }) => {
            let mut store = Store::open_default()?;
            if revert {
                revert_pop(&mut store, json)
            } else {
                let target = match id {
                    Some(id) => PopTarget::Id(id),
                    None => PopTarget::Position(position.map_or(1, |p| p as usize)),
                };
                pop(&mut store, target, verbose, json)
            }
        }
        Some(Command::Session(args)) => session(args, json),
        Some(Command::History { listing, session }) => {
            let store = Store::open_default()?;
            history(&store, listing, session, json)
        }
        None => match cli.create {
            Some(mut words) => {
                words.extend(cli.create_tail);
                // Read the note and the referenced line before taking the
                // write lock.
                let text = note_text(&words)?;
                let reference = cli
                    .reference
                    .as_deref()
                    .map(|spec| parse_reference(spec, cli.ref_text.as_deref()))
                    .transpose()?;
                let mut store = Store::open_default()?;
                add(
                    &mut store,
                    &text,
                    cli.priority.unwrap_or_default(),
                    reference.as_ref(),
                    json,
                )
            }
            None => {
                let store = Store::open_default()?;
                show(&store, cli.listing, cli.session, json)
            }
        },
    }
}

// ---------------------------------------------------------------------------
// Resolving sessions
// ---------------------------------------------------------------------------

/// The session commands act on by default, and whether `NOTESTACK_SESSION`
/// selected it instead of the global checkout.
struct Current {
    session: Session,
    pinned: bool,
}

fn pin_value() -> Option<String> {
    std::env::var(PIN_VAR).ok().filter(|v| !v.trim().is_empty())
}

/// Looks a session up by name first, then by ID if the text is a number.
fn find_session(conn: &Connection, name_or_id: &str) -> Result<Option<Session>> {
    if let Some(s) = store::session_by_name(conn, name_or_id.trim())? {
        return Ok(Some(s));
    }
    match name_or_id.trim().parse::<i64>() {
        Ok(id) => store::session_by_id(conn, id),
        Err(_) => Ok(None),
    }
}

fn current(conn: &Connection) -> Result<Option<Current>> {
    if let Some(value) = pin_value() {
        let session = find_session(conn, &value)?.ok_or_else(|| {
            AppError::with_hint(
                format!("{PIN_VAR} is set to '{value}', but no such session exists"),
                format!("unset {PIN_VAR} or set it to an existing session name or ID"),
            )
        })?;
        return Ok(Some(Current {
            session,
            pinned: true,
        }));
    }
    match store::current_session_id(conn)? {
        Some(id) => Ok(store::session_by_id(conn, id)?.map(|session| Current {
            session,
            pinned: false,
        })),
        None => Ok(None),
    }
}

/// ID of the session commands act on by default; `None` if there is none or
/// the pin is broken (listing must still work then).
fn current_id(conn: &Connection) -> Option<i64> {
    current(conn).ok().flatten().map(|c| c.session.id)
}

fn require_current(conn: &Connection) -> Result<Current> {
    current(conn)?.ok_or_else(|| AppError::with_hint("no session checked out", HINT_NO_SESSION))
}

/// Archived sessions are read-only (Q-28).
fn require_writable(session: &Session) -> Result<()> {
    if session.is_archived() {
        Err(AppError::with_hint(
            format!("session {} is archived and read-only", session.label()),
            "create a new session with `notestack session -c <name>`",
        ))
    } else {
        Ok(())
    }
}

fn session_by_id_or_err(conn: &Connection, id: i64) -> Result<Session> {
    store::session_by_id(conn, id)?.ok_or_else(|| {
        AppError::with_hint(
            format!("no session with ID {id}"),
            "list all sessions with `notestack session -a -H`",
        )
    })
}

fn session_by_name_or_err(conn: &Connection, name: &str) -> Result<Session> {
    store::session_by_name(conn, name)?.ok_or_else(|| {
        AppError::with_hint(
            format!("no session named '{name}'"),
            format!(
                "create it with `notestack session -c {}`",
                shell_quote(name)
            ),
        )
    })
}

/// Quotes a name for copy-pasting into a shell command when needed.
fn shell_quote(name: &str) -> String {
    let plain = name
        .chars()
        .all(|c| c.is_alphanumeric() || "-_.,:+@/".contains(c));
    if plain {
        name.to_string()
    } else {
        format!("'{}'", name.replace('\'', "'\\''"))
    }
}

/// Tells the user that the checkout they changed does not apply to this
/// terminal because it is pinned.
fn warn_if_pinned() {
    if let Some(value) = pin_value() {
        eprintln!("note: {PIN_VAR} is set, so this terminal stays on session '{value}'");
    }
}

// ---------------------------------------------------------------------------
// FE-1: add
// ---------------------------------------------------------------------------

/// Builds the note text from the words after `-c`, or from stdin when there
/// are none (Q-04, Q-07).
fn note_text(words: &[String]) -> Result<String> {
    let raw = if words.is_empty() {
        let mut input = String::new();
        if std::io::stdin().is_terminal() {
            eprint!("Note: ");
            std::io::stderr().flush()?;
            std::io::stdin().read_line(&mut input)?;
        } else {
            std::io::stdin().read_to_string(&mut input)?;
        }
        input
    } else {
        words.join(" ")
    };
    normalize_note(&raw)
}

/// Single line; one pair of enclosing double quotes is removed and `\"`
/// becomes a literal quote. Usually the shell has done both already.
pub fn normalize_note(raw: &str) -> Result<String> {
    let single_line = raw.trim().replace("\r\n", " ").replace(['\r', '\n'], " ");
    let mut text = single_line.as_str();
    if text.len() >= 2 && text.starts_with('"') && text.ends_with('"') && !text.ends_with("\\\"") {
        text = &text[1..text.len() - 1];
    }
    let text = text.replace("\\\"", "\"").trim().to_string();
    if text.is_empty() {
        return Err(AppError::user("the note is empty"));
    }
    Ok(text)
}

/// Parses `PATH:LINE` or `PATH:LINE-END`. The path is made absolute; the
/// text of the first line is taken from `text` or read from the file.
pub fn parse_reference(spec: &str, text: Option<&str>) -> Result<Reference> {
    let invalid = || {
        AppError::with_hint(
            format!("invalid reference '{spec}'"),
            "use PATH:LINE or PATH:LINE-END, for example src/main.rs:42",
        )
    };
    let (path, lines) = spec.rsplit_once(':').ok_or_else(invalid)?;
    if path.trim().is_empty() {
        return Err(invalid());
    }
    let (start, end) = match lines.split_once('-') {
        Some((start, end)) => (start, Some(end)),
        None => (lines, None),
    };
    let line: i64 = start
        .trim()
        .parse()
        .ok()
        .filter(|n| *n >= 1)
        .ok_or_else(invalid)?;
    let end_line = match end {
        Some(end) => Some(
            end.trim()
                .parse::<i64>()
                .ok()
                .filter(|n| *n >= line)
                .ok_or_else(invalid)?,
        ),
        None => None,
    };
    let absolute = std::path::absolute(path)?;
    let text = match text {
        Some(t) => Some(t.trim().replace(['\r', '\n'], " ")),
        None => read_line(&absolute, line),
    }
    .filter(|t| !t.is_empty());
    Ok(Reference {
        path: absolute.to_string_lossy().into_owned(),
        line,
        end_line: end_line.filter(|e| *e != line),
        text,
    })
}

/// The trimmed text of a 1-based line, if the file can be read.
fn read_line(path: &Path, line: i64) -> Option<String> {
    let file = std::fs::File::open(path).ok()?;
    BufReader::new(file)
        .lines()
        .nth((line - 1) as usize)?
        .ok()
        .map(|l| l.trim().to_string())
}

fn add(
    store: &mut Store,
    text: &str,
    priority: Priority,
    reference: Option<&Reference>,
    json: bool,
) -> Result<()> {
    let (session, note, position, current_id) = store.write(|tx| {
        let current = require_current(tx)?;
        require_writable(&current.session)?;
        let note = store::add_note(tx, current.session.id, text, priority, reference, now_ms())?;
        let position = store::position_of(tx, current.session.id, &note)?;
        let session = store::session_by_id(tx, current.session.id)?.unwrap_or(current.session);
        Ok((session, note, position, current_id(tx)))
    })?;
    if json {
        return json::print(&json!({
            "session": SessionJson::new(&session, current_id),
            "note": NoteJson::new(&note, position),
        }));
    }
    let mut line = format!(
        "Added to {} at position {position} [{}]: {text}",
        session.label(),
        priority.name()
    );
    if let Some(r) = &note.reference {
        line.push_str(&format!(" ({})", r.location(&display_path(&r.path))));
    }
    println!("{line}");
    Ok(())
}

// ---------------------------------------------------------------------------
// FE-3: show the stack
// ---------------------------------------------------------------------------

fn show(store: &Store, listing: Listing, session_id: Option<i64>, json: bool) -> Result<()> {
    let conn = store.conn();
    let (session, pinned) = match session_id {
        Some(id) => (session_by_id_or_err(conn, id)?, false),
        None => match current(conn)? {
            Some(c) => (c.session, c.pinned),
            None => return no_session(conn, json),
        },
    };

    let total = store::count_notes(conn, session.id)?;
    let notes = store::stack(conn, session.id, listing.limit(DEFAULT_STACK_LIMIT))?;

    if json {
        let notes: Vec<NoteJson> = notes
            .iter()
            .enumerate()
            .map(|(i, n)| NoteJson::new(n, i + 1))
            .collect();
        return json::print(&json!({
            "session": SessionJson::new(&session, current_id(conn)),
            "pinned": pinned,
            "total": total,
            "notes": notes,
        }));
    }

    let paint = Painter::for_stdout();
    let mut header = format!(
        "{} in session {}",
        plural(total, "note", "notes"),
        session.label()
    );
    if session.is_archived() {
        header.push_str(" [archived, read-only]");
    }
    if pinned {
        header.push_str(&format!(" (pinned by {PIN_VAR})"));
    }
    println!("{}", paint.bold(&header));

    let width = total.to_string().len().max(2);
    for (i, note) in notes.iter().enumerate() {
        let mut line = format!(
            "{:>width$}  {}  {}  {}",
            i + 1,
            paint.priority(note.priority),
            paint.dim(&timestamp(note.created_at)),
            truncate(&note.text, MAX_VIEW_CHARS),
        );
        if let Some(r) = &note.reference {
            line.push_str(&paint.dim(&format!("  → {}", r.location(&display_path(&r.path)))));
        }
        println!("{line}");
    }
    Ok(())
}

/// Plain `notestack` when no session is checked out (Q-34). In JSON mode this
/// is not an error: the plugin shows its own hint.
fn no_session(conn: &Connection, json: bool) -> Result<()> {
    let recent = store::list_sessions(conn, false, Some(RECENT_IN_HINT))?;
    if json {
        let recent: Vec<SessionJson> = recent.iter().map(|s| SessionJson::new(s, None)).collect();
        return json::print(&json!({
            "session": null,
            "pinned": false,
            "total": 0,
            "notes": [],
            "recent": recent,
        }));
    }
    eprintln!("No session checked out.");
    eprintln!("  Create one:     notestack session -c <name>");
    eprintln!("  Check one out:  notestack session <name>");
    if !recent.is_empty() {
        eprintln!("Recently active sessions:");
        for s in &recent {
            eprintln!("  #{:<3} {}  {}", s.id, timestamp(s.last_active), s.name);
        }
    }
    Err(AppError::Reported)
}

// ---------------------------------------------------------------------------
// FE-4 / FE-5: pop and revert
// ---------------------------------------------------------------------------

enum PopTarget {
    Position(usize),
    Id(i64),
}

fn pop(store: &mut Store, target: PopTarget, verbose: bool, json: bool) -> Result<()> {
    let (session, note, position, current_id) = store.write(|tx| {
        let session = require_current(tx)?.session;
        require_writable(&session)?;
        let total = store::count_notes(tx, session.id)?;
        if total == 0 {
            return Err(AppError::user(format!(
                "the stack of session {} is empty",
                session.label()
            )));
        }
        let (note, position) = match target {
            PopTarget::Position(position) => {
                let note = store::note_at(tx, session.id, position)?.ok_or_else(|| {
                    AppError::user(format!(
                        "position {position} is out of range; the stack of session {} has {}",
                        session.label(),
                        plural(total, "note", "notes")
                    ))
                })?;
                (note, position)
            }
            PopTarget::Id(id) => {
                let note = store::open_note_by_id(tx, session.id, id)?.ok_or_else(|| {
                    AppError::user(format!(
                        "note {id} is not on the stack of session {}",
                        session.label()
                    ))
                })?;
                let position = store::position_of(tx, session.id, &note)?;
                (note, position)
            }
        };
        store::pop_note(tx, session.id, &note, now_ms())?;
        let session = store::session_by_id(tx, session.id)?.unwrap_or(session);
        Ok((session, note, position, current_id(tx)))
    })?;

    if json {
        return json::print(&json!({
            "session": SessionJson::new(&session, current_id),
            "note": NoteJson::new(&note, position),
        }));
    }
    // The note goes to stdout on its own so it can be piped (Q-10); the
    // session goes to stderr so the user sees where it came from.
    if verbose {
        let mut line = format!(
            "[{}] {}  {}",
            note.priority.name(),
            timestamp(note.created_at),
            note.text
        );
        if let Some(r) = &note.reference {
            line.push_str(&format!("  ({})", r.location(&display_path(&r.path))));
        }
        println!("{line}");
    } else {
        println!("{}", note.text);
    }
    eprintln!("Popped from {}", session.label());
    Ok(())
}

fn revert_pop(store: &mut Store, json: bool) -> Result<()> {
    let (session, note, position, current_id) = store.write(|tx| {
        let session = require_current(tx)?.session;
        require_writable(&session)?;
        let (entry_id, note) = store::last_unreverted_pop(tx, session.id)?.ok_or_else(|| {
            AppError::user(format!("nothing to revert in session {}", session.label()))
        })?;
        store::revert_pop(tx, session.id, entry_id, &note, now_ms())?;
        let position = store::position_of(tx, session.id, &note)?;
        let session = store::session_by_id(tx, session.id)?.unwrap_or(session);
        Ok((session, note, position, current_id(tx)))
    })?;
    if json {
        return json::print(&json!({
            "session": SessionJson::new(&session, current_id),
            "note": NoteJson::new(&note, position),
        }));
    }
    println!(
        "Reverted pop in {}; back at position {position} [{}]: {}",
        session.label(),
        note.priority.name(),
        note.text
    );
    Ok(())
}

// ---------------------------------------------------------------------------
// FE-6: sessions
// ---------------------------------------------------------------------------

fn session(args: SessionArgs, json: bool) -> Result<()> {
    let mut store = Store::open_default()?;
    match args.action {
        Some(SessionCommand::Close) => return close_session(&mut store, json),
        Some(SessionCommand::Archive { name, id }) => {
            let name = name.map(|words| words.join(" "));
            return archive_session(&mut store, name.as_deref(), id, json);
        }
        None => {}
    }
    if let Some(words) = args.create {
        return create_session(&mut store, &words.join(" "), json);
    }
    if let Some(id) = args.id {
        return checkout(&mut store, |conn| session_by_id_or_err(conn, id), json);
    }
    if let Some(words) = args.name {
        let name = words.join(" ");
        return checkout(
            &mut store,
            |conn| session_by_name_or_err(conn, name.trim()),
            json,
        );
    }
    list_sessions(&store, args.listing, args.hidden, json)
}

fn validate_name(name: &str) -> Result<&str> {
    let name = name.trim();
    if name.is_empty() {
        return Err(AppError::user("the session name is empty"));
    }
    if RESERVED_NAMES.contains(&store::name_key(name).as_str()) {
        return Err(AppError::with_hint(
            format!("'{name}' is reserved and cannot be a session name"),
            format!("reserved names: {}", RESERVED_NAMES.join(", ")),
        ));
    }
    Ok(name)
}

/// Prints the result of a session action in JSON mode.
fn print_session_action(
    action: &str,
    session: &Session,
    current_id: Option<i64>,
    closed: bool,
) -> Result<()> {
    json::print(&json!({
        "action": action,
        "closed": closed,
        "session": SessionJson::new(session, current_id),
    }))
}

fn create_session(store: &mut Store, name: &str, json: bool) -> Result<()> {
    let name = validate_name(name)?;
    let (session, current_id) = store.write(|tx| {
        if let Some(existing) = store::session_by_name(tx, name)? {
            return Err(AppError::with_hint(
                format!("session {} already exists", existing.label()),
                format!(
                    "check it out with `notestack session {}`",
                    shell_quote(&existing.name)
                ),
            ));
        }
        let session = store::create_session(tx, name, now_ms())?;
        store::set_current_session(tx, Some(session.id))?;
        Ok((session, current_id(tx)))
    })?;
    if json {
        return print_session_action("created", &session, current_id, false);
    }
    println!("Created session {} and checked it out", session.label());
    warn_if_pinned();
    Ok(())
}

fn checkout(
    store: &mut Store,
    find: impl FnOnce(&Connection) -> Result<Session>,
    json: bool,
) -> Result<()> {
    let (session, current_id) = store.write(|tx| {
        let session = find(tx)?;
        store::set_current_session(tx, Some(session.id))?;
        store::touch_session(tx, session.id, now_ms())?;
        let session = store::session_by_id(tx, session.id)?.unwrap_or(session);
        Ok((session, current_id(tx)))
    })?;
    if json {
        return print_session_action("checked_out", &session, current_id, false);
    }
    if session.is_archived() {
        println!(
            "Checked out session {} (archived, read-only)",
            session.label()
        );
    } else {
        println!("Checked out session {}", session.label());
    }
    warn_if_pinned();
    Ok(())
}

fn close_session(store: &mut Store, json: bool) -> Result<()> {
    let (session, current_id) = store.write(|tx| {
        let id = store::current_session_id(tx)?
            .ok_or_else(|| AppError::user("no session checked out, nothing to close"))?;
        let session = session_by_id_or_err(tx, id)?;
        store::set_current_session(tx, None)?;
        Ok((session, current_id(tx)))
    })?;
    if json {
        return print_session_action("closed", &session, current_id, true);
    }
    println!(
        "Closed session {}; no session is checked out",
        session.label()
    );
    warn_if_pinned();
    Ok(())
}

fn archive_session(
    store: &mut Store,
    name: Option<&str>,
    id: Option<i64>,
    json: bool,
) -> Result<()> {
    let (session, closed, current_id) = store.write(|tx| {
        let session = match (name, id) {
            (Some(name), _) => session_by_name_or_err(tx, name.trim())?,
            (None, Some(id)) => session_by_id_or_err(tx, id)?,
            (None, None) => require_current(tx)?.session,
        };
        if session.is_archived() {
            return Err(AppError::user(format!(
                "session {} is already archived",
                session.label()
            )));
        }
        store::archive_session(tx, session.id, now_ms())?;
        // Archiving the checked-out session also closes it (Q-27).
        let closed = store::current_session_id(tx)? == Some(session.id);
        if closed {
            store::set_current_session(tx, None)?;
        }
        let session = store::session_by_id(tx, session.id)?.unwrap_or(session);
        Ok((session, closed, current_id(tx)))
    })?;
    if json {
        return print_session_action("archived", &session, current_id, closed);
    }
    if closed {
        println!(
            "Archived and closed session {}; no session is checked out",
            session.label()
        );
    } else {
        println!("Archived session {}", session.label());
    }
    Ok(())
}

fn list_sessions(
    store: &Store,
    listing: Listing,
    include_archived: bool,
    json: bool,
) -> Result<()> {
    let conn = store.conn();
    let (total, archived) = store::count_sessions(conn)?;
    let sessions =
        store::list_sessions(conn, include_archived, listing.limit(DEFAULT_SESSION_LIMIT))?;
    // A broken pin must not prevent listing sessions.
    let current_id = current_id(conn);

    if json {
        let sessions: Vec<SessionJson> = sessions
            .iter()
            .map(|s| SessionJson::new(s, current_id))
            .collect();
        return json::print(&json!({
            "total": total,
            "archived": archived,
            "pinned": pin_value().is_some(),
            "sessions": sessions,
        }));
    }

    let paint = Painter::for_stdout();
    println!(
        "{}",
        paint.bold(&format!(
            "{} ({archived} archived)",
            plural(total, "session", "sessions")
        ))
    );
    let id_width = sessions
        .iter()
        .map(|s| s.id.to_string().len())
        .max()
        .unwrap_or(1);
    let name_width = sessions
        .iter()
        .map(|s| s.name.chars().count())
        .max()
        .unwrap_or(0)
        .min(32);
    for s in &sessions {
        let marker = if Some(s.id) == current_id { "*" } else { " " };
        let id = format!("#{:<id_width$}", s.id);
        let mut line = format!(
            "{marker} {id}  {:<name_width$}  {}",
            truncate(&s.name, 32),
            paint.dim(&timestamp(s.last_active)),
        );
        if s.is_archived() {
            line.push_str("  [archived]");
        }
        println!("{line}");
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// FE-8: history
// ---------------------------------------------------------------------------

fn history(store: &Store, listing: Listing, session_id: Option<i64>, json: bool) -> Result<()> {
    let conn = store.conn();
    let session = match session_id {
        Some(id) => session_by_id_or_err(conn, id)?,
        None => require_current(conn)?.session,
    };
    let total = store::count_history(conn, session.id)?;
    let entries = store::history(conn, session.id, listing.limit(DEFAULT_HISTORY_LIMIT))?;

    if json {
        let entries: Vec<HistoryJson> = entries.iter().map(HistoryJson::new).collect();
        return json::print(&json!({
            "session": SessionJson::new(&session, current_id(conn)),
            "total": total,
            "entries": entries,
        }));
    }

    let paint = Painter::for_stdout();
    println!(
        "{}",
        paint.bold(&format!(
            "{} in session {}",
            plural(total, "history entry", "history entries"),
            session.label()
        ))
    );
    for e in &entries {
        println!(
            "{}  {}  {}",
            paint.dim(&timestamp(e.ts)),
            paint.action(e.action),
            e.text
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{normalize_note, parse_reference};

    #[test]
    fn plain_text_is_kept() {
        assert_eq!(normalize_note("buy milk").unwrap(), "buy milk");
    }

    #[test]
    fn enclosing_quotes_are_removed() {
        assert_eq!(normalize_note("\"buy milk\"").unwrap(), "buy milk");
    }

    #[test]
    fn escaped_quotes_become_literal() {
        assert_eq!(
            normalize_note("\"fix \\\"login\\\" bug\"").unwrap(),
            "fix \"login\" bug"
        );
        assert_eq!(normalize_note("say \\\"hi\\\"").unwrap(), "say \"hi\"");
    }

    #[test]
    fn quotes_already_handled_by_the_shell_stay() {
        assert_eq!(
            normalize_note("fix \"login\" bug").unwrap(),
            "fix \"login\" bug"
        );
    }

    #[test]
    fn note_becomes_single_line() {
        assert_eq!(
            normalize_note("line one\nline two\n").unwrap(),
            "line one line two"
        );
    }

    #[test]
    fn empty_notes_are_rejected() {
        assert!(normalize_note("").is_err());
        assert!(normalize_note("   \n").is_err());
        assert!(normalize_note("\"\"").is_err());
    }

    #[test]
    fn references_parse_lines_and_ranges() {
        let r = parse_reference("/tmp/x.rs:42", Some("  let a = 1;  ")).unwrap();
        assert_eq!(
            (r.path.as_str(), r.line, r.end_line),
            ("/tmp/x.rs", 42, None)
        );
        assert_eq!(r.text.as_deref(), Some("let a = 1;"));

        let r = parse_reference("/tmp/x.rs:3-7", None).unwrap();
        assert_eq!((r.line, r.end_line), (3, Some(7)));
        let r = parse_reference("/tmp/x.rs:5-5", None).unwrap();
        assert_eq!(r.end_line, None);
    }

    #[test]
    fn relative_reference_paths_become_absolute() {
        let r = parse_reference("src/main.rs:1", None).unwrap();
        assert!(std::path::Path::new(&r.path).is_absolute());
        assert!(r.path.ends_with("src/main.rs"));
        // Read from the file when no text is given.
        assert_eq!(
            r.text.as_deref(),
            Some("//! notestack: a command-line note stack with priority-ordered notes per work")
        );
    }

    #[test]
    fn invalid_references_are_rejected() {
        for spec in [
            "file.rs",
            "file.rs:",
            ":3",
            "file.rs:0",
            "file.rs:x",
            "file.rs:5-3",
        ] {
            assert!(parse_reference(spec, None).is_err(), "{spec}");
        }
    }
}
