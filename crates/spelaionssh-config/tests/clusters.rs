//! Clusters in the configuration and in team folders (SSH-102, CONT-11, ADR-015, ADR-014): one
//! file per entry under `clusters/`, resolved with each person's own context, never naming a
//! program or a kubeconfig, and under a team folder's trust and review like a server. The ways
//! around that are tried: a program or a kubeconfig in the file, a variable whose value tries
//! to become an option, names a shell or `kubectl` would read as something else, a change that
//! a forged review tries to accept, a file new since the folder was trusted.

#[path = "support/passwords.rs"]
mod passwords;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use spelaionssh_config::{
    ClusterError, ClusterKey, ClusterListing, ClusterPods, ClusterProblem, Config, ConnectionId,
    ConnectionKey, FieldChange, FolderRoot, FolderTrust, InvalidCluster, ItemReview,
    ResolvedCluster, ReviewItem, TrustError, WorkloadKindName, check_team_folder,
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

const PAYMENTS: &str = "schema_version = 1\nname = \"Payments\"\nenv = \"prod\"\n\
context = \"${user.kube_context}\"\nnamespace = \"payments\"\n[selector]\napp = \"web\"\n";

/// Two people (each a personal folder, each with their own kubeconfig context's name) and one
/// team folder they share.
struct Team {
    ana: tempfile::TempDir,
    ben: tempfile::TempDir,
    team: tempfile::TempDir,
}

impl Team {
    fn new() -> Self {
        let team = Self {
            ana: tempfile::tempdir().unwrap(),
            ben: tempfile::tempdir().unwrap(),
            team: tempfile::tempdir().unwrap(),
        };
        write(
            team.ana.path(),
            "user.toml",
            "[vars]\nkube_context = \"ana@prod-eu\"\n",
        );
        write(
            team.ben.path(),
            "user.toml",
            "[vars]\nkube_context = \"prod\"\n",
        );
        team.file("clusters/payments.toml", PAYMENTS);
        team.file(
            "servers/kubehost.toml",
            "schema_version = 1\nhost = \"kubehost.internal\"\nuser = \"ops\"\n",
        );
        team
    }

    fn root(&self) -> FolderRoot {
        FolderRoot::new(self.team.path())
    }

    fn file(&self, relative: &str, text: &str) -> PathBuf {
        write(self.team.path(), &format!(".spelaion/{relative}"), text)
    }

    fn config(&self, person: &Path) -> Config {
        Config::load(person, &[self.root()])
    }

    fn key(&self, id: &str) -> ClusterKey {
        ClusterKey::in_folder(self.root(), id)
    }

    fn resolve(&self, person: &Path, id: &str) -> Result<ResolvedCluster, ClusterError> {
        self.config(person)
            .resolve_cluster_with(&self.key(id), &|_| None)
    }

    fn trust(&self, person: &Path) {
        self.config(person)
            .trust_folder(&self.root(), &mut Saved::default())
            .unwrap();
    }

