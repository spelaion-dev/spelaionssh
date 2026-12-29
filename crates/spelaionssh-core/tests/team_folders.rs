//! A team folder's server in the core (SSH-84, ADR-014): one that changed after its session was
//! opened is not reconnected, nor opened again, until the change is accepted; the session that
//! is already there goes on. No server is needed: the team's server is unreachable, and what
//! is checked is what the core refuses before connecting.

#[path = "../../spelaionssh-config/tests/support/passwords.rs"]
mod passwords;

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use spelaionssh_config::{ConnectionId, FolderRoot, FolderTrust, team_folder_root};
use spelaionssh_core::{
    Config, ConnectionKey, Core, KnownHosts, NonInteractive, ResolveError, SessionState,
    TerminalSize,
};

use passwords::Saved;

const SIZE: TerminalSize = TerminalSize { cols: 80, rows: 24 };

fn write(root: &Path, relative: &str, text: &str) {
    let path = relative
        .split('/')
        .fold(root.to_path_buf(), |path, part| path.join(part));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn server(port: u16) -> String {
    format!("schema_version = 1\nhost = \"127.0.0.1\"\nport = {port}\nuser = \"u\"\n")
}

#[tokio::test(flavor = "multi_thread")]
async fn a_changed_team_server_is_not_reconnected_or_opened_until_accepted() {
    let personal = spelaionssh_testing::folder();
    let team = spelaionssh_testing::folder();
    write(team.path(), ".spelaion/servers/web.toml", &server(1));
    let root: FolderRoot = team_folder_root(team.path()).unwrap();
    let load = || Config::load(personal.path(), std::slice::from_ref(&root));
    load().trust_folder(&root, &mut Saved::default()).unwrap();

    let core = Core::new(
        load(),
        KnownHosts {
            team_files: Vec::new(),
            user_file: None,
            app_file: personal.path().join("known_hosts"),
        },
    );
    let key = ConnectionKey::in_folder(root.clone(), ConnectionId::new("web"));
    let session = core
        .open(&key, SIZE, Arc::new(NonInteractive))
        .await
        .expect("trusted and unchanged, it resolves");
    // Unreachable: it fails, and waits.
    let failed = || {
        core.sessions()
            .iter()
            .any(|summary| matches!(summary.state, SessionState::Failed { .. }))
    };
    for _ in 0..100 {
        if failed() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(failed(), "{:?}", core.sessions());

    // A pull changes the server's port; the app reads the files again, as it does before
    // reconnecting.
    write(team.path(), ".spelaion/servers/web.toml", &server(2));
    core.reload(load());
    assert!(matches!(
        core.reconnect(session, Arc::new(NonInteractive)),
        Err(ResolveError::NeedsReview { .. })
    ));
    assert!(matches!(
        core.open(&key, SIZE, Arc::new(NonInteractive)).await,
        Err(ResolveError::NeedsReview { .. })
    ));
    // The session that was there is still there, as it was.
    assert_eq!(core.sessions().len(), 1);

    // Accepted, it reconnects.
    let config = load();
    let FolderTrust::Trusted { review } = config.folder_trust(&root) else {
        panic!("trusted");
    };
    config
        .accept_items(&root, &review, &mut Saved::default())
        .unwrap();
    core.reload(load());
    core.reconnect(session, Arc::new(NonInteractive))
        .expect("accepted, it resolves");
    core.close(session);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_team_server_of_an_untrusted_folder_is_never_opened() {
    let personal = spelaionssh_testing::folder();
    let team = spelaionssh_testing::folder();
    write(team.path(), ".spelaion/servers/web.toml", &server(1));
    let root = team_folder_root(team.path()).unwrap();
    let core = Core::new(
        Config::load(personal.path(), std::slice::from_ref(&root)),
        KnownHosts {
            team_files: Vec::new(),
            user_file: None,
            app_file: personal.path().join("known_hosts"),
        },
    );
    let key = ConnectionKey::in_folder(root.clone(), ConnectionId::new("web"));
    assert_eq!(
        core.open(&key, SIZE, Arc::new(NonInteractive))
            .await
            .unwrap_err(),
        ResolveError::Untrusted { folder: root }
    );
    assert!(core.sessions().is_empty());
}
