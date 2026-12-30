//! The `spelaionssh` binary: `check` for a team repository's CI, `import openssh`, and `mcp`
//! (SSH-61).
//!
//! `spelaionssh check [--strict] [<repository>]` validates the team folder (`.spelaion/`) of a
//! repository, the current directory by default. It reads only the repository: never the
//! personal folder, a secret or the keychain, and it needs no trust (ADR-014).
//!
//! Exit codes: 0 when it passes, 1 when it found an error (or, with `--strict`, a warning), 2
//! when it could not check (no team folder, a wrong argument).
//!
//! `spelaionssh import openssh|putty|winsshterm [--write] [<file>]` (CONN-7, SSH-69, SSH-70)
//! reads another program's connections: an OpenSSH client configuration, `~/.ssh/config` by
//! default; PuTTY's saved sessions, a registry export (`.reg`) or their folder,
//! `~/.putty/sessions` by default away from Windows; WinSSHTerm's `connections.xml`. It says
//! which servers and network profiles they give and everything it does not import. With
//! `--write` it writes them into the personal folder, under a folder named after the program,
//! keeping every file already there; agent access or a password an earlier server left at the path
//! of a new one is removed first, and said (ADR-040). Exit codes: 0 when it read the source (and, with
//! `--write`, wrote all it could), 1 when a file could not be written, 2 when the source could
//! not be read.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use spelaionssh_config::{
    CheckReport, ConnectionImport, Finding, ImportWritten, LeftPassword, check_team_folder,
    import_openssh, import_putty, import_winsshterm, personal_folder, putty_sessions_from_dir,
    putty_sessions_from_reg,
};
use spelaionssh_core::secrets::SystemKeychain;

/// The program whose connections are imported. Each goes under a folder of its name in
/// `servers/` and `tunnels/` of the personal folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Source {
    OpenSsh,
    Putty,
    WinSshTerm,
}

impl Source {
    fn name(self) -> &'static str {
        match self {
            Self::OpenSsh => "openssh",
            Self::Putty => "putty",
            Self::WinSshTerm => "winsshterm",
        }
    }

    /// What is read when no file is named, under the home folder; `None` where it must be.
    fn default_file(self) -> Option<&'static [&'static str]> {
        match self {
            Self::OpenSsh => Some(&[".ssh", "config"]),
            Self::Putty if cfg!(windows) => None,
            Self::Putty => Some(&[".putty", "sessions"]),
            Self::WinSshTerm => Some(&["Documents", "WinSSHTerm", "config", "connections.xml"]),
        }
    }
}

const USAGE: &str = "\
Usage: spelaionssh check [--strict] [<repository>]
       spelaionssh mcp
       spelaionssh import openssh|putty|winsshterm [--write] [<file>]

`mcp` serves the connections you allowed agents to use to an MCP client, over standard input
and output. Every call is checked against your ssh/agents.toml and recorded in your audit. It
asks you nothing, except on the servers where you turned on approving agents' commands in the
app: there a running SpelaionSSH asks you to approve each one.

`check` checks the team folder (.spelaion/) of a repository, the current directory by default, as the
repository's CI and a pre-commit hook see it. It reads only the repository: not your personal
folder, not a secret, not the keychain.

`import` reads another program's connections and says which servers and network profiles they
give and everything it does not import:
  openssh     an OpenSSH client configuration, ~/.ssh/config by default
  putty       PuTTY's saved sessions: a registry export (.reg) of them, or their folder,
              ~/.putty/sessions by default away from Windows. On Windows, export PuTTY's
              Sessions key with the registry editor.
  winsshterm  WinSSHTerm's connections.xml, ~/Documents/WinSSHTerm/config/ by default
Nothing is written without --write; then they go into your personal folder, under a folder
named after the program, and a file already there is kept, never replaced. Agent access or a
password left where a new server goes by an earlier one is removed first, and it says so.

Options:
  --strict    warnings fail the check too
  --write     write what `import` found
  -h, --help  this help
  -V, --version";

