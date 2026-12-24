//! A file that does not load, as the page words it (SSH-153): where it is, and why as a typed
//! reason with its values, never a sentence in English. What the system or the TOML reader said
//! comes as their words (`detail`), shown as given.

use serde::Serialize;
use specta::Type;
use spelaionssh_config::{FileProblem, MaskPatternFault, MaskPatternProblem, ProblemReason};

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
    /// The masking patterns of an environment type, which SpelaionDB reads: `number` counts
    /// them from 1, and `pattern` is one as it can be shown.
    MaskTooMany {
        type_id: String,
        max: u32,
    },
    MaskEmpty {
        type_id: String,
        number: u32,
    },
    MaskTooLong {
        type_id: String,
        number: u32,
        pattern: String,
        max: u32,
    },
    MaskHiddenCharacters {
        type_id: String,
        number: u32,
        pattern: String,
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
    /// Boxed, as the configuration has it: every command's error can hold one, and stays small.
    pub reason: Box<ProblemReasonItem>,
}

fn small(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

fn mask_pattern(MaskPatternProblem { type_id, fault }: MaskPatternProblem) -> ProblemReasonItem {
    match fault {
        MaskPatternFault::TooMany { max } => ProblemReasonItem::MaskTooMany {
            type_id,
            max: small(max),
        },
        MaskPatternFault::Empty { number } => ProblemReasonItem::MaskEmpty {
            type_id,
            number: small(number),
        },
        MaskPatternFault::TooLong {
            number,
            pattern,
            max,
        } => ProblemReasonItem::MaskTooLong {
            type_id,
            number: small(number),
            pattern,
            max: small(max),
        },
        MaskPatternFault::HiddenCharacters { number, pattern } => {
            ProblemReasonItem::MaskHiddenCharacters {
                type_id,
                number: small(number),
                pattern,
            }
        }
    }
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
            ProblemReason::Other { detail } => match MaskPatternProblem::of(problem) {
                Some(problem) => mask_pattern(problem),
                None => ProblemReasonItem::Other {
                    detail: detail.clone(),
                },
            },
        };
        Self {
            file: problem.file.display().to_string(),
            line: problem.line.map(small),
            column: problem.column.map(small),
            reason: Box::new(reason),
        }
    }
}

#[cfg(test)]
mod tests {
    use spelaionssh_config::Config;

    use super::*;

    /// Through the file, as the window gets it: the type and the pattern as values, and where.
    #[test]
    fn a_wrong_masking_pattern_reaches_the_window_as_values() {
        let long = "x".repeat(200);
        let dir = std::env::temp_dir().join(format!("spelaion-mask-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (patterns, expected) in [
            (
                "\"iban\", \"\"".to_owned(),
                ProblemReasonItem::MaskEmpty {
                    type_id: "live".into(),
                    number: 2,
                },
            ),
            (
                "\"a\\u200Bb\"".to_owned(),
                ProblemReasonItem::MaskHiddenCharacters {
                    type_id: "live".into(),
                    number: 1,
                    pattern: "a\\u{200b}b".into(),
                },
            ),
            (
                format!("\"{long}\""),
                ProblemReasonItem::MaskTooLong {
                    type_id: "live".into(),
                    number: 1,
                    pattern: format!("{}…", "x".repeat(40)),
                    max: 128,
                },
            ),
            (
                vec!["\"a\""; 101].join(", "),
                ProblemReasonItem::MaskTooMany {
                    type_id: "live".into(),
                    max: 100,
                },
            ),
        ] {
            std::fs::write(
                dir.join("connection-types.toml"),
                format!("schema_version = 1\n[types.live]\nmask_columns = [{patterns}]\n"),
            )
            .unwrap();
            let problems = Config::load(&dir, &[]).problems();
            let [problem] = problems.as_slice() else {
                panic!("{problems:?}");
            };
            let item = FileProblemItem::from(problem);
            assert_eq!((item.line, &*item.reason), (Some(3), &expected));
            assert!(item.file.ends_with("connection-types.toml"));
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
