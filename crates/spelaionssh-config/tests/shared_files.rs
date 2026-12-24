//! The files the Spelaion products share, read by `spelaion-files` (ADR-043), seen from here: what
//! 0.11.1 read, trusted and named before that is the same after. `fixtures/trusted_by_0_11` holds
//! a personal and a team folder, and the trust file 0.11.1 wrote for them.

#[path = "support/passwords.rs"]
mod passwords;

use std::fs;
use std::path::{Path, PathBuf};

use spelaionssh_config::{
    Config, ConnectionId, ConnectionKey, FieldChange, FolderRoot, FolderTrust, MaskPatternFault,
    MaskPatternProblem, ProfileError, ProfileFile, ProfileProblem, ProfileValue, ResolveError,
    SecretOwner, SecretRef, TRUST_FILE, TeamSnippetKey, save_personal_profile, secret_reference,
    team_folder_root,
};

use passwords::Saved;

fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let to = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy(&entry.path(), &to);
        } else {
            fs::copy(entry.path(), to).unwrap();
        }
    }
}

/// The folders of `trusted_by_0_11`, copied, with the trust file 0.11.1 wrote.
struct Before {
    personal: tempfile::TempDir,
    team: tempfile::TempDir,
}

impl Before {
    fn new() -> Self {
        let fixture =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/trusted_by_0_11");
        let before = Self {
            personal: tempfile::tempdir().unwrap(),
            team: tempfile::tempdir().unwrap(),
        };
        copy(&fixture.join("personal"), before.personal.path());
        copy(&fixture.join("team"), &before.team.path().join(".spelaion"));
        let trusted = fs::read_to_string(fixture.join("trusted-folders.toml")).unwrap();
        // Quoted as TOML writes it, which is not the same for a path with backslashes.
        let root = toml::Value::from(before.root().to_string()).to_string();
        before.write_trust(&trusted.replace("'@TEAM@'", &root));
        before
    }

    fn root(&self) -> FolderRoot {
        team_folder_root(self.team.path()).unwrap()
    }

    fn trust(&self) -> String {
        fs::read_to_string(self.personal.path().join(TRUST_FILE)).unwrap()
    }

    fn write_trust(&self, text: &str) {
        let file = self.personal.path().join(TRUST_FILE);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }

    /// Replaces `from`, which is there once, in the team folder's `file`.
    fn edit(&self, file: &str, from: &str, to: &str) {
        let path = self.team.path().join(".spelaion").join(file);
        let text = fs::read_to_string(&path).unwrap();
        assert_eq!(text.matches(from).count(), 1, "{file}: {from}");
        fs::write(path, text.replace(from, to)).unwrap();
    }

    /// As 0.11.1 would have trusted `file` with `to` in the place of `from`: both in the file and
    /// in what was trusted.
    fn edit_as_trusted(&self, file: &str, from: &str, to: &str, trusted: (&str, &str)) {
        self.edit(file, from, to);
        let text = self.trust();
        assert_eq!(text.matches(trusted.0).count(), 1, "{}", trusted.0);
        self.write_trust(&text.replace(trusted.0, trusted.1));
    }

    fn config(&self) -> Config {
        Config::load(self.personal.path(), &[self.root()])
    }

    /// Everything the review shows: each item's name, then its changes.
    fn review(&self) -> Vec<(String, Vec<FieldChange>)> {
        match self.config().folder_trust(&self.root()) {
            FolderTrust::Trusted { review } => review
                .into_iter()
                .map(|item| (item.item.label(), item.changes))
                .collect(),
            other => panic!("not trusted: {other:?}"),
        }
    }

    fn server(&self, id: &str) -> Result<(), ResolveError> {
        let key = ConnectionKey::in_folder(self.root(), ConnectionId::new(id));
        self.config().resolve_with(&key, &|_| None).map(|_| ())
    }
}

fn change(field: &str, before: &str, after: &str) -> FieldChange {
    FieldChange {
        field: field.into(),
        before: Some(before.into()),
        after: Some(after.into()),
    }
}

