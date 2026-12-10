//! End-to-end tests: every test runs the real binary against its own
//! temporary data directory. Test names refer to the features (FE-n) and
//! decisions (Q-n) of the Vision and Scope document.

use std::io::Write;
use std::process::{Command, Output, Stdio};

use tempfile::TempDir;

struct Env {
    dir: TempDir,
}

impl Env {
    fn new() -> Env {
        Env {
            dir: tempfile::tempdir().unwrap(),
        }
    }

    /// A fresh "terminal": a new process sharing the same data directory.
    fn cmd(&self) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_notestack"));
        c.env("NOTESTACK_HOME", self.dir.path())
            .env_remove("NOTESTACK_SESSION")
            .env("NO_COLOR", "1")
            .stdin(Stdio::null());
        c
    }

    fn run(&self, args: &[&str]) -> Output {
        self.cmd().args(args).output().unwrap()
    }

    /// Runs a command that must succeed; returns stdout.
    fn ok(&self, args: &[&str]) -> String {
        let out = self.run(args);
        assert!(
            out.status.success(),
            "`notestack {}` failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    }

    /// Runs a command that must fail with exit code 1; returns stderr.
    fn fail(&self, args: &[&str]) -> String {
        let out = self.run(args);
        assert_eq!(
            out.status.code(),
            Some(1),
            "`notestack {}` should fail with exit code 1; stdout: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stdout)
        );
        String::from_utf8(out.stderr).unwrap()
    }

    /// Note texts of the current stack, top first.
    fn stack(&self) -> Vec<String> {
        lines(&self.ok(&["-a"]))
            .iter()
            .skip(1)
            .map(|l| note_text(l))
            .collect()
    }
}

fn lines(s: &str) -> Vec<String> {
    s.lines().map(str::to_string).collect()
}

/// Extracts the note text from a stack line: `  1  High    2026-12-09 08:00  text`.
fn note_text(line: &str) -> String {
    let parts: Vec<&str> = line.split_whitespace().collect();
    parts[4..].join(" ")
}

// ---------------------------------------------------------------------------
// No session (Q-02, Q-34)
// ---------------------------------------------------------------------------

#[test]
fn plain_view_without_session_prints_hint_and_exits_1() {
    let env = Env::new();
    let err = env.fail(&[]);
    assert!(err.contains("No session checked out"));
    assert!(err.contains("notestack session -c <name>"));
    assert!(err.contains("notestack session <name>"));
}

#[test]
fn view_hint_lists_three_most_recent_sessions() {
    let env = Env::new();
    for name in ["a", "b", "c", "d"] {
        env.ok(&["session", "-c", name]);
    }
    env.ok(&["session", "close"]);
    let err = env.fail(&[]);
    assert!(err.contains("Recently active sessions"));
    assert!(err.contains(" d") && err.contains(" c") && err.contains(" b"));
    assert!(!err.contains(" a\n"));
}

#[test]
fn stack_commands_without_session_fail_with_hint() {
    let env = Env::new();
    for args in [&["-c", "note"][..], &["pop"], &["pop", "-r"], &["history"]] {
        let err = env.fail(args);
        assert!(err.contains("no session checked out"), "{args:?}: {err}");
        assert!(err.contains("hint:"));
    }
}

// ---------------------------------------------------------------------------
// FE-6: creating and checking out sessions
// ---------------------------------------------------------------------------

#[test]
fn create_session_checks_it_out_and_logs_crt() {
    let env = Env::new();
    let out = env.ok(&["session", "-c", "sprint", "42"]);
    assert!(out.contains("Created session 'sprint 42' (#1)"));
    assert!(
        env.ok(&[])
            .starts_with("0 notes in session 'sprint 42' (#1)")
    );
    let hist = env.ok(&["history"]);
    assert!(hist.starts_with("1 history entry"));
    assert!(hist.contains("CRT"));
}

#[test]
fn duplicate_session_name_is_reported_ignoring_case() {
    let env = Env::new();
    env.ok(&["session", "-c", "Work"]);
    let err = env.fail(&["session", "-c", "work"]);
    assert!(err.contains("session 'Work' (#1) already exists"));
    assert!(err.contains("notestack session Work"));
}

#[test]
fn reserved_and_empty_session_names_are_rejected() {
    let env = Env::new();
    assert!(env.fail(&["session", "-c", "close"]).contains("reserved"));
    assert!(env.fail(&["session", "-c", "Archive"]).contains("reserved"));
    assert!(env.fail(&["session", "-c", "  "]).contains("empty"));
}

#[test]
fn session_ids_increment_automatically() {
    let env = Env::new();
    assert!(env.ok(&["session", "-c", "a"]).contains("(#1)"));
    assert!(env.ok(&["session", "-c", "b"]).contains("(#2)"));
    assert!(env.ok(&["session", "-c", "42"]).contains("'42' (#3)"));
}

#[test]
fn checkout_by_name_and_by_id() {
    let env = Env::new();
    env.ok(&["session", "-c", "first"]);
    env.ok(&["session", "-c", "second", "one"]);
    assert!(
        env.ok(&["session", "FIRST"])
            .contains("Checked out session 'first' (#1)")
    );
    assert!(env.ok(&[]).contains("session 'first'"));
    assert!(
        env.ok(&["session", "second", "one"])
            .contains("'second one' (#2)")
    );
    assert!(env.ok(&["session", "-i", "1"]).contains("'first' (#1)"));
}

#[test]
fn checkout_of_unknown_session_fails_with_hint() {
    let env = Env::new();
    let err = env.fail(&["session", "nope"]);
    assert!(err.contains("no session named 'nope'"));
    assert!(err.contains("notestack session -c nope"));
    assert!(
        env.fail(&["session", "-i", "7"])
            .contains("no session with ID 7")
    );
}

#[test]
fn checked_out_session_is_shared_between_terminals() {
    let env = Env::new();
    env.ok(&["session", "-c", "shared"]);
    // Each call is a separate process, like a separate terminal.
    env.ok(&["-c", "from terminal A"]);
    assert_eq!(env.stack(), vec!["from terminal A"]);
}

#[test]
fn environment_variable_pins_a_terminal_to_a_session() {
    let env = Env::new();
    env.ok(&["session", "-c", "pinned"]);
    env.ok(&["session", "-c", "global"]);
    let out = env
        .cmd()
        .args(["-c", "into pinned"])
        .env("NOTESTACK_SESSION", "pinned")
        .output()
        .unwrap();
    assert!(String::from_utf8_lossy(&out.stdout).contains("'pinned' (#1)"));
    assert_eq!(env.stack(), Vec::<String>::new()); // global is unchanged

    let out = env
        .cmd()
        .args(["-c", "by id"])
        .env("NOTESTACK_SESSION", "1")
        .output()
        .unwrap();
    assert!(out.status.success());
    assert!(env.ok(&["-s", "1"]).starts_with("2 notes"));

    let out = env
        .cmd()
        .env("NOTESTACK_SESSION", "missing")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("NOTESTACK_SESSION"));
}

