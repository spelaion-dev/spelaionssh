//! A container saved as a connection (SSH-96, CONT-6): a server's `[container]`, resolved into
//! the connection's `SavedContainer`, refused where it cannot be what it says, and under a team
//! folder's trust and review like every other field (ADR-014).

#[path = "support/passwords.rs"]
mod passwords;

use std::fs;
use std::path::{Path, PathBuf};

use spelaionssh_config::{
    Config, ConnectionId, ConnectionKey, ContainerEngineName, ContainerFind, ContainerSessionKind,
    FolderTrust, ResolveError, ResolvedConnection, SavedContainer, team_folder_root,
};

use passwords::Saved;

fn write(root: &Path, relative: &str, text: &str) -> PathBuf {
    let path = relative
        .split('/')
        .fold(root.to_path_buf(), |path, part| path.join(part));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, text).unwrap();
    path
}

fn resolve(config: &Config, id: &str) -> Result<ResolvedConnection, ResolveError> {
    config.resolve_with(&ConnectionKey::personal(ConnectionId::new(id)), &|_| None)
}

fn invalid_message(error: ResolveError) -> String {
    match error {
        ResolveError::Invalid { problem, .. } => problem.to_string(),
        other => panic!("expected Invalid, got {other:?}"),
    }
}

const HOST: &str = "schema_version = 1\nhost = \"docker.internal\"\nuser = \"ops\"\n";

#[test]
fn a_container_by_name_or_by_label_resolves_with_its_engine_and_session() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "servers/app.toml",
        &format!("{HOST}[container]\nname = \"app\"\n"),
    );
    write(
        dir.path(),
        "servers/web-logs.toml",
        &format!(
            "{HOST}[container]\nengine = \"podman\"\nlabel = \"com.example/role=web\"\nsession = \"logs\"\n"
        ),
    );
    write(dir.path(), "servers/plain.toml", HOST);
    let config = Config::load(dir.path(), &[]);
    assert_eq!(
        resolve(&config, "app").unwrap().container,
        Some(SavedContainer {
            engine: None,
            find: ContainerFind::Name("app".into()),
            session: ContainerSessionKind::Shell,
        })
    );
    assert_eq!(
        resolve(&config, "web-logs").unwrap().container,
        Some(SavedContainer {
            engine: Some(ContainerEngineName::Podman),
            find: ContainerFind::Label {
                key: "com.example/role".into(),
                value: "web".into(),
            },
            session: ContainerSessionKind::Logs,
        })
    );
    assert_eq!(resolve(&config, "plain").unwrap().container, None);
}

#[test]
fn a_container_that_cannot_be_what_it_says_is_refused_with_why() {
    let dir = tempfile::tempdir().unwrap();
    for (id, section, said) in [
        (
            "both",
            "name = \"a\"\nlabel = \"k=v\"\n",
            "both `name` and `label`",
        ),
        (
            "neither",
            "session = \"shell\"\n",
            "neither `name` nor `label`",
        ),
        (
            "injection",
            "name = \"app;id\"\n",
            "is not a container's name",
        ),
        (
            "option",
            "name = \"--privileged\"\n",
            "is not a container's name",
        ),
        ("spaces", "label = \"k=a b\"\n", "is not `key=value`"),
        ("subshell", "label = \"k=$(id)\"\n", "is not `key=value`"),
        ("no-equals", "label = \"role\"\n", "is not `key=value`"),
    ] {
        write(
            dir.path(),
            &format!("servers/{id}.toml"),
            &format!("{HOST}[container]\n{section}"),
        );
        let config = Config::load(dir.path(), &[]);
        let message = invalid_message(resolve(&config, id).unwrap_err());
        assert!(message.contains(said), "{id}: {message}");
    }
    write(
        dir.path(),
        "servers/telnet.toml",
        "schema_version = 1\nprotocol = \"telnet\"\nhost = \"switch\"\n[container]\nname = \"a\"\n",
    );
    let config = Config::load(dir.path(), &[]);
    let message = invalid_message(resolve(&config, "telnet").unwrap_err());
    assert!(message.contains("not for a Telnet server"), "{message}");
}

#[test]
fn a_team_folder_s_container_is_reviewed_like_any_field() {
    let personal = tempfile::tempdir().unwrap();
    let team = tempfile::tempdir().unwrap();
    let file = write(
        team.path(),
        ".spelaion/servers/app.toml",
        &format!("{HOST}[container]\nname = \"app\"\n"),
    );
    let root = team_folder_root(team.path()).unwrap();
    let key = ConnectionKey::in_folder(root.clone(), ConnectionId::new("app"));
    let config = Config::load(personal.path(), std::slice::from_ref(&root));
    config.trust_folder(&root, &mut Saved::default()).unwrap();
    let config = Config::load(personal.path(), std::slice::from_ref(&root));
    assert!(
        config
            .resolve_with(&key, &|_| None)
            .unwrap()
            .container
            .is_some()
    );

    // The team changes which container it opens: nothing of it is used until reviewed.
    fs::write(&file, format!("{HOST}[container]\nlabel = \"role=db\"\n")).unwrap();
    let config = Config::load(personal.path(), std::slice::from_ref(&root));
    match config.resolve_with(&key, &|_| None) {
        Err(ResolveError::NeedsReview { changes, .. }) => {
            let fields: Vec<&str> = changes.iter().map(|c| c.field.as_str()).collect();
            // Each named with its file: `servers/app.toml: container.label`.
            for field in ["container.label", "container.name"] {
                assert!(
                    fields
                        .iter()
                        .any(|said| said.ends_with(&format!(": {field}"))),
                    "{fields:?}"
                );
            }
        }
        other => panic!("expected NeedsReview, got {other:?}"),
    }
    match config.folder_trust(&root) {
        FolderTrust::Trusted { review } => assert_eq!(review.len(), 1),
        other => panic!("expected a trusted folder, got {other:?}"),
    }
}
