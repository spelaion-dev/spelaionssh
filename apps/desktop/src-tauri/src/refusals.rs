//! Why the configuration did not save, move or delete a connection, as the page words it
//! (SSH-153): a typed reason with its values (the folder, the file, the id), never a sentence
//! in English. What the system said comes as its words (`detail`), shown as given.

use serde::Serialize;
use specta::Type;
use spelaionssh_config::{
    DeleteError, FolderRoot, IdProblem, LayerError, MoveError, SaveError, TrustError,
};

use crate::error::CommandError;
use crate::problems::FileProblemItem;

/// Why an id cannot be a connection's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum IdProblemItem {
    Empty,
    EmptyPart,
    DotName,
    BadCharacter,
    SpaceOrDot,
    Reserved,
    Underscore,
}

impl From<IdProblem> for IdProblemItem {
    fn from(problem: IdProblem) -> Self {
        match problem {
            IdProblem::Empty => Self::Empty,
            IdProblem::EmptyPart => Self::EmptyPart,
            IdProblem::DotName => Self::DotName,
            IdProblem::BadCharacter => Self::BadCharacter,
            IdProblem::SpaceOrDot => Self::SpaceOrDot,
            IdProblem::Reserved => Self::Reserved,
            IdProblem::Underscore => Self::Underscore,
        }
    }
}

/// Why the configuration refused to save, move or delete a connection. Nothing was written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum RefusalItem {
    /// The team folder is not open (it was closed meanwhile). Its root.
    FolderNotOpen { folder: String },
    /// The connection changed in its team folder since it was trusted: saving over it would
    /// accept a change nobody reviewed. Its file under `.spelaion/`.
    NeedsReview { item: String },
    /// A connection is already at that file.
    Taken { file: String },
    /// The id cannot be a connection's: which, and why.
    InvalidId { id: String, problem: IdProblemItem },
    /// The connection is written with a schema version this program does not write.
    WrongVersion { expected: u32, found: u32 },
    /// Its file as it is does not load, so it is not written over and nothing in it is lost.
    FileDoesNotLoad { problem: FileProblemItem },
    /// The trust file does not load, so nothing is written over it.
    TrustFileDoesNotLoad { problem: FileProblemItem },
    /// An item accepted is not as it was shown any more. Its file under `.spelaion/`.
    ChangedSinceShown { item: String },
    /// What would be written does not read back as what was saved: a fault of this program,
    /// refused rather than written. The file, and what the reader said.
    WouldNotReadBack { file: String, detail: String },
    /// The system refused to read or write a file: which, and the system's words.
    Io { file: String, detail: String },
}

fn root_text(root: &FolderRoot) -> String {
    root.as_path().to_string_lossy().into_owned()
}

fn file_text(file: &std::path::Path) -> String {
    file.display().to_string()
}

fn refused(reason: RefusalItem) -> CommandError {
    CommandError::Refused { reason }
}

