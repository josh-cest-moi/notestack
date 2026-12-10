# notestack

A note stack for the terminal. Capture short notes while you develop or run
requirements workshops, keep them ordered by priority, and separate them by
topic in named sessions. Sessions survive closing the terminal and are shared
by every terminal you have open.

Version 1.1 implements the Vision and Scope document (features FE-1 to FE-8,
decisions Q-01 to Q-34) and adds file locations on notes and `--json` output
for editor plugins such as notestack.nvim.

## Install

Requires a Rust toolchain (1.85 or newer). SQLite is compiled in, so nothing
else is needed.

```sh
cargo install --path .
```

This puts `notestack` into `~/.cargo/bin`. Run the tests with `cargo test`.

## Quick start

```sh
notestack session -c sprint 42           # create a session and check it out
notestack -c ask PO about login -p high  # add a note with priority High
notestack -c write release notes         # add a note with priority Medium
notestack                                # show the top 10 notes
notestack pop                            # pop the top note and print it
notestack pop -r                         # oops: put it back
notestack history                        # what happened in this session
```

```
$ notestack
3 notes in session 'sprint 42' (#1)
 1  XHigh   2026-12-09 08:55  fix "login" bug
 2  High    2026-12-09 08:55  ask PO about login
 3  Medium  2026-12-09 08:56  write release notes
```

## Commands

### Notes

| Command | What it does |
| --- | --- |
| `notestack -c <note> [-p <priority>] [-r <path:line>]` | Add a note to the current session. Prints the session and the note's position. `-r` attaches a file location (see below). |
| `notestack -c` | Read the note from stdin (or prompt for it in a terminal). |
| `notestack [-n <count> \| -a] [-s <id>]` | Show the total note count, then the top 10 notes (or `count`, or all). `-s` shows another session, archived ones included. |
| `notestack pop [<position>] [-v]` | Remove a note and print its text; position 1 is the top note and the default. `-v` adds priority, time and location. |
| `notestack pop --id <id>` | Remove the note with this ID (IDs appear in `--json` output). |
| `notestack pop -r` | Revert the most recent pop. Repeat to revert earlier pops; each note returns to its original place. |
| `notestack history [-n <count> \| -a] [-s <id>]` | Show the total entry count, then the 20 newest history entries (or `count`, or all). |

**Priorities**: `XLow`, `Low`, `Medium` (default), `High`, `XHigh`, case-insensitive,
or the short forms `xl`, `l`, `m`, `h`, `xh`. Higher priorities float to the top;
within a priority the newest note is on top.

**Note text**: all words after `-c` form the note, so quotes are optional:
`notestack -c call Anna about specs`. Quote the note when it contains characters
your shell treats specially (`?`, `*`, `#`, `;`, `&`, ...). Inside double quotes,
write a literal double quote as `\"`:

```sh
notestack -c "fix \"login\" bug"   # stored as: fix "login" bug
```

A note that starts with a dash goes after `--`, with options placed before it:

```sh
notestack -p high -c -- -5 degrees in the server room
```

Notes are single lines. Line breaks from stdin become spaces. Long notes are shortened in
the stack view only; `pop` and `history` print them in full.

**File locations**: `-r` attaches the file and line a note is about, as
`PATH:LINE` or `PATH:LINE-END`. The path is stored as a full path, together
with the text of that line (read from the file, or given with `--ref-text`),
so editors can find the line again after the code moved. The stack view shows
the location after the note:

```sh
notestack -c handle missing user -p xh -r src/auth.rs:4
notestack
# 1  XHigh   2026-12-09 14:39  handle missing user  → src/auth.rs:4
```

**Output for scripts**: `pop` writes only the note text to stdout and the
"Popped from ..." line to stderr, so `notestack pop | pbcopy` works.

### Sessions

