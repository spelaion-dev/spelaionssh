//! A container's files (CONT-5, SSH-97): another backend of the explorer beside SFTP, for a
//! container of a host reached over SSH. Nothing is installed in the container or on the host:
//! every operation is one of the fixed scripts of files reached by commands, run by the
//! container's own `sh` through the host's engine (`docker exec`, `podman exec`) on an exec
//! channel of the host's connection, through every hop; contents go through `cat`, between the
//! disk and the channel, never through the page.
//!
//! What its image has decides what can be done, and is asked once, when the files open:
//! - no `sh`: nothing (the engine says so, and [`FilesError::NoShellInContainer`] tells it);
//! - no `stat`: no listing, so nothing either ([`FilesError::ContainerLacks`]);
//! - no other program of [`PROGRAMS`]: what needs it is refused, saying which program
//!   ([`Files::unavailable`] tells the window which actions to turn off).
//!
//! Like files without SFTP (SSH-57), names that are not UTF-8, times, owner names and resuming
//! a transfer are missing ([`Files::missing`]).

use std::path::Path;
use std::sync::Mutex;

use tokio::io::AsyncWriteExt;

use super::{
    Files, FilesError, Names, Opener, RemotePath, SHELL_PROBE, Script, local_error,
    reads_quotes_as_posix, run_on, shell_failure,
};
use crate::containers::{ContainerEngine, container_name};
use crate::routes::{Asker, Unavailable};

/// A container of the host whose files these are: one its engine runs, or a pod's run by the
/// cluster its `kubectl` reaches (SSH-105), every name checked against the allowlists of
/// ADR-022 before anything is sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inside {
    pub(crate) place: Place,
}

/// Where the commands of a container's files run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Place {
    /// `name`, a container of the host's `engine`.
    Engine {
        engine: ContainerEngine,
        name: String,
    },
    /// A pod's container, through the host's `kubectl`: `name` is the pod's (and its
    /// container's, after a `/`), `args` its context, namespace, pod and container, checked.
    Pod { name: String, args: Vec<String> },
}

impl Inside {
    /// The container `name` of `engine`, if it is a name a container can have; refused with
    /// why before anything is sent.
    pub fn new(engine: ContainerEngine, name: &str) -> Result<Inside, FilesError> {
        let name = container_name(name).map_err(|error| FilesError::Failed {
            path: name
                .chars()
                .take(crate::containers::MAX_CONTAINER_NAME)
                .collect(),
            message: error.to_string(),
        })?;
        Ok(Inside {
            place: Place::Engine {
                engine,
                name: name.to_owned(),
            },
        })
    }

    /// The container of `target`'s pod (its default one without a container named), through
    /// the host's `kubectl` and its kubeconfig; refused with why before anything is sent when a
    /// name is not one Kubernetes allows. `target`'s session is not used.
    pub fn pod(target: &crate::kube::PodTarget) -> Result<Inside, FilesError> {
        let name = match &target.container {
            Some(container) => format!("{}/{container}", target.pod),
            None => target.pod.clone(),
        };
        let args = target.exec_args().map_err(|error| FilesError::Failed {
            path: name
                .chars()
                .take(crate::containers::MAX_CONTAINER_NAME)
                .collect(),
            message: error.to_string(),
        })?;
        Ok(Inside {
            place: Place::Pod { name, args },
        })
    }

    /// Its name, as the person knows it: the container's, or the pod's and its container's.
    pub(crate) fn name(&self) -> &str {
        match &self.place {
            Place::Engine { name, .. } | Place::Pod { name, .. } => name,
        }
    }

    /// The program on the host that runs its commands.
    pub(crate) fn program(&self) -> &'static str {
        match &self.place {
            Place::Engine { engine, .. } => engine.program(),
            Place::Pod { .. } => crate::kube::HOST_KUBECTL,
        }
    }

    /// What runs a program in it, before the program: the engine's or `kubectl`'s `exec`, with
    /// `-i` when the command reads its input, and the checked names written bare.
    pub(crate) fn exec_prefix(&self, input: bool) -> String {
        let input = if input { " -i" } else { "" };
        match &self.place {
            Place::Engine { engine, name } => format!("{} exec{input} {name}", engine.program()),
            Place::Pod { args, .. } => format!(
                "{} exec{input} {} --",
                crate::kube::HOST_KUBECTL,
                args.join(" ")
            ),
        }
    }
}