/// What a command answers when the configuration did not save, move or delete a connection in
/// a layer. A team folder's state, and a connection that is not there, are variants of their
/// own, so the page says where to act; any other refusal is typed for the page to word.
pub fn layer_error(error: LayerError) -> CommandError {
    match error {
        LayerError::NotOpen(root) | LayerError::Trust(TrustError::NotOpen(root)) => {
            refused(RefusalItem::FolderNotOpen {
                folder: root_text(&root),
            })
        }
        LayerError::ReadOnly(root) => CommandError::TeamFolderReadOnly {
            folder: root_text(&root),
        },
        LayerError::Unreachable(root) => CommandError::TeamFolderUnreachable {
            folder: root_text(&root),
        },
        LayerError::Trust(TrustError::NotTrusted(root)) => CommandError::TeamFolderUntrusted {
            folder: root_text(&root),
        },
        LayerError::Trust(TrustError::Refused(problem)) => {
            refused(RefusalItem::TrustFileDoesNotLoad {
                problem: FileProblemItem::from(&problem),
            })
        }
        LayerError::Trust(TrustError::ChangedSinceShown { item }) => {
            refused(RefusalItem::ChangedSinceShown { item })
        }
        LayerError::Trust(TrustError::Io { file, source }) => refused(RefusalItem::Io {
            file: file_text(&file),
            detail: source.to_string(),
        }),
        LayerError::NeedsReview { item } => refused(RefusalItem::NeedsReview { item }),
        LayerError::Taken { file } | LayerError::Move(MoveError::Taken { file }) => {
            refused(RefusalItem::Taken {
                file: file_text(&file),
            })
        }
        LayerError::NotFound(_)
        | LayerError::Delete(DeleteError::NotFound { .. })
        | LayerError::Move(MoveError::NotFound { .. }) => CommandError::NotFound,
        LayerError::Save(SaveError::InvalidId { id, reason })
        | LayerError::Delete(DeleteError::InvalidId { id, reason })
        | LayerError::Move(MoveError::InvalidId { id, reason }) => {
            refused(RefusalItem::InvalidId {
                id,
                problem: reason.into(),
            })
        }
        LayerError::Save(SaveError::WrongVersion { found }) => refused(RefusalItem::WrongVersion {
            expected: spelaionssh_config::SCHEMA_VERSION,
            found,
        }),
        LayerError::Save(SaveError::Refused(problem)) => refused(RefusalItem::FileDoesNotLoad {
            problem: FileProblemItem::from(&problem),
        }),
        LayerError::Save(SaveError::WouldNotReadBack { file, detail }) => {
            refused(RefusalItem::WouldNotReadBack {
                file: file_text(&file),
                detail,
            })
        }
        LayerError::Save(SaveError::Io { file, source })
        | LayerError::Delete(DeleteError::Io { file, source })
        | LayerError::Move(MoveError::Io { file, source })
        | LayerError::Io { file, source } => refused(RefusalItem::Io {
            file: file_text(&file),
            detail: source.to_string(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use spelaionssh_config::{ConnectionId, ConnectionKey};

    use super::*;

    fn root() -> FolderRoot {
        FolderRoot::new(PathBuf::from("/teams/ops"))
    }

    /// Every refusal the configuration gives crosses as a variant with its values, and none as
    /// an English sentence: there is no `detail` but what the system or the reader said.
    #[test]
    fn each_refusal_is_a_variant_with_its_values() {
        let file = PathBuf::from("/p/servers/web.toml");
        let io = || std::io::Error::other("Access is denied. (os error 5)");
        let cases = [
            (
                LayerError::NotOpen(root()),
                refused(RefusalItem::FolderNotOpen {
                    folder: root_text(&root()),
                }),
            ),
            (
                LayerError::Trust(TrustError::NotTrusted(root())),
                CommandError::TeamFolderUntrusted {
                    folder: root_text(&root()),
                },
            ),
            (
                LayerError::NeedsReview {
                    item: "servers/web.toml".into(),
                },
                refused(RefusalItem::NeedsReview {
                    item: "servers/web.toml".into(),
                }),
            ),
            (
                LayerError::Move(MoveError::Taken { file: file.clone() }),
                refused(RefusalItem::Taken {
                    file: file_text(&file),
                }),
            ),
            (
                LayerError::Save(SaveError::InvalidId {
                    id: "con".into(),
                    reason: IdProblem::Reserved,
                }),
                refused(RefusalItem::InvalidId {
                    id: "con".into(),
                    problem: IdProblemItem::Reserved,
                }),
            ),
            (
                LayerError::Save(SaveError::WrongVersion { found: 9 }),
                refused(RefusalItem::WrongVersion {
                    expected: spelaionssh_config::SCHEMA_VERSION,
                    found: 9,
                }),
            ),
            (
                LayerError::Delete(DeleteError::Io {
                    file: file.clone(),
                    source: io(),
                }),
                refused(RefusalItem::Io {
                    file: file_text(&file),
                    detail: "Access is denied. (os error 5)".into(),
                }),
            ),
            (
                LayerError::NotFound(ConnectionKey {
                    folder: None,
                    id: ConnectionId::new("web"),
                }),
                CommandError::NotFound,
            ),
        ];
        for (error, expected) in cases {
            assert_eq!(layer_error(error), expected);
        }
    }

    /// A file that does not load is the same typed problem a broken file in the tree is.
    #[test]
    fn a_file_that_does_not_load_is_its_typed_problem() {
        let problem = spelaionssh_config::FileProblem {
            file: PathBuf::from("/p/servers/web.toml"),
            line: Some(2),
            column: Some(8),
            message: "invalid type: string \"x\", expected u16".into(),
            kind: spelaionssh_config::ProblemKind::Invalid,
            reason: Box::new(spelaionssh_config::ProblemReason::Toml {
                detail: "invalid type: string \"x\", expected u16".into(),
            }),
        };
        let CommandError::Refused {
            reason: RefusalItem::FileDoesNotLoad { problem: item },
        } = layer_error(LayerError::Save(SaveError::Refused(problem.clone())))
        else {
            panic!("not a file that does not load")
        };
        assert_eq!(item, FileProblemItem::from(&problem));
    }
}