// ---------------------------------------------------------------------------
// FE-1 / FE-2: adding notes and priority order
// ---------------------------------------------------------------------------

#[test]
fn notes_are_ordered_by_priority_then_newest_first() {
    let env = Env::new();
    env.ok(&["session", "-c", "s"]);
    env.ok(&["-c", "medium one"]);
    env.ok(&["-c", "high one", "-p", "high"]);
    env.ok(&["-c", "medium two"]);
    env.ok(&["-c", "xlow", "-p", "xl"]);
    env.ok(&["-c", "xhigh", "-p", "XHIGH"]);
    env.ok(&["-c", "low", "-p", "Low"]);
    env.ok(&["-c", "high two", "-p", "h"]);
    assert_eq!(
        env.stack(),
        vec![
            "xhigh",
            "high two",
            "high one",
            "medium two",
            "medium one",
            "low",
            "xlow"
        ]
    );
}

#[test]
fn add_reports_session_position_and_priority() {
    let env = Env::new();
    env.ok(&["session", "-c", "s"]);
    env.ok(&["-c", "urgent", "-p", "xh"]);
    let out = env.ok(&["-c", "plain", "note"]);
    assert_eq!(
        out.trim(),
        "Added to 's' (#1) at position 2 [Medium]: plain note"
    );
}

