//! Why the configuration did not save, move or delete a connection, as the page words it
//! (SSH-153): a typed reason with its values (the folder, the file, the id), never a sentence
//! in English. What the system said comes as its words (`detail`), shown as given.

use serde::Serialize;
use specta::Type;
use spelaionssh_config::{
    ClusterKey, ConnectionKey, FolderError, FolderRoot, IdProblem, LayerError, LeftAccessError,
    SaveError, TrustError,
};

use spelaionssh_core::folders::FolderChangeError;
use spelaionssh_core::saved_secrets::ServerSaveError;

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
    Hidden,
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
            IdProblem::Hidden => Self::Hidden,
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
    /// What was typed cannot be a folder's name: which, and why (CONN-6).
    InvalidFolderName {
        name: String,
        problem: IdProblemItem,
    },
    /// The folder is not in the tree any more. Its path.
    FolderNotFound { path: String },
    /// There is already a folder there. Its path.
    FolderTaken { path: String },
    /// A folder cannot be moved into itself.
    FolderIntoItself,
    /// A link on the way to the folder, or in it: which.
    FolderHasLink { file: String },
    /// Clusters are reached through a server in the folder, by its path: their ids.
    FolderUsedByClusters { clusters: Vec<String> },
    /// The folder does not hold what the person was told: how much is in it now.
    FolderChanged { servers: u32, folders: u32 },
    /// Something is open of these servers in the folder: their ids.
    FolderInUse { servers: Vec<String> },
    /// Clusters are reached through the connection, by its path: their ids (CONN-6).
    UsedByClusters { clusters: Vec<String> },
    /// Something is open of the connection to move.
    InUse,
    /// What is at the path of agent access with no server is not as it was shown (ADR-040).
    LeftAccessChanged,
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
        LayerError::Taken { file } => refused(RefusalItem::Taken {
            file: file_text(&file),
        }),
        LayerError::NotFound(_) | LayerError::NotThere { .. } => CommandError::NotFound,
        LayerError::Agents(error) | LayerError::Trust(TrustError::Agents(error)) => {
            crate::reasons::not_saved(crate::reasons::agents_write(error))
        }
        LayerError::Save(SaveError::InvalidId { id, reason }) => refused(RefusalItem::InvalidId {
            id,
            problem: reason.into(),
        }),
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
        LayerError::Save(SaveError::Io { file, source }) | LayerError::Io { file, source } => {
            refused(RefusalItem::Io {
                file: file_text(&file),
                detail: source.to_string(),
            })
        }
    }
}

/// What a command answers when a server's changes were not saved.
pub fn server_save_error(error: ServerSaveError) -> CommandError {
    match error {
        ServerSaveError::Layer(error) => layer_error(error),
        ServerSaveError::Unknown { source, .. } => {
            crate::reasons::resolve(*source).into_error(crate::reasons::not_saved)
        }
        ServerSaveError::Changed { .. } => {
            crate::reasons::not_saved(crate::reasons::ReasonItem::ServerChanged)
        }
        ServerSaveError::PasswordLeft { source, .. } => {
            let why = Box::new(crate::reasons::keychain(source));
            crate::reasons::not_saved(crate::reasons::ReasonItem::ServerPasswordLeft { why })
        }
    }
}

/// What a command answers when a folder of the tree was not created, changed, moved, copied or
/// deleted.
pub fn folder_error(error: FolderError) -> CommandError {
    match error {
        FolderError::Layer(error) => layer_error(error),
        FolderError::InvalidName { name, reason } => refused(RefusalItem::InvalidFolderName {
            name,
            problem: reason.into(),
        }),
        FolderError::NotFound { path } => refused(RefusalItem::FolderNotFound { path }),
        FolderError::Taken { path } => refused(RefusalItem::FolderTaken { path }),
        FolderError::IntoItself => refused(RefusalItem::FolderIntoItself),
        FolderError::Link { file } => refused(RefusalItem::FolderHasLink {
            file: file_text(&file),
        }),
        FolderError::UsedByClusters { clusters } => refused(RefusalItem::FolderUsedByClusters {
            clusters: cluster_ids(clusters),
        }),
        FolderError::Agents(error) => {
            crate::reasons::not_saved(crate::reasons::agents_write(error))
        }
        FolderError::Changed { now } => refused(RefusalItem::FolderChanged {
            servers: count(now.servers),
            folders: count(now.folders),
        }),
    }
}