/// The programs of a container's image the explorer uses, asked for when its files open.
pub(crate) const PROGRAMS: [&str; 9] = [
    "cat", "chmod", "ln", "mkdir", "mv", "readlink", "rm", "rmdir", "stat",
];

/// Says, one per line, which of [`PROGRAMS`] the container's `sh` does not find. A constant
/// with no single quote, no backslash and no `!`, like every script (ADR-022).
const LACKING: &str = "for p in cat chmod ln mkdir mv readlink rm rmdir stat; \
     do command -v $p >/dev/null 2>&1 || echo $p; done";

/// Writes the regular file `$1` to the output.
const READ: &str = "cat -- \"$1\"";
/// Writes what comes on the input to the file `$1`, created or emptied. The shell stays until
/// `cat` ends, holding the output open: containerd (a pod's, SSH-105) stops passing the input
/// to a command once its output is closed, and a `cat` the shell became, whose output is the
/// file, would read an early end and leave the file cut short, with a status of 0.
///
/// When the file cannot be written (the shell cannot create it, `cat` fails part way), the
/// rest of the input is still read, into `/dev/null`, before the shell exits with the failure.
/// `kubectl exec -i` (1.31, its WebSocket protocol) waits for ever when a command ends with
/// its input unread: the API server never sends the exit status, and the upload would never
/// end. Reading it all costs sending the rest of a file that fails; it never hangs.
const WRITE: &str = "cat > \"$1\"; s=$?; [ $s -eq 0 ] || cat > /dev/null; exit $s";

/// What the explorer does to a container's files that needs a program of its image, beyond
/// listing them (which needs `stat`, without which the files do not open).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileAction {
    Download,
    Upload,
    MakeFolder,
    Rename,
    Delete,
    Permissions,
}

impl FileAction {
    pub const ALL: [FileAction; 6] = [
        FileAction::Download,
        FileAction::Upload,
        FileAction::MakeFolder,
        FileAction::Rename,
        FileAction::Delete,
        FileAction::Permissions,
    ];

    /// The programs it needs. An upload writes beside its file and renames it over it.
    fn programs(self) -> &'static [&'static str] {
        match self {
            FileAction::Download => &["cat"],
            FileAction::Upload => &["cat", "mv"],
            FileAction::MakeFolder => &["mkdir"],
            FileAction::Rename => &["mv"],
            FileAction::Delete => &["rm"],
            FileAction::Permissions => &["chmod"],
        }
    }
}

/// What the engine's error output says when the container's image has no `sh`: Docker's and
/// Podman's runtimes both say the executable file was not found.
fn says_no_shell(stderr: &str) -> bool {
    let lower = stderr.to_ascii_lowercase();
    lower.contains("executable file") && lower.contains("not found")
}

