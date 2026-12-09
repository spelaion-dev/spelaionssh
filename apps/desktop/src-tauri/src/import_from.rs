//! "Import from OpenSSH…", "Import from PuTTY…" and "Import from WinSSHTerm…" (CONN-7,
//! SSH-167, SSH-70): another program's connections, read by the configuration
//! (`import_openssh`, `import_putty`, `import_winsshterm`), previewed in the window before
//! anything is written, and written under the personal folder's folder of that program on
//! request (`save_import`), keeping every file that is already there. The rules are the
//! configuration's.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use specta::Type;
use spelaionssh_config::{
    ConnectionImport, PuttySessionsError, RegistryExportProblem, WinSshTermError, import_openssh,
    import_putty, import_winsshterm, personal_folder, putty_sessions_from_dir,
    putty_sessions_from_reg, save_import,
};
use spelaionssh_desktop_macros::command;

use crate::error::{CmdResult, CommandError};

/// The program whose connections are imported.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ImportSourceItem {
    /// An OpenSSH client configuration, `~/.ssh/config` by default.
    Openssh,
    /// PuTTY's saved sessions: a registry export (`.reg`) of them, or their folder
    /// (`~/.putty/sessions` by default, away from Windows).
    Putty,
    /// WinSSHTerm's `connections.xml`.
    Winsshterm,
}

impl ImportSourceItem {
    /// The folder the servers and profiles go in, under `servers/` and `tunnels/`, as the
    /// command line's `spelaionssh import` writes them.
    fn folder(self) -> &'static str {
        match self {
            Self::Openssh => "openssh",
            Self::Putty => "putty",
            Self::Winsshterm => "winsshterm",
        }
    }

    /// What is read when no path is given, from the home folder; `None` where the person
    /// must name it.
    fn default_path(self) -> Option<&'static str> {
        match self {
            Self::Openssh => Some("~/.ssh/config"),
            // On Windows PuTTY keeps them in the registry, which is read only through an
            // export of it.
            Self::Putty if cfg!(windows) => None,
            Self::Putty => Some("~/.putty/sessions"),
            Self::Winsshterm => Some("~/Documents/WinSSHTerm/config/connections.xml"),
        }
    }
}

/// A server the source gives.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ImportServerItem {
    /// Its id: the file it is written to, under `servers/`.
    pub id: String,
    /// Its name in the source.
    pub alias: String,
    /// The source's line it starts on, when the source has lines.
    pub line: Option<u32>,
    pub host: String,
    pub user: Option<String>,
    pub port: Option<u16>,
    /// The network profile it goes through; `null` for none.
    pub profile: Option<String>,
}

/// A network profile the source's jump servers or proxies give.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ImportProfileItem {
    pub name: String,
    /// Its hops' hosts, in order, after its proxy's when it has one.
    pub hops: Vec<String>,
}

/// Something not imported, with its line when it has one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ImportNoteItem {
    pub line: Option<u32>,
    pub host: Option<String>,
    pub message: String,
}

/// What an import would write, before anything is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ImportPreviewItem {
    /// The file or folder read, as a path of this computer.
    pub file: String,
    /// The folder they are written under, in `servers/` and `tunnels/`.
    pub folder: String,
    pub servers: Vec<ImportServerItem>,
    pub profiles: Vec<ImportProfileItem>,
    pub notes: Vec<ImportNoteItem>,
}

/// What an import wrote.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ImportWrittenItem {
    /// The folder they were written under, in `servers/` and `tunnels/`.
    pub folder: String,
    pub written: Vec<String>,
    /// Already there: kept, never replaced.
    pub kept: Vec<String>,
    pub failed: Vec<ImportFailedItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ImportFailedItem {
    pub path: String,
    pub message: String,
}

fn line(number: usize) -> u32 {
    u32::try_from(number).unwrap_or(u32::MAX)
}

/// `path` as typed (`~/` is the home folder), or the source's default when empty.
fn chosen(source: ImportSourceItem, path: &str) -> CmdResult<PathBuf> {
    let path = path.trim();
    let path = if path.is_empty() {
        source.default_path().ok_or_else(|| {
            crate::reasons::unreadable(crate::reasons::ReasonItem::PuttyNeedsExport)
        })?
    } else {
        path
    };
    Ok(
        match (
            path.strip_prefix("~/").or_else(|| path.strip_prefix("~\\")),
            std::env::home_dir(),
        ) {
            (Some(rest), Some(home)) => home.join(rest),
            _ => PathBuf::from(path),
        },
    )
}

/// Why a file is not what an import reads, for the window to say in its language. What the
/// system or the XML reader said stays in its own words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ImportProblemItem {
    /// It does not start as a registry export does.
    NotARegistryExport,
    /// A line of the registry export, counted from 1, and what is wrong with it.
    RegistryLine {
        line: u32,
        problem: RegistryLineItem,
    },
    /// A file of PuTTY's folder of sessions could not be read.
    Unreadable { detail: String },
    /// It is not XML: what the XML reader said.
    NotXml { detail: String },
    /// It is XML, but its root is not WinSSHTerm's.
    NotWinSshTerm { root: String },
}

