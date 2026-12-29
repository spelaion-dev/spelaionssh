//! Following the terminal (SSH-58, FILE-7, SSH-279): the snippet that makes a shell report its
//! directory (OSC 7) before each prompt, and adding it to the login user's startup file over the
//! file channel, on the person's click. Nothing is typed into a terminal and no command is sent
//! for it: the file is read, the snippet appended between two marker lines, and the whole file
//! written back as the explorer writes one ([`Files::upload`]: a temporary name, then a rename
//! over it), its permission bits put back.

use super::{Change, EntryKind, Files, FilesError, RemotePath, Whose, Work};

/// The first marker line around the snippet in a startup file: while it is there, nothing is
/// added again.
pub const BEGIN_MARKER: &str = "# >>> SpelaionSSH: follow the terminal (OSC 7) >>>";
/// The last marker line around the snippet.
pub const END_MARKER: &str = "# <<< SpelaionSSH: follow the terminal (OSC 7) <<<";

/// The permission bits of a startup file the snippet creates.
const NEW_FILE_MODE: u32 = 0o644;

/// A shell the snippet is given for, and the startup file it is added to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartupShell {
    Bash,
    Zsh,
    /// A POSIX `sh`: BusyBox ash, dash, ksh.
    Sh,
}

impl StartupShell {
    /// The startup file's name in the home folder: `.bashrc`, `.zshrc` or `.profile`.
    pub fn file_name(self) -> &'static str {
        match self {
            StartupShell::Bash => ".bashrc",
            StartupShell::Zsh => ".zshrc",
            StartupShell::Sh => ".profile",
        }
    }

    /// The startup file as a person reads it: `~/.bashrc`.
    pub fn file_shown(self) -> String {
        format!("~/{}", self.file_name())
    }

    /// What makes the shell report its directory before each prompt: OSC 7, its path escaped as
    /// a URL's (bash, zsh) or as it is (sh: BusyBox ash, ksh). Checked in bash 5, zsh 5 and
    /// BusyBox ash with a name holding a space, a quote, a `%` and a letter outside ASCII.
    pub fn snippet(self) -> &'static str {
        match self {
            StartupShell::Bash => concat!(
                "__spelaion_cwd() {\n",
                "  local LC_ALL=C path=$PWD encoded= c i\n",
                "  for ((i = 0; i < ${#path}; i++)); do\n",
                "    c=${path:i:1}\n",
                "    case $c in\n",
                "      [-/._~A-Za-z0-9]) encoded+=$c ;;\n",
                "      *) printf -v c %d \"'$c\"; printf -v c '%%%02X' $(( c & 255 )); encoded+=$c ;;\n",
                "    esac\n",
                "  done\n",
                "  printf '\\033]7;file://%s%s\\007' \"$HOSTNAME\" \"$encoded\"\n",
                "}\n",
                "PROMPT_COMMAND=\"__spelaion_cwd${PROMPT_COMMAND:+;$PROMPT_COMMAND}\"",
            ),
            StartupShell::Zsh => concat!(
                "__spelaion_cwd() {\n",
                "  emulate -L zsh\n",
                "  local LC_ALL=C encoded= c\n",
                "  for c in ${(s::)PWD}; do\n",
                "    case $c in\n",
                "      [-/._~A-Za-z0-9]) encoded+=$c ;;\n",
                "      *) printf -v c %d \"'$c\"; printf -v c '%%%02X' $(( c & 255 )); encoded+=$c ;;\n",
                "    esac\n",
                "  done\n",
                "  printf '\\033]7;file://%s%s\\007' \"$HOST\" \"$encoded\"\n",
                "}\n",
                "autoload -Uz add-zsh-hook\n",
                "add-zsh-hook precmd __spelaion_cwd",
            ),
            StartupShell::Sh => concat!(
                "__spelaion_cwd() { printf '\\033]7;file://%s%s\\007' \"$(hostname)\" \"$PWD\"; }\n",
                "PS1='\\[$(__spelaion_cwd)\\]'\"$PS1\"",
            ),
        }
    }

    /// The exact text added to the startup file: the snippet between the two marker lines.
    pub fn addition(self) -> String {
        format!("{BEGIN_MARKER}\n{}\n{END_MARKER}\n", self.snippet())
    }
}

/// What adding the snippet to a startup file did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartupFileAdded {
    /// The file now ends with the snippet.
    Added,
    /// Its markers were already there: nothing was written.
    AlreadyThere,
}

/// `existing` with `shell`'s addition at its end, on a line of its own, every byte of it kept;
/// `None` when the markers are already in it.
pub(crate) fn appended(existing: &[u8], shell: StartupShell) -> Option<Vec<u8>> {
    if has_marker(existing) {
        return None;
    }
    let mut content = existing.to_vec();
    if !content.is_empty() && !content.ends_with(b"\n") {
        content.push(b'\n');
    }
    content.extend_from_slice(shell.addition().as_bytes());
    Some(content)
}

/// Whether a line of `content` is the first marker.
fn has_marker(content: &[u8]) -> bool {
    content
        .split(|byte| *byte == b'\n')
        .any(|line| line.strip_suffix(b"\r").unwrap_or(line) == BEGIN_MARKER.as_bytes())
}

