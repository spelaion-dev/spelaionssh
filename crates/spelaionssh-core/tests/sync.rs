//! Comparing and synchronising a folder with testing/docker's target, with SFTP and without it
//! (FILE-11): the same tests on both servers, since what they can do differs. Without
//! testing/docker's variables each test says it was skipped, and skipped is not tested.
//!
//! They try to get around the barrier: files, folders and links that change after the
//! person saw the list.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicU64;
use std::time::Duration;

use spelaionssh_config::{ConnectionId, ConnectionKey};
use spelaionssh_core::compare::{Comparison, Found, Groups, compare};
use spelaionssh_core::files::{Files, RemotePath};
use spelaionssh_core::sync::{Direction, Review, SyncRefused};
use spelaionssh_core::transfers::{
    SyncCounts, SyncProblem, SyncTrouble, TransferFailure, TransferId, TransferState,
};
use spelaionssh_core::{Config, Core, KnownHosts, NonInteractive};
use spelaionssh_testing as env;

const LIMIT: Duration = Duration::from_secs(120);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Server {
    Sftp,
    WithoutSftp,
}

struct Setup {
    core: Core,
    key: ConnectionKey,
    files: Arc<Files>,
    base: String,
    here: PathBuf,
    dir: spelaionssh_testing::Folder,
}

/// The server, of the environment type `environment`, when it says one, and an empty
/// folder on each side.
async fn setup(server: Server, name: &str, environment: Option<&str>) -> Option<Setup> {
    let (address, host_key) = match server {
        Server::Sftp => (env::address(env::SSH_TARGET)?, "target"),
        Server::WithoutSftp => (env::address(env::SSH_NOSFTP)?, "target-nosftp"),
    };
    let keys = env::keys()?;
    let (host, port) = address.rsplit_once(':').unwrap();
    let dir = spelaionssh_testing::folder();
    std::fs::create_dir_all(dir.path().join("servers")).unwrap();
    let environment = environment
        .map(|name| format!("env = \"{name}\"\n"))
        .unwrap_or_default();
    std::fs::write(
        dir.path().join("servers/server.toml"),
        format!(
            "schema_version = 1\nhost = \"{host}\"\nport = {port}\nuser = \"{}\"\nauth = [\"key\"]\n\
             identity_file = '{}'\n{environment}",
            env::SSH_USER,
            keys.join("id_ed25519").display()
        ),
    )
    .unwrap();
    let public =
        std::fs::read_to_string(keys.join(format!("hostkeys/{host_key}/ssh_host_ed25519_key.pub")))
            .unwrap();
    let public: Vec<&str> = public.split_whitespace().take(2).collect();
    let known = dir.path().join("known_hosts");
    std::fs::write(&known, format!("[{host}]:{port} {}\n", public.join(" "))).unwrap();
    let core = Core::new(
        Config::load(dir.path(), &[]),
        KnownHosts {
            team_files: Vec::new(),
            user_file: Some(known),
            app_file: dir.path().join("app_known_hosts"),
        },
    );
    let key = ConnectionKey::personal(ConnectionId::new("server"));
    let files = Arc::new(
        core.open_files(&key, Arc::new(NonInteractive))
            .await
            .unwrap_or_else(|error| panic!("{error}")),
    );
    assert_eq!(
        files.without_sftp_subsystem(),
        server == Server::WithoutSftp
    );
    let base = format!("/tmp/spelaion-sync-{name}-{}", std::process::id());
    let _ = files.remove_tree(&RemotePath::from(base.as_str())).await;
    files
        .make_folder(&RemotePath::from(base.as_str()))
        .await
        .expect("mkdir");
    let here = dir.path().join("here");
    std::fs::create_dir(&here).unwrap();
    Some(Setup {
        core,
        key,
        files,
        base,
        here,
        dir,
    })
}

fn set_modified(path: &Path, seconds: f64) {
    let file = std::fs::File::options().write(true).open(path).unwrap();
    file.set_modified(std::time::UNIX_EPOCH + Duration::from_secs_f64(seconds))
        .unwrap();
}

impl Setup {
    fn remote(&self, name: &str) -> RemotePath {
        RemotePath::from(format!("{}/{name}", self.base).as_str())
    }