    fn review(&self, person: &Path) -> Vec<ItemReview> {
        match self.config(person).folder_trust(&self.root()) {
            FolderTrust::Trusted { review } => review,
            other => panic!("expected a trusted folder, got {other:?}"),
        }
    }
}

fn change(field: &str, before: Option<&str>, after: Option<&str>) -> FieldChange {
    FieldChange {
        field: field.into(),
        before: before.map(Into::into),
        after: after.map(Into::into),
    }
}

fn invalid(result: Result<ResolvedCluster, ClusterError>) -> InvalidCluster {
    match result {
        Err(ClusterError::Invalid { problem, .. }) => problem,
        other => panic!("expected Invalid, got {other:?}"),
    }
}

/// The problems of an entry whose file loads and whose variables are replaced.
fn problems(invalid: &InvalidCluster) -> &[ClusterProblem] {
    match invalid {
        InvalidCluster::Problems { problems, .. } => problems,
        other => panic!("expected the entry's problems, got {other:?}"),
    }
}

fn labels(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
        .collect()
}

#[test]
fn two_people_with_different_context_names_open_the_same_shared_entry() {
    let team = Team::new();
    for person in [team.ana.path(), team.ben.path()] {
        team.trust(person);
    }
    let ana = team.resolve(team.ana.path(), "payments").unwrap();
    let ben = team.resolve(team.ben.path(), "payments").unwrap();
    // Each their own context; everything else is the team's.
    assert_eq!(ana.context, "ana@prod-eu");
    assert_eq!(ben.context, "prod");
    for resolved in [&ana, &ben] {
        assert_eq!(resolved.key, team.key("payments"));
        assert_eq!(resolved.name, "Payments");
        assert_eq!(resolved.namespace, "payments");
        assert_eq!(
            resolved.pods,
            ClusterPods::Selector(labels(&[("app", "web")]))
        );
        assert_eq!(resolved.server, None);
        let environment = resolved.environment.as_ref().expect("its type");
        assert_eq!(environment.id, "prod");
        assert!(environment.guarded);
    }
}

#[test]
fn a_pulled_change_to_its_namespace_waits_for_review() {
    let team = Team::new();
    let ana = team.ana.path();
    team.trust(ana);
    assert_eq!(team.resolve(ana, "payments").unwrap().namespace, "payments");

    // A pull renames the display name only: nothing to review.
    team.file(
        "clusters/payments.toml",
        &PAYMENTS.replace("\"Payments\"", "\"Payments (EU)\""),
    );
    assert_eq!(team.resolve(ana, "payments").unwrap().name, "Payments (EU)");

    // A pull moves it to another namespace: nothing of it is used until it is reviewed, not
    // even this person's variable.
    let pulled = PAYMENTS
        .replace("\"Payments\"", "\"Payments (EU)\"")
        .replace("\"payments\"", "\"payments-v2\"");
    team.file("clusters/payments.toml", &pulled);
    match team.resolve(ana, "payments") {
        Err(ClusterError::NeedsReview { key, changes }) => {
            assert_eq!(key, team.key("payments"));
            assert_eq!(
                changes,
                [change(
                    "clusters/payments.toml: namespace",
                    Some("\"payments\""),
                    Some("\"payments-v2\"")
                )]
            );
        }
        other => panic!("expected a review, got {other:?}"),
    }
    // The folder's review shows it as an item of its own, with its file.
    let review = team.review(ana);
    assert_eq!(review.len(), 1, "{review:?}");
    assert_eq!(review[0].item, ReviewItem::Cluster("payments".into()));
    assert_eq!(review[0].item.label(), "clusters/payments.toml");

    // A forged acceptance (another namespace than the one shown) records nothing.
    let trust_file = ana.join("ssh/trusted-folders.toml");
    let before = fs::read(&trust_file).unwrap();
    let forged = ItemReview {
        item: ReviewItem::Cluster("payments".into()),
        changes: vec![change(
            "clusters/payments.toml: namespace",
            Some("\"payments\""),
            Some("\"kube-system\""),
        )],
    };
    assert!(matches!(
        team.config(ana).accept_items(&team.root(), &[forged], &mut Saved::default()),
        Err(TrustError::ChangedSinceShown { item }) if item == "clusters/payments.toml"
    ));
    assert_eq!(fs::read(&trust_file).unwrap(), before);
    assert!(matches!(
        team.resolve(ana, "payments"),
        Err(ClusterError::NeedsReview { .. })
    ));

    // Accepted as shown: used, with the new namespace. The other person still reviews it.
    team.config(ana)
        .accept_items(&team.root(), &review, &mut Saved::default())
        .unwrap();
    assert_eq!(
        team.resolve(ana, "payments").unwrap().namespace,
        "payments-v2"
    );
    team.trust(team.ben.path());
    assert_eq!(
        team.resolve(team.ben.path(), "payments").unwrap().namespace,
        "payments-v2"
    );
}

#[test]
fn nothing_of_an_untrusted_or_unreachable_folder_is_used() {
    let team = Team::new();
    let ana = team.ana.path();
    // Listed as written, and refused before its variables are even looked at.
    let config = team.config(ana);
    let listed = config.clusters();
    assert_eq!(listed.len(), 1);
    match &listed[0].listing {
        ClusterListing::Cluster(overview) => {
            assert_eq!(overview.name, "Payments");
            assert_eq!(overview.context, "${user.kube_context}");
            assert_eq!(overview.namespace, "payments");
            assert_eq!(overview.env.as_deref(), Some("prod"));
        }
        other => panic!("expected a cluster, got {other:?}"),
    }
    write(ana, "user.toml", "[vars]\n");
    assert!(matches!(
        team.resolve(ana, "payments"),
        Err(ClusterError::Untrusted { folder }) if folder == team.root()
    ));

    // Trusted, then the share goes away: listed from the snapshot, used for nothing.
    team.trust(ana);
    fs::rename(
        team.team.path().join(".spelaion"),
        team.team.path().join("spelaion-away"),
    )
    .unwrap();
    let config = team.config(ana);
    assert_eq!(config.clusters()[0].listing, ClusterListing::Unreachable);
    assert!(matches!(
        team.resolve(ana, "payments"),
        Err(ClusterError::Unreachable { .. })
    ));
}

#[test]
fn an_entry_new_since_the_folder_was_trusted_waits_and_a_gone_one_is_shown() {
    let team = Team::new();
    let ana = team.ana.path();
    team.trust(ana);
    team.file(
        "clusters/eu/search.toml",
        "schema_version = 1\ncontext = \"${user.kube_context}\"\nnamespace = \"search\"\n",
    );
    match team.resolve(ana, "eu/search") {
        Err(ClusterError::NeedsReview { changes, .. }) => {
            assert!(changes.iter().all(|c| c.before.is_none()), "{changes:?}");
            assert!(
                changes
                    .iter()
                    .any(|c| c.field == "clusters/eu/search.toml: namespace")
            );
        }
        other => panic!("expected a review, got {other:?}"),
    }
    fs::remove_file(team.team.path().join(".spelaion/clusters/payments.toml")).unwrap();
    let items: Vec<ReviewItem> = team.review(ana).into_iter().map(|r| r.item).collect();
    assert_eq!(
        items,
        [
            ReviewItem::Cluster("eu/search".into()),
            ReviewItem::Cluster("payments".into())
        ]
    );
    // Accepting both: the new one is used; the gone one is no longer in the trust file.
    let review = team.review(ana);
    team.config(ana)
        .accept_items(&team.root(), &review, &mut Saved::default())
        .unwrap();
    assert!(team.review(ana).is_empty());
    let resolved = team.resolve(ana, "eu/search").unwrap();
    assert_eq!(resolved.name, "search");
    assert_eq!(resolved.pods, ClusterPods::All);
}

#[test]
fn a_change_to_the_environment_types_holds_back_a_team_entry() {
    let team = Team::new();
    let ana = team.ana.path();
    team.file(
        "connection-types.toml",
        "schema_version = 1\n[types.critical]\nname = \"Critical\"\ntone = \"red\"\nconfirm_execution = true\n",
    );
    team.file(
        "clusters/payments.toml",
        &PAYMENTS.replace("env = \"prod\"", "env = \"critical\""),
    );
    team.trust(ana);
    assert!(
        team.resolve(ana, "payments")
            .unwrap()
            .environment
            .unwrap()
            .guarded
    );
    // A pull takes the safeguard away: the entry is not used until that is reviewed.
    team.file(
        "connection-types.toml",
        "schema_version = 1\n[types.critical]\nname = \"Critical\"\ntone = \"red\"\n",
    );
    match team.resolve(ana, "payments") {
        Err(ClusterError::NeedsReview { changes, .. }) => assert_eq!(
            changes,
            [change(
                "connection-types.toml: types.critical.confirm_execution",
                Some("true"),
                Some("false")
            )]
        ),
        other => panic!("expected a review, got {other:?}"),
    }
}

#[test]
fn a_cluster_never_names_a_program_a_kubeconfig_or_a_credential() {
    let team = Team::new();
    let ana = team.ana.path();
    for (id, extra, said) in [
        (
            "program",
            "kubectl = \"C:/Windows/System32/cmd.exe\"\n",
            "never names a `kubectl` or a kubeconfig",
        ),
        (
            "kubeconfig",
            "kubeconfig = \"~/.kube/stolen\"\n",
            "never names a `kubectl` or a kubeconfig",
        ),
        ("token", "token = \"abc\"\n", "token"),
        (
            "password",
            "password = { secret = \"keychain\" }\n",
            "password",
        ),
        ("agents", "agent_access = true\n", "agent_access"),
        ("exec", "[exec]\ncommand = \"sh\"\n", "exec"),
    ] {
        let text = format!("schema_version = 1\ncontext = \"c\"\nnamespace = \"n\"\n{extra}");
        team.file(&format!("clusters/{id}.toml"), &text);
        team.trust(ana);
        let config = team.config(ana);
        let problem = config
            .problems()
            .into_iter()
            .find(|p| p.file.ends_with(format!("{id}.toml")))
            .unwrap_or_else(|| panic!("{id}: a problem"));
        assert!(problem.message.contains(said), "{id}: {}", problem.message);
        // A file that does not load is never resolved, never recorded, never an item to accept.
        assert!(matches!(
            team.resolve(ana, id),
            Err(ClusterError::Invalid { .. })
        ));
        assert!(
            !team
                .review(ana)
                .iter()
                .any(|r| r.item == ReviewItem::Cluster(id.into())),
            "{id}"
        );
    }
    // The value written by mistake is never repeated by the problem.
    let problem = team
        .config(ana)
        .problems()
        .into_iter()
        .find(|p| p.file.ends_with("program.toml"))
        .unwrap();
    assert!(!problem.message.contains("cmd.exe"), "{}", problem.message);
}

#[test]
fn names_that_try_to_become_arguments_are_refused_after_variables_are_replaced() {
    let dir = tempfile::tempdir().unwrap();
    let person = dir.path();
    write(
        person,
        "user.toml",
        "[vars]\nevil = \"--kubeconfig=/tmp/x\"\nspaced = \"a b\"\nsub = \"$(id)\"\nctl = \"a\\u0007b\"\n",
    );
    write(
        person,
        "servers/kubehost.toml",
        "schema_version = 1\nhost = \"h\"\nuser = \"u\"\n",
    );
    let base = "schema_version = 1\n";
    for (id, body, said, field) in [
        (
            "context-option",
            "context = \"${user.evil}\"\nnamespace = \"n\"\n",
            "cannot be a kubeconfig context",
            "context",
        ),
        (
            "context-control",
            "context = \"${user.ctl}\"\nnamespace = \"n\"\n",
            "a\\u{7}b",
            "context",
        ),
        (
            "namespace-spaces",
            "context = \"c\"\nnamespace = \"${user.spaced}\"\n",
            "is not a namespace",
            "namespace",
        ),
        (
            "namespace-option",
            "context = \"c\"\nnamespace = \"--all-namespaces\"\n",
            "is not a namespace",
            "namespace",
        ),
        (
            "label-key",
            "context = \"c\"\nnamespace = \"n\"\n[selector]\n\"a=b,c\" = \"d\"\n",
            "is not a label's key",
            "selector.a=b,c",
        ),
        (
            "label-value",
            "context = \"c\"\nnamespace = \"n\"\n[selector]\napp = \"${user.sub}\"\n",
            "is not a label's value",
            "selector.app",
        ),
        (
            "workload-name",
            "context = \"c\"\nnamespace = \"n\"\n[workload]\nkind = \"deployment\"\nname = \"web;id\"\n",
            "is not a workload's name",
            "workload.name",
        ),
        (
            "both",
            "context = \"c\"\nnamespace = \"n\"\n[selector]\napp = \"web\"\n[workload]\nkind = \"job\"\nname = \"once\"\n",
            "give at most one",
            "workload",
        ),
        (
            "empty-selector",
            "context = \"c\"\nnamespace = \"n\"\n[selector]\n",
            "`[selector]` is empty",
            "selector",
        ),
        (
            "server-climbs",
            "context = \"c\"\nnamespace = \"n\"\nserver = \"../servers/kubehost\"\n",
            "is not a server's id",
            "server",
        ),
        (
            "server-missing",
            "context = \"c\"\nnamespace = \"n\"\nserver = \"elsewhere\"\n",
            "there is no server of that id",
            "server",
        ),
        (
            "env-unknown",
            "context = \"c\"\nnamespace = \"n\"\nenv = \"staging-ish\"\n",
            "names no environment type",
            "env",
        ),
    ] {
        write(
            person,
            &format!("clusters/{id}.toml"),
            &format!("{base}{body}"),
        );
        let config = Config::load(person, &[]);
        let problem = invalid(config.resolve_cluster_with(&ClusterKey::personal(id), &|_| None));
        // A typed problem per check (SSH-250), about the field the file wrote.
        let fields: Vec<String> = problems(&problem)
            .iter()
            .map(ClusterProblem::field)
            .collect();
        assert_eq!(fields, [field], "{id}: {problem:?}");
        let message = problem.to_string();
        assert!(message.contains(said), "{id}: {message}");
        assert!(!message.contains('\u{7}'), "{id}: {message}");
    }
}

#[test]
fn every_missing_variable_is_asked_for_together() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "clusters/lab.toml",
        "schema_version = 1\ncontext = \"${user.kube_context}\"\nnamespace = \"${user.kube_namespace}\"\n",
    );
    let config = Config::load(dir.path(), &[]);
    assert_eq!(
        config.resolve_cluster_with(&ClusterKey::personal("lab"), &|_| None),
        Err(ClusterError::MissingVariables {
            names: vec!["user.kube_context".into(), "user.kube_namespace".into()]
        })
    );
    // `${env:…}` is read from the environment given.
    write(
        dir.path(),
        "clusters/lab.toml",
        "schema_version = 1\ncontext = \"${env:KUBE_CONTEXT}\"\nnamespace = \"lab\"\n",
    );
    let config = Config::load(dir.path(), &[]);
    let resolved = config
        .resolve_cluster_with(&ClusterKey::personal("lab"), &|name| {
            (name == "KUBE_CONTEXT").then(|| "kind-lab".to_owned())
        })
        .unwrap();
    assert_eq!(resolved.context, "kind-lab");
}

