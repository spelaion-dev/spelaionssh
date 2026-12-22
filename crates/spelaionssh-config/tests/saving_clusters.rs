//! Saving a cluster from the app (SSH-199, ADR-014 rule 7, TEAM-10): in the personal folder or
//! a team folder the person chooses, as a server is saved. A team folder's save is the person's
//! own and needs no review, and records nothing else on the way. The ways around that are
//! tried: saving over a change nobody reviewed, into an untrusted, read-only or closed folder,
//! over a file that does not load, a new entry over one already there.

#[path = "support/passwords.rs"]
mod passwords;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use spelaionssh_config::{
    ClusterError, ClusterFile, ClusterKey, Config, FolderRoot, FolderTrust, LayerError,
    WorkloadKindName, WorkloadSection, open_team_folder, open_team_folders,
    set_team_folder_read_only,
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

const PANES: &str = "schema_version = 1\n# Our panes, for the on-call.\nname = \"Panes\"\n\
context = \"admin\"\nnamespace = \"spelaion-panes\"\n";

/// A personal folder, and a team folder it has open (writable) and trusted.
struct Fixture {
    personal: tempfile::TempDir,
    team: tempfile::TempDir,
    root: FolderRoot,
}

impl Fixture {
    fn new() -> Self {
        let team = tempfile::tempdir().unwrap();
        write(team.path(), ".spelaion/clusters/panes.toml", PANES);
        let root = spelaionssh_config::team_folder_root(team.path()).unwrap();
        let fx = Self {
            personal: tempfile::tempdir().unwrap(),
            team,
            root,
        };
        open_team_folder(fx.personal.path(), fx.team.path()).unwrap();
        fx.config()
            .trust_folder(&fx.root, &mut Saved::default())
            .unwrap();
        fx
    }

    fn config(&self) -> Config {
        Config::load(
            self.personal.path(),
            &open_team_folders(self.personal.path()).unwrap(),
        )
    }

    fn key(&self, id: &str) -> ClusterKey {
        ClusterKey::in_folder(self.root.clone(), id)
    }

    fn file(&self, id: &str) -> PathBuf {
        self.team
            .path()
            .join(".spelaion/clusters")
            .join(format!("{id}.toml"))
    }

    fn review(&self) -> usize {
        match self.config().folder_trust(&self.root) {
            FolderTrust::Trusted { review } => review.len(),
            other => panic!("{other:?}"),
        }
    }