impl Files {
    /// Opens the files of the container `opener` names, on its host's connection, which these
    /// files hold while open (logging in with `route`, its secrets read, when there is none).
    /// The host's login shell is probed first (ADR-022): the commands carry a quoted script and
    /// quoted paths. Then the container is asked which programs it lacks.
    pub(super) async fn in_container(
        opener: Opener,
        route: spelaion_transport::RouteSpec,
        name_encoding: &'static encoding_rs::Encoding,
    ) -> Result<Files, FilesError> {
        let Some(inside) = opener.inside.clone() else {
            return Err(FilesError::Failed {
                path: String::new(),
                message: "no container named".into(),
            });
        };
        let held = opener
            .routes
            .hold(
                &opener.connection,
                route,
                opener.asker,
                opener.before.clone(),
                opener.interaction.clone(),
            )
            .await
            .map_err(|unavailable| match unavailable {
                Unavailable::Failed(error) => match crate::core::PersonAction::of(&error) {
                    Some(action) => FilesError::NeedsPerson {
                        unreached: crate::Unreached::transport(&error),
                        action,
                    },
                    None => FilesError::Unavailable(crate::Unreached::transport(&error)),
                },
                Unavailable::Refused(refused) => FilesError::NoFreeSession(refused.message),
                Unavailable::BeforeConnect(stopped) => {
                    FilesError::Unavailable(crate::Unreached::stopped(&stopped))
                }
                Unavailable::Closing => FilesError::Unavailable(crate::Unreached::closing()),
            })?;
        let (status, out, _, _) = run_on(&opener, SHELL_PROBE).await?;
        if !reads_quotes_as_posix(status, &out) {
            return Err(FilesError::Failed {
                path: inside.name().to_owned(),
                message: "the host's login shell does not read commands as a POSIX shell does, \
                          so its containers' files are not reached"
                    .into(),
            });
        }
        let command = opener.command(&Script::new(LACKING), false);
        let (status, out, err, number) = run_on(&opener, &command).await?;
        if status != 0 {
            // Docker writes its runtime's error on its output, not its error output.
            let said = if err.trim().is_empty() {
                String::from_utf8_lossy(&out).into_owned()
            } else {
                err
            };
            return Err(if says_no_shell(&said) {
                FilesError::NoShellInContainer {
                    container: inside.name().to_owned(),
                }
            } else {
                FilesError::Failed {
                    path: inside.name().to_owned(),
                    message: format!(
                        "{} said: {}",
                        inside.program(),
                        said.lines().next().unwrap_or("nothing").trim()
                    ),
                }
            });
        }
        // Only the programs asked for are taken from what it said; nothing else of the
        // container's output is kept.
        let said: Vec<&[u8]> = out
            .split(|byte| *byte == b'\n')
            .map(|line| line.strip_suffix(b"\r").unwrap_or(line))
            .collect();
        let lacks: Vec<&'static str> = PROGRAMS
            .into_iter()
            .filter(|program| said.contains(&program.as_bytes()))
            .collect();
        if lacks.contains(&"stat") {
            return Err(FilesError::ContainerLacks {
                container: inside.name().to_owned(),
                program: "stat",
            });
        }
        Ok(Files {
            explorer: None,
            opener,
            features: super::Features::default(),
            number,
            names: Mutex::new(Names::default()),
            name_encoding,
            lacks,
            _held: Some(held.lease),
        })
    }

    /// The container whose files these are, by its name; `None` for a server's own.
    pub fn container(&self) -> Option<&str> {
        self.opener.inside.as_ref().map(|inside| inside.name())
    }

    /// What cannot be done to these files for a program their container's image lacks, and
    /// that program: nothing for a server's own.
    pub fn unavailable(&self) -> Vec<(FileAction, &'static str)> {
        FileAction::ALL
            .into_iter()
            .filter_map(|action| {
                action
                    .programs()
                    .iter()
                    .find(|program| self.lacks.contains(program))
                    .map(|program| (action, *program))
            })
            .collect()
    }

