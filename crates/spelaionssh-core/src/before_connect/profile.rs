//! The program of the person's network profile (`[before]`, ADR-046): found on this machine as
//! SpelaionDB finds it (its ADR-076), and run once for each route that opens, one at a time for
//! each profile. Whose may run is `spelaionssh-config`'s to say: a route that has none here is not
//! refused, it has no program.
//!
//! It runs only for something the person started ([`crate::routes`]): the app's own work and an
//! agent's call never open such a route.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::Instant;

use spelaionssh_config::{BeforeProgram, ResolvedProfileProgram};
use tokio::sync::Semaphore;

use super::Stopped;
use super::program::{Launch, Ran, run};
use crate::session::{BeforeConnectProblem, FailureKind};
use crate::tools::ProgramMissing;

/// The programs of the person's profiles that run now. Cloning it gives another handle to the
/// same ones.
///
/// One at a time for each profile, and who asks before a run ends shares its result (ADR-047):
/// thirty servers opened together behind a VPN start it once, and with the VPN down none of them
/// waits for its limit twice. Who asks once it has ended runs it again, since what it found may be
/// old.
#[derive(Clone, Default)]
pub(crate) struct ProfilePrograms {
    turns: Arc<Mutex<HashMap<String, Weak<Turn>>>>,
}

/// The turns of one profile. It goes, with the output it holds, once nobody waits for one.
struct Turn {
    free: Semaphore,
    last: Mutex<Option<Last>>,
}

/// The last run that ended while somebody else waited.
struct Last {
    program: ResolvedProfileProgram,
    ended: Instant,
    ran: Ran,
}

/// A program asked for, not waited for yet: a run that ends from now on serves.
pub(crate) struct Asked {
    program: ResolvedProfileProgram,
    turn: Arc<Turn>,
    at: Instant,
}

impl Asked {
    /// Runs the program to its end, or waits for the run that serves. `Err` when the route must
    /// not open. Dropping the future stops the program, if this one is running it.
    pub(crate) async fn run(&self) -> Result<Ran, Box<Stopped>> {
        let ran = {
            // Never closed: an error would only mean that nobody else runs it.
            let _mine = self.turn.free.acquire().await.ok();
            match self.turn.shared(&self.program, self.at) {
                Some(ran) => ran,
                None => {
                    let ran = launched(&self.program).await;
                    *self.turn.last() = Some(Last {
                        program: self.program.clone(),
                        ended: Instant::now(),
                        ran: ran.clone(),
                    });
                    ran
                }
            }
        };
        match &ran.result {
            Ok(()) => Ok(ran),
            Err(problem) => Err(stopped(&self.program, problem.clone(), Some(ran))),
        }
    }
}

impl ProfilePrograms {
    /// Asks for `program` now, to run it, or share a run of it, later.
    pub(crate) fn ask(&self, program: &ResolvedProfileProgram) -> Asked {
        Asked {
            program: program.clone(),
            turn: self.turn(&program.profile),
            at: Instant::now(),
        }
    }

    /// [`ask`](Self::ask) and [`Asked::run`] in one.
    pub(crate) async fn run(&self, program: &ResolvedProfileProgram) -> Result<Ran, Box<Stopped>> {
        self.ask(program).run().await
    }

    fn turn(&self, profile: &str) -> Arc<Turn> {
        let mut turns = self.turns.lock().unwrap_or_else(PoisonError::into_inner);
        turns.retain(|_, turn| turn.strong_count() > 0);
        if let Some(turn) = turns.get(profile).and_then(Weak::upgrade) {
            return turn;
        }
        let turn = Arc::new(Turn {
            free: Semaphore::new(1),
            last: Mutex::new(None),
        });
        turns.insert(profile.to_owned(), Arc::downgrade(&turn));
        turn
    }
}

impl Turn {
    fn last(&self) -> std::sync::MutexGuard<'_, Option<Last>> {
        self.last.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// What the last run gave, if it ended once `program` was already asked for and is the same.
    fn shared(&self, program: &ResolvedProfileProgram, asked: Instant) -> Option<Ran> {
        self.last()
            .as_ref()
            .filter(|last| last.ended >= asked && last.program == *program)
            .map(|last| last.ran.clone())
    }
}

/// Why the route does not open: `program` stopped it.
fn stopped(
    program: &ResolvedProfileProgram,
    problem: BeforeConnectProblem,
    ran: Option<Ran>,
) -> Box<Stopped> {
    Box::new(Stopped {
        kind: FailureKind::ProfileProgram {
            profile: program.profile.clone(),
            program: program.written.clone(),
            problem,
        },
        ran,
    })
}

