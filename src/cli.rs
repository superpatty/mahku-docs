//! Command-line parsing for the `mahku` binary.
//!
//! The parser is hand-rolled: the interface is small (one optional path and a
//! few flags), and keeping it dependency-free keeps it easy to test. Whether
//! the path is a document or a folder is decided when the app starts
//! ([`App::with_services`](crate::app::App::with_services)).

use std::ffi::OsString;
use std::fmt;
use std::path::PathBuf;

/// The name of the binary, used in help and error output.
pub const BIN_NAME: &str = "mahku";

/// Options that control how the application starts.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Options {
    /// Start in fullscreen mode instead of windowed.
    pub fullscreen: bool,
    /// The document to open, or the folder to show in the sidebar, if one
    /// was given.
    pub file: Option<PathBuf>,
}

/// What the command line asked the binary to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Launch the application with the given options.
    Run(Options),
    /// Print usage information and exit.
    Help,
    /// Print the version and exit.
    Version,
}

/// A command line that could not be parsed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CliError {
    /// An option that `mahku` does not recognize.
    UnknownOption(String),
    /// A second path was given; only one document can be opened.
    UnexpectedArgument(PathBuf),
}

impl fmt::Display for CliError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownOption(option) => write!(f, "unknown option '{option}'"),
            Self::UnexpectedArgument(path) => write!(
                f,
                "unexpected argument '{}': only one file can be opened",
                path.display()
            ),
        }
    }
}

impl std::error::Error for CliError {}

/// Parses command-line arguments, excluding the program name.
///
/// `--help` and `--version` win as soon as they are seen. Everything after
/// `--` is treated as a path, so files whose names start with `-` can still be
/// opened. A lone `-` is treated as a path.
///
/// # Errors
///
/// Returns [`CliError`] for unknown options or more than one path.
pub fn parse<I, A>(args: I) -> Result<Command, CliError>
where
    I: IntoIterator<Item = A>,
    A: Into<OsString>,
{
    let mut options = Options::default();
    let mut only_paths = false;

    for arg in args {
        let arg = arg.into();

        if !only_paths {
            match arg.to_str() {
                Some("-h" | "--help") => return Ok(Command::Help),
                Some("-V" | "--version") => return Ok(Command::Version),
                Some("-f" | "--fullscreen") => {
                    options.fullscreen = true;
                    continue;
                }
                Some("--") => {
                    only_paths = true;
                    continue;
                }
                Some(flag) if flag.starts_with('-') && flag != "-" => {
                    return Err(CliError::UnknownOption(flag.to_owned()));
                }
                _ => {}
            }
        }

        if options.file.is_some() {
            return Err(CliError::UnexpectedArgument(arg.into()));
        }
        options.file = Some(arg.into());
    }

    Ok(Command::Run(options))
}

/// The text printed by `--help`.
#[must_use]
pub fn help() -> String {
    format!(
        "\
{name} {version}
{description}

Usage: {bin} [OPTIONS] [PATH]

Arguments:
  [PATH]  Markdown (.md), PDF (.pdf) or plain text document to open, or
          a folder to show in the sidebar

Options:
  -f, --fullscreen  Start in fullscreen mode
  -h, --help        Print help
  -V, --version     Print version

Keys (Cmd instead of Ctrl on macOS):
  Ctrl+N, Ctrl+O        New Markdown document, open a file
  Ctrl+Shift+O          Open a folder in the sidebar
  Ctrl+B                Collapse or restore the sidebar
  F5                    Read the folder in the sidebar again
  Ctrl+S, Ctrl+Shift+S  Save, save as
  Ctrl+W                Close the document (the window stays open)
  Ctrl+E                Cycle view: split, editor, preview
  PageUp, PageDown      Previous, next PDF page
  Home, End             First, last PDF page
  Up, Down              Scroll the PDF
  Ctrl+=, Ctrl+-        Zoom the PDF in, out
  Ctrl+0                Fit the PDF to the window width
  F11                   Toggle fullscreen
  Esc                   Leave fullscreen

Keys in the editor (Cmd, and Option for words, instead of Ctrl on macOS):
  Ctrl+Z                Undo
  Ctrl+Y, Ctrl+Shift+Z  Redo
  Ctrl+C, Ctrl+X        Copy, cut
  Ctrl+V                Paste
  Ctrl+A                Select everything
  Ctrl+Left, Ctrl+Right Previous, next word
  Ctrl+Home, Ctrl+End   Start, end of the document
  Shift+arrows, ...     Extend the selection with any key that moves
  Ctrl+Backspace        Delete to the start of the word
  Ctrl+Delete           Delete to the end of the word
  Tab, Shift+Tab        Insert a tab or indent the selection, outdent
",
        name = crate::APP_NAME,
        version = env!("CARGO_PKG_VERSION"),
        description = env!("CARGO_PKG_DESCRIPTION"),
        bin = BIN_NAME,
    )
}