    /// Downloads the regular file `remote` of the container with its `cat`, its output written
    /// to `local`. `progress` hears each run of bytes; `stopped` is asked between them. The
    /// bytes written, and whether it was stopped before the end.
    pub(super) async fn cat_download(
        &self,
        asker: Asker,
        remote: &RemotePath,
        local: &Path,
        progress: &(dyn Fn(u64) + Sync),
        stopped: &(dyn Fn() -> bool + Sync),
    ) -> Result<(u64, bool), FilesError> {
        self.needs("cat")?;
        let kind = self.shell_stat(remote, false).await?.kind;
        if kind != super::EntryKind::File {
            return Err(FilesError::NotARegularFile {
                path: remote.display(),
                kind,
            });
        }
        let command = self.opener.command(&Script::new(READ).path(remote)?, false);
        let opened = self.opener.session(self.opener.route()?, asker).await?;
        let mut channel = opened.channel;
        channel
            .exec(&command)
            .await
            .map_err(|error| FilesError::Unavailable(crate::Unreached::transport(&error)))?;
        let mut out = tokio::fs::File::create(local)
            .await
            .map_err(|error| local_error(local, &error))?;
        let (mut written, mut err, mut status) = (0u64, Vec::new(), None);
        while let Some(event) = channel.next().await {
            if stopped() {
                out.flush()
                    .await
                    .map_err(|error| local_error(local, &error))?;
                return Ok((written, true));
            }
            match event {
                spelaion_transport::ChannelEvent::Data(bytes) => {
                    out.write_all(&bytes)
                        .await
                        .map_err(|error| local_error(local, &error))?;
                    written += bytes.len() as u64;
                    progress(bytes.len() as u64);
                }
                spelaion_transport::ChannelEvent::Stderr(bytes) => err.extend(bytes),
                spelaion_transport::ChannelEvent::ExitStatus(code) => status = Some(code),
                spelaion_transport::ChannelEvent::Eof
                | spelaion_transport::ChannelEvent::ExitSignal { .. } => {}
            }
        }
        drop(channel);
        drop(opened.lease);
        out.flush()
            .await
            .map_err(|error| local_error(local, &error))?;
        match status {
            Some(0) => Ok((written, false)),
            _ => Err(shell_failure(remote, &String::from_utf8_lossy(&err))),
        }
    }