#[test]
fn an_entry_names_a_server_of_its_own_folder_and_a_workload() {
    let team = Team::new();
    let ana = team.ana.path();
    // Ana has a personal server of the same id: a team entry still means the team's.
    write(
        ana,
        "servers/kubehost.toml",
        "schema_version = 1\nhost = \"mine\"\nuser = \"ana\"\n",
    );
    team.file(
        "clusters/db.toml",
        "schema_version = 1\ncontext = \"test\"\nnamespace = \"spelaion-apps\"\nserver = \"kubehost\"\n[workload]\nkind = \"statefulset\"\nname = \"db\"\n",
    );
    // One that names a server only Ana has: refused, never hers.
    team.file(
        "clusters/mine.toml",
        "schema_version = 1\ncontext = \"test\"\nnamespace = \"x\"\nserver = \"personal-only\"\n",
    );
    write(
        ana,
        "servers/personal-only.toml",
        "schema_version = 1\nhost = \"h\"\nuser = \"ana\"\n",
    );
    team.trust(ana);
    let db = team.resolve(ana, "db").unwrap();
    assert_eq!(
        db.server,
        Some(ConnectionKey::in_folder(
            team.root(),
            ConnectionId::new("kubehost")
        ))
    );
    assert_eq!(
        db.pods,
        ClusterPods::Workload {
            kind: WorkloadKindName::StatefulSet,
            name: "db".into()
        }
    );
    let problem = invalid(team.resolve(ana, "mine"));
    assert_eq!(
        problems(&problem),
        [ClusterProblem::NoSuchServer {
            id: "personal-only".into(),
            team: true
        }]
    );
    assert!(problem.to_string().contains("its team folder"), "{problem}");
}