    /// Writes a file here, changed `seconds` after 1970.
    fn here(&self, name: &str, text: &str, seconds: f64) {
        let path = self.here.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        set_modified(&path, seconds);
    }

    /// Writes a file on the server, changed when it is written.
    async fn there(&self, name: &str, text: &str) {
        let scratch = self.dir.path().join("scratch");
        std::fs::write(&scratch, text).unwrap();
        self.files
            .upload(&scratch, &self.remote(name))
            .await
            .unwrap_or_else(|error| panic!("{name}: {error}"));
    }

    async fn folder_there(&self, name: &str) {
        self.files.make_folder(&self.remote(name)).await.unwrap();
    }

    async fn text_there(&self, name: &str) -> Option<String> {
        let copy = self.dir.path().join("copy");
        self.files.download(&self.remote(name), &copy).await.ok()?;
        Some(std::fs::read_to_string(&copy).unwrap())
    }

    fn text_here(&self, name: &str) -> Option<String> {
        std::fs::read_to_string(self.here.join(name)).ok()
    }

    async fn compare(&self) -> Comparison {
        compare(
            self.files.clone(),
            self.here.clone(),
            RemotePath::from(self.base.as_str()),
            Arc::new(AtomicU64::new(0)),
        )
        .await
        .unwrap_or_else(|error| panic!("{error}"))
    }

    async fn review(&self, direction: Direction, delete: bool) -> Review {
        let mut review = Review::new(Arc::new(self.compare().await));
        review.choose(direction, delete);
        review
    }

    fn start(&self, review: &Review) -> TransferId {
        self.core
            .start_sync(
                &self.key,
                self.files.clone(),
                review,
                review.revision(),
                true,
            )
            .unwrap_or_else(|error| panic!("{error}"))
    }

    async fn finished(&self, id: TransferId) -> TransferState {
        tokio::time::timeout(LIMIT, self.core.transfers().settled())
            .await
            .expect("in time");
        self.core.transfers().state(id).unwrap()
    }

    /// Runs `review`: what it copied, what else it did, and what it reports.
    async fn run(&self, review: &Review) -> (u64, SyncCounts, Vec<SyncProblem>) {
        let id = self.start(review);
        let state = self.finished(id).await;
        let problems = self.core.transfers().sync_problems(id);
        let TransferState::Done {
            files,
            sync: Some(counts),
            ..
        } = state
        else {
            panic!("{state:?}: {problems:?}");
        };
        (files, counts, problems)
    }

    async fn clean(self) {
        self.files
            .remove_tree(&RemotePath::from(self.base.as_str()))
            .await
            .expect("cleaned up");
    }
}

fn row(comparison: &Comparison, path: &str) -> u32 {
    (0..comparison.rows.len() as u32)
        .find(|index| comparison.path(*index) == path)
        .unwrap_or_else(|| panic!("no {path}"))
}

fn changed(path: &str) -> SyncProblem {
    SyncProblem {
        path: path.into(),
        what: SyncTrouble::Changed,
    }
}

