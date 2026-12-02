//! A file that does not load: what is shown beside the rest, which still loads.

use std::fmt;
use std::ops::Range;
use std::path::{Path, PathBuf};

/// Why a file did not load.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProblemKind {
    /// It could not be read: a permission, a name that is not text, a folder that vanished.
    Unreadable,
    /// It is not a valid file of its kind: TOML syntax, an unknown field, a wrong value.
    Invalid,
    /// A newer version of SpelaionSSH wrote it (`schema_version` above what this one reads).
    /// It is refused, and never rewritten.
    NewerVersion { found: i64 },
}

/// A problem in one file, with its line and column when they are known, so the editor can
/// point at it. Its message never holds a value of the file that may be a secret: a password
/// written as text is named, never repeated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileProblem {
    pub file: PathBuf,
    /// 1-based.
    pub line: Option<usize>,
    /// 1-based, in characters.
    pub column: Option<usize>,
    pub message: String,
    pub kind: ProblemKind,
}

impl FileProblem {
    pub(crate) fn new(file: &Path, kind: ProblemKind, message: impl Into<String>) -> Self {
        Self {
            file: file.to_path_buf(),
            line: None,
            column: None,
            message: message.into(),
            kind,
        }
    }

    /// A problem at a byte range of the file's text.
    pub(crate) fn at(
        file: &Path,
        text: &str,
        span: Option<Range<usize>>,
        kind: ProblemKind,
        message: impl Into<String>,
    ) -> Self {
        let mut problem = Self::new(file, kind, message);
        if let Some(span) = span {
            let before = text.get(..span.start.min(text.len())).unwrap_or(text);
            problem.line = Some(before.matches('\n').count() + 1);
            problem.column = Some(before.rsplit('\n').next().map_or(0, |l| l.chars().count()) + 1);
        }
        problem
    }

    /// A TOML error, from its message and its position only: never the error's own display,
    /// which quotes the file's line, and that line may hold a secret written by mistake.
    pub(crate) fn from_toml(file: &Path, text: &str, error: &toml::de::Error) -> Self {
        Self::at(
            file,
            text,
            error.span(),
            ProblemKind::Invalid,
            error.message().trim_end(),
        )
    }
}

impl fmt::Display for FileProblem {
    /// `<file>:<line>:<column>: <message>`, as compilers write it.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.file.display())?;
        if let Some(line) = self.line {
            write!(f, ":{line}")?;
            if let Some(column) = self.column {
                write!(f, ":{column}")?;
            }
        }
        write!(f, ": {}", self.message)
    }
}

impl std::error::Error for FileProblem {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_position_is_counted_from_one() {
        let text = "a = 1\nbé = 2\n";
        let offset = text.find('=').unwrap();
        let problem = FileProblem::at(
            Path::new("x.toml"),
            text,
            Some(offset..offset + 1),
            ProblemKind::Invalid,
            "first",
        );
        assert_eq!((problem.line, problem.column), (Some(1), Some(3)));
        let offset = text.rfind('=').unwrap();
        let problem = FileProblem::at(
            Path::new("x.toml"),
            text,
            Some(offset..offset + 1),
            ProblemKind::Invalid,
            "second",
        );
        assert_eq!((problem.line, problem.column), (Some(2), Some(4)));
        assert_eq!(
            problem.to_string(),
            format!("{}:2:4: second", Path::new("x.toml").display())
        );
    }
}