#[test]
fn unknown_priority_is_a_usage_error() {
    let env = Env::new();
    env.ok(&["session", "-c", "s"]);
    let out = env.run(&["-c", "x", "-p", "urgent"]);
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn quotes_and_escapes_in_notes() {
    let env = Env::new();
    env.ok(&["session", "-c", "s"]);
    // What arrives after the shell already removed the quotes:
    env.ok(&["-c", "fix \"login\" bug"]);
    // Literal quotes that reached notestack (e.g. from single-quoted input):
    env.ok(&["-c", "\"say \\\"hi\\\"\""]);
    assert_eq!(env.stack(), vec!["say \"hi\"", "fix \"login\" bug"]);
}

#[test]
fn notes_starting_with_a_dash_follow_a_double_dash() {
    let env = Env::new();
    env.ok(&["session", "-c", "s"]);
    let out = env.ok(&["-p", "high", "-c", "--", "-5", "degrees", "outside"]);
    assert!(out.contains("[High]: -5 degrees outside"));
    env.ok(&["-c", "warm", "up", "--", "-x", "flag"]);
    assert_eq!(env.stack(), vec!["-5 degrees outside", "warm up -x flag"]);
}

#[test]
fn note_is_read_from_stdin_when_no_words_follow() {
    let env = Env::new();
    env.ok(&["session", "-c", "s"]);
    let mut child = env
        .cmd()
        .args(["-c", "-p", "high"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"from stdin\nsecond line\n")
        .unwrap();
    assert!(child.wait_with_output().unwrap().status.success());
    assert_eq!(env.stack(), vec!["from stdin second line"]);
}

#[test]
fn empty_note_is_rejected() {
    let env = Env::new();
    env.ok(&["session", "-c", "s"]);
    assert!(env.fail(&["-c"]).contains("empty")); // stdin is empty
}

// ---------------------------------------------------------------------------
// FE-3: viewing the stack
// ---------------------------------------------------------------------------

#[test]
fn view_shows_total_then_top_ten_by_default() {
    let env = Env::new();
    env.ok(&["session", "-c", "s"]);
    for i in 1..=12 {
        env.ok(&["-c", &format!("note {i}")]);
    }
    let out = lines(&env.ok(&[]));
    assert_eq!(out[0], "12 notes in session 's' (#1)");
    assert_eq!(out.len(), 11);
    assert_eq!(note_text(&out[1]), "note 12");
    assert!(out[10].trim_start().starts_with("10 "));

    assert_eq!(lines(&env.ok(&["-n", "3"])).len(), 4);
    assert_eq!(lines(&env.ok(&["-a"])).len(), 13);
    assert_eq!(env.run(&["-n", "0"]).status.code(), Some(2));
    assert_eq!(env.run(&["-n", "2", "-a"]).status.code(), Some(2));
}

#[test]
fn long_notes_are_shortened_in_the_view_only() {
    let env = Env::new();
    env.ok(&["session", "-c", "s"]);
    let long = "x".repeat(100);
    env.ok(&["-c", &long]);
    let view = env.ok(&[]);
    assert!(view.contains('…'));
    assert!(!view.contains(&long));
    assert_eq!(env.ok(&["pop"]).trim(), long);
}

#[test]
fn view_another_session_by_id_without_marking_it_active() {
    let env = Env::new();
    env.ok(&["session", "-c", "old"]);
    env.ok(&["-c", "old note"]);
    env.ok(&["session", "-c", "new"]);
    let view = env.ok(&["-s", "1"]);
    assert!(view.starts_with("1 note in session 'old' (#1)"));
    assert!(view.contains("old note"));
    // Q-20: viewing does not change the order of the session list.
    let list = lines(&env.ok(&["session"]));
    assert!(list[1].contains("new"));
    assert!(list[2].contains("old"));
    assert!(env.fail(&["-s", "9"]).contains("no session with ID 9"));
}

// ---------------------------------------------------------------------------
// FE-4 / FE-5: pop and revert
// ---------------------------------------------------------------------------

#[test]
fn pop_prints_only_the_note_on_stdout() {
    let env = Env::new();
    env.ok(&["session", "-c", "s"]);
    env.ok(&["-c", "first"]);
    env.ok(&["-c", "second", "-p", "high"]);
    let out = env.run(&["pop"]);
    assert_eq!(String::from_utf8_lossy(&out.stdout), "second\n");
    assert!(String::from_utf8_lossy(&out.stderr).contains("Popped from 's' (#1)"));
    assert_eq!(env.stack(), vec!["first"]);
}

#[test]
fn pop_at_position_and_verbose() {
    let env = Env::new();
    env.ok(&["session", "-c", "s"]);
    for n in ["c", "b", "a"] {
        env.ok(&["-c", n]);
    }
    assert_eq!(env.ok(&["pop", "1"]).trim(), "a");
    let verbose = env.ok(&["pop", "2", "-v"]);
    assert!(verbose.starts_with("[Medium] "));
    assert!(verbose.trim_end().ends_with("  c"));
    assert_eq!(env.stack(), vec!["b"]);
}

#[test]
fn pop_errors_for_empty_stack_and_bad_position() {
    let env = Env::new();
    env.ok(&["session", "-c", "s"]);
    assert!(env.fail(&["pop"]).contains("is empty"));
    env.ok(&["-c", "only"]);
    assert!(
        env.fail(&["pop", "2"])
            .contains("position 2 is out of range")
    );
    assert_eq!(env.run(&["pop", "0"]).status.code(), Some(2));
}

#[test]
fn revert_walks_back_through_pops_restoring_positions() {
    let env = Env::new();
    env.ok(&["session", "-c", "s"]);
    env.ok(&["-c", "low", "-p", "low"]);
    env.ok(&["-c", "medium"]);
    env.ok(&["-c", "high", "-p", "high"]);
    env.ok(&["pop", "2"]); // medium
    env.ok(&["pop"]); // high
    assert_eq!(env.stack(), vec!["low"]);

    let out = env.ok(&["pop", "-r"]);
    assert!(out.contains("back at position 1 [High]: high"));
    let out = env.ok(&["pop", "-r"]);
    assert!(out.contains("back at position 2 [Medium]: medium"));
    assert_eq!(env.stack(), vec!["high", "medium", "low"]);
    assert!(env.fail(&["pop", "-r"]).contains("nothing to revert"));
}

#[test]
fn revert_works_after_new_notes_and_has_no_redo() {
    let env = Env::new();
    env.ok(&["session", "-c", "s"]);
    env.ok(&["-c", "old"]);
    env.ok(&["pop"]);
    env.ok(&["-c", "newer"]);
    env.ok(&["pop", "-r"]);
    // "old" is older than "newer" with the same priority, so it goes below it.
    assert_eq!(env.stack(), vec!["newer", "old"]);
    assert!(env.fail(&["pop", "-r"]).contains("nothing to revert"));
}

#[test]
fn revert_is_per_session() {
    let env = Env::new();
    env.ok(&["session", "-c", "a"]);
    env.ok(&["-c", "in a"]);
    env.ok(&["pop"]);
    env.ok(&["session", "-c", "b"]);
    assert!(
        env.fail(&["pop", "-r"])
            .contains("nothing to revert in session 'b'")
    );
}

// ---------------------------------------------------------------------------
// FE-6: listing, closing and archiving sessions
// ---------------------------------------------------------------------------

#[test]
fn session_list_shows_total_recent_first_and_marks_current() {
    let env = Env::new();
    for name in ["a", "b", "c"] {
        env.ok(&["session", "-c", name]);
    }
    env.ok(&["session", "a"]);
    let list = lines(&env.ok(&["session"]));
    assert_eq!(list[0], "3 sessions (0 archived)");
    assert!(list[1].starts_with("* #1") && list[1].contains(" a "));
    assert!(list[2].starts_with("  #3"));
    assert!(list[3].starts_with("  #2"));
    assert_eq!(lines(&env.ok(&["session", "-n", "2"])).len(), 3);
}

#[test]
fn session_list_defaults_to_ten_and_all_shows_every_session() {
    let env = Env::new();
    for i in 1..=12 {
        env.ok(&["session", "-c", &format!("s{i}")]);
    }
    let list = lines(&env.ok(&["session"]));
    assert_eq!(list[0], "12 sessions (0 archived)");
    assert_eq!(list.len(), 11);
    assert_eq!(lines(&env.ok(&["session", "-a"])).len(), 13);
}

#[test]
fn stack_changes_mark_a_session_active() {
    let env = Env::new();
    env.ok(&["session", "-c", "a"]);
    env.ok(&["session", "-c", "b"]);
    env.ok(&["-c", "note for a"]); // goes to b, the current session
    env.ok(&["session", "a"]);
    env.ok(&["-c", "note"]);
    let list = lines(&env.ok(&["session"]));
    assert!(list[1].contains(" a "));
}

#[test]
fn close_detaches_from_current_session() {
    let env = Env::new();
    env.ok(&["session", "-c", "s"]);
    assert!(
        env.ok(&["session", "close"])
            .contains("Closed session 's' (#1)")
    );
    env.fail(&[]);
    assert!(env.fail(&["session", "close"]).contains("nothing to close"));
    assert!(!env.ok(&["session"]).contains('*'));
}

#[test]
fn archiving_the_current_session_closes_it_and_hides_it() {
    let env = Env::new();
    env.ok(&["session", "-c", "keep"]);
    env.ok(&["session", "-c", "done"]);
    env.ok(&["-c", "last note"]);
    let out = env.ok(&["session", "archive"]);
    assert!(out.contains("Archived and closed session 'done' (#2)"));
    env.fail(&[]); // nothing checked out

    let list = lines(&env.ok(&["session"]));
    assert_eq!(list[0], "2 sessions (1 archived)");
    assert_eq!(list.len(), 2);
    assert!(!list[1].contains("done"));

    let hidden = env.ok(&["session", "-H"]);
    assert!(hidden.contains("done") && hidden.contains("[archived]"));
}

#[test]
fn archive_by_name_or_id_keeps_current_session() {
    let env = Env::new();
    env.ok(&["session", "-c", "old", "stuff"]);
    env.ok(&["session", "-c", "other"]);
    env.ok(&["session", "-c", "current"]);
    assert!(
        env.ok(&["session", "archive", "old", "stuff"])
            .contains("Archived session 'old stuff' (#1)")
    );
    assert!(
        env.ok(&["session", "archive", "-i", "2"])
            .contains("Archived session 'other' (#2)")
    );
    assert!(env.ok(&[]).contains("session 'current'"));
    assert!(
        env.fail(&["session", "archive", "-i", "2"])
            .contains("already archived")
    );
}

#[test]
fn archived_sessions_are_read_only_but_viewable() {
    let env = Env::new();
    env.ok(&["session", "-c", "s"]);
    env.ok(&["-c", "kept"]);
    env.ok(&["pop"]);
    env.ok(&["-c", "kept"]);
    env.ok(&["session", "archive"]);

    // Checking out does not unarchive (Q-28).
    assert!(env.ok(&["session", "s"]).contains("archived, read-only"));
    for args in [&["-c", "new"][..], &["pop"], &["pop", "-r"]] {
        assert!(
            env.fail(args).contains("archived and read-only"),
            "{args:?}"
        );
    }
    assert!(env.ok(&[]).contains("[archived, read-only]"));
    assert!(env.ok(&["-s", "1"]).contains("kept"));
    let hist = env.ok(&["history", "-s", "1"]);
    assert!(lines(&hist)[1].contains("ARC"));
    assert!(env.ok(&["session", "-H"]).contains("[archived]"));
}

// ---------------------------------------------------------------------------
// FE-8: history
// ---------------------------------------------------------------------------

#[test]
fn history_logs_actions_newest_first() {
    let env = Env::new();
    env.ok(&["session", "-c", "s"]);
    env.ok(&["-c", "alpha"]);
    env.ok(&["pop"]);
    env.ok(&["pop", "-r"]);
    let hist = lines(&env.ok(&["history"]));
    assert_eq!(hist[0], "4 history entries in session 's' (#1)");
    let actions: Vec<(String, String)> = hist[1..]
        .iter()
        .map(|l| {
            let p: Vec<&str> = l.split_whitespace().collect();
            (p[2].to_string(), p[3..].join(" "))
        })
        .collect();
    assert_eq!(
        actions,
        vec![
            ("RVT".into(), "alpha".into()),
            ("POP".into(), "alpha".into()),
            ("ADD".into(), "alpha".into()),
            ("CRT".into(), "session created".into()),
        ]
    );
}

#[test]
fn history_limits_and_other_session() {
    let env = Env::new();
    env.ok(&["session", "-c", "busy"]);
    for i in 0..25 {
        env.ok(&["-c", &format!("n{i}")]);
    }
    let hist = lines(&env.ok(&["history"]));
    assert_eq!(hist[0], "26 history entries in session 'busy' (#1)");
    assert_eq!(hist.len(), 21);
    assert_eq!(lines(&env.ok(&["history", "-n", "5"])).len(), 6);
    assert_eq!(lines(&env.ok(&["history", "-a"])).len(), 27);

    env.ok(&["session", "-c", "quiet"]);
    assert!(
        env.ok(&["history", "-s", "1"])
            .starts_with("26 history entries in session 'busy'")
    );
    assert!(
        env.ok(&["history"])
            .starts_with("1 history entry in session 'quiet'")
    );
    assert!(
        env.fail(&["history", "-s", "5"])
            .contains("no session with ID 5")
    );
}

// ---------------------------------------------------------------------------
// FE-7: persistence and concurrent use (SM-2)
// ---------------------------------------------------------------------------

#[test]
fn parallel_terminals_do_not_lose_notes() {
    let env = Env::new();
    env.ok(&["session", "-c", "busy"]);
    let workers = 8;
    let per_worker = 25;
    std::thread::scope(|scope| {
        for w in 0..workers {
            let env = &env;
            scope.spawn(move || {
                for i in 0..per_worker {
                    let out = env.run(&["-c", &format!("w{w} n{i}")]);
                    assert!(
                        out.status.success(),
                        "{}",
                        String::from_utf8_lossy(&out.stderr)
                    );
                }
            });
        }
    });
    let total = workers * per_worker;
    assert!(env.ok(&[]).starts_with(&format!("{total} notes")));
    assert!(
        env.ok(&["history"])
            .starts_with(&format!("{} history entries", total + 1))
    );
}

#[test]
fn parallel_pops_never_return_the_same_note_twice() {
    let env = Env::new();
    env.ok(&["session", "-c", "s"]);
    for i in 0..40 {
        env.ok(&["-c", &format!("note {i}")]);
    }
    let popped = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                for _ in 0..10 {
                    let out = env.run(&["pop"]);
                    assert!(out.status.success());
                    popped
                        .lock()
                        .unwrap()
                        .push(String::from_utf8(out.stdout).unwrap());
                }
            });
        }
    });
    let mut popped = popped.into_inner().unwrap();
    popped.sort();
    popped.dedup();
    assert_eq!(popped.len(), 40);
    assert!(env.fail(&["pop"]).contains("is empty"));
}