/// [`folder_error`], with what only the core refuses.
pub fn folder_change_error(error: FolderChangeError) -> CommandError {
    match error {
        FolderChangeError::Folder(error) => folder_error(error),
        FolderChangeError::InUse { servers } => refused(RefusalItem::FolderInUse {
            servers: ids(&servers),
        }),
    }
}

/// [`folder_change_error`], for one connection moved or deleted.
pub fn server_change_error(error: FolderChangeError) -> CommandError {
    match error {
        FolderChangeError::Folder(FolderError::UsedByClusters { clusters }) => {
            refused(RefusalItem::UsedByClusters {
                clusters: cluster_ids(clusters),
            })
        }
        FolderChangeError::InUse { .. } => refused(RefusalItem::InUse),
        FolderChangeError::Folder(error) => folder_error(error),
    }
}

/// What the Security page answers when access left where there is no server was not removed.
pub fn left_access_error(error: LeftAccessError) -> CommandError {
    match error {
        LeftAccessError::ChangedSinceShown => refused(RefusalItem::LeftAccessChanged),
        LeftAccessError::Agents(error) => {
            crate::reasons::not_saved(crate::reasons::agents_write(error))
        }
    }
}

fn cluster_ids(clusters: Vec<ClusterKey>) -> Vec<String> {
    clusters
        .into_iter()
        .map(|ClusterKey { id, .. }| id)
        .collect()
}

/// The servers' ids, for the page to name them.
pub fn ids(servers: &[ConnectionKey]) -> Vec<String> {
    servers.iter().map(|key| key.id.to_string()).collect()
}

/// How many, for the page: far below the limit in any tree.
pub fn count(many: usize) -> u32 {
    u32::try_from(many).unwrap_or(u32::MAX)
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
                LayerError::Taken { file: file.clone() },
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
                LayerError::Io {
                    file: file.clone(),
                    source: io(),
                },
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

    /// A folder's refusals cross the same way (CONN-6): each names what stops it.
    #[test]
    fn each_refusal_of_a_folder_is_a_variant_with_its_values() {
        let db = ConnectionKey::personal(ConnectionId::new("lab/db"));
        let cases = [
            (
                FolderError::InvalidName {
                    name: "../up".into(),
                    reason: IdProblem::BadCharacter,
                },
                RefusalItem::InvalidFolderName {
                    name: "../up".into(),
                    problem: IdProblemItem::BadCharacter,
                },
            ),
            (
                FolderError::Taken { path: "lab".into() },
                RefusalItem::FolderTaken { path: "lab".into() },
            ),
            (FolderError::IntoItself, RefusalItem::FolderIntoItself),
            (
                FolderError::UsedByClusters {
                    clusters: vec![ClusterKey {
                        folder: None,
                        id: "shop".into(),
                    }],
                },
                RefusalItem::FolderUsedByClusters {
                    clusters: vec!["shop".into()],
                },
            ),
            (
                FolderError::Changed {
                    now: spelaionssh_config::FolderContents {
                        servers: 3,
                        folders: 1,
                    },
                },
                RefusalItem::FolderChanged {
                    servers: 3,
                    folders: 1,
                },
            ),
        ];
        for (error, expected) in cases {
            assert_eq!(folder_error(error), refused(expected));
        }
        assert_eq!(
            folder_change_error(FolderChangeError::InUse { servers: vec![db] }),
            refused(RefusalItem::FolderInUse {
                servers: vec!["lab/db".into()],
            })
        );
        assert_eq!(
            folder_error(FolderError::Layer(LayerError::ReadOnly(root()))),
            CommandError::TeamFolderReadOnly {
                folder: root_text(&root()),
            }
        );
    }

    /// One connection's say it of the connection, never of a folder.
    #[test]
    fn a_refusal_of_one_connection_does_not_speak_of_a_folder() {
        let used = FolderError::UsedByClusters {
            clusters: vec![ClusterKey {
                folder: None,
                id: "shop".into(),
            }],
        };
        assert_eq!(
            server_change_error(FolderChangeError::Folder(used)),
            refused(RefusalItem::UsedByClusters {
                clusters: vec!["shop".into()],
            })
        );
        let web = ConnectionKey::personal(ConnectionId::new("web"));
        assert_eq!(
            server_change_error(FolderChangeError::InUse { servers: vec![web] }),
            refused(RefusalItem::InUse)
        );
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