    fn trust_text(&self) -> String {
        fs::read_to_string(self.personal.path().join("ssh/trusted-folders.toml")).unwrap()
    }
}

fn cluster(namespace: &str) -> ClusterFile {
    ClusterFile {
        schema_version: 1,
        name: Some("Payments".into()),
        description: None,
        env: None,
        context: "${user.kube_context}".into(),
        namespace: namespace.into(),
        server: None,
        selector: None,
        workload: None,
    }
}

#[test]
fn a_personal_cluster_is_one_new_file_that_reads_back_as_saved() {
    let fx = Fixture::new();
    let config = fx.config();
    let id = config.new_cluster_id_in(None, "Payments / EU");
    assert_eq!(id, "Payments - EU");
    let mut saved = cluster("payments");
    saved.selector = Some(BTreeMap::from([("app".into(), "web".into())]));
    let key = ClusterKey::personal(id.clone());
    let file = config.create_cluster(&key, &saved).unwrap().file;
    assert_eq!(
        file,
        fx.personal
            .path()
            .join("clusters")
            .join(format!("{id}.toml"))
    );
    let text = fs::read_to_string(&file).unwrap();
    assert!(
        text.starts_with("#:schema https://spelaion.dev/schema/ssh/cluster.schema.json\n"),
        "{text}"
    );
    assert!(text.contains("selector = { app = \"web\" }"), "{text}");
    let config = fx.config();
    assert_eq!(config.cluster(&key), Some(&saved));
    // The next one of that name gets an id of its own; a team folder's ids are apart.
    assert_eq!(
        config.new_cluster_id_in(None, "payments - eu"),
        "payments - eu-2"
    );
    assert_eq!(config.new_cluster_id_in(Some(&fx.root), "Panes"), "Panes-2");
    assert_eq!(
        config.new_cluster_id_in(Some(&fx.root), "Payments - EU"),
        "Payments - EU"
    );
}

#[test]
fn a_cluster_saved_in_a_team_folder_needs_no_review_and_keeps_its_comments() {
    let fx = Fixture::new();
    let key = fx.key("panes");
    let mut edited = fx.config().cluster(&key).unwrap().clone();
    edited.namespace = "spelaion-other".into();
    edited.workload = Some(WorkloadSection {
        kind: WorkloadKindName::Deployment,
        name: "trio".into(),
    });
    fx.config().save_cluster(&key, &edited).unwrap();
    let text = fs::read_to_string(fx.file("panes")).unwrap();
    assert!(text.contains("# Our panes, for the on-call."), "{text}");
    assert!(text.contains("namespace = \"spelaion-other\""), "{text}");
    assert_eq!(fx.review(), 0);
    let resolved = fx.config().resolve_cluster_with(&key, &|_| None).unwrap();
    assert_eq!(resolved.namespace, "spelaion-other");

    // A new entry saved there is the person's own too: no review.
    let new = fx.key(&fx.config().new_cluster_id_in(Some(&fx.root), "Payments"));
    fx.config()
        .create_cluster(&new, &cluster("payments"))
        .unwrap();
    assert_eq!(fx.review(), 0);
    assert!(fx.trust_text().contains("payments"), "{}", fx.trust_text());
}

#[test]
fn saving_over_a_change_nobody_reviewed_is_refused() {
    let fx = Fixture::new();
    let key = fx.key("panes");
    // A pull moves the entry to another namespace, unreviewed.
    write(
        fx.team.path(),
        ".spelaion/clusters/panes.toml",
        &PANES.replace("spelaion-panes", "kube-system"),
    );
    let config = fx.config();
    let before = fx.trust_text();
    assert!(matches!(
        config.save_cluster(&key, &cluster("spelaion-panes")),
        Err(LayerError::NeedsReview { item }) if item == "clusters/panes.toml"
    ));
    // Nothing was written, and the pulled change still waits.
    assert!(
        fs::read_to_string(fx.file("panes"))
            .unwrap()
            .contains("kube-system")
    );
    assert_eq!(fx.trust_text(), before);
    assert!(matches!(
        fx.config().resolve_cluster_with(&key, &|_| None),
        Err(ClusterError::NeedsReview { .. })
    ));

    // A file new since the folder was trusted is not the person's to save over either.
    write(fx.team.path(), ".spelaion/clusters/pulled.toml", PANES);
    assert!(matches!(
        fx.config().save_cluster(&fx.key("pulled"), &cluster("x")),
        Err(LayerError::NeedsReview { item }) if item == "clusters/pulled.toml"
    ));
}

#[test]
fn nothing_is_saved_in_an_untrusted_read_only_or_closed_folder() {
    let fx = Fixture::new();
    let key = fx.key("new");
    set_team_folder_read_only(fx.personal.path(), &fx.root, true).unwrap();
    assert!(matches!(
        fx.config().create_cluster(&key, &cluster("x")),
        Err(LayerError::ReadOnly(_))
    ));
    set_team_folder_read_only(fx.personal.path(), &fx.root, false).unwrap();

    let other = tempfile::tempdir().unwrap();
    fs::create_dir_all(other.path().join(".spelaion")).unwrap();
    let closed = ClusterKey::in_folder(
        spelaionssh_config::team_folder_root(other.path()).unwrap(),
        "new",
    );
    assert!(matches!(
        fx.config().create_cluster(&closed, &cluster("x")),
        Err(LayerError::NotOpen(_))
    ));

    let untrusted = tempfile::tempdir().unwrap();
    fs::create_dir_all(untrusted.path().join(".spelaion")).unwrap();
    open_team_folder(fx.personal.path(), untrusted.path()).unwrap();
    let untrusted_key = ClusterKey::in_folder(
        spelaionssh_config::team_folder_root(untrusted.path()).unwrap(),
        "new",
    );
    assert!(matches!(
        fx.config().create_cluster(&untrusted_key, &cluster("x")),
        Err(LayerError::Trust(_))
    ));
    assert!(!fx.file("new").exists());
    assert!(
        !untrusted
            .path()
            .join(".spelaion/clusters/new.toml")
            .exists()
    );
}

#[test]
fn a_file_that_does_not_load_is_never_written_over() {
    let fx = Fixture::new();
    // A personal entry that names a program: refused when read, so never rewritten.
    let broken = write(
        fx.personal.path(),
        "clusters/mine.toml",
        "schema_version = 1\ncontext = \"admin\"\nnamespace = \"x\"\nkubectl = \"/tmp/evil\"\n",
    );
    let before = fs::read(&broken).unwrap();
    assert!(matches!(
        fx.config()
            .save_cluster(&ClusterKey::personal("mine"), &cluster("x")),
        Err(LayerError::Save(_))
    ));
    assert_eq!(fs::read(&broken).unwrap(), before);
    // An id that cannot be a file's name is refused before anything is written.
    assert!(matches!(
        fx.config()
            .save_cluster(&ClusterKey::personal("../out"), &cluster("x")),
        Err(LayerError::Save(_))
    ));
}