impl Files {
    /// Adds `shell`'s snippet to the login user's startup file in its home folder, on the
    /// person's click (SSH-279): the file is read (a missing one is created), the snippet is
    /// appended between the marker lines, and the whole file is written back under a temporary
    /// name and renamed over it, its permission bits put back (`0644` for a new one). A file
    /// that is a link has the file it leads to written. Nothing is written when the markers are
    /// already there.
    ///
    /// Refused before anything is read: files of a container or of another account (the file
    /// would be someone else's), a file this account may not write (read-only, or another
    /// account's: a rename would replace it), and anything that is not a regular file.
    pub async fn add_to_startup_file(
        &self,
        shell: StartupShell,
    ) -> Result<StartupFileAdded, FilesError> {
        match self.whose() {
            Whose::Login => {}
            Whose::As(_) | Whose::Container(_) => {
                return Err(FilesError::StartupFileNotLogin {
                    file: shell.file_shown(),
                });
            }
        }
        let _going = self
            .starts
            .start(|id| Work::Change(Change::StartupFile, id))?;
        let home = self.real_path(&RemotePath::from(".")).await?;
        let named = home.join(shell.file_name().as_bytes());
        let target = match self.lstat(&named).await {
            Ok(meta) if meta.kind == EntryKind::Link => Some(self.real_path(&named).await?),
            Ok(_) => Some(named.clone()),
            Err(FilesError::NoSuchFile { .. }) => None,
            Err(error) => return Err(error),
        };
        let scratch = tempfile::tempdir().map_err(|error| FilesError::Local {
            path: std::env::temp_dir().display().to_string(),
            message: error.to_string(),
        })?;
        let local = scratch.path().join("startup");
        let (target, existing, mode) = match target {
            None => (named, Vec::new(), NEW_FILE_MODE),
            Some(target) => {
                let meta = self.stat(&target).await?;
                if meta.kind != EntryKind::File {
                    return Err(FilesError::NotARegularFile {
                        path: target.display(),
                        kind: meta.kind,
                    });
                }
                let home_owner = self.stat(&home).await?.uid;
                let others = meta.uid.is_some() && home_owner.is_some() && meta.uid != home_owner;
                let mode = meta.permissions.unwrap_or(NEW_FILE_MODE);
                if mode & 0o200 == 0 || others {
                    return Err(FilesError::PermissionDenied {
                        path: target.display(),
                    });
                }
                self.download(&target, &local).await?;
                let existing = tokio::fs::read(&local)
                    .await
                    .map_err(|error| super::local_error(&local, &error))?;
                (target, existing, mode)
            }
        };
        let Some(content) = appended(&existing, shell) else {
            return Ok(StartupFileAdded::AlreadyThere);
        };
        tokio::fs::write(&local, &content)
            .await
            .map_err(|error| super::local_error(&local, &error))?;
        self.upload(&local, &target).await?;
        self.set_permissions(&target, mode).await?;
        Ok(StartupFileAdded::Added)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHELLS: [StartupShell; 3] = [StartupShell::Bash, StartupShell::Zsh, StartupShell::Sh];

    #[test]
    fn each_shell_has_its_own_startup_file() {
        let files: Vec<String> = SHELLS.iter().map(|shell| shell.file_shown()).collect();
        assert_eq!(files, ["~/.bashrc", "~/.zshrc", "~/.profile"]);
    }

    #[test]
    fn the_addition_is_the_snippet_between_the_markers() {
        for shell in SHELLS {
            let addition = shell.addition();
            let lines: Vec<&str> = addition.lines().collect();
            assert_eq!(lines.first(), Some(&BEGIN_MARKER), "{shell:?}");
            assert_eq!(lines.last(), Some(&END_MARKER), "{shell:?}");
            assert!(addition.contains(shell.snippet()), "{shell:?}");
            assert!(addition.ends_with('\n'), "{shell:?}");
            assert!(shell.snippet().starts_with("__spelaion_cwd()"), "{shell:?}");
            assert!(
                shell.snippet().contains(r"\033]7;file://%s%s\007"),
                "{shell:?}"
            );
        }
        assert!(StartupShell::Bash.snippet().contains("PROMPT_COMMAND="));
        assert!(
            StartupShell::Zsh
                .snippet()
                .contains("add-zsh-hook precmd __spelaion_cwd")
        );
        assert!(
            StartupShell::Sh
                .snippet()
                .lines()
                .any(|line| line.starts_with("PS1="))
        );
    }

    #[test]
    fn appending_keeps_every_byte_before_it() {
        let shell = StartupShell::Bash;
        let addition = shell.addition();
        let existing: &[u8] = b"# mine\r\nalias ll='ls -l'\n\xff\xfe not UTF-8\n";
        let content = appended(existing, shell).expect("no marker yet");
        assert_eq!(&content[..existing.len()], existing);
        assert_eq!(&content[existing.len()..], addition.as_bytes());
        // A file without a final line end gets one before the addition, and nothing else.
        let content = appended(b"export A=1", shell).expect("no marker yet");
        assert_eq!(content, [b"export A=1\n", addition.as_bytes()].concat());
        // An empty or missing file is only the addition.
        assert_eq!(appended(b"", shell).unwrap(), addition.as_bytes());
    }

    #[test]
    fn a_file_with_the_marker_gets_nothing() {
        for shell in SHELLS {
            let once = appended(b"export A=1\n", shell).unwrap();
            assert_eq!(appended(&once, shell), None, "{shell:?}");
            // Another shell's addition holds the same marker: one snippet is enough.
            for other in SHELLS {
                assert_eq!(appended(&once, other), None, "{shell:?} then {other:?}");
            }
        }
        let crlf = format!("x\r\n{BEGIN_MARKER}\r\n");
        assert_eq!(appended(crlf.as_bytes(), StartupShell::Sh), None);
        // Only a line that is the marker counts, not a mention of it.
        let quoted = format!("echo '{BEGIN_MARKER}'\n");
        assert!(appended(quoted.as_bytes(), StartupShell::Sh).is_some());
    }
}
