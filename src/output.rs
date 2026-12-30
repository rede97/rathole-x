//! Human output only. Never put terminal escapes in data, diagnostics or config files.
use std::ffi::OsString;
use std::fmt::{self, Display};
use std::io::{self, IsTerminal};
use std::sync::OnceLock;

use clap::{ArgEnum, ColorChoice};
use dialoguer::theme::{ColorfulTheme, SimpleTheme, Theme};

#[derive(ArgEnum, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Color {
    #[default]
    Auto,
    Always,
    Never,
}

struct Streams {
    stdout: bool,
    stderr: bool,
}

static COLORS: OnceLock<Streams> = OnceLock::new();

pub fn stdout_color() -> bool {
    COLORS.get().is_some_and(|s| s.stdout)
}

pub fn stderr_color() -> bool {
    COLORS.get().is_some_and(|s| s.stderr)
}

pub fn requests_json(args: &[OsString]) -> bool {
    args.iter()
        .take_while(|s| *s != "--")
        .any(|s| s == "--json")
}

pub(crate) fn configure(mode: Color, json: bool) -> ColorChoice {
    let choice = match mode {
        _ if json => ColorChoice::Never,
        Color::Always => ColorChoice::Always,
        Color::Never => ColorChoice::Never,
        Color::Auto
            if std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty())
                || std::env::var_os("TERM").is_some_and(|v| v == "dumb") =>
        {
            ColorChoice::Never
        }
        Color::Auto => ColorChoice::Auto,
    };
    COLORS.get_or_init(|| {
        let enabled = |terminal| match choice {
            ColorChoice::Always => true,
            ColorChoice::Never => false,
            ColorChoice::Auto => terminal,
        };
        let streams = Streams {
            stdout: enabled(io::stdout().is_terminal()),
            stderr: enabled(io::stderr().is_terminal()),
        };
        crate::platform::enable_console_colors(streams.stdout, streams.stderr);
        streams
    });
    choice
}

pub(crate) fn prompt_theme() -> &'static dyn Theme {
    static THEME: OnceLock<ColorfulTheme> = OnceLock::new();
    if !stderr_color() {
        return &SimpleTheme;
    }
    THEME.get_or_init(|| {
        // dialoguer styles prompts on stderr, independently of Clap's color policy.
        dialoguer::console::set_colors_enabled_stderr(true);
        ColorfulTheme::default()
    })
}

#[derive(Clone, Copy)]
pub enum Style {
    Command,
    Flag,
    Example,
    Success,
    Warning,
    Error,
    Muted,
}

struct Styled<T> {
    text: T,
    color: Option<Style>,
}

impl<T: Display> Display for Styled<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(style) = self.color {
            write!(f, "{}{}\x1b[0m", style.code(), self.text)
        } else {
            self.text.fmt(f)
        }
    }
}

impl Style {
    fn code(self) -> &'static str {
        match self {
            Self::Command => "\x1b[1;36m",
            Self::Flag => "\x1b[34m",
            Self::Example => "\x1b[36m",
            Self::Success => "\x1b[32m",
            Self::Warning => "\x1b[33m",
            Self::Error => "\x1b[31m",
            Self::Muted => "\x1b[90m",
        }
    }

    pub fn paint(self, text: impl Display) -> impl Display {
        Styled {
            text,
            color: stdout_color().then_some(self),
        }
    }

    pub fn stderr(self, text: impl Display) -> impl Display {
        Styled {
            text,
            color: stderr_color().then_some(self),
        }
    }
}

// Resolve println! at the call site: platform modules redirect JSON progress to stderr.
macro_rules! ui_println {
    ($style:ident, $($arg:tt)+) => {
        println!("{}", $crate::output::Style::$style.paint(format_args!($($arg)+)))
    };
}