/// Free tables, references of every kind, profiles, types and `known_hosts`: the update asks for
/// nothing, and trusting the folder again writes the same file.
#[test]
fn a_folder_trusted_by_0_11_asks_for_nothing() {
    let before = Before::new();
    assert_eq!(before.review(), []);
    for id in ["plain", "prod/web", "prod/db"] {
        assert_eq!(before.server(id), Ok(()), "{id}");
    }
    let config = before.config();
    assert_eq!(config.clusters().len(), 3);
    for cluster in config.clusters() {
        assert!(config.resolve_cluster(&cluster.key).is_ok(), "{cluster:?}");
    }
    let snippet = TeamSnippetKey {
        folder: before.root(),
        id: "disk".into(),
    };
    assert!(config.team_snippet(&snippet).is_ok());

    let as_0_11_wrote_it = before.trust();
    config
        .trust_folder(&before.root(), &mut Saved::default())
        .unwrap();
    assert_eq!(before.trust().trim_end(), as_0_11_wrote_it.trim_end());
}

/// Whatever names the team gives the keys of a table that is free, a change is a change.
#[test]
fn a_change_under_any_name_of_a_free_table_is_reviewed() {
    let unquoted = |text: &str| format!("\"{text}\"");
    for (file, field, old, item) in [
        (
            "servers/prod/web.toml",
            "session.env.secret",
            "alone in a server",
            "servers/prod/web.toml",
        ),
        (
            "servers/prod/_folder.toml",
            "session.env.secret",
            "alone in a folder",
            "servers/prod/_folder.toml",
        ),
        (
            "clusters/labels.toml",
            "selector.secret",
            "orders",
            "clusters/labels.toml",
        ),
        (
            "clusters/more.toml",
            "selector.secret",
            "beside-others",
            "clusters/more.toml",
        ),
    ] {
        let before = Before::new();
        before.edit(file, &unquoted(old), "\"changed\"");
        assert_eq!(
            before.review(),
            [(
                item.to_owned(),
                vec![change(
                    &format!("{item}: {field}"),
                    &unquoted(old),
                    "\"changed\""
                )]
            )]
        );
        if file.starts_with("servers/") {
            assert!(matches!(
                before.server("prod/web"),
                Err(ResolveError::NeedsReview { .. })
            ));
        } else {
            let config = before.config();
            let key = config
                .clusters()
                .into_iter()
                .map(|cluster| cluster.key)
                .find(|key| file.contains(&key.id.to_string()))
                .unwrap();
            assert!(config.resolve_cluster(&key).is_err());
        }
    }
}

const NOT_A_REFERENCE: &str = "\"(not a secret reference)\"";

/// A password written where a reference goes, wherever a file has one: 0.11 copied it into the
/// trust file. That file is reviewed once more, no other is, and the copy goes.
#[test]
fn a_password_written_as_a_reference_is_reviewed_once_and_no_longer_kept() {
    for (file, written, trusted) in [
        ("servers/plain.toml", "\"prompt\"", "'\"prompt\"'"),
        (
            "servers/_folder.toml",
            "\"keychain:team\"",
            "'\"keychain:team\"'",
        ),
        (
            "tunnels/bastion.toml",
            "\"keychain:proxy\"",
            "'\"keychain:proxy\"'",
        ),
        (
            "tunnels/bastion.toml",
            "\"keychain\"",
            "\"hops.2.password.secret\" = '\"keychain\"'",
        ),
    ] {
        let before = Before::new();
        let kept = trusted.replace(written, "\"hunter2\"");
        before.edit_as_trusted(file, written, "\"hunter2\"", (trusted, &kept));
        assert!(before.trust().contains("hunter2"));

        let review = before.review();
        let [(item, changes)] = review.as_slice() else {
            panic!("{file}: {review:?}");
        };
        assert_eq!(item, file);
        let [only] = changes.as_slice() else {
            panic!("{file}: {changes:?}");
        };
        assert!(only.field.ends_with("password.secret"), "{only:?}");
        assert_eq!(only.after.as_deref(), Some(NOT_A_REFERENCE), "{file}");

        let config = before.config();
        let FolderTrust::Trusted { review } = config.folder_trust(&before.root()) else {
            panic!("not trusted");
        };
        config
            .accept_items(&before.root(), &review, &mut Saved::default())
            .unwrap();
        assert_eq!(before.review(), [], "{file}");
        assert!(!before.trust().contains("hunter2"), "{file}");
    }
}

