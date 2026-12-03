//! The `spelaionssh` binary: `check` for a team repository's CI, and `mcp` (SSH-61).
//!
//! `spelaionssh check [--strict] [<repository>]` validates the team folder (`.spelaion/`) of a
//! repository, the current directory by default. It reads only the repository: never the
//! personal folder, a secret or the keychain, and it needs no trust (ADR-014).
//!
//! Exit codes: 0 when it passes, 1 when it found an error (or, with `--strict`, a warning), 2
//! when it could not check (no team folder, a wrong argument).

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use spelaionssh_config::{CheckReport, Finding, check_team_folder};

const USAGE: &str = "\
Usage: spelaionssh check [--strict] [<repository>]
       spelaionssh mcp

`mcp` serves the connections you allowed agents to use to an MCP client, over standard input
and output. Every call is checked against your ssh/agents.toml and recorded in your audit; it
never asks you anything.

`check` checks the team folder (.spelaion/) of a repository, the current directory by default, as the
repository's CI and a pre-commit hook see it. It reads only the repository: not your personal
folder, not a secret, not the keychain.

Options:
  --strict    warnings fail the check too
  -h, --help  this help
  -V, --version";

/// What the command line asks for.
#[derive(Debug, PartialEq, Eq)]
enum Request {
    Check { strict: bool, root: PathBuf },
    Mcp,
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
        "{} and {} in {}",
        counted(report.servers, "server", "servers"),
        counted(report.profiles, "network profile", "network profiles"),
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
        for wrong in [
            &[][..],
            &["serve"][..],
            &["check", "--fix"][..],
            &["check", "a", "b"][..],
        ] {
            assert!(parse(&args(wrong)).is_err(), "{wrong:?}");
        }
    }
}