/// What the command line asks for.
#[derive(Debug, PartialEq, Eq)]
enum Request {
    Check {
        strict: bool,
        root: PathBuf,
    },
    Mcp,
    /// `None`: the source's own place.
    Import {
        source: Source,
        write: bool,
        file: Option<PathBuf>,
    },
    Help,
    Version,
}

fn parse(arguments: &[String]) -> Result<Request, String> {
    let Some((command, rest)) = arguments.split_first() else {
        return Err("say what to do: `spelaionssh check` or `spelaionssh mcp`".into());
    };
    match command.as_str() {
        "-h" | "--help" | "help" => return Ok(Request::Help),
        "-V" | "--version" => return Ok(Request::Version),
        "check" => {}
        "mcp" => {
            return match rest.first() {
                None => Ok(Request::Mcp),
                Some(option) if option == "-h" || option == "--help" => Ok(Request::Help),
                Some(other) => Err(format!("`mcp` takes no argument, not `{other}`")),
            };
        }
        "import" => return parse_import(rest),
        other => {
            return Err(format!(
                "`{other}` is not a command: try `spelaionssh check`"
            ));
        }
    }
    let mut strict = false;
    let mut root = None;
    for argument in rest {
        match argument.as_str() {
            "--strict" => strict = true,
            "-h" | "--help" => return Ok(Request::Help),
            option if option.starts_with('-') => {
                return Err(format!("`{option}` is not an option of `check`"));
            }
            path => {
                if root.replace(PathBuf::from(path)).is_some() {
                    return Err("`check` takes one repository".into());
                }
            }
        }
    }
    Ok(Request::Check {
        strict,
        root: root.unwrap_or_else(|| PathBuf::from(".")),
    })
}