/// Another text that is no reference either is not a change to accept, and it still reads nothing.
#[test]
fn a_reference_that_is_not_one_never_becomes_one_unseen() {
    let before = Before::new();
    before.edit("servers/plain.toml", "\"prompt\"", "\"hunter2\"");
    before
        .config()
        .trust_folder(&before.root(), &mut Saved::default())
        .unwrap();
    before.edit("servers/plain.toml", "\"hunter2\"", "\"hunter3\"");
    assert_eq!(before.review(), []);
    let error = before.server("plain").unwrap_err().to_string();
    assert!(!error.contains("hunter"), "{error}");
    // As soon as it is one, it is a change.
    for reference in [
        "keychain",
        "keychain:other",
        "env:HOME",
        "cmd: x",
        "op://a/b/c",
    ] {
        before.edit(
            "servers/plain.toml",
            "\"hunter3\"",
            &format!("\"{reference}\""),
        );
        assert_eq!(
            before.review(),
            [(
                "servers/plain.toml".to_owned(),
                vec![change(
                    "servers/plain.toml: password.secret",
                    NOT_A_REFERENCE,
                    &format!("\"{reference}\"")
                )]
            )]
        );
        before.edit(
            "servers/plain.toml",
            &format!("\"{reference}\""),
            "\"hunter3\"",
        );
    }
}

// What one masking pattern that is not one stops: `connection-types.toml` does not load.

const EMPTY_PATTERN: (&str, &str) = ("\"iban\"", "\"\"");

/// In a trusted team folder the types a server was trusted with are not known any more, so
/// everything that types can hold back waits, a server with no type included. The rest goes on.
#[test]
fn a_wrong_pattern_in_a_team_folder_stops_that_folders_connections() {
    let before = Before::new();
    fs::write(
        before.team.path().join(".spelaion/servers/untyped.toml"),
        "schema_version = 1\nhost = \"h\"\n",
    )
    .unwrap();
    before
        .config()
        .trust_folder(&before.root(), &mut Saved::default())
        .unwrap();
    assert_eq!(before.server("untyped"), Ok(()));
    before.edit("connection-types.toml", EMPTY_PATTERN.0, EMPTY_PATTERN.1);
    let config = before.config();
    for id in ["untyped", "plain", "prod/web", "prod/db"] {
        assert!(
            matches!(before.server(id), Err(ResolveError::NeedsReview { .. })),
            "{id}"
        );
    }
    for cluster in config.clusters() {
        assert!(config.resolve_cluster(&cluster.key).is_err(), "{cluster:?}");
    }
    // The snippets, the person's own servers and what the folder says of host keys do not wait.
    let snippet = TeamSnippetKey {
        folder: before.root(),
        id: "disk".into(),
    };
    assert!(config.team_snippet(&snippet).is_ok());
    let home = ConnectionKey::personal(ConnectionId::new("home"));
    assert!(config.resolve_with(&home, &|_| None).is_ok());
    assert!(config.trusted_known_hosts(&before.root()).is_some());

    // The file's problem says which pattern it is.
    let problems = config.problems();
    let [problem] = problems.as_slice() else {
        panic!("{problems:?}");
    };
    assert!(problem.file.ends_with("connection-types.toml"));
    assert_eq!(
        MaskPatternProblem::of(problem),
        Some(MaskPatternProblem {
            type_id: "critical".into(),
            fault: MaskPatternFault::Empty { number: 2 },
        })
    );

    // Mended, all is as it was, with nothing to accept.
    before.edit("connection-types.toml", EMPTY_PATTERN.1, EMPTY_PATTERN.0);
    assert_eq!(before.review(), []);
}

