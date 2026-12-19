//! Error type shared by `msrust` commands.

use std::backtrace::{Backtrace, BacktraceStatus};
use std::fmt;
use std::io;

/// Error reported by an `msrust` command.
#[derive(Debug)]
pub struct CliError {
    kind: ErrorKind,
    backtrace: Backtrace,
}

/// Internal failure categories for [`CliError`].
#[derive(Debug)]
enum ErrorKind {
    NotFound {
        query: String,
        scope: NotFoundScope,
        suggestions: Vec<String>,
    },
    NoHits {
        query: String,
    },
    Serialize(serde_json::Error),
    File {
        message: String,
        source: Option<io::Error>,
    },
}

/// Which names a not-found error searched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NotFoundScope {
    /// Only section slugs were searched.
    Topic,
    /// Guideline ids and section slugs were searched.
    IdOrTopic,
}

impl CliError {
    /// Create a not-found error with suggested guideline ids and topic slugs.
    pub(crate) fn not_found(query: impl Into<String>, suggestions: Vec<String>) -> Self {
        Self {
            kind: ErrorKind::NotFound {
                query: query.into(),
                scope: NotFoundScope::IdOrTopic,
                suggestions,
            },
            backtrace: Backtrace::capture(),
        }
    }

    /// Create a not-found error with suggested topic slugs.
    pub(crate) fn topic_not_found(query: impl Into<String>, suggestions: Vec<String>) -> Self {
        Self {
            kind: ErrorKind::NotFound {
                query: query.into(),
                scope: NotFoundScope::Topic,
                suggestions,
            },
            backtrace: Backtrace::capture(),
        }
    }

    /// Create a one-line error when a search query matches nothing.
    pub(crate) fn no_hits(query: impl Into<String>) -> Self {
        Self {
            kind: ErrorKind::NoHits {
                query: query.into(),
            },
            backtrace: Backtrace::capture(),
        }
    }

    /// Create a file error with a message that names the file and action.
    pub(crate) fn file(message: impl Into<String>) -> Self {
        Self {
            kind: ErrorKind::File {
                message: message.into(),
                source: None,
            },
            backtrace: Backtrace::capture(),
        }
    }

    /// Create a file error that also keeps the underlying I/O failure.
    pub(crate) fn file_io(message: impl Into<String>, source: io::Error) -> Self {
        Self {
            kind: ErrorKind::File {
                message: message.into(),
                source: Some(source),
            },
            backtrace: Backtrace::capture(),
        }
    }

    /// Return `true` when a guideline id or topic slug matched nothing.
    #[must_use]
    pub fn is_not_found(&self) -> bool {
        matches!(&self.kind, ErrorKind::NotFound { .. })
    }

    /// Return `true` when the error is a file read, write, or marker failure.
    #[must_use]
    pub fn is_file(&self) -> bool {
        matches!(&self.kind, ErrorKind::File { .. })
    }

    /// Return the suggested ids or topic slugs for a not-found query.
    #[must_use]
    pub fn suggestions(&self) -> &[String] {
        match &self.kind {
            ErrorKind::NotFound { suggestions, .. } => suggestions,
            ErrorKind::NoHits { .. } | ErrorKind::Serialize(_) | ErrorKind::File { .. } => &[],
        }
    }

    /// Return the process exit code for this error.
    #[must_use]
    pub fn exit_code(&self) -> u8 {
        match &self.kind {
            ErrorKind::NotFound { .. }
            | ErrorKind::NoHits { .. }
            | ErrorKind::Serialize(_)
            | ErrorKind::File { .. } => 1,
        }
    }
}

impl fmt::Display for CliError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.kind {
            ErrorKind::NotFound {
                query,
                scope,
                suggestions,
            } => match scope {
                NotFoundScope::Topic => {
                    write!(f, "topic not found: {query}")?;
                    if suggestions.is_empty() {
                        write!(f, "\nno close topics")?;
                    } else {
                        write!(f, "\nclosest topics: {}", suggestions.join(", "))?;
                    }
                }
                NotFoundScope::IdOrTopic => {
                    write!(f, "guideline or topic not found: {query}")?;
                    if suggestions.is_empty() {
                        write!(f, "\nno close ids or topics")?;
                    } else {
                        write!(f, "\nclosest ids or topics: {}", suggestions.join(", "))?;
                    }
                }
            },
            ErrorKind::NoHits { query } => {
                return write!(f, "no guidelines match: {query}");
            }
            ErrorKind::Serialize(error) => {
                write!(f, "cannot render JSON output: {error}")?;
            }
            ErrorKind::File { message, .. } => {
                f.write_str(message)?;
            }
        }
        if self.backtrace.status() == BacktraceStatus::Captured {
            write!(f, "\n{}", self.backtrace)?;
        }
        Ok(())
    }
}

impl std::error::Error for CliError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match &self.kind {
            ErrorKind::Serialize(error) => Some(error),
            ErrorKind::File {
                source: Some(error),
                ..
            } => Some(error),
            ErrorKind::NotFound { .. }
            | ErrorKind::NoHits { .. }
            | ErrorKind::File { source: None, .. } => None,
        }
    }
}

impl From<serde_json::Error> for CliError {
    fn from(error: serde_json::Error) -> Self {
        Self {
            kind: ErrorKind::Serialize(error),
            backtrace: Backtrace::capture(),
        }
    }
}