async fn both_ways(server: Server) {
    let Some(setup) = setup(server, "ways", None).await else {
        return;
    };
    // Times with a fraction, which no server keeps.
    setup.here("a.txt", "one", 1_000_000.9);
    setup.here("docs/deep/ñandú 'q' $x.txt", "two", 1_500_000.4);
    setup.here("empty.txt", "", 1_000_000.0);
    std::fs::create_dir(setup.here.join("empty folder")).unwrap();
    setup.folder_there("old").await;
    setup.there("old/gone.txt", "gone").await;
    setup.there("a.txt", "another").await;

    let mut review = setup.review(Direction::ToServer, false).await;
    assert_eq!(
        review.comparison().groups(),
        Groups {
            only_here: 5,
            only_there: 2,
            different: 1,
            same: 0,
            set_aside: 0,
        }
    );
    let (files, counts, problems) = setup.run(&review).await;
    assert_eq!((files, counts), (3, SyncCounts::default()), "{problems:?}");
    assert_eq!(setup.text_there("a.txt").await.as_deref(), Some("one"));
    assert_eq!(
        setup
            .text_there("docs/deep/ñandú 'q' $x.txt")
            .await
            .as_deref(),
        Some("two")
    );
    // Nothing is deleted unless it is asked, and compared again nothing is different.
    assert_eq!(
        setup.text_there("old/gone.txt").await.as_deref(),
        Some("gone")
    );
    review = setup.review(Direction::ToServer, true).await;
    assert_eq!(
        review.comparison().groups(),
        Groups {
            only_there: 2,
            same: 3,
            ..Groups::default()
        }
    );
    assert_eq!(review.comparison().by_size, 0);
    let (files, counts, _) = setup.run(&review).await;
    assert_eq!((files, counts.deleted), (0, 2));
    assert!(setup.files.lstat(&setup.remote("old")).await.is_err());

    // Back: into an empty folder, with the server's times.
    std::fs::remove_dir_all(&setup.here).unwrap();
    setup.here("mine/x.txt", "x", 5.0e8);
    let review = setup.review(Direction::ToComputer, true).await;
    let (files, counts, problems) = setup.run(&review).await;
    assert_eq!((files, counts.deleted), (3, 2), "{problems:?}");
    assert_eq!(
        setup.text_here("docs/deep/ñandú 'q' $x.txt").as_deref(),
        Some("two")
    );
    assert!(setup.here.join("empty folder").is_dir());
    assert!(!setup.here.join("mine").exists());
    let again = setup.compare().await;
    assert_eq!(
        again.groups(),
        Groups {
            same: 3,
            ..Groups::default()
        }
    );
    assert!(
        again
            .rows
            .iter()
            .all(|row| !matches!(row.found, Found::FolderOnly(_)))
    );
    setup.clean().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_folder_goes_up_and_comes_back_the_same() {
    both_ways(Server::Sftp).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_folder_goes_up_and_comes_back_the_same_without_sftp() {
    both_ways(Server::WithoutSftp).await;
}

/// Everything that can change between the list and its run: each entry that did is left as it
/// is now and reported, and the others are done.
async fn changes_after_the_preview(server: Server) {
    let Some(setup) = setup(server, "after", None).await else {
        return;
    };
    for name in ["source", "target", "fine", "appears"] {
        setup.here(name, "mine", 1_000_000.0);
    }
    for name in ["target", "deleted", "swapped", "kept"] {
        setup.there(name, "theirs").await;
    }
    setup.folder_there("fills").await;
    setup.folder_there("link").await;
    setup.there("link/inside", "theirs").await;
    setup.folder_there("elsewhere").await;
    setup.here("link/new", "mine", 1_000_000.0);
    let mut review = setup.review(Direction::ToServer, true).await;
    let elsewhere = row(review.comparison(), "elsewhere");
    review.leave_out(elsewhere, true);

    setup.here("source", "mine, changed", 1_000_100.0);
    setup.there("target", "theirs, changed").await;
    setup.there("appears", "theirs").await;
    setup.there("kept", "theirs, changed").await;
    setup.there("fills/new", "theirs").await;
    // A folder swapped for a link to another: nothing is written or deleted through it.
    setup
        .files
        .remove_tree(&setup.remote("link"))
        .await
        .unwrap();
    setup.there("elsewhere/inside", "theirs").await;
    setup
        .files
        .make_symlink(&setup.remote("link"), &RemotePath::from("elsewhere"))
        .await
        .unwrap();

    let (files, counts, mut problems) = setup.run(&review).await;
    problems.sort_by(|a, b| a.path.cmp(&b.path));
    assert_eq!(files, 1, "only the file nobody touched");
    assert_eq!(counts.deleted, 2, "deleted and swapped: {problems:?}");
    assert_eq!(
        problems,
        [
            changed("appears"),
            SyncProblem {
                path: "fills".into(),
                what: SyncTrouble::NotEmpty,
            },
            changed("kept"),
            changed("link/inside"),
            changed("link/new"),
            changed("source"),
            changed("target"),
        ]
    );
    assert_eq!(counts.skipped, 7);
    for (name, text) in [
        ("target", "theirs, changed"),
        ("appears", "theirs"),
        ("kept", "theirs, changed"),
        ("fills/new", "theirs"),
        ("elsewhere/inside", "theirs"),
        ("fine", "mine"),
    ] {
        assert_eq!(
            setup.text_there(name).await.as_deref(),
            Some(text),
            "{name}"
        );
    }
    assert_eq!(setup.text_there("source").await, None);
    assert_eq!(setup.text_there("elsewhere/new").await, None);
    let left = setup.files.list_all(&setup.remote("")).await.unwrap();
    assert!(
        left.iter()
            .all(|entry| !entry.name.starts_with(b".spelaion")),
        "no staging is left"
    );
    setup.clean().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn what_changed_after_the_preview_is_left_alone() {
    changes_after_the_preview(Server::Sftp).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn what_changed_after_the_preview_is_left_alone_without_sftp() {
    changes_after_the_preview(Server::WithoutSftp).await;
}

/// The same on this computer.
#[tokio::test(flavor = "multi_thread")]
async fn what_changed_here_after_the_preview_is_left_alone() {
    let Some(setup) = setup(Server::Sftp, "here", None).await else {
        return;
    };
    for name in ["source", "target", "fine", "appears"] {
        setup.there(name, "theirs").await;
    }
    for name in ["target", "kept", "deleted"] {
        setup.here(name, "mine", 1_000_000.0);
    }
    std::fs::create_dir(setup.here.join("fills")).unwrap();
    let review = setup.review(Direction::ToComputer, true).await;
    setup.there("source", "theirs, changed").await;
    // The same size, a moment later: a server would not tell it.
    setup.here("target", "mike", 1_000_000.001);
    setup.here("kept", "mine, changed", 1_000_000.0);
    setup.here("appears", "mine", 1_000_000.0);
    setup.here("fills/new", "mine", 1_000_000.0);
    let (files, counts, mut problems) = setup.run(&review).await;
    problems.sort_by(|a, b| a.path.cmp(&b.path));
    assert_eq!((files, counts.deleted), (1, 1));
    assert_eq!(
        problems,
        [
            changed("appears"),
            SyncProblem {
                path: "fills".into(),
                what: SyncTrouble::NotEmpty,
            },
            changed("kept"),
            changed("source"),
            changed("target"),
        ]
    );
    for (name, text) in [
        ("target", Some("mike")),
        ("kept", Some("mine, changed")),
        ("appears", Some("mine")),
        ("fills/new", Some("mine")),
        ("fine", Some("theirs")),
        ("source", None),
        ("deleted", None),
    ] {
        assert_eq!(setup.text_here(name).as_deref(), text, "{name}");
    }
    let names = std::fs::read_dir(&setup.here).unwrap();
    assert!(
        names
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .all(|name| !name.starts_with(".spelaion"))
    );
    // The folder compared, swapped for another with the same path: nothing is done.
    let review = setup.review(Direction::ToComputer, true).await;
    std::fs::rename(&setup.here, setup.dir.path().join("moved")).unwrap();
    setup.here("fills/new", "mine", 1_000_000.0);
    let id = setup.start(&review);
    let state = setup.finished(id).await;
    assert!(matches!(state, TransferState::Failed { .. }), "{state:?}");
    assert_eq!(setup.text_here("fills/new").as_deref(), Some("mine"));
    setup.clean().await;
}

/// Makes `link` a link to the folder `target`: a junction on Windows, which needs no privilege.
fn link_folder(target: &Path, link: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link).unwrap();
    #[cfg(windows)]
    {
        let made = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .args([link, target])
            .output()
            .unwrap();
        assert!(made.status.success(), "{made:?}");
    }
}

/// A link of this computer is not followed when the folders are compared, nor one that takes
/// the place of a folder afterwards.
#[tokio::test(flavor = "multi_thread")]
async fn a_link_here_leads_nowhere() {
    let Some(setup) = setup(Server::Sftp, "links", None).await else {
        return;
    };
    let outside = setup.dir.path().join("outside");
    std::fs::create_dir(&outside).unwrap();
    std::fs::write(outside.join("precious"), "outside").unwrap();
    set_modified(&outside.join("precious"), 1_000_000.0);
    link_folder(&outside, &setup.here.join("link"));
    setup.here("folder/precious", "outside", 1_000_000.0);
    setup.folder_there("folder").await;
    setup.there("folder/new", "theirs").await;
    let up = setup.review(Direction::ToServer, true).await;
    assert_eq!(up.comparison().groups().set_aside, 1);
    let down = setup.review(Direction::ToComputer, true).await;

    std::fs::remove_dir_all(setup.here.join("folder")).unwrap();
    link_folder(&outside, &setup.here.join("folder"));
    let (files, counts, _) = setup.run(&down).await;
    assert_eq!((files, counts.deleted, counts.skipped), (0, 0, 2));
    let (files, ..) = setup.run(&up).await;
    assert_eq!(files, 0);
    assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 1);
    assert_eq!(setup.text_there("folder/precious").await, None);
    assert!(setup.files.lstat(&setup.remote("link")).await.is_err());
    setup.clean().await;
}

/// An entry that fails does not stop the others, but nothing is deleted while a copy failed;
/// tried again, only what is left is done.
#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_deleted_until_every_copy_is_done() {
    let Some(setup) = setup(Server::Sftp, "fails", None).await else {
        return;
    };
    setup.folder_there("closed").await;
    setup.there("old", "theirs").await;
    setup.here("closed/a", "mine", 1_000_000.0);
    setup.here("open", "mine", 1_000_000.0);
    let closed = setup.remote("closed");
    setup.files.set_permissions(&closed, 0o555).await.unwrap();
    let review = setup.review(Direction::ToServer, true).await;
    let id = setup.start(&review);
    let state = setup.finished(id).await;
    assert_eq!(
        state,
        TransferState::Failed {
            failure: TransferFailure::SyncInPart { failed: 1 }
        }
    );
    let problems = setup.core.transfers().sync_problems(id);
    assert!(
        matches!(&problems[..], [SyncProblem { path, what: SyncTrouble::Failed { .. } }]
            if path == "closed/a"),
        "{problems:?}"
    );
    assert_eq!(setup.text_there("open").await.as_deref(), Some("mine"));
    assert_eq!(setup.text_there("old").await.as_deref(), Some("theirs"));

    setup.files.set_permissions(&closed, 0o755).await.unwrap();
    setup
        .core
        .resume_transfer(id, Arc::new(NonInteractive))
        .await
        .unwrap();
    let state = setup.finished(id).await;
    assert!(
        matches!(
            state,
            TransferState::Done {
                files: 2,
                sync: Some(SyncCounts {
                    deleted: 1,
                    skipped: 0,
                    times_not_kept: 0
                }),
                ..
            }
        ),
        "{state:?}"
    );
    assert_eq!(setup.text_there("closed/a").await.as_deref(), Some("mine"));
    assert_eq!(setup.text_there("old").await, None);
    setup.clean().await;
}

/// The core refuses what the person did not see, and a deletion on a guarded server that was
/// not confirmed apart.
#[tokio::test(flavor = "multi_thread")]
async fn a_guarded_server_s_deletions_are_confirmed_apart() {
    let Some(setup) = setup(Server::Sftp, "guarded", Some("prod")).await else {
        return;
    };
    setup.there("old", "theirs").await;
    setup.here("new", "mine", 1_000_000.0);
    let start = |review: &Review, revision: u32, confirmed: bool| {
        setup
            .core
            .start_sync(&setup.key, setup.files.clone(), review, revision, confirmed)
    };
    let mut review = setup.review(Direction::ToServer, true).await;
    assert_eq!(
        start(&review, review.revision(), false),
        Err(SyncRefused::MustConfirmGuarded {
            server: "server".into(),
            deleted: 1,
        })
    );
    // Shown before the deletions were asked for.
    assert_eq!(
        start(&review, review.revision() - 1, true),
        Err(SyncRefused::NotAsShown)
    );
    assert_eq!(setup.core.transfers().list(), []);
    review.choose(Direction::ToServer, false);
    let id = start(&review, review.revision(), false).expect("nothing is deleted");
    setup.finished(id).await;
    assert_eq!(setup.text_there("old").await.as_deref(), Some("theirs"));
    assert_eq!(setup.text_there("new").await.as_deref(), Some("mine"));
    // Deletions on this computer are not the server's.
    setup.here("mine", "mine", 1_000_000.0);
    let review = setup.review(Direction::ToComputer, true).await;
    let id = start(&review, review.revision(), false).expect("the server keeps everything");
    setup.finished(id).await;
    let review = setup.review(Direction::ToServer, true).await;
    assert_eq!(
        start(&review, review.revision(), true),
        Err(SyncRefused::Nothing)
    );
    setup.clean().await;
}
