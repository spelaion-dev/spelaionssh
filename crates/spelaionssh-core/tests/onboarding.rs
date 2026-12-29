//! Every missing value asked once (SSH-85, TEAM-8, ADR-014): what a connection needs that this
//! person has not given, saved where it belongs, and only that. The ways around it are tried:
//! a value the connection did not ask for, another connection's entry, a server's own entry,
//! an untrusted or changed team folder.

#[path = "../../spelaionssh-config/tests/support/passwords.rs"]
mod passwords;

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::{Arc, Mutex};

use spelaionssh_config::{ClusterError, ClusterKey, ConnectionId, FolderRoot, team_folder_root};
use spelaionssh_core::onboarding::{GivenValues, OnboardingError};
use spelaionssh_core::secrets::{Keychain, KeychainError};
use spelaionssh_core::{Config, ConnectionKey, Core, KnownHosts, ResolveError, Secret};

use passwords::Saved;

/// A keychain in memory: entry → value.
#[derive(Default)]
struct MemoryKeychain {
    entries: Mutex<HashMap<String, String>>,
    missing: bool,
}

impl MemoryKeychain {
    fn value(&self, entry: &str) -> Option<String> {
        self.entries.lock().unwrap().get(entry).cloned()
    }
}

impl Keychain for MemoryKeychain {
    fn available(&self) -> bool {
        !self.missing
    }
    fn get(&self, entry: &str) -> Result<Option<Secret>, KeychainError> {
        Ok(self.value(entry).map(Secret::new))
    }
    fn set(&self, entry: &str, secret: &Secret) -> Result<(), KeychainError> {
        self.entries
            .lock()
            .unwrap()
            .insert(entry.into(), secret.expose().into());
        Ok(())
    }
    fn delete(&self, entry: &str) -> Result<(), KeychainError> {
        self.entries.lock().unwrap().remove(entry);
        Ok(())
    }
}