// ---------------------------------------------------------------------------
// 1.1: references, --json, pop --id, schema upgrade
// ---------------------------------------------------------------------------

fn json(env: &Env, args: &[&str]) -> serde_json::Value {
    let mut all = vec!["--json"];
    all.extend_from_slice(args);
    serde_json::from_str(&env.ok(&all)).expect("valid JSON")
}

#[test]
fn notes_can_refer_to_a_file_location() {
    let env = Env::new();
    let src = env.dir.path().join("auth.rs");
    std::fs::write(&src, "fn a() {}\n    if user.is_none() {\n}\n").unwrap();
    env.ok(&["session", "-c", "s"]);
    let spec = format!("{}:2", src.display());
    let out = env.ok(&["-c", "check null", "-r", &spec]);
    assert!(out.contains("auth.rs:2"), "{out}");
    assert!(env.ok(&[]).contains("→ ") && env.ok(&[]).contains("auth.rs:2"));

    let v = json(&env, &[]);
    let r = &v["notes"][0]["ref"];
    assert_eq!(r["path"], src.to_str().unwrap());
    assert_eq!(r["line"], 2);
    assert_eq!(r["end_line"], serde_json::Value::Null);
    assert_eq!(r["text"], "if user.is_none() {"); // read from the file, trimmed

    let verbose = env.ok(&["pop", "-v"]);
    assert!(verbose.contains("auth.rs:2"));
}