| Command | What it does |
| --- | --- |
| `notestack session -c <name>` | Create an empty session and check it out. IDs are assigned automatically (1, 2, 3, ...) and never reused. |
| `notestack session [-n <count> \| -a] [-H]` | Show the session count, then the 10 most recently active sessions (or `count`, or all). `*` marks the current session; `-H` includes archived sessions. |
| `notestack session <name>` | Check out a session by name (case-insensitive). |
| `notestack session -i <id>` | Check out a session by ID. |
| `notestack session close` | Detach from the current session; afterwards none is checked out. |
| `notestack session archive [<name> \| -i <id>]` | Archive a session, by default the current one. Archiving the current session also closes it. |

- There is no default session: create or check out one first.
- Session names are unique ignoring case. `close` and `archive` are reserved.
- A session counts as active when it is checked out or its stack changes; viewing does not count.
- **Archived sessions are read-only.** You can check them out, view them and show their history, but adding, popping and reverting are refused. Unarchiving is planned for a later release.

### History entry types

| Type | Meaning |
| --- | --- |
| `CRT` | Session created (always the first entry) |
| `ADD` | Note added |
| `POP` | Note popped |
| `RVT` | Pop reverted |
| `ARC` | Session archived |

## JSON output

Add `--json` to any command to get one JSON object on stdout instead of text,
for example `notestack --json -a`, `notestack session --json -H` or
`notestack pop --json`. Errors still go to stderr with exit code 1. Plain
`notestack --json` without a checked-out session prints
`{"session": null, ...}` with exit code 0.

| Command | Object |
| --- | --- |
| `notestack --json` | `session`, `pinned`, `total`, `notes[]` (`id`, `position`, `text`, `priority`, `created_at`, `ref`) |
| `notestack -c ... --json`, `pop --json`, `pop -r --json` | `session`, `note` |
| `notestack session --json` | `total`, `archived`, `pinned`, `sessions[]` (`id`, `name`, `archived`, `last_active`, `current`) |
| `session -c/<name>/close/archive --json` | `action`, `closed`, `session` |
| `notestack history --json` | `session`, `total`, `entries[]` (`timestamp`, `action`, `text`) |

`ref` is `null` or `{ "path", "line", "end_line", "text" }`. Times are local
RFC 3339, e.g. `2026-12-09T14:39:05+01:00`.

## Several terminals

The checked-out session is global: `notestack session work` in one terminal
switches every terminal. To keep one terminal on a different session, pin it:

```sh
export NOTESTACK_SESSION="sprint 42"   # session name or ID
```

All terminals read and write the same database. Writes are transactional and
locked, so parallel use never loses or duplicates notes.

## Configuration

| Variable | Effect |
| --- | --- |
| `NOTESTACK_HOME` | Directory for the database. Default: `~/.local/share/notestack` on Linux, `~/Library/Application Support/notestack` on macOS, `%APPDATA%\notestack\data` on Windows. |
| `NOTESTACK_SESSION` | Pins this terminal to a session (name or ID). |
| `NO_COLOR` | Disables colors. Colors are also off when output is not a terminal. |

All data lives in one SQLite file, `notestack.db`. Back it up by copying the
directory. Popped notes and history are kept forever. A newer notestack
upgrades the file automatically on first use (1.0 to 1.1 adds the location
fields); existing notes and history stay as they are.

## Exit codes

| Code | Meaning |
| --- | --- |
| 0 | Success |
| 1 | Error, e.g. no session checked out, empty stack, position out of range, nothing to revert, unknown or duplicate session, archived session |
| 2 | Invalid command line, e.g. an unknown priority or `-n` together with `-a` |

## Project layout

```
src/
  main.rs      entry point and exit codes
  cli.rs       command-line definition (clap)
  json.rs      --json output
  commands.rs  command behavior and output
  store.rs     SQLite schema, migrations and queries
  model.rs     priorities, notes, sessions, history types
  output.rs    timestamps, truncation, colors
  error.rs     error type
tests/
  cli.rs       end-to-end tests against the real binary
```

The schema version is kept in SQLite's `user_version`. When the schema changes,
add a migration step in `store.rs` so existing data is upgraded automatically.