fn write(root: &Path, relative: &str, text: &str) {
    let path = relative
        .split('/')
        .fold(root.to_path_buf(), |path, part| path.join(part));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// A newcomer: a personal folder with nothing in it, and a team folder whose servers name a
/// user variable and a named password, and a profile whose hop names another.
struct Newcomer {
    personal: spelaionssh_testing::Folder,
    _team: spelaionssh_testing::Folder,
    root: FolderRoot,
    keychain: Arc<MemoryKeychain>,
    core: Core,
}

const SERVER: &str = "schema_version = 1\nhost = \"web.internal\"\nuser = \"${user.ad_user}\"\n\
                      auth = [\"password\"]\npassword = { secret = \"keychain:directory\" }\n";

impl Newcomer {
    fn new() -> Self {
        let personal = spelaionssh_testing::folder();
        let team = spelaionssh_testing::folder();
        write(team.path(), ".spelaion/servers/web.toml", SERVER);
        write(
            team.path(),
            ".spelaion/servers/db.toml",
            &SERVER.replace("web.internal", "db.internal"),
        );
        write(
            team.path(),
            ".spelaion/servers/inner.toml",
            "schema_version = 1\nhost = \"inner\"\nuser = \"u\"\ntunnel = \"bastion\"\n",
        );
        write(
            team.path(),
            ".spelaion/tunnels/bastion.toml",
            "schema_version = 1\n[[hops]]\nhost = \"bastion\"\nuser = \"${user.ad_user}\"\n\
             auth = [\"password\"]\npassword = { secret = \"keychain:bastion\" }\n",
        );
        write(
            personal.path(),
            "servers/own.toml",
            "schema_version = 1\nhost = \"own\"\nuser = \"me\"\npassword = { secret = \"keychain\" }\n",
        );
        let root = team_folder_root(team.path()).unwrap();
        Config::load(personal.path(), std::slice::from_ref(&root))
            .trust_folder(&root, &mut Saved::default())
            .unwrap();
        let keychain = Arc::new(MemoryKeychain::default());
        let core = Core::with_keychain(
            Config::load(personal.path(), std::slice::from_ref(&root)),
            KnownHosts {
                team_files: Vec::new(),
                user_file: None,
                app_file: personal.path().join("known_hosts"),
            },
            keychain.clone(),
        );
        Self {
            personal,
            _team: team,
            root,
            keychain,
            core,
        }
    }

    fn reload(&self) {
        self.core.reload(Config::load(
            self.personal.path(),
            std::slice::from_ref(&self.root),
        ));
    }

    fn key(&self, id: &str) -> ConnectionKey {
        ConnectionKey::in_folder(self.root.clone(), ConnectionId::new(id))
    }

    fn entry(&self, name: &str) -> String {
        format!(
            "repo:{}//{name}",
            std::fs::canonicalize(self.root.as_path())
                .unwrap()
                .display()
        )
    }
}

fn given(variables: &[(&str, &str)], secrets: &[(&str, &str)]) -> GivenValues {
    GivenValues {
        variables: variables
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect::<BTreeMap<_, _>>(),
        secrets: secrets
            .iter()
            .map(|(entry, value)| ((*entry).to_owned(), Secret::new(*value)))
            .collect(),
    }
}

#[test]
fn a_first_connection_asks_everything_once_and_a_second_asks_nothing() {
    let fx = Newcomer::new();
    let missing = fx.core.missing_values(&fx.key("web")).unwrap();
    assert_eq!(missing.variables, ["ad_user"]);
    assert_eq!(missing.secrets.len(), 1);
    assert_eq!(missing.secrets[0].name, "directory");
    assert_eq!(missing.secrets[0].entry, fx.entry("directory"));

    fx.core
        .give_values(
            &fx.key("web"),
            given(
                &[("ad_user", "jdoe")],
                &[(&fx.entry("directory"), "s3cret")],
            ),
        )
        .unwrap();
    fx.reload();
    // Saved where each belongs: the variable in user.toml, the secret in the keychain only.
    let user = std::fs::read_to_string(fx.personal.path().join("user.toml")).unwrap();
    assert!(user.contains("ad_user = \"jdoe\""), "{user}");
    assert!(!user.contains("s3cret"), "{user}");
    assert_eq!(
        fx.keychain.value(&fx.entry("directory")).as_deref(),
        Some("s3cret")
    );
    // The same connection, and another that names the same ones, ask nothing.
    assert!(fx.core.missing_values(&fx.key("web")).unwrap().is_empty());
    assert!(fx.core.missing_values(&fx.key("db")).unwrap().is_empty());
}

#[test]
fn a_routes_named_secret_is_asked_with_the_rest() {
    let fx = Newcomer::new();
    let missing = fx.core.missing_values(&fx.key("inner")).unwrap();
    assert_eq!(missing.variables, ["ad_user"]);
    let names: Vec<&str> = missing.secrets.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["bastion"]);
}

#[test]
fn a_value_the_connection_did_not_ask_for_saves_nothing() {
    let fx = Newcomer::new();
    // Another connection's entry, a server's own entry, and a variable nobody asked for: each
    // refuses the whole answer, with the asked values in it too.
    for answer in [
        given(
            &[("ad_user", "jdoe")],
            &[
                (&fx.entry("directory"), "s3cret"),
                (&fx.entry("bastion"), "other"),
            ],
        ),
        given(
            &[("ad_user", "jdoe")],
            &[
                (&fx.entry("directory"), "s3cret"),
                ("ssh~/own/password", "planted"),
            ],
        ),
        given(
            &[("ad_user", "jdoe"), ("shell", "/bin/evil")],
            &[(&fx.entry("directory"), "s3cret")],
        ),
        // The raw name a team file's secret would have in a personal file.
        given(&[], &[("directory", "s3cret")]),
    ] {
        assert!(matches!(
            fx.core.give_values(&fx.key("web"), answer),
            Err(OnboardingError::NotAsked { .. })
        ));
    }
    assert!(!fx.personal.path().join("user.toml").exists());
    assert!(fx.keychain.entries.lock().unwrap().is_empty());
}