/// Why `connection`'s route does not open for work the person did not start.
pub(crate) fn only_when_started(
    program: &ResolvedProfileProgram,
    connection: &str,
) -> Box<Stopped> {
    let problem = BeforeConnectProblem::OnlyWhenStarted {
        connection: connection.to_owned(),
    };
    stopped(program, problem, None)
}

async fn launched(program: &ResolvedProfileProgram) -> Ran {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let folders: Vec<PathBuf> = std::env::split_paths(&path).collect();
    let found = match find(&program.program, &folders) {
        Ok(found) => found,
        Err(missing) => return Ran::not_run(BeforeConnectProblem::ProgramMissing { missing }),
    };
    run(Launch {
        program: found,
        args: program.args.clone(),
        folder: program.starts_in(),
        time_limit: program.time_limit,
    })
    .await
}

/// Where a program is: a path as given, or a name in the first of `folders` that has it. Never the
/// current directory: a folder of the `PATH` that is not absolute is left out.
fn find(program: &BeforeProgram, folders: &[PathBuf]) -> Result<PathBuf, ProgramMissing> {
    match program {
        BeforeProgram::File(path) => there(path).ok_or_else(|| ProgramMissing::NoFile {
            program: path.display().to_string(),
        }),
        BeforeProgram::OnPath(name) => folders
            .iter()
            .filter(|folder| folder.is_absolute())
            .find_map(|folder| there(&folder.join(name)))
            .ok_or_else(|| ProgramMissing::NotOnPath {
                program: name.clone(),
            }),
    }
}

/// `path` if it can be started; on Windows, also with one of the extensions of programs.
#[cfg(windows)]
fn there(path: &Path) -> Option<PathBuf> {
    const EXTENSIONS: [&str; 4] = ["exe", "com", "cmd", "bat"];
    // The Store's programs (`python`, `winget`) are links that only starting them follows.
    let is_there = |path: &Path| std::fs::symlink_metadata(path).is_ok_and(|found| !found.is_dir());
    let named = path
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            EXTENSIONS
                .iter()
                .any(|known| extension.eq_ignore_ascii_case(known))
        });
    if named && is_there(path) {
        return Some(path.to_path_buf());
    }
    EXTENSIONS.iter().find_map(|extension| {
        let mut full = path.as_os_str().to_os_string();
        full.push(".");
        full.push(extension);
        let full = PathBuf::from(full);
        is_there(&full).then_some(full)
    })
}