#[test]
fn reference_ranges_relative_paths_and_given_text() {
    let env = Env::new();
    env.ok(&["session", "-c", "s"]);
    let out = env
        .cmd()
        .current_dir(env.dir.path())
        .args([
            "--json",
            "-c",
            "range",
            "-r",
            "lib/x.rs:3-9",
            "--ref-text",
            "unsaved line",
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let r = &v["note"]["ref"];
    assert_eq!(r["path"], env.dir.path().join("lib/x.rs").to_str().unwrap());
    assert_eq!(
        (r["line"].as_i64(), r["end_line"].as_i64()),
        (Some(3), Some(9))
    );
    assert_eq!(r["text"], "unsaved line");
    assert!(
        env.fail(&["-c", "bad", "-r", "x.rs:0"])
            .contains("invalid reference")
    );
}

#[test]
fn json_stack_view_and_no_session() {
    let env = Env::new();
    let v = json(&env, &[]);
    assert_eq!(v["session"], serde_json::Value::Null);
    assert_eq!(v["notes"].as_array().unwrap().len(), 0);

    env.ok(&["session", "-c", "work"]);
    env.ok(&["-c", "low", "-p", "l"]);
    env.ok(&["-c", "top", "-p", "xh"]);
    let v = json(&env, &["-n", "1"]);
    assert_eq!(v["total"], 2);
    assert_eq!(v["pinned"], false);
    assert_eq!(v["session"]["name"], "work");
    assert_eq!(v["session"]["current"], true);
    assert_eq!(v["session"]["archived"], false);
    let notes = v["notes"].as_array().unwrap();
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0]["text"], "top");
    assert_eq!(notes[0]["priority"], "XHigh");
    assert_eq!(notes[0]["position"], 1);
    assert_eq!(notes[0]["ref"], serde_json::Value::Null);
    assert!(notes[0]["created_at"].as_str().unwrap().contains('T'));
}