#[test]
fn a_secret_already_kept_is_not_asked_and_not_written_over() {
    let fx = Newcomer::new();
    fx.keychain
        .set(&fx.entry("directory"), &Secret::new("kept"))
        .unwrap();
    let missing = fx.core.missing_values(&fx.key("web")).unwrap();
    assert!(missing.secrets.is_empty());
    assert!(matches!(
        fx.core.give_values(
            &fx.key("web"),
            given(&[], &[(&fx.entry("directory"), "replaced")])
        ),
        Err(OnboardingError::NotAsked { .. })
    ));
    assert_eq!(
        fx.keychain.value(&fx.entry("directory")).as_deref(),
        Some("kept")
    );
}

#[test]
fn an_untrusted_or_changed_team_folder_is_asked_nothing() {
    let fx = Newcomer::new();
    // Changed after trust: refused before anything is looked at.
    write(
        fx._team.path(),
        ".spelaion/servers/web.toml",
        &SERVER.replace("keychain:directory", "keychain:other"),
    );
    fx.reload();
    assert!(matches!(
        fx.core.missing_values(&fx.key("web")),
        Err(ResolveError::NeedsReview { .. })
    ));
    assert!(matches!(
        fx.core.give_values(
            &fx.key("web"),
            given(&[("ad_user", "x")], &[(&fx.entry("other"), "s")])
        ),
        Err(OnboardingError::Resolve(ResolveError::NeedsReview { .. }))
    ));
    // And a folder that was never trusted.
    let other = spelaionssh_testing::folder();
    write(other.path(), ".spelaion/servers/x.toml", SERVER);
    let root = team_folder_root(other.path()).unwrap();
    fx.core.reload(Config::load(
        fx.personal.path(),
        std::slice::from_ref(&root),
    ));
    assert!(matches!(
        fx.core
            .missing_values(&ConnectionKey::in_folder(root, ConnectionId::new("x"))),
        Err(ResolveError::Untrusted { .. })
    ));
    assert!(fx.keychain.entries.lock().unwrap().is_empty());
}

#[test]
fn the_settings_list_names_and_change_only_named_secrets() {
    let fx = Newcomer::new();
    let listed = fx.core.named_secrets();
    let names: Vec<(&str, Option<bool>)> = listed
        .iter()
        .map(|s| (s.secret.name.as_str(), s.stored))
        .collect();
    assert_eq!(
        names,
        [("bastion", Some(false)), ("directory", Some(false))]
    );

    fx.core
        .set_named_secret(&fx.entry("directory"), &Secret::new("new"))
        .unwrap();
    assert_eq!(
        fx.keychain.value(&fx.entry("directory")).as_deref(),
        Some("new")
    );
    // A server's own entry, or any other, is not a named secret: not changed, not removed.
    fx.keychain
        .set("ssh~/own/password", &Secret::new("own"))
        .unwrap();
    assert!(matches!(
        fx.core
            .set_named_secret("ssh~/own/password", &Secret::new("x")),
        Err(OnboardingError::NotNamed { .. })
    ));
    assert!(matches!(
        fx.core.forget_named_secret("ssh~/own/password"),
        Err(OnboardingError::NotNamed { .. })
    ));
    assert_eq!(
        fx.keychain.value("ssh~/own/password").as_deref(),
        Some("own")
    );
    fx.core.forget_named_secret(&fx.entry("directory")).unwrap();
    assert_eq!(fx.keychain.value(&fx.entry("directory")), None);

    // A changed team folder's names are not listed until it is reviewed.
    write(
        fx._team.path(),
        ".spelaion/servers/web.toml",
        &SERVER.replace("web.internal", "moved.internal"),
    );
    fx.reload();
    assert!(fx.core.named_secrets().is_empty());
}