#[test]
fn a_personal_entry_is_listed_with_its_problems_beside_the_rest() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "clusters/good.toml",
        "schema_version = 1\ncontext = \"kind-lab\"\nnamespace = \"lab\"\n",
    );
    write(
        dir.path(),
        "clusters/newer.toml",
        "schema_version = 2\ncontext = \"c\"\nnamespace = \"n\"\n",
    );
    write(dir.path(), "clusters/_folder.toml", "schema_version = 1\n");
    let config = Config::load(dir.path(), &[]);
    let listed: Vec<(String, bool)> = config
        .clusters()
        .into_iter()
        .map(|c| (c.key.id, matches!(c.listing, ClusterListing::Cluster(_))))
        .collect();
    assert_eq!(
        listed,
        [("good".to_owned(), true), ("newer".to_owned(), false)]
    );
    let problems: Vec<String> = config.problems().into_iter().map(|p| p.message).collect();
    assert!(
        problems.iter().any(|m| m.contains("has no folder files")),
        "{problems:?}"
    );
    assert!(
        problems.iter().any(|m| m.contains("newer version")),
        "{problems:?}"
    );
    assert_eq!(
        config
            .cluster(&ClusterKey::personal("good"))
            .unwrap()
            .namespace,
        "lab"
    );
    assert_eq!(
        config
            .resolve_cluster_with(&ClusterKey::personal("good"), &|_| None)
            .unwrap()
            .context,
        "kind-lab"
    );
}