    /// Uploads `local` into the container with its `cat`, under a temporary name beside
    /// `remote`, renamed over it once whole: a stopped or failed upload leaves no partial file
    /// under the final name. The bytes sent, and whether it was stopped before the end.
    pub(super) async fn cat_upload(
        &self,
        asker: Asker,
        local: &Path,
        remote: &RemotePath,
        progress: &(dyn Fn(u64) + Sync),
        stopped: &(dyn Fn() -> bool + Sync),
    ) -> Result<(u64, bool), FilesError> {
        self.needs("cat")?;
        self.needs("mv")?;
        let mut input = tokio::fs::File::open(local)
            .await
            .map_err(|error| local_error(local, &error))?;
        let mut partial = remote.as_bytes().to_vec();
        partial.extend_from_slice(b".spelaion-part");
        let partial = RemotePath::new(partial);
        let command = self
            .opener
            .command(&Script::new(WRITE).path(&partial)?, true);
        let result = async {
            let opened = self.opener.session(self.opener.route()?, asker).await?;
            let mut channel = opened.channel;
            channel
                .exec(&command)
                .await
                .map_err(|error| FilesError::Unavailable(crate::Unreached::transport(&error)))?;
            let mut buffer = vec![0u8; 256 * 1024];
            let mut sent = 0u64;
            // The command can end before it has read everything (it could not create the
            // file, its disk is full): then the rest is not sent, and the upload fails.
            let mut ended_early = false;
            loop {
                if stopped() {
                    return Ok((sent, true));
                }
                let read = tokio::io::AsyncReadExt::read(&mut input, &mut buffer)
                    .await
                    .map_err(|error| local_error(local, &error))?;
                if read == 0 {
                    break;
                }
                match channel
                    .send(&buffer[..read])
                    .await
                    .map_err(|e| FilesError::Unavailable(crate::Unreached::transport(&e)))?
                {
                    spelaion_transport::Sent::All => {}
                    spelaion_transport::Sent::FarEnded => {
                        ended_early = true;
                        break;
                    }
                }
                sent += read as u64;
                progress(read as u64);
            }
            if !ended_early {
                channel
                    .eof()
                    .await
                    .map_err(|e| FilesError::Unavailable(crate::Unreached::transport(&e)))?;
            }
            let (mut err, mut status) = (Vec::new(), None);
            while let Some(event) = channel.next().await {
                match event {
                    spelaion_transport::ChannelEvent::Stderr(bytes) => err.extend(bytes),
                    spelaion_transport::ChannelEvent::ExitStatus(code) => status = Some(code),
                    spelaion_transport::ChannelEvent::Data(_)
                    | spelaion_transport::ChannelEvent::Eof
                    | spelaion_transport::ChannelEvent::ExitSignal { .. } => {}
                }
            }
            drop(channel);
            drop(opened.lease);
            match (status, ended_early) {
                (Some(0), false) => Ok::<(u64, bool), FilesError>((sent, false)),
                // It said it succeeded, yet stopped reading: the file is not whole.
                (Some(0), true) => Err(FilesError::Failed {
                    path: remote.display(),
                    message: format!(
                        "the container's command ended after {sent} bytes, before the whole file was sent"
                    ),
                }),
                (Some(_) | None, _) => Err(shell_failure(&partial, &String::from_utf8_lossy(&err))),
            }
        }
        .await;
        match result {
            Ok((sent, false)) => {
                if let Err(error) = self.rename(&partial, remote, true).await {
                    let _ = self.remove_file(&partial).await;
                    return Err(error);
                }
                Ok((sent, false))
            }
            Ok((sent, true)) => {
                let _ = self.remove_file(&partial).await;
                Ok((sent, true))
            }
            Err(error) => {
                let _ = self.remove_file(&partial).await;
                Err(error)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_programs_asked_for_are_the_ones_listed() {
        let asked: Vec<&str> = LACKING
            .split_once("for p in ")
            .and_then(|(_, rest)| rest.split_once(';'))
            .map(|(names, _)| names.split(' ').collect())
            .unwrap_or_default();
        assert_eq!(asked, PROGRAMS);
        for action in FileAction::ALL {
            for program in action.programs() {
                assert!(PROGRAMS.contains(program), "{program} is asked for");
            }
        }
    }

    #[test]
    fn a_container_s_scripts_hold_nothing_a_shell_reads_inside_single_quotes() {
        for script in [LACKING, READ, WRITE] {
            assert!(
                !script.contains(['\'', '\\', '!']),
                "{script:?} can stand between single quotes"
            );
        }
    }

    /// The upload's script reads its whole input even when it cannot write the file, so a
    /// `kubectl exec` that waits for unread input still ends (see `WRITE`). Run with this
    /// machine's `sh`, where there is one.
    #[test]
    fn the_upload_script_reads_all_its_input_even_when_it_cannot_write() {
        use std::io::Write;
        use std::process::{Command, Stdio};
        let mut child = match Command::new("sh")
            .args(["-c", WRITE, "sh", "/no-such-folder-spelaion/file"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
        {
            Ok(child) => child,
            Err(error) => {
                eprintln!("SKIPPED: no sh on this machine ({error})");
                return;
            }
        };
        let mut input = child.stdin.take().unwrap();
        let chunk = vec![7u8; 64 * 1024];
        for _ in 0..128 {
            input
                .write_all(&chunk)
                .expect("the script took all 8 MiB of its input");
        }
        drop(input);
        let ended = child.wait_with_output().unwrap();
        assert!(!ended.status.success(), "it said it wrote the file");
        assert!(!ended.stderr.is_empty(), "the shell said why");
    }

    #[test]
    fn a_name_is_checked_before_a_command_is_built() {
        for name in [
            "", "-u root", "a b", "a;id", "a'b", "a$(id)", "a`id`", "../x",
        ] {
            assert!(
                Inside::new(ContainerEngine::Docker, name).is_err(),
                "{name:?} is refused"
            );
        }
        assert!(Inside::new(ContainerEngine::Podman, "web-1.a_b").is_ok());
    }

    #[test]
    fn the_engine_s_words_for_an_image_without_sh_are_told_apart() {
        assert!(says_no_shell(
            "OCI runtime exec failed: exec failed: unable to start container process: exec: \
             \"sh\": executable file not found in $PATH: unknown"
        ));
        assert!(says_no_shell(
            "Error: crun: executable file `sh` not found in $PATH: No such file or directory: \
             OCI runtime attempted to invoke a command that was not found"
        ));
        assert!(!says_no_shell(
            "Error response from daemon: container app is not running"
        ));
    }
}
