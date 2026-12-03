//! A file that does not load, as the page words it (SSH-153): where it is, and why as a typed
//! reason with its values, never a sentence in English. What the system or the TOML reader said
//! comes as their words (`detail`), shown as given.

use serde::Serialize;
use specta::Type;
use spelaionssh_config::{FileProblem, ProblemReason};

/// Why a file did not load.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ProblemReasonItem {
    CouldNotRead {
        detail: String,
    },
    FolderCouldNotRead {
        detail: String,
    },
    NameNotText,
    UnknownField {
        field: String,
    },
    MissingField {
        field: String,
    },
    Toml {
        detail: String,
    },
    MissingSchemaVersion {
        expected: u32,
    },
    NewerVersion {
        found: String,
        reads: u32,
    },
    WrongSchemaVersion {
        expected: u32,
        found: Option<String>,
    },
    Other {
        detail: String,
    },
}

/// A file that does not load: the file, its line and column when known (from 1), and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct FileProblemItem {
    pub file: String,
    pub line: Option<u32>,
    pub column: Option<u32>,
    pub reason: ProblemReasonItem,
}

fn small(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

impl From<&FileProblem> for FileProblemItem {
    fn from(problem: &FileProblem) -> Self {
        let reason = match problem.reason.as_ref() {
            ProblemReason::CouldNotRead { detail } => ProblemReasonItem::CouldNotRead {
                detail: detail.clone(),
            },
            ProblemReason::FolderCouldNotRead { detail } => ProblemReasonItem::FolderCouldNotRead {
                detail: detail.clone(),
            },
            ProblemReason::NameNotText => ProblemReasonItem::NameNotText,
            ProblemReason::UnknownField { field } => ProblemReasonItem::UnknownField {
                field: field.clone(),
            },
            ProblemReason::MissingField { field } => ProblemReasonItem::MissingField {
                field: field.clone(),
            },
            ProblemReason::Toml { detail } => ProblemReasonItem::Toml {
                detail: detail.clone(),
            },
            ProblemReason::MissingSchemaVersion { expected } => {
                ProblemReasonItem::MissingSchemaVersion {
                    expected: *expected,
                }
            }
            // A version number as text: it is shown, never computed with, and an i64 does not
            // cross to TypeScript as a number.
            ProblemReason::NewerVersion { found, reads } => ProblemReasonItem::NewerVersion {
                found: found.to_string(),
                reads: *reads,
            },
            ProblemReason::WrongSchemaVersion { expected, found } => {
                ProblemReasonItem::WrongSchemaVersion {
                    expected: *expected,
                    found: found.map(|found| found.to_string()),
                }
            }
            ProblemReason::Other { detail } => ProblemReasonItem::Other {
                detail: detail.clone(),
            },
        };
        Self {
            file: problem.file.display().to_string(),
            line: problem.line.map(small),
            column: problem.column.map(small),
            reason,
        }
    }
}