#[test]
fn check_validates_every_cluster_of_a_team_folder() {
    let repo = tempfile::tempdir().unwrap();
    let spelaion = repo.path().join(".spelaion");
    write(
        &spelaion,
        "servers/kubehost.toml",
        "schema_version = 1\nhost = \"h\"\nuser = \"${user.name}\"\n",
    );
    write(&spelaion, "clusters/good.toml", PAYMENTS);
    write(
        &spelaion,
        "clusters/through-host.toml",
        "schema_version = 1\ncontext = \"${user.kube_context}\"\nnamespace = \"apps\"\nserver = \"kubehost\"\n",
    );
    write(
        &spelaion,
        "clusters/program.toml",
        "schema_version = 1\ncontext = \"c\"\nnamespace = \"n\"\nkubectl = \"/bin/sh\"\n",
    );
    write(
        &spelaion,
        "clusters/bad-names.toml",
        "schema_version = 1\ncontext = \"-x\"\nnamespace = \"Not_A_Namespace\"\nserver = \"nowhere\"\n",
    );
    write(
        &spelaion,
        "clusters/malformed.toml",
        "schema_version = 1\ncontext = \"${user.\"\nnamespace = \"n\"\n",
    );
    let report = check_team_folder(repo.path()).unwrap();
    assert_eq!(report.clusters, 5);
    let found: Vec<(String, Option<usize>, String)> = report
        .findings
        .iter()
        .map(|f| {
            (
                f.file.file_name().unwrap().to_string_lossy().into_owned(),
                f.line,
                f.message.clone(),
            )
        })
        .collect();
    let at = |file: &str, line: usize, said: &str| {
        assert!(
            found
                .iter()
                .any(|(f, l, m)| f == file && *l == Some(line) && m.contains(said)),
            "{file}:{line} {said}: {found:#?}"
        );
    };
    at("program.toml", 4, "never names a `kubectl`");
    at("bad-names.toml", 2, "cannot be a kubeconfig context");
    at("bad-names.toml", 3, "is not a namespace");
    at("bad-names.toml", 4, "there is no server of that id");
    at("malformed.toml", 2, "`context`");
    for (file, _, message) in &found {
        assert!(
            file != "good.toml" && file != "through-host.toml",
            "{file}: {message}"
        );
    }
}