#[test]
fn a_variable_is_removed_from_user_toml_keeping_the_rest() {
    let fx = Newcomer::new();
    write(
        fx.personal.path(),
        "user.toml",
        "schema_version = 1\n# mine\n[vars]\nad_user = \"jdoe\" # me\nregion = \"eu\"\n\n[other]\nkept = true\n",
    );
    fx.reload();
    fx.core.forget_variable("ad_user").unwrap();
    let text = std::fs::read_to_string(fx.personal.path().join("user.toml")).unwrap();
    assert_eq!(
        text,
        "schema_version = 1\n# mine\n[vars]\nregion = \"eu\"\n\n[other]\nkept = true\n"
    );
    fx.reload();
    assert_eq!(
        fx.core.missing_values(&fx.key("web")).unwrap().variables,
        ["ad_user"]
    );
}

#[test]
fn with_no_keychain_only_variables_are_asked() {
    let personal = spelaionssh_testing::folder();
    write(
        personal.path(),
        "servers/web.toml",
        &SERVER.replace("auth", "port = 22\nauth"),
    );
    let core = Core::with_keychain(
        Config::load(personal.path(), &[]),
        KnownHosts {
            team_files: Vec::new(),
            user_file: None,
            app_file: personal.path().join("known_hosts"),
        },
        Arc::new(MemoryKeychain {
            missing: true,
            ..MemoryKeychain::default()
        }),
    );
    let missing = core
        .missing_values(&ConnectionKey::personal(ConnectionId::new("web")))
        .unwrap();
    assert_eq!(missing.variables, ["ad_user"]);
    assert!(missing.secrets.is_empty());
}

/// A team folder's cluster entry that names `${user.kube_context}` (SSH-199): asked by name,
/// saved to `user.toml`, and nothing it did not ask for is taken.
#[test]
fn a_cluster_entry_asks_its_variable_by_name_and_takes_nothing_else() {
    let personal = spelaionssh_testing::folder();
    let team = spelaionssh_testing::folder();
    write(
        team.path(),
        ".spelaion/clusters/panes.toml",
        "schema_version = 1\ncontext = \"${user.kube_context}\"\nnamespace = \"panes\"\n",
    );
    let root = team_folder_root(team.path()).unwrap();
    Config::load(personal.path(), std::slice::from_ref(&root))
        .trust_folder(&root, &mut Saved::default())
        .unwrap();
    let core = Core::with_keychain(
        Config::load(personal.path(), std::slice::from_ref(&root)),
        KnownHosts {
            team_files: Vec::new(),
            user_file: None,
            app_file: personal.path().join("known_hosts"),
        },
        Arc::new(MemoryKeychain::default()),
    );
    let key = ClusterKey::in_folder(root.clone(), "panes");
    assert_eq!(
        core.cluster_missing_values(&key).unwrap(),
        vec!["kube_context".to_owned()]
    );
    // A variable it did not ask for saves nothing, not even the one it did.
    let wrong = BTreeMap::from([
        ("kube_context".to_owned(), "admin".to_owned()),
        ("ad_user".to_owned(), "x".to_owned()),
    ]);
    assert!(matches!(
        core.give_cluster_values(&key, &wrong),
        Err(OnboardingError::NotAsked { .. })
    ));
    assert!(!personal.path().join("user.toml").exists());
    // The one it asked for is saved, and then it resolves with it and asks nothing.
    let right = BTreeMap::from([("kube_context".to_owned(), "admin".to_owned())]);
    core.give_cluster_values(&key, &right).unwrap();
    core.reload(Config::load(personal.path(), std::slice::from_ref(&root)));
    assert!(core.cluster_missing_values(&key).unwrap().is_empty());
    assert_eq!(core.resolve_cluster(&key).unwrap().context, "admin");
    // A changed entry is asked nothing: its review comes first.
    write(
        team.path(),
        ".spelaion/clusters/panes.toml",
        "schema_version = 1\ncontext = \"${user.other}\"\nnamespace = \"panes\"\n",
    );
    core.reload(Config::load(personal.path(), std::slice::from_ref(&root)));
    assert!(matches!(
        core.cluster_missing_values(&key),
        Err(ClusterError::NeedsReview { .. })
    ));
    let other = BTreeMap::from([("other".to_owned(), "x".to_owned())]);
    assert!(matches!(
        core.give_cluster_values(&key, &other),
        Err(OnboardingError::Cluster(ClusterError::NeedsReview { .. }))
    ));
}