#[test]
fn json_for_changes_and_lists() {
    let env = Env::new();
    let v = json(&env, &["session", "-c", "a"]);
    assert_eq!(
        (v["action"].as_str(), v["session"]["id"].as_i64()),
        (Some("created"), Some(1))
    );
    assert_eq!(v["session"]["current"], true);

    let v = json(&env, &["-c", "first", "-p", "high"]);
    assert_eq!(v["note"]["position"], 1);
    assert_eq!(v["note"]["priority"], "High");
    let v = json(&env, &["-c", "second"]);
    assert_eq!(v["note"]["position"], 2);

    let v = json(&env, &["pop", "2"]);
    assert_eq!(
        (v["note"]["text"].as_str(), v["note"]["position"].as_i64()),
        (Some("second"), Some(2))
    );
    let v = json(&env, &["pop", "-r"]);
    assert_eq!(v["note"]["position"], 2);

    json(&env, &["session", "-c", "b"]);
    let v = json(&env, &["session", "a"]);
    assert_eq!(v["action"], "checked_out");
    let v = json(&env, &["session", "archive", "b"]);
    assert_eq!(
        (v["action"].as_str(), v["closed"].as_bool()),
        (Some("archived"), Some(false))
    );

    let v = json(&env, &["session", "-H"]);
    assert_eq!(
        (v["total"].as_i64(), v["archived"].as_i64()),
        (Some(2), Some(1))
    );
    let sessions = v["sessions"].as_array().unwrap();
    assert_eq!(sessions[0]["name"], "a");
    assert_eq!(sessions[0]["current"], true);
    assert_eq!(sessions[1]["archived"], true);

    let v = json(&env, &["history", "-n", "2"]);
    assert_eq!(v["total"], 5); // CRT, ADD, ADD, POP, RVT
    assert_eq!(v["entries"][0]["action"], "RVT");
    assert_eq!(v["entries"][1]["action"], "POP");

    let v = json(&env, &["session", "close"]);
    assert_eq!(
        (v["action"].as_str(), v["closed"].as_bool()),
        (Some("closed"), Some(true))
    );
    assert_eq!(v["session"]["current"], false);
}

