//! A server's start directory (TERM-10, SSH-120): `[session] start_directory`, where its shell
//! starts and its file explorer opens.
//!
//! SSH has no request for a starting directory. The session's own channel runs a fixed script
//! instead of asking for the login shell: it changes to the directory, written as one quoted
//! word, and replaces itself with the account's login shell (ADR-022, parts 1 and 4). Before
//! that, on channels of their own, the core sends the fixed probe of the server's shell and then
//! `cd` alone, so a shell that would read the quoted word otherwise gets nothing of it, and a
//! directory that cannot be entered is known before the shell starts: the session then opens
//! in the home directory, as without the field, and says why. Nothing is typed into the shell.


use crate::event::StartDirectoryProblem;
use crate::files::{RemotePath, SHELL_PROBE, quote, reads_quotes_as_posix};
use crate::routes::OwnConnection;

/// How long each question to the server (the probe, then `cd`) may take.
const ANSWER_LIMIT: std::time::Duration = std::time::Duration::from_secs(15);

/// The directory as written, as a path the server reads from the home directory: `~` is the
/// home directory itself (`.`), `~/` at the start stands for it, and anything else is used as
/// written (absolute, or relative to the home directory, where SFTP and a command start).
pub fn path_of(written: &str) -> RemotePath {
    let relative = match written.strip_prefix('~') {
        Some("") => ".",
        Some(rest) if rest.starts_with('/') => match rest.trim_start_matches('/') {
            "" => ".",
            rest => rest,
        },
        Some(_) | None => written,
    };
    RemotePath::from(relative)
}

/// What checks that the directory can be entered: `cd` alone, its exit status the answer.
fn check_command(path: &RemotePath) -> Option<String> {
    Some(format!("cd -- {}", quote(path).ok()?))
}

/// What the session's channel runs instead of asking for the shell: the directory, then the
/// account's login shell in its place (`$SHELL`, set by the server from the account; `sh` where
/// it is not). A directory gone since it was checked leaves the shell in the home directory.
fn shell_command(path: &RemotePath) -> Option<String> {
    Some(format!(
        "cd -- {} 2>/dev/null; exec \"${{SHELL:-/bin/sh}}\" -l",
        quote(path).ok()?
    ))
}

/// The command the session's channel runs to start its shell in `written`, once the server's
/// shell has answered the probe as a POSIX shell does and `cd` has entered it, each on a
/// channel of `connection` of its own. Otherwise why not: the session then starts the shell as
/// usual, in the home directory.
pub(crate) async fn shell_in(
    connection: &OwnConnection,
    written: &str,
) -> Result<String, StartDirectoryProblem> {
    let path = path_of(written);
    let (Some(check), Some(shell)) = (check_command(&path), shell_command(&path)) else {
        return Err(StartDirectoryProblem::Unwritable);
    };
    let probe = crate::containers::exec_within(connection, SHELL_PROBE, ANSWER_LIMIT)
        .await
        .ok_or(StartDirectoryProblem::NoAnswer)?;
    if !reads_quotes_as_posix(probe.status.unwrap_or(u32::MAX), &probe.stdout) {
        return Err(StartDirectoryProblem::ShellNotPosix);
    }
    let checked = crate::containers::exec_within(connection, &check, ANSWER_LIMIT)
        .await
        .ok_or(StartDirectoryProblem::NoAnswer)?;
    match checked.status {
        Some(0) => Ok(shell),
        Some(_) | None => Err(StartDirectoryProblem::Missing {
            detail: crate::containers::first_line(&checked.stderr),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_home_directory_is_written_as_the_server_reads_it() {
        for (written, path) in [
            ("~", "."),
            ("~/", "."),
            ("~//", "."),
            ("~/src/app", "src/app"),
            ("~//src", "src"),
            ("/srv/app", "/srv/app"),
            ("src", "src"),
            ("~other/x", "~other/x"),
            ("a dir/it's", "a dir/it's"),
        ] {
            assert_eq!(path_of(written), RemotePath::from(path), "{written}");
        }
    }

    #[test]
    fn the_directory_is_one_quoted_word_after_the_end_of_the_options() {
        let path = RemotePath::from("a b/it's; touch pwned-$(id -u) #");
        assert_eq!(
            check_command(&path).unwrap(),
            r"cd -- 'a b/it'\''s; touch pwned-$(id -u) #'"
        );
        assert_eq!(
            shell_command(&path).unwrap(),
            r#"cd -- 'a b/it'\''s; touch pwned-$(id -u) #' 2>/dev/null; exec "${SHELL:-/bin/sh}" -l"#
        );
    }

    #[test]
    fn a_path_that_cannot_be_quoted_is_never_sent() {
        let path = RemotePath::new(b"/a\0b".to_vec());
        assert_eq!(check_command(&path), None);
        assert_eq!(shell_command(&path), None);
        let path = RemotePath::new(vec![b'/', 0xff]);
        assert_eq!(check_command(&path), None);
    }
}
