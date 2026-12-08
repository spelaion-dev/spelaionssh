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
//! `spelaionssh import openssh [--write] [<config>]` (CONN-7, SSH-69) reads an OpenSSH client
//! configuration, `~/.ssh/config` by default, and says which servers and network profiles it
//! gives and everything it does not import. With `--write` it writes them into the personal
//! folder, under `openssh/`, keeping every file already there. Exit codes: 0 when it read the
//! file (and, with `--write`, wrote all it could), 1 when a file could not be written, 2 when
//! the file could not be read.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use spelaionssh_config::{
    CheckReport, Finding, OpenSshImport, check_team_folder, import_openssh, personal_folder,
    save_openssh_import,
};

/// Where an import goes: `servers/openssh/` and `tunnels/openssh/` of the personal folder.
const IMPORT_FOLDER: &str = "openssh";

const USAGE: &str = "\
Usage: spelaionssh check [--strict] [<repository>]
       spelaionssh mcp
       spelaionssh import openssh [--write] [<config>]

`mcp` serves the connections you allowed agents to use to an MCP client, over standard input
and output. Every call is checked against your ssh/agents.toml and recorded in your audit; it
never asks you anything.

`check` checks the team folder (.spelaion/) of a repository, the current directory by default, as the
repository's CI and a pre-commit hook see it. It reads only the repository: not your personal
folder, not a secret, not the keychain.

`import openssh` reads an OpenSSH client configuration, ~/.ssh/config by default, and says
which servers and network profiles it gives and everything it does not import. Nothing is
written without --write; then they go into your personal folder, under openssh/, and a file
already there is kept, never replaced.

Options:
  --strict    warnings fail the check too
  --write     write what `import openssh` found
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
    /// `None`: `~/.ssh/config`.
    ImportOpenSsh {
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
        return Err("say what to import: `spelaionssh import openssh`".into());
    };
    match what.as_str() {
        "openssh" => {}
        "-h" | "--help" => return Ok(Request::Help),
        other => return Err(format!("`{other}` cannot be imported yet: only `openssh`")),
    }
    let mut write = false;
    let mut file = None;
    for argument in rest {
        match argument.as_str() {
            "--write" => write = true,
            "-h" | "--help" => return Ok(Request::Help),
            option if option.starts_with('-') => {
                return Err(format!("`{option}` is not an option of `import openssh`"));
            }
            path => {
                if file.replace(PathBuf::from(path)).is_some() {
                    return Err("`import openssh` takes one file".into());
                }
            }
        }
    }
    Ok(Request::ImportOpenSsh { write, file })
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
        Ok(Request::Mcp) => mcp(),
        Ok(Request::ImportOpenSsh { write, file }) => import(write, file),
        Err(message) => {
            eprintln!("spelaionssh: {message}\n\n{USAGE}");
            ExitCode::from(2)
        }
    }
}

/// Serves MCP on standard input and output until the client goes away. Notes go to standard
/// error: standard output is the MCP stream.
fn mcp() -> ExitCode {
    let runtime = match tokio::runtime::Runtime::new() {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("spelaionssh mcp: could not start: {error}");
            return ExitCode::FAILURE;
        }
    };
    match runtime.block_on(spelaionssh_mcp::serve_stdio()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("spelaionssh mcp: {error}");
            ExitCode::FAILURE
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

fn import(write: bool, file: Option<PathBuf>) -> ExitCode {
    let Some(file) =
        file.or_else(|| std::env::home_dir().map(|home| home.join(".ssh").join("config")))
    else {
        eprintln!("spelaionssh import: there is no home folder: name the file");
        return ExitCode::from(2);
    };
    let text = match std::fs::read_to_string(&file) {
        Ok(text) => text,
        Err(error) => {
            eprintln!("spelaionssh import: {}: {error}", file.display());
            return ExitCode::from(2);
        }
    };
    let found = import_openssh(&text, IMPORT_FOLDER);
    print!("{}", described(&found, &file.display().to_string()));
    if !write {
        println!("nothing written: run again with --write to write them");
        return ExitCode::SUCCESS;
    }
    let Some(personal) = personal_folder() else {
        eprintln!("spelaionssh import: there is no personal folder");
        return ExitCode::from(2);
    };
    let done = save_openssh_import(&personal, &found);
    for path in &done.written {
        println!("written: {}", path.display());
    }
    for path in &done.kept {
        println!("kept, already there: {}", path.display());
    }
    for (path, why) in &done.failed {
        println!("not written: {}: {why}", path.display());
    }
    if done.failed.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// What an import found, as the command prints it: the servers, the profiles, the report.
fn described(found: &OpenSshImport, file: &str) -> String {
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
        let hops: Vec<&str> = profile
            .profile
            .hops
            .iter()
            .map(|hop| hop.host.as_str())
            .collect();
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
        "{}, {} and {} in {}",
        counted(report.servers, "server", "servers"),
        counted(report.profiles, "network profile", "network profiles"),
        counted(report.clusters, "cluster", "clusters"),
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
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|arg| (*arg).to_owned()).collect()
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
            Ok(Request::ImportOpenSsh {
                write: false,
                file: None
            })
        );
        assert_eq!(
            parse(&args(&["import", "openssh", "--write", "my-config"])),
            Ok(Request::ImportOpenSsh {
                write: true,
                file: Some(PathBuf::from("my-config"))
            })
        );
        for wrong in [
            &[][..],
            &["serve"][..],
            &["check", "--fix"][..],
            &["check", "a", "b"][..],
            &["import"][..],
            &["import", "putty"][..],
            &["import", "openssh", "a", "b"][..],
            &["import", "openssh", "--force"][..],
        ] {
            assert!(parse(&args(wrong)).is_err(), "{wrong:?}");
        }
    }
}