/// In the personal folder only what has an environment type waits: the file may guard any.
#[test]
fn a_wrong_pattern_in_the_personal_folder_stops_what_has_a_type() {
    let before = Before::new();
    fs::write(
        before.personal.path().join("connection-types.toml"),
        "schema_version = 1\n[types.prod]\nmask_columns = [\"\"]\n",
    )
    .unwrap();
    fs::write(
        before.personal.path().join("servers/untyped.toml"),
        "schema_version = 1\nhost = \"h\"\nuser = \"u\"\n",
    )
    .unwrap();
    let config = before.config();
    let personal =
        |id: &str| config.resolve_with(&ConnectionKey::personal(ConnectionId::new(id)), &|_| None);
    assert!(personal("untyped").is_ok());
    assert!(matches!(
        personal("home"),
        Err(ResolveError::Invalid { .. })
    ));
    // A team's server with a type waits too; its folder has nothing to review.
    assert!(matches!(
        before.server("prod/web"),
        Err(ResolveError::Invalid { .. })
    ));
    assert_eq!(before.review(), []);
    assert_eq!(config.problems().len(), 1);
}

// Profiles.

/// Every reason a profile is not saved for reaches the window as a value: the shared crate gives
/// it as a sentence, and a new or reworded one is found here.
#[test]
fn a_profile_that_cannot_be_says_why_as_a_value() {
    use ProfileProblem as P;
    use ProfileValue as V;
    let ssm = "[ssm]\ntarget = \"i-1\"\n";
    let kube = |text: &str| format!("[kubernetes]\n{text}\n");
    let hop = "[[hops]]\nhost = \"h\"\nuser = \"u\"\n";
    let proxy = |text: &str| format!("[proxy]\n{text}\n");
    let cases: Vec<(String, P)> = vec![
        (String::new(), P::NoWay),
        (
            format!("{}{hop}", kube("resource = \"svc/a\"")),
            P::KubernetesWithOthers,
        ),
        (
            format!("keepalive_interval = 5\n{}", kube("resource = \"svc/a\"")),
            P::KubernetesSshSettings,
        ),
        (kube("resource = \"a\""), P::KubernetesResource),
        (kube("resource = \"node/a\""), P::KubernetesResource),
        (
            kube("resource = \" \""),
            P::Empty {
                value: V::KubernetesResource,
            },
        ),
        (
            kube("resource = \"svc/a\"\ncontext = \"\""),
            P::Empty {
                value: V::KubernetesContext,
            },
        ),
        (
            kube("resource = \"svc/a\"\nnamespace = \"a\\u200Bb\""),
            P::HiddenCharacters {
                value: V::KubernetesNamespace,
            },
        ),
        (
            kube("resource = \"svc/a\"\nkubeconfig = \"\""),
            P::Empty {
                value: V::KubernetesKubeconfig,
            },
        ),
        (
            kube("resource = \"svc/a\"\nkubectl = \"\""),
            P::Empty {
                value: V::KubernetesKubectl,
            },
        ),
        (
            format!("{ssm}{}", proxy("type = \"http\"\nhost = \"p\"\nport = 1")),
            P::SsmAndProxy,
        ),
        (format!("{ssm}{hop}command = \"x\"\n"), P::CommandAndSsm),
        ("[ssm]\ntarget = \"\"\n".to_owned(), P::SsmNoTarget),
        (
            format!("{ssm}region = \"\"\n"),
            P::Empty {
                value: V::SsmRegion,
            },
        ),
        (
            format!("{ssm}profile = \"\"\n"),
            P::Empty {
                value: V::SsmProfile,
            },
        ),
        (
            format!("{ssm}aws = \"a\\u200Bb\"\n"),
            P::HiddenCharacters { value: V::SsmAws },
        ),
        (
            proxy("type = \"http\"\nhost = \" \"\nport = 1"),
            P::ProxyNoHost,
        ),
        (
            proxy("type = \"http\"\nhost = \"p\"\nport = 0"),
            P::ProxyPort,
        ),
        (
            proxy("type = \"http\"\nhost = \"p\"\nport = 1\npassword = { secret = \"prompt\" }"),
            P::ProxyPasswordWithoutUser,
        ),
        (
            proxy(
                "type = \"socks4\"\nhost = \"p\"\nport = 1\nuser = \"u\"\npassword = { secret = \"prompt\" }",
            ),
            P::Socks4Password,
        ),
        (
            format!(
                "{}{hop}command = \"x\"\n",
                proxy("type = \"http\"\nhost = \"p\"\nport = 1")
            ),
            P::CommandAndProxy,
        ),
        (
            format!("keepalive_interval = 999999\n{hop}"),
            P::KeepaliveInterval { max: 86_400 },
        ),
        (
            format!("keepalive_count = 999999\n{hop}"),
            P::KeepaliveCount { max: 1000 },
        ),
        (
            format!("connect_timeout = 999999\n{hop}"),
            P::ConnectTimeout { max: 600 },
        ),
    ];
    let dir = tempfile::tempdir().unwrap();
    for (text, expected) in cases {
        let profile: ProfileFile =
            toml::from_str(&format!("schema_version = 1\n{text}")).expect(&text);
        match save_personal_profile(dir.path(), "x", &profile) {
            Err(ProfileError::Invalid(problem)) => assert_eq!(problem, expected, "{text}"),
            other => panic!("{text}: {other:?}"),
        }
        assert!(!dir.path().join("tunnels/x.toml").exists(), "{text}");
    }
}