/// What is wrong with a line of a registry export.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum RegistryLineItem {
    NotUtf16,
    KeyNotClosed { text: String },
    NotAValue,
    StringNotEnded { name: String },
    NotADword { name: String },
}

impl From<RegistryExportProblem> for RegistryLineItem {
    fn from(problem: RegistryExportProblem) -> Self {
        match problem {
            RegistryExportProblem::NotUtf16 => Self::NotUtf16,
            RegistryExportProblem::KeyNotClosed { line } => Self::KeyNotClosed { text: line },
            RegistryExportProblem::NotAValue => Self::NotAValue,
            RegistryExportProblem::StringNotEnded { name } => Self::StringNotEnded { name },
            RegistryExportProblem::NotADword { name } => Self::NotADword { name },
        }
    }
}

impl From<PuttySessionsError> for ImportProblemItem {
    fn from(error: PuttySessionsError) -> Self {
        match error {
            PuttySessionsError::NotARegistryExport => Self::NotARegistryExport,
            PuttySessionsError::RegistryExport { line: at, problem } => Self::RegistryLine {
                line: line(at),
                problem: problem.into(),
            },
            PuttySessionsError::Unreadable { message, .. } => Self::Unreadable { detail: message },
        }
    }
}

impl From<WinSshTermError> for ImportProblemItem {
    fn from(error: WinSshTermError) -> Self {
        match error {
            WinSshTermError::NotXml(detail) => Self::NotXml { detail },
            WinSshTermError::NotWinSshTerm(root) => Self::NotWinSshTerm { root },
        }
    }
}

fn not_importable(file: &Path, problem: ImportProblemItem) -> CommandError {
    crate::reasons::unreadable(crate::reasons::ReasonItem::NotImportable {
        file: file.display().to_string(),
        problem,
    })
}

fn read(source: ImportSourceItem, file: &Path) -> CmdResult<ConnectionImport> {
    let io = |error: std::io::Error| crate::reasons::unreadable(crate::reasons::io(file, &error));
    let folder = source.folder();
    match source {
        ImportSourceItem::Openssh => {
            let text = std::fs::read_to_string(file).map_err(io)?;
            Ok(import_openssh(&text, folder))
        }
        ImportSourceItem::Putty => {
            let mut notes = Vec::new();
            let sessions = if file.is_dir() {
                putty_sessions_from_dir(file)
            } else {
                let bytes = std::fs::read(file).map_err(io)?;
                putty_sessions_from_reg(&bytes, &mut notes)
            };
            let sessions = sessions.map_err(|error| match &error {
                PuttySessionsError::Unreadable { path, .. } => {
                    not_importable(&path.clone(), error.into())
                }
                PuttySessionsError::NotARegistryExport
                | PuttySessionsError::RegistryExport { .. } => not_importable(file, error.into()),
            })?;
            let mut found = import_putty(&sessions, folder);
            notes.append(&mut found.notes);
            found.notes = notes;
            Ok(found)
        }
        ImportSourceItem::Winsshterm => {
            let text = std::fs::read_to_string(file).map_err(io)?;
            import_winsshterm(&text, folder).map_err(|error| not_importable(file, error.into()))
        }
    }
}

fn preview(file: &Path, folder: &str, found: &ConnectionImport) -> ImportPreviewItem {
    ImportPreviewItem {
        file: file.display().to_string(),
        folder: folder.to_owned(),
        servers: found
            .servers
            .iter()
            .map(|server| ImportServerItem {
                id: server.id.as_str().to_owned(),
                alias: server.alias.clone(),
                line: server.line.map(line),
                host: server.server.host.clone(),
                user: server.server.user.clone(),
                port: server.server.port,
                profile: server
                    .server
                    .tunnel
                    .clone()
                    .filter(|profile| !profile.is_empty()),
            })
            .collect(),
        profiles: found
            .profiles
            .iter()
            .map(|profile| ImportProfileItem {
                name: profile.name.clone(),
                hops: profile
                    .profile
                    .proxy
                    .iter()
                    .map(|proxy| proxy.host.clone())
                    .chain(profile.profile.hops.iter().map(|hop| hop.host.clone()))
                    .collect(),
            })
            .collect(),
        notes: found
            .notes
            .iter()
            .map(|note| ImportNoteItem {
                line: note.line.map(line),
                host: note.host.clone(),
                message: note.message.clone(),
            })
            .collect(),
    }
}

/// What importing `path` of `source` (its default when empty) would write, and the report of
/// what it would not import. Nothing is written.
#[command]
pub async fn import_preview(
    source: ImportSourceItem,
    path: String,
) -> CmdResult<ImportPreviewItem> {
    let file = chosen(source, &path)?;
    let found = read(source, &file)?;
    Ok(preview(&file, source.folder(), &found))
}