fn parse_import(arguments: &[String]) -> Result<Request, String> {
    let Some((what, rest)) = arguments.split_first() else {
        return Err(
            "say what to import: `spelaionssh import openssh`, `putty` or `winsshterm`".into(),
        );
    };
    let source = match what.as_str() {
        "openssh" => Source::OpenSsh,
        "putty" => Source::Putty,
        "winsshterm" => Source::WinSshTerm,
        "-h" | "--help" => return Ok(Request::Help),
        other => {
            return Err(format!(
                "`{other}` cannot be imported: `openssh`, `putty` or `winsshterm`"
            ));
        }
    };
    let command = format!("import {}", source.name());
    let mut write = false;
    let mut file = None;
    for argument in rest {
        match argument.as_str() {
            "--write" => write = true,
            "-h" | "--help" => return Ok(Request::Help),
            option if option.starts_with('-') => {
                return Err(format!("`{option}` is not an option of `{command}`"));
            }
            path => {
                if file.replace(PathBuf::from(path)).is_some() {
                    return Err(format!("`{command}` takes one file"));
                }
            }
        }
    }
    Ok(Request::Import {
        source,
        write,
        file,
    })
}

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    match parse(&arguments) {
        Ok(Request::Help) => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        Ok(Request::Version) => {
            println!("spelaionssh {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Ok(Request::Check { strict, root }) => check(&root, strict),
        Ok(Request::Mcp) => spelaionssh_mcp::run_stdio(spelaionssh_mcp::Program::CommandLine),
        Ok(Request::Import {
            source,
            write,
            file,
        }) => import(source, write, file),
        Err(message) => {
            eprintln!("spelaionssh: {message}\n\n{USAGE}");
            ExitCode::from(2)
        }
    }
}

fn check(root: &Path, strict: bool) -> ExitCode {
    let report = match check_team_folder(root) {
        Ok(report) => report,
        Err(error) => {
            eprintln!("spelaionssh check: {error}");
            return ExitCode::from(2);
        }
    };
    for finding in &report.findings {
        println!("{}", shown(finding, root));
    }
    println!("{}", summary(&report, strict));
    if report.fails(strict) {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

/// What `source` gives, read from `file`.
fn read_source(source: Source, file: &Path) -> Result<ConnectionImport, String> {
    let shown = |error: &dyn std::fmt::Display| format!("{}: {error}", file.display());
    let folder = source.name();
    match source {
        Source::OpenSsh => {
            let text = std::fs::read_to_string(file).map_err(|error| shown(&error))?;
            Ok(import_openssh(&text, folder))
        }
        Source::Putty => {
            let mut notes = Vec::new();
            let sessions = if file.is_dir() {
                putty_sessions_from_dir(file)
            } else {
                let bytes = std::fs::read(file).map_err(|error| shown(&error))?;
                putty_sessions_from_reg(&bytes, &mut notes)
            }
            .map_err(|error| shown(&error))?;
            let mut found = import_putty(&sessions, folder);
            notes.append(&mut found.notes);
            found.notes = notes;
            Ok(found)
        }
        Source::WinSshTerm => {
            let text = std::fs::read_to_string(file).map_err(|error| shown(&error))?;
            import_winsshterm(&text, folder).map_err(|error| shown(&error))
        }
    }
}

fn import(source: Source, write: bool, file: Option<PathBuf>) -> ExitCode {
    let default = || {
        let parts = source.default_file()?;
        let mut path = std::env::home_dir()?;
        path.extend(parts);
        Some(path)
    };
    let Some(file) = file.or_else(default) else {
        eprintln!(
            "spelaionssh import {}: name the file: a registry export of PuTTY's sessions",
            source.name()
        );
        return ExitCode::from(2);
    };
    let found = match read_source(source, &file) {
        Ok(found) => found,
        Err(message) => {
            eprintln!("spelaionssh import {}: {message}", source.name());
            return ExitCode::from(2);
        }
    };
    print!("{}", described(&found, &file.display().to_string()));
    if !write {
        println!("nothing written: run again with --write to write them");
        return ExitCode::SUCCESS;
    }
    let Some(personal) = personal_folder() else {
        eprintln!("spelaionssh import: there is no personal folder");
        return ExitCode::from(2);
    };
    let done = spelaionssh_core::import_connections(&personal, &found, &SystemKeychain);
    print!("{}", outcome(&done));
    if done.failed.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// How an import that wrote went, as the command prints it: each file, and what was left at the
/// paths of the new servers.
fn outcome(done: &ImportWritten) -> String {
    let mut text = String::new();
    for path in &done.written {
        text.push_str(&format!("written: {}\n", path.display()));
    }
    for path in &done.kept {
        text.push_str(&format!("kept, already there: {}\n", path.display()));
    }
    for (path, why) in &done.failed {
        text.push_str(&format!("not written: {}: {why}\n", path.display()));
    }
    for entry in &done.passwords_left {
        text.push_str(&format!(
            "the system keychain may still have a password of an earlier network profile at \
             {entry}: the one written asks for its own each time\n"
        ));
    }
    for at in &done.cleared {
        let id = at.path.id();
        if at.cleared.agents {
            text.push_str(&format!(
                "removed the agent access left by an earlier server at {id}\n"
            ));
        }
        match at.cleared.password {
            LeftPassword::None => {}
            LeftPassword::Removed => text.push_str(&format!(
                "removed the password left by an earlier server at {id}\n"
            )),
            LeftPassword::MayRemain => text.push_str(&format!(
                "the system keychain did not answer: a password left by an earlier server at {id} \
                 may still be there\n"
            )),
        }
    }
    text
}

/// What an import found, as the command prints it: the servers, the profiles, the report.
fn described(found: &ConnectionImport, file: &str) -> String {
    let mut text = String::new();
    for server in &found.servers {
        let via = match server.server.tunnel.as_deref() {
            Some("") | None => String::new(),
            Some(profile) => format!(" via {profile}"),
        };
        text.push_str(&format!(
            "server {} ({}){via}\n",
            server.id.as_str(),
            server.server.host
        ));
    }
    for profile in &found.profiles {
        let way = profile.profile.way_as_written();
        let hops: Vec<&str> = way.hops.iter().map(|hop| hop.host.as_str()).collect();
        text.push_str(&format!(
            "network profile {} ({})\n",
            profile.name,
            hops.join(" → ")
        ));
    }
    for note in &found.notes {
        text.push_str(&format!("not imported: {note}\n"));
    }
    text.push_str(&format!(
        "{file}: {} servers, {} network profiles, {} things not imported\n",
        found.servers.len(),
        found.profiles.len(),
        found.notes.len()
    ));
    text
}

/// A finding with its file relative to the repository, as a CI log and an editor read it.
fn shown(finding: &Finding, root: &Path) -> Finding {
    let mut finding = finding.clone();
    if let Ok(relative) = finding.file.strip_prefix(root) {
        finding.file = relative.to_path_buf();
    }
    finding
}

fn summary(report: &CheckReport, strict: bool) -> String {
    let counted =
        |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
    let what = format!(
        "{}, {}, {} and {} in {}",
        counted(report.servers, "server", "servers"),
        counted(report.profiles, "network profile", "network profiles"),
        counted(report.clusters, "cluster", "clusters"),
        counted(report.snippets, "snippet", "snippets"),
        report.folder.display()
    );
    match (report.errors(), report.warnings()) {
        (0, 0) => format!("checked {what}: no problems"),
        (errors, warnings) => {
            let verdict = if report.fails(strict) {
                "fails"
            } else {
                "passes"
            };
            let strictly = if strict && errors == 0 {
                " (--strict)"
            } else {
                ""
            };
            format!(
                "checked {what}: {}, {}; the check {verdict}{strictly}",
                counted(errors, "error", "errors"),
                counted(warnings, "warning", "warnings")
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::Mutex;

    use spelaionssh_config::{
        AgentChange, AgentSwitch, AgentTarget, AgentsWriteError, Cleared, ClearedAt, ConnectionId,
        ConnectionKey, ItemPath, change_agent_access,
    };
    use spelaionssh_core::Secret;
    use spelaionssh_core::secrets::{Keychain, KeychainError};

    use super::*;

    struct MemoryKeychain(Mutex<HashMap<String, String>>);

    impl Keychain for MemoryKeychain {
        fn available(&self) -> bool {
            true
        }
        fn get(&self, entry: &str) -> Result<Option<Secret>, KeychainError> {
            Ok(self.0.lock().unwrap().get(entry).cloned().map(Secret::new))
        }
        fn set(&self, entry: &str, secret: &Secret) -> Result<(), KeychainError> {
            let mut entries = self.0.lock().unwrap();
            entries.insert(entry.into(), secret.expose().into());
            Ok(())
        }
        fn delete(&self, entry: &str) -> Result<(), KeychainError> {
            self.0.lock().unwrap().remove(entry);
            Ok(())
        }
    }

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|arg| (*arg).to_owned()).collect()
    }

    /// Each fixture's import written, with a keychain in memory: the real one may hold passwords
    /// of the person running the tests at these very paths.
    #[test]
    fn what_is_written_kept_and_left_by_an_earlier_server_is_said() {
        let keychain = MemoryKeychain(Mutex::new(
            [("ssh~/openssh/db/password", "of-an-earlier-one")]
                .map(|(entry, value)| (entry.to_owned(), value.to_owned()))
                .into(),
        ));
        for (source, file, wrote) in [
            (Source::OpenSsh, "openssh/config", "servers/openssh/db.toml"),
            (
                Source::Putty,
                "putty/sessions.reg",
                "servers/putty/web-1.toml",
            ),
            (
                Source::WinSshTerm,
                "winsshterm/connections.xml",
                "servers/winsshterm/Production/db.toml",
            ),
        ] {
            let personal = spelaionssh_testing::folder();
            let db = AgentTarget::Server(ConnectionKey::personal(ConnectionId::new("openssh/db")));
            let change = AgentChange {
                switch: AgentSwitch::RunCommands,
                on: true,
            };
            change_agent_access::<AgentsWriteError>(personal.path(), &db, change, |_| Ok(()))
                .unwrap();
            let fixtures = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../crates/spelaionssh-config/tests/fixtures");
            let found = read_source(source, &fixtures.join(file)).unwrap();
            let files = found.servers.len() + found.profiles.len();

            let done = spelaionssh_core::import_connections(personal.path(), &found, &keychain);
            let said = outcome(&done);
            assert_eq!(said.matches("written: ").count(), files, "{said}");
            assert!(personal.path().join(wrote).is_file());
            let left = [
                "removed the agent access left by an earlier server at openssh/db\n",
                "removed the password left by an earlier server at openssh/db\n",
            ];
            for line in left {
                assert_eq!(said.contains(line), source == Source::OpenSsh, "{said}");
            }
            assert!(!said.contains("of-an-earlier-one"));

            // A second time, everything is there: kept, and nothing of it removed.
            let again = spelaionssh_core::import_connections(personal.path(), &found, &keychain);
            let said = outcome(&again);
            assert_eq!(
                said.matches("kept, already there: ").count(),
                files,
                "{said}"
            );
            assert_eq!(said.lines().count(), files, "{said}");
        }
        assert!(keychain.0.lock().unwrap().is_empty());
    }

    #[test]
    fn a_keychain_that_does_not_answer_is_said() {
        let done = ImportWritten {
            cleared: vec![ClearedAt {
                path: ItemPath::Server(ConnectionKey::personal(ConnectionId::new("putty/web"))),
                cleared: Cleared {
                    agents: false,
                    password: LeftPassword::MayRemain,
                },
            }],
            ..ImportWritten::default()
        };
        assert_eq!(
            outcome(&done),
            "the system keychain did not answer: a password left by an earlier server at \
             putty/web may still be there\n"
        );
    }

    #[test]
    fn the_command_line_is_read() {
        assert_eq!(
            parse(&args(&["check"])),
            Ok(Request::Check {
                strict: false,
                root: PathBuf::from(".")
            })
        );
        assert_eq!(
            parse(&args(&["check", "infra", "--strict"])),
            Ok(Request::Check {
                strict: true,
                root: PathBuf::from("infra")
            })
        );
        assert_eq!(parse(&args(&["--help"])), Ok(Request::Help));
        assert_eq!(parse(&args(&["check", "-h"])), Ok(Request::Help));
        assert_eq!(parse(&args(&["-V"])), Ok(Request::Version));
        assert_eq!(parse(&args(&["mcp"])), Ok(Request::Mcp));
        assert_eq!(parse(&args(&["mcp", "--help"])), Ok(Request::Help));
        assert!(parse(&args(&["mcp", "extra"])).is_err());
        assert_eq!(
            parse(&args(&["import", "openssh"])),
            Ok(Request::Import {
                source: Source::OpenSsh,
                write: false,
                file: None
            })
        );
        assert_eq!(
            parse(&args(&["import", "openssh", "--write", "my-config"])),
            Ok(Request::Import {
                source: Source::OpenSsh,
                write: true,
                file: Some(PathBuf::from("my-config"))
            })
        );
        assert_eq!(
            parse(&args(&["import", "putty", "sessions.reg"])),
            Ok(Request::Import {
                source: Source::Putty,
                write: false,
                file: Some(PathBuf::from("sessions.reg"))
            })
        );
        assert_eq!(
            parse(&args(&["import", "winsshterm", "--write"])),
            Ok(Request::Import {
                source: Source::WinSshTerm,
                write: true,
                file: None
            })
        );
        for wrong in [
            &[][..],
            &["serve"][..],
            &["check", "--fix"][..],
            &["check", "a", "b"][..],
            &["import"][..],
            &["import", "mremoteng"][..],
            &["import", "putty", "a", "b"][..],
            &["import", "openssh", "a", "b"][..],
            &["import", "openssh", "--force"][..],
        ] {
            assert!(parse(&args(wrong)).is_err(), "{wrong:?}");
        }
    }
}