// Which entry a password is read from.

/// A team's file cannot name an entry of the person's, nor of another folder, whatever it writes.
#[test]
fn a_team_file_names_no_entry_but_its_folders_own() {
    let folder = FolderRoot::new(if cfg!(windows) {
        r"C:\work\a"
    } else {
        "/work/a"
    });
    let owners = [
        SecretOwner::Server(ConnectionKey::in_folder(
            folder.clone(),
            ConnectionId::new("web"),
        )),
        SecretOwner::ProfileHop {
            layer: Some(folder.clone()),
            profile: "bastion".into(),
            hop: 0,
        },
        SecretOwner::ProfileProxy {
            layer: Some(folder.clone()),
            profile: "bastion".into(),
        },
    ];
    let shared = if cfg!(windows) {
        r"repo:\\?\C:\work\a//"
    } else {
        "repo:/work/a//"
    };
    for owner in &owners {
        for name in [
            "directory",
            "~/tunnel/bastion/1/password",
            "../b//directory",
            "/directory",
            "ssh~/home/password",
            "repo:/work/b//directory",
            "ssh-repo:/work/b//web/password",
            "key:/home/ana/.ssh/id_ed25519",
        ] {
            match secret_reference(&format!("keychain:{name}"), owner) {
                Ok(SecretRef::Keychain { entry }) => {
                    assert_eq!(entry, format!("{shared}{name}"), "{owner:?}");
                }
                Ok(other) => panic!("{name}: {other:?}"),
                Err(problem) => assert!(!problem.to_string().contains(name), "{problem}"),
            }
        }
        for program in ["cmd: pass show x", "op://vault/item/field", " cmd:x "] {
            assert!(secret_reference(program, owner).is_err(), "{program}");
        }
    }
}

/// A folder that is not on disk, named by hand in the list, still has the names it had.
#[test]
fn a_folder_out_of_reach_keeps_its_names() {
    let folder = FolderRoot::new(Path::new("team"));
    let owner = SecretOwner::ProfileProxy {
        layer: Some(folder),
        profile: "bastion".into(),
    };
    let entry = owner.own_entry();
    assert!(entry.starts_with("repo:"), "{entry}");
    assert!(
        entry.ends_with("//tunnel/bastion/proxy/password"),
        "{entry}"
    );
}