/// Imports `path` of `source` (read again, as it is now) into the personal folder: the servers
/// under `servers/<source>/`, the profiles under `tunnels/<source>/`. A file already there is
/// kept.
#[command]
pub async fn import_write(source: ImportSourceItem, path: String) -> CmdResult<ImportWrittenItem> {
    let file = chosen(source, &path)?;
    let found = read(source, &file)?;
    let personal = personal_folder().ok_or(CommandError::NoPersonalFolder)?;
    let done = save_import(&personal, &found);
    let shown = |paths: Vec<PathBuf>| paths.iter().map(|p| p.display().to_string()).collect();
    Ok(ImportWrittenItem {
        folder: source.folder().to_owned(),
        written: shown(done.written),
        kept: shown(done.kept),
        failed: done
            .failed
            .into_iter()
            .map(|(path, message)| ImportFailedItem {
                path: path.display().to_string(),
                message,
            })
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn problem_of(source: ImportSourceItem, bytes: &[u8]) -> ImportProblemItem {
        use std::sync::atomic::{AtomicU32, Ordering};
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let file = std::env::temp_dir().join(format!(
            "spelaion-import-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::write(&file, bytes).unwrap();
        let result = read(source, &file);
        std::fs::remove_file(&file).unwrap();
        match result {
            Err(CommandError::Unreadable {
                reason:
                    crate::reasons::ReasonItem::NotImportable {
                        file: named,
                        problem,
                    },
            }) => {
                assert_eq!(named, file.display().to_string());
                problem
            }
            Err(other) => panic!("{other:?}"),
            Ok(_) => panic!("imported"),
        }
    }

    #[test]
    fn a_file_that_is_not_the_source_s_says_why_as_a_value_not_an_english_sentence() {
        assert_eq!(
            problem_of(ImportSourceItem::Putty, b"<WinSSHTerm Version='1'/>"),
            ImportProblemItem::NotARegistryExport
        );
        assert_eq!(
            problem_of(
                ImportSourceItem::Putty,
                b"REGEDIT4\n\n[HKEY_CURRENT_USER\\Software\\SimonTatham\\PuTTY\\Sessions\\web]\n\"PortNumber\"=dword:zz\n"
            ),
            ImportProblemItem::RegistryLine {
                line: 4,
                problem: RegistryLineItem::NotADword {
                    name: "PortNumber".into()
                }
            }
        );
        assert_eq!(
            problem_of(ImportSourceItem::Winsshterm, b"<Connections/>"),
            ImportProblemItem::NotWinSshTerm {
                root: "Connections".into()
            }
        );
        assert!(matches!(
            problem_of(
                ImportSourceItem::Winsshterm,
                b"Windows Registry Editor Version 5.00"
            ),
            ImportProblemItem::NotXml { .. }
        ));
    }

    #[test]
    fn the_preview_names_servers_profiles_and_what_is_not_imported_by_line() {
        let found = import_openssh(
            "Host bastion\n  HostName b.example\n  User ops\n\nHost web\n  HostName w.example\n  \
             ProxyJump bastion\n  Port 2222\n  Compression yes\n\nMatch host *\n  User x\n",
            "openssh",
        );
        let shown = preview(&PathBuf::from("/home/ana/.ssh/config"), "openssh", &found);
        let web = shown
            .servers
            .iter()
            .find(|server| server.alias == "web")
            .expect("web");
        assert_eq!(web.host, "w.example");
        assert_eq!(web.port, Some(2222));
        assert_eq!(web.line, Some(5));
        assert!(web.profile.is_some(), "{web:?}");
        assert_eq!(shown.profiles.len(), 1);
        assert_eq!(shown.profiles[0].hops, ["b.example"]);
        assert!(
            shown.notes.iter().any(|note| note.line == Some(9)),
            "{:?}",
            shown.notes
        );
    }

    #[test]
    fn a_profiles_proxy_comes_before_its_hops_in_the_preview() {
        let reg = "Windows Registry Editor Version 5.00\n\n\
                   [HKEY_CURRENT_USER\\Software\\SimonTatham\\PuTTY\\Sessions\\app]\n\
                   \"HostName\"=\"app.example.test\"\n\"ProxyMethod\"=dword:00000002\n\
                   \"ProxyHost\"=\"socks.example.test\"\n";
        let sessions = putty_sessions_from_reg(reg.as_bytes(), &mut Vec::new()).unwrap();
        let found = import_putty(&sessions, "putty");
        let shown = preview(&PathBuf::from("sessions.reg"), "putty", &found);
        assert_eq!(shown.profiles[0].hops, ["socks.example.test"]);
        assert_eq!(shown.servers[0].line, Some(3));
    }

    #[test]
    fn without_a_path_each_source_reads_its_own_place() {
        let home = std::env::home_dir().expect("home");
        assert_eq!(
            chosen(ImportSourceItem::Openssh, " ").unwrap(),
            home.join(".ssh/config")
        );
        assert_eq!(
            chosen(ImportSourceItem::Winsshterm, "").unwrap(),
            home.join("Documents/WinSSHTerm/config/connections.xml")
        );
        // On Windows PuTTY's sessions are in the registry: the person exports them.
        assert_eq!(chosen(ImportSourceItem::Putty, "").is_err(), cfg!(windows));
        assert_eq!(
            chosen(ImportSourceItem::Putty, "/x/sessions.reg").unwrap(),
            PathBuf::from("/x/sessions.reg")
        );
    }
}