#[test]
fn pop_by_id_pops_exactly_that_note() {
    let env = Env::new();
    env.ok(&["session", "-c", "s"]);
    env.ok(&["-c", "one"]);
    env.ok(&["-c", "two"]);
    env.ok(&["-c", "three"]);
    let v = json(&env, &[]);
    let id = v["notes"][1]["id"].as_i64().unwrap(); // "two"
    assert_eq!(env.ok(&["pop", "--id", &id.to_string()]).trim(), "two");
    assert_eq!(env.stack(), vec!["three", "one"]);
    let err = env.fail(&["pop", "--id", &id.to_string()]);
    assert!(err.contains("is not on the stack"));
    assert_eq!(env.run(&["pop", "--id", "1", "2"]).status.code(), Some(2));
}

#[test]
fn a_1_0_database_is_upgraded_without_losing_data() {
    let env = Env::new();
    {
        let conn = rusqlite::Connection::open(env.dir.path().join("notestack.db")).unwrap();
        conn.execute_batch(
            "CREATE TABLE sessions (id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL,
                 name_key TEXT NOT NULL UNIQUE, created_at INTEGER NOT NULL,
                 last_active INTEGER NOT NULL, archived_at INTEGER);
             CREATE TABLE notes (id INTEGER PRIMARY KEY AUTOINCREMENT,
                 session_id INTEGER NOT NULL REFERENCES sessions(id), text TEXT NOT NULL,
                 priority INTEGER NOT NULL, created_at INTEGER NOT NULL, popped_at INTEGER);
             CREATE INDEX notes_stack ON notes(session_id, popped_at, priority DESC, id DESC);
             CREATE TABLE history (id INTEGER PRIMARY KEY AUTOINCREMENT,
                 session_id INTEGER NOT NULL REFERENCES sessions(id), ts INTEGER NOT NULL,
                 action TEXT NOT NULL, note_id INTEGER REFERENCES notes(id), text TEXT NOT NULL,
                 reverted INTEGER NOT NULL DEFAULT 0);
             CREATE TABLE state (key TEXT PRIMARY KEY, value TEXT NOT NULL);
             INSERT INTO sessions VALUES (1, 'old', 'old', 1765000000000, 1765000000000, NULL);
             INSERT INTO notes VALUES (1, 1, 'from 1.0', 4, 1765000000000, NULL);
             INSERT INTO history VALUES (1, 1, 1765000000000, 'CRT', NULL, 'session created', 0);
             INSERT INTO history VALUES (2, 1, 1765000000000, 'ADD', 1, 'from 1.0', 0);
             INSERT INTO state VALUES ('current_session', '1');
             PRAGMA user_version = 1;",
        )
        .unwrap();
    }
    assert_eq!(env.stack(), vec!["from 1.0"]);
    env.ok(&["-c", "from 1.1", "-r", "/tmp/x.rs:4", "--ref-text", "x"]);
    let v = json(&env, &["-a"]);
    assert_eq!(v["notes"][0]["text"], "from 1.0"); // High stays on top
    assert_eq!(v["notes"][0]["ref"], serde_json::Value::Null);
    assert_eq!(v["notes"][1]["ref"]["line"], 4);
    let conn = rusqlite::Connection::open(env.dir.path().join("notestack.db")).unwrap();
    let version: i64 = conn
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, 2);
}
