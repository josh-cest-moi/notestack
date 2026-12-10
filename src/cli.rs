//! Command-line interface (see Appendix A of the Vision and Scope document).

use clap::{Args, Parser, Subcommand};

use crate::model::Priority;

#[derive(Debug, Parser)]
#[command(
    name = "notestack",
    version,
    about = "A note stack for the terminal: priority-ordered notes per work session",
    long_about = "A note stack for the terminal: priority-ordered notes per work session.\n\n\
        Without arguments, shows the top 10 notes of the current session.",
    after_help = "Examples:\n  \
        notestack session -c sprint-42     create and check out a session\n  \
        notestack -c ask PO about login -p high\n  \
        notestack                          show the top 10 notes\n  \
        notestack pop                      pop the top note\n  \
        notestack pop -r                   revert the last pop"
)]
pub struct Cli {
    /// Add a note on top of the current session's stack. All words form the
    /// note; text in double quotes is one note. With no words, read stdin.
    #[arg(short = 'c', long = "create", value_name = "NOTE", num_args = 0..)]
    pub create: Option<Vec<String>>,

    /// Priority of the new note: XLow, Low, Medium, High, XHigh (or xl, l, m, h, xh)
    #[arg(short = 'p', long, requires = "create", value_parser = parse_priority)]
    pub priority: Option<Priority>,

    /// File location the new note refers to: PATH:LINE or PATH:LINE-END
    #[arg(
        short = 'r',
        long = "ref",
        value_name = "PATH:LINE",
        requires = "create"
    )]
    pub reference: Option<String>,

    /// Text of the referenced line, used to find it again after edits.
    /// Read from the file when not given.
    #[arg(long = "ref-text", value_name = "TEXT", requires = "reference")]
    pub ref_text: Option<String>,

    /// Note words after `--`, for notes that start with a dash:
    /// `notestack -c -- -5 degrees`
    #[arg(last = true, value_name = "NOTE", requires = "create", hide = true)]
    pub create_tail: Vec<String>,

    #[command(flatten)]
    pub listing: Listing,

    /// Show the stack of the session with this ID instead of the current one
    #[arg(
        short = 's',
        long = "session",
        value_name = "ID",
        conflicts_with = "create"
    )]
    pub session: Option<i64>,

    /// Print machine-readable JSON instead of text (for editor plugins and scripts)
    #[arg(long, global = true)]
    pub json: bool,

    #[command(subcommand)]
    pub command: Option<Command>,
}

/// `-n <count>` / `-a`, shared by the stack view, session list and history.
#[derive(Debug, Args, Clone, Copy)]
pub struct Listing {
    /// Number of entries to show
    #[arg(short = 'n', long = "number", value_name = "COUNT",
          value_parser = clap::value_parser!(u64).range(1..), conflicts_with = "all")]
    pub number: Option<u64>,

    /// Show all entries
    #[arg(short = 'a', long = "all")]
    pub all: bool,
}

impl Listing {
    /// `None` means no limit.
    pub fn limit(self, default: usize) -> Option<usize> {
        if self.all {
            None
        } else {
            Some(self.number.map_or(default, |n| n as usize))
        }
    }
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Remove the top note (or the note at POSITION) and print it
    Pop {
        /// Stack position to pop; 1 is the top note
        #[arg(value_parser = clap::value_parser!(u64).range(1..), conflicts_with = "revert")]
        position: Option<u64>,

        /// Pop the note with this ID (as shown by --json) instead of a position
        #[arg(long = "id", value_name = "ID", conflicts_with_all = ["position", "revert"])]
        id: Option<i64>,

        /// Revert the most recent pop; repeat to revert earlier pops
        #[arg(short = 'r', long = "revert")]
        revert: bool,

        /// Also print priority and creation time of the popped note
        #[arg(short = 'v', long = "verbose", conflicts_with = "revert")]
        verbose: bool,
    },

    /// List sessions, check one out, or create, close and archive sessions
    Session(SessionArgs),

    /// Show the history log of the current session
    History {
        #[command(flatten)]
        listing: Listing,

        /// Show the history of the session with this ID instead of the current one
        #[arg(short = 's', long = "session", value_name = "ID")]
        session: Option<i64>,
    },
}

#[derive(Debug, Args)]
#[command(
    args_conflicts_with_subcommands = true,
    after_help = "Without arguments, lists the 10 most recently active sessions."
)]
pub struct SessionArgs {
    /// Create a new empty session with this name and check it out
    #[arg(short = 'c', long = "create", value_name = "NAME", num_args = 1..,
          conflicts_with_all = ["name", "id", "number", "all", "hidden"])]
    pub create: Option<Vec<String>>,

    /// Name of the session to check out (several words are joined)
    #[arg(value_name = "NAME", num_args = 1.., conflicts_with = "id")]
    pub name: Option<Vec<String>>,

    /// Check out the session with this ID
    #[arg(short = 'i', long = "id", value_name = "ID",
          conflicts_with_all = ["number", "all", "hidden"])]
    pub id: Option<i64>,

    #[command(flatten)]
    pub listing: Listing,

    /// Include archived sessions in the list
    #[arg(short = 'H', long = "hidden")]
    pub hidden: bool,

    #[command(subcommand)]
    pub action: Option<SessionCommand>,
}