#[cfg(not(windows))]
fn there(path: &Path) -> Option<PathBuf> {
    (path.is_file() && crate::tools::executable(path)).then(|| path.to_path_buf())
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use spelaion_transport::NonInteractive;
    use spelaionssh_config::{Config, ConnectionId, ConnectionKey};

    use super::*;
    use crate::KnownHosts;
    use crate::route::{Plan, RouteSecrets, plan};
    use crate::routes::{Asker, BeforeRun, Routes, Unavailable, Watch};

    /// Only what the person started makes it run: neither the app's own work, nor what goes on
    /// their session's connection, nor an agent, whatever each says about the tools that run
    /// before connecting. The program is not on this machine, which only looking for it to run it
    /// tells.
    #[tokio::test]
    async fn only_what_the_person_started_makes_it_run() {
        let dir = tempfile::tempdir().unwrap();
        for (file, text) in [
            (
                "servers/web.toml",
                "schema_version = 1\nhost = \"127.0.0.1\"\nport = 1\nuser = \"u\"\n\
                 auth = [\"agent\"]\ntunnel = \"vpn\"\n",
            ),
            (
                "tunnels/vpn.toml",
                "schema_version = 1\n[before]\nprogram = \"no-such-vpn\"\n",
            ),
        ] {
            let path = dir.path().join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        let connection = Config::load(dir.path(), &[])
            .resolve(&ConnectionKey::personal(ConnectionId::new("web")))
            .unwrap();
        let routes = Routes::new(KnownHosts {
            team_files: Vec::new(),
            user_file: None,
            app_file: dir.path().join("known_hosts"),
        });
        let runs = || BeforeRun::Runs {
            personal: dir.path().to_path_buf(),
        };
        let agent = Asker::Agent {
            keep: Duration::from_secs(60),
        };
        for (asker, before, makes_it_run) in [
            (Asker::Person, runs(), true),
            (Asker::Person, BeforeRun::Ran, true),
            (Asker::Person, BeforeRun::Never, false),
            (Asker::App, runs(), false),
            (Asker::App, BeforeRun::Ran, false),
            (Asker::App, BeforeRun::Never, false),
            (agent, runs(), false),
            (agent, BeforeRun::Ran, false),
            (agent, BeforeRun::Never, false),
        ] {
            let asked = format!("{asker:?}, {before:?}");
            let no_secrets = RouteSecrets {
                proxy: None,
                hops: Vec::new(),
                server: None,
            };
            let Plan::Connection { route } = plan(&connection, no_secrets) else {
                panic!("an SSH server");
            };
            let opening = routes.session(
                &connection,
                route,
                asker,
                before,
                Arc::new(NonInteractive),
                Watch::default(),
            );
            let Err(Unavailable::BeforeConnect(stopped)) = opening.await else {
                panic!("{asked}: it went on");
            };
            let FailureKind::ProfileProgram { problem, .. } = &stopped.kind else {
                panic!("{asked}: {:?}", stopped.kind);
            };
            assert_eq!(
                matches!(problem, BeforeConnectProblem::ProgramMissing { .. }),
                makes_it_run,
                "{asked}: {problem:?}"
            );
            assert_eq!(
                matches!(problem, BeforeConnectProblem::OnlyWhenStarted { .. }),
                !makes_it_run,
                "{asked}: {problem:?}"
            );
        }
    }

    /// The Store's programs are links that `metadata` cannot follow, and that start all the same.
    /// Here, a link to a folder that is gone.
    #[cfg(windows)]
    #[test]
    fn a_link_that_only_starting_it_follows_is_found() {
        let dir = tempfile::tempdir().unwrap();
        let (gone, link) = (dir.path().join("gone"), dir.path().join("vpn.exe"));
        std::fs::create_dir(&gone).unwrap();
        let made = std::process::Command::new("cmd")
            .args(["/d", "/c", "mklink", "/j"])
            .args([&link, &gone])
            .output()
            .unwrap();
        assert!(made.status.success(), "{made:?}");
        std::fs::remove_dir(&gone).unwrap();
        assert!(std::fs::metadata(&link).is_err());

        assert_eq!(there(&link), Some(link.clone()));
        assert_eq!(there(&dir.path().join("vpn")), Some(link));
        assert_eq!(there(&gone), None);
    }

    /// Only who had asked when the run ended, and only for the same program with the same
    /// arguments: a profile edited meanwhile runs what it says now.
    #[test]
    fn a_result_is_shared_only_by_who_waited_for_that_program() {
        let program = ResolvedProfileProgram {
            profile: "vpn".into(),
            written: "vpn-up".into(),
            program: BeforeProgram::OnPath("vpn-up".into()),
            args: vec!["office".into()],
            time_limit: 30,
        };
        let moment = Duration::from_millis(1);
        let asked = Instant::now();
        let ended = asked + moment;
        let turn = Turn {
            free: Semaphore::new(1),
            last: Mutex::new(Some(Last {
                program: program.clone(),
                ended,
                ran: Ran::not_run(BeforeConnectProblem::Ended),
            })),
        };
        assert!(turn.shared(&program, asked).is_some());
        assert!(turn.shared(&program, ended).is_some());
        assert!(
            turn.shared(&program, ended + moment).is_none(),
            "an old one"
        );
        for other in [
            ResolvedProfileProgram {
                program: BeforeProgram::OnPath("other".into()),
                ..program.clone()
            },
            ResolvedProfileProgram {
                args: vec!["home".into()],
                ..program.clone()
            },
        ] {
            assert!(turn.shared(&other, asked).is_none(), "{other:?}");
        }
    }

    /// A program of a relative folder of the `PATH`, or of the current directory, is never the one
    /// that runs.
    #[test]
    fn a_name_is_never_found_in_the_current_directory() {
        let here = std::env::current_dir().unwrap();
        let dir = tempfile::tempdir_in(&here).unwrap();
        let name = if cfg!(windows) {
            "planted.exe"
        } else {
            "planted"
        };
        let file = dir.path().join(name);
        std::fs::write(&file, "x").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let relative = PathBuf::from(dir.path().file_name().unwrap());
        assert!(relative.join(name).is_file(), "it is there from here");
        let planted = BeforeProgram::OnPath("planted".into());
        for folders in [
            vec![],
            vec![relative.clone()],
            vec![PathBuf::new(), ".".into()],
        ] {
            assert_eq!(
                find(&planted, &folders),
                Err(ProgramMissing::NotOnPath {
                    program: "planted".into()
                }),
                "{folders:?}"
            );
        }
        let absolute = dir.path().to_path_buf();
        assert_eq!(find(&planted, &[relative, absolute]), Ok(file.clone()));
        // An absolute path, with its extension or without it.
        let written = BeforeProgram::File(dir.path().join("planted"));
        assert_eq!(find(&written, &[]), Ok(file));
        assert!(matches!(
            find(&BeforeProgram::File(dir.path().join("other")), &[]),
            Err(ProgramMissing::NoFile { .. })
        ));
    }
}