/// The text printed by `--version`: the binary name and the
/// [version of this build](crate::version::full), e.g.
/// `mahku 0.1.0 (a38949d 2026-12-10)`.
#[must_use]
pub fn version() -> String {
    format!("{BIN_NAME} {}", crate::version::full())
}

/// The message printed to stderr when the command line is invalid.
#[must_use]
pub fn usage_error(error: &CliError) -> String {
    format!("{BIN_NAME}: {error}\n\nFor more information, try '{BIN_NAME} --help'.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[allow(clippy::unnecessary_wraps, reason = "compared against parse results")]
    fn run(options: Options) -> Result<Command, CliError> {
        Ok(Command::Run(options))
    }

    #[test]
    fn no_arguments_runs_windowed_without_a_file() {
        assert_eq!(parse(Vec::<OsString>::new()), run(Options::default()));
    }

    #[test]
    fn fullscreen_flag_long_and_short() {
        let expected = run(Options {
            fullscreen: true,
            file: None,
        });
        assert_eq!(parse(["--fullscreen"]), expected);
        assert_eq!(parse(["-f"]), expected);
    }

    #[test]
    fn file_path_is_captured() {
        assert_eq!(
            parse(["notes.md"]),
            run(Options {
                fullscreen: false,
                file: Some("notes.md".into()),
            })
        );
    }

    #[test]
    fn flags_and_path_in_any_order() {
        let expected = run(Options {
            fullscreen: true,
            file: Some("paper.pdf".into()),
        });
        assert_eq!(parse(["paper.pdf", "--fullscreen"]), expected);
        assert_eq!(parse(["--fullscreen", "paper.pdf"]), expected);
    }

    #[test]
    fn help_and_version_win() {
        assert_eq!(parse(["--help"]), Ok(Command::Help));
        assert_eq!(parse(["-h"]), Ok(Command::Help));
        assert_eq!(parse(["--version"]), Ok(Command::Version));
        assert_eq!(parse(["-V"]), Ok(Command::Version));
        assert_eq!(parse(["a.md", "--help", "--bogus"]), Ok(Command::Help));
    }

    #[test]
    fn unknown_option_is_an_error() {
        assert_eq!(
            parse(["--bogus"]),
            Err(CliError::UnknownOption("--bogus".to_owned()))
        );
    }

    #[test]
    fn second_path_is_an_error() {
        assert_eq!(
            parse(["a.md", "b.md"]),
            Err(CliError::UnexpectedArgument("b.md".into()))
        );
    }

    #[test]
    fn double_dash_allows_paths_that_look_like_flags() {
        assert_eq!(
            parse(["--", "--help"]),
            run(Options {
                fullscreen: false,
                file: Some("--help".into()),
            })
        );
    }

    #[test]
    fn lone_dash_is_a_path() {
        assert_eq!(
            parse(["-"]),
            run(Options {
                fullscreen: false,
                file: Some("-".into()),
            })
        );
    }

    #[cfg(unix)]
    #[test]
    fn non_utf8_paths_are_accepted() {
        use std::os::unix::ffi::OsStringExt;

        let raw = OsString::from_vec(vec![b'a', 0xff, b'.', b'm', b'd']);
        assert_eq!(
            parse([raw.clone()]),
            run(Options {
                fullscreen: false,
                file: Some(raw.into()),
            })
        );
    }

    #[test]
    fn error_messages() {
        assert_eq!(
            CliError::UnknownOption("--x".to_owned()).to_string(),
            "unknown option '--x'"
        );
        assert_eq!(
            CliError::UnexpectedArgument("b.md".into()).to_string(),
            "unexpected argument 'b.md': only one file can be opened"
        );
        let message = usage_error(&CliError::UnknownOption("--x".to_owned()));
        assert!(message.starts_with("mahku: unknown option '--x'"));
        assert!(message.ends_with("try 'mahku --help'."));
    }

    #[test]
    fn help_and_version_text() {
        let help = help();
        assert!(help.starts_with(&format!("Mahku Docs {}", env!("CARGO_PKG_VERSION"))));
        assert!(help.contains("Usage: mahku [OPTIONS] [PATH]"));
        assert!(help.contains("a folder to show"));
        assert!(help.contains("Markdown (.md), PDF (.pdf) or plain text document"));
        assert!(help.contains("Ctrl+Shift+O          Open a folder"));
        assert!(help.contains("Ctrl+B                Collapse or restore the sidebar"));
        assert!(help.contains("F5"));
        assert!(help.contains("--fullscreen"));
        assert!(help.contains("F11"));
        assert!(help.contains("Ctrl+Shift+S"));
        assert!(help.contains("Ctrl+W                Close the document"));
        assert!(help.contains("Keys in the editor"));
        assert!(help.contains("Ctrl+Z                Undo"));
        assert!(help.contains("Ctrl+Y, Ctrl+Shift+Z  Redo"));
        assert!(help.contains("Ctrl+Backspace        Delete to the start of the word"));
        assert!(help.contains("Tab, Shift+Tab        Insert a tab"));
        assert_eq!(version(), format!("mahku {}", crate::version::full()));
    }
}