#[derive(Debug, Subcommand)]
pub enum SessionCommand {
    /// Detach from the current session; afterwards no session is checked out
    Close,

    /// Archive a session (the current one if none is named). Archived sessions
    /// are read-only and hidden from the session list.
    Archive {
        /// Name of the session to archive (several words are joined)
        #[arg(value_name = "NAME", num_args = 1.., conflicts_with = "id")]
        name: Option<Vec<String>>,

        /// ID of the session to archive
        #[arg(short = 'i', long = "id", value_name = "ID")]
        id: Option<i64>,
    },
}

impl Cli {
    /// Names of top-level options that were given but only apply without a
    /// subcommand (`--json` applies everywhere).
    pub fn stray_top_level_options(&self) -> Vec<&'static str> {
        if self.command.is_none() {
            return Vec::new();
        }
        let mut stray = Vec::new();
        if self.create.is_some() {
            stray.push("--create");
        }
        if self.priority.is_some() {
            stray.push("--priority");
        }
        if self.reference.is_some() {
            stray.push("--ref");
        }
        if self.listing.number.is_some() {
            stray.push("--number");
        }
        if self.listing.all {
            stray.push("--all");
        }
        if self.session.is_some() {
            stray.push("--session");
        }
        stray
    }
}

fn parse_priority(s: &str) -> Result<Priority, String> {
    s.parse()
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn cli_definition_is_consistent() {
        Cli::command().debug_assert();
    }

    #[test]
    fn create_collects_words_and_priority() {
        let cli = Cli::try_parse_from(["notestack", "-c", "ask", "PO", "-p", "high"]).unwrap();
        assert_eq!(cli.create.unwrap(), vec!["ask", "PO"]);
        assert_eq!(cli.priority, Some(Priority::High));
    }

    #[test]
    fn words_after_double_dash_belong_to_the_note() {
        let cli =
            Cli::try_parse_from(["notestack", "-p", "h", "-c", "--", "-5", "degrees"]).unwrap();
        assert!(cli.create.unwrap().is_empty());
        assert_eq!(cli.create_tail, vec!["-5", "degrees"]);
        assert_eq!(cli.priority, Some(Priority::High));
    }

    #[test]
    fn words_after_c_are_not_subcommands() {
        let cli = Cli::try_parse_from(["notestack", "-c", "pop", "the", "question"]).unwrap();
        assert_eq!(cli.create.unwrap(), vec!["pop", "the", "question"]);
        assert!(cli.command.is_none());
    }

    #[test]
    fn session_subcommand_words_win_over_names() {
        let cli = Cli::try_parse_from(["notestack", "session", "close"]).unwrap();
        match cli.command {
            Some(Command::Session(args)) => {
                assert!(matches!(args.action, Some(SessionCommand::Close)));
                assert!(args.name.is_none());
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn session_names_may_have_several_words() {
        let cli = Cli::try_parse_from(["notestack", "session", "sprint", "42"]).unwrap();
        match cli.command {
            Some(Command::Session(args)) => assert_eq!(args.name.unwrap(), vec!["sprint", "42"]),
            other => panic!("unexpected {other:?}"),
        }
        let cli = Cli::try_parse_from(["notestack", "session", "archive", "sprint", "42"]).unwrap();
        match cli.command {
            Some(Command::Session(SessionArgs {
                action: Some(SessionCommand::Archive { name, .. }),
                ..
            })) => assert_eq!(name.unwrap(), vec!["sprint", "42"]),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn number_and_all_conflict() {
        assert!(Cli::try_parse_from(["notestack", "-n", "3", "-a"]).is_err());
        assert!(Cli::try_parse_from(["notestack", "history", "-n", "3", "-a"]).is_err());
        assert!(Cli::try_parse_from(["notestack", "session", "-n", "3", "-a"]).is_err());
    }

    #[test]
    fn priority_and_reference_require_create() {
        assert!(Cli::try_parse_from(["notestack", "-p", "high"]).is_err());
        assert!(Cli::try_parse_from(["notestack", "-r", "a.rs:1"]).is_err());
        assert!(Cli::try_parse_from(["notestack", "-c", "x", "--ref-text", "y"]).is_err());
    }

    #[test]
    fn top_level_options_before_a_subcommand_are_reported() {
        let cli = Cli::try_parse_from(["notestack", "-n", "3", "history"]).unwrap();
        assert_eq!(cli.stray_top_level_options(), vec!["--number"]);
        let cli = Cli::try_parse_from(["notestack", "--json", "history"]).unwrap();
        assert!(cli.stray_top_level_options().is_empty());
    }

    #[test]
    fn json_is_accepted_everywhere() {
        for args in [
            &["notestack", "--json"][..],
            &["notestack", "--json", "session", "-c", "x"],
            &["notestack", "--json", "pop", "2"],
            &["notestack", "pop", "--json"],
            &["notestack", "session", "--json", "-H"],
            &["notestack", "history", "--json"],
            &["notestack", "-c", "x", "-r", "a.rs:3", "--json"],
        ] {
            assert!(Cli::try_parse_from(args).unwrap().json, "{args:?}");
        }
    }
}
