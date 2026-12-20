//! Agent access (SSH-60, ADR-011, ADR-017): only the person's own `ssh/agents.toml` turns it
//! on, capability by capability; everything else is off. The ways around it are tried: a
//! server's or a folder's file naming it, an `agents.toml` shipped in a repository, a file that
//! does not load, a field nobody knows.

use std::fs;
use std::path::{Path, PathBuf};

use spelaionssh_config::{
    AGENTS_FILE, AgentAccess, Config, ConnectionId, ConnectionKey, Listing, team_folder_root,
};

fn write(root: &Path, relative: &str, text: &str) -> PathBuf {
    let path = relative
        .split('/')
        .fold(root.to_path_buf(), |path, part| path.join(part));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, text).unwrap();
    path
}

const SERVER: &str = "schema_version = 1\nhost = \"h\"\nuser = \"u\"\n";

struct Fixture {
    personal: tempfile::TempDir,
    team: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Self {
        let fx = Self {
            personal: tempfile::tempdir().unwrap(),
            team: tempfile::tempdir().unwrap(),
        };
        write(fx.personal.path(), "servers/lab/sandbox.toml", SERVER);
        write(fx.personal.path(), "servers/prod/db.toml", SERVER);
        write(fx.team.path(), ".spelaion/servers/web.toml", SERVER);
        fx
    }

    fn root(&self) -> spelaionssh_config::FolderRoot {
        team_folder_root(self.team.path()).unwrap()
    }

    fn config(&self) -> Config {
        Config::load(self.personal.path(), &[self.root()])
    }

    fn agents(&self, text: &str) {
        write(self.personal.path(), AGENTS_FILE, text);
    }
}

fn personal(id: &str) -> ConnectionKey {
    ConnectionKey::personal(ConnectionId::new(id))
}

fn only(run: bool, read: bool, write: bool) -> AgentAccess {
    AgentAccess {
        run_commands: run,
        read_files: read,
        write_files: write,
        interactive_shells: false,
        approve_in_app: false,
    }
}

#[test]
fn with_no_file_agents_get_nothing() {
    let fx = Fixture::new();
    let config = fx.config();
    assert!(config.agent_connections().is_empty());
    assert_eq!(
        config.agent_access(&personal("lab/sandbox")),
        AgentAccess::default()
    );
    let resolved = config
        .resolve_with(&personal("lab/sandbox"), &|_| None)
        .unwrap();
    assert!(!resolved.agent_access.any());
}

#[test]
fn each_capability_is_turned_on_alone_for_the_server_named() {
    let fx = Fixture::new();
    fx.agents("schema_version = 1\n\n[[access]]\nserver = \"lab/sandbox\"\nread_files = true\n");
    let config = fx.config();
    assert_eq!(
        config.agent_access(&personal("lab/sandbox")),
        only(false, true, false)
    );
    // Another server, even beside it, gets nothing.
    assert_eq!(
        config.agent_access(&personal("prod/db")),
        AgentAccess::default()
    );
    assert_eq!(
        config.agent_connections(),
        [(personal("lab/sandbox"), only(false, true, false))]
    );
    let resolved = config
        .resolve_with(&personal("lab/sandbox"), &|_| None)
        .unwrap();
    assert_eq!(resolved.agent_access, only(false, true, false));
}

/// An agent names a server by text (MCP-2): no other spelling of an allowed server's id reaches
/// it, nor anything beside it. Letter case, a path around it, its file's name, spaces, another
/// folder of the same id: each is another server, and none exists, so each gets nothing.
#[test]
fn an_allowed_server_is_reached_by_its_exact_id_and_no_other_spelling() {
    let fx = Fixture::new();
    fx.agents(
        "schema_version = 1\n\n[[access]]\nserver = \"lab/sandbox\"\nrun_commands = true\nread_files = true\nwrite_files = true\n",
    );
    let config = fx.config();
    assert_eq!(
        config.agent_access(&personal("lab/sandbox")),
        only(true, true, true)
    );
    for other in [
        "Lab/Sandbox",
        "LAB/SANDBOX",
        "lab/sandbox/",
        "/lab/sandbox",
        "./lab/sandbox",
        "lab/./sandbox",
        "prod/../lab/sandbox",
        "lab//sandbox",
        "lab\\sandbox",
        "lab/sandbox.toml",
        " lab/sandbox",
        "lab/sandbox ",
        "lab",
        "lab/*",
        "*",
        "",
    ] {
        assert_eq!(
            config.agent_access(&personal(other)),
            AgentAccess::default(),
            "{other:?}"
        );
    }
    // The same id in a team folder is another server.
    let in_team = ConnectionKey::in_folder(fx.root(), ConnectionId::new("lab/sandbox"));
    assert_eq!(config.agent_access(&in_team), AgentAccess::default());
    assert_eq!(
        config.agent_connections(),
        [(personal("lab/sandbox"), only(true, true, true))]
    );
}

#[test]
fn a_team_server_is_named_by_its_folder_and_only_that_folder() {
    let fx = Fixture::new();
    // Written as the person wrote it, with a trailing separator: the canonical root matches.
    let written = format!("{}{}", fx.team.path().display(), std::path::MAIN_SEPARATOR);
    fx.agents(&format!(
        "schema_version = 1\n\n[[access]]\nfolder = '{written}'\nserver = \"web\"\nrun_commands = true\n"
    ));
    let config = fx.config();
    let web = ConnectionKey::in_folder(fx.root(), ConnectionId::new("web"));
    assert_eq!(config.agent_access(&web), only(true, false, false));
    // The same id as a personal server is another server: nothing.
    assert_eq!(
        config.agent_access(&personal("web")),
        AgentAccess::default()
    );
}

#[test]
fn a_repository_cannot_turn_agent_access_on() {
    let fx = Fixture::new();
    // A server's file and a folder file naming it do not load.
    write(
        fx.team.path(),
        ".spelaion/servers/web.toml",
        &format!("{SERVER}agent_access = {{ run_commands = true }}\n"),
    );
    write(
        fx.team.path(),
        ".spelaion/servers/_folder.toml",
        "schema_version = 1\nagent_access = { run_commands = true }\n",
    );
    // An `agents.toml` shipped in the repository, where the app might look: never read.
    let forged = format!(
        "schema_version = 1\n\n[[access]]\nfolder = '{}'\nserver = \"web\"\nrun_commands = true\nread_files = true\nwrite_files = true\n",
        fx.team.path().display()
    );
    write(fx.team.path(), ".spelaion/agents.toml", &forged);
    write(fx.team.path(), "ssh/agents.toml", &forged);
    write(fx.team.path(), ".spelaion/ssh/agents.toml", &forged);
    let config = fx.config();
    let web = ConnectionKey::in_folder(fx.root(), ConnectionId::new("web"));
    assert!(matches!(
        config.list().iter().find(|s| s.key == web).unwrap().listing,
        Listing::Broken(_)
    ));
    assert_eq!(config.agent_access(&web), AgentAccess::default());
    assert!(config.agent_connections().is_empty());
    assert!(
        config
            .problems()
            .iter()
            .any(|p| p.file.ends_with("_folder.toml"))
    );
}

#[test]
fn a_file_that_does_not_load_gives_nothing_to_anyone() {
    let fx = Fixture::new();
    for broken in [
        // A field nobody knows: refused, not ignored.
        "schema_version = 1\n\n[[access]]\nserver = \"lab/sandbox\"\nrun_everything = true\n",
        // A good entry and a broken one: neither counts.
        "schema_version = 1\n\n[[access]]\nserver = \"lab/sandbox\"\nread_files = true\n\n[[access]]\nserver = 3\n",
        // A newer version.
        "schema_version = 99\n\n[[access]]\nserver = \"lab/sandbox\"\nread_files = true\n",
        "not toml at all [",
    ] {
        fx.agents(broken);
        let config = fx.config();
        assert_eq!(
            config.agent_access(&personal("lab/sandbox")),
            AgentAccess::default(),
            "{broken}"
        );
        assert!(config.agent_connections().is_empty(), "{broken}");
        assert!(
            config
                .problems()
                .iter()
                .any(|p| p.file.ends_with("agents.toml")),
            "{broken}"
        );
    }
}

#[test]
fn an_entry_for_a_server_that_is_not_there_shows_nothing() {
    let fx = Fixture::new();
    fx.agents("schema_version = 1\n\n[[access]]\nserver = \"gone\"\nrun_commands = true\n");
    let config = fx.config();
    assert!(config.agent_connections().is_empty());
    assert_eq!(
        config.agent_access(&personal("gone")),
        AgentAccess::default()
    );
}

const CLUSTER: &str = "schema_version = 1\ncontext = \"c\"\nnamespace = \"n\"\n";

fn cluster(id: &str) -> spelaionssh_config::ClusterKey {
    spelaionssh_config::ClusterKey::personal(id)
}

#[test]
fn a_servers_containers_and_a_clusters_pods_are_turned_on_apart_from_the_server() {
    let fx = Fixture::new();
    write(fx.personal.path(), "clusters/shop.toml", CLUSTER);
    write(fx.personal.path(), "clusters/other.toml", CLUSTER);
    fx.agents(
        "schema_version = 1\n\n\
         [[access]]\nserver = \"lab/sandbox\"\nrun_commands = true\n\n\
         [[access]]\nserver = \"prod/db\"\ncontainers = true\nread_files = true\n\n\
         [[access]]\ncluster = \"shop\"\nwrite_files = true\n",
    );
    let config = fx.config();
    // The server's own access never reaches its containers, nor theirs the server.
    assert_eq!(
        config.agent_access(&personal("lab/sandbox")),
        only(true, false, false)
    );
    assert_eq!(
        config.agent_container_access(&personal("lab/sandbox")),
        only(false, false, false)
    );
    assert_eq!(
        config.agent_access(&personal("prod/db")),
        only(false, false, false)
    );
    assert_eq!(
        config.agent_container_access(&personal("prod/db")),
        only(false, true, false)
    );
    // A cluster entry, by its id; the one not named has nothing.
    assert_eq!(
        config.agent_cluster_access(&cluster("shop")),
        only(false, false, true)
    );
    assert_eq!(
        config.agent_cluster_access(&cluster("other")),
        only(false, false, false)
    );
    // A cluster id is not a server id, nor the other way round.
    assert_eq!(
        config.agent_access(&personal("shop")),
        only(false, false, false)
    );
    assert_eq!(
        config.agent_cluster_access(&cluster("lab/sandbox")),
        only(false, false, false)
    );
    assert_eq!(
        config.agent_container_hosts(),
        vec![(personal("prod/db"), only(false, true, false))]
    );
    assert_eq!(
        config.agent_cluster_list(),
        vec![(cluster("shop"), only(false, false, true))]
    );
    // A server's listing for agents is its own access only.
    assert_eq!(
        config.agent_connections(),
        vec![(personal("lab/sandbox"), only(true, false, false))]
    );
}

#[test]
fn an_entry_that_names_nothing_it_may_gives_nothing_to_anyone() {
    for entry in [
        "server = \"lab/sandbox\"\ncluster = \"shop\"\nrun_commands = true\n",
        "cluster = \"shop\"\ncontainers = true\nrun_commands = true\n",
        "run_commands = true\n",
    ] {
        let fx = Fixture::new();
        write(fx.personal.path(), "clusters/shop.toml", CLUSTER);
        fx.agents(&format!(
            "schema_version = 1\n\n[[access]]\nserver = \"prod/db\"\nrun_commands = true\n\n\
             [[access]]\n{entry}"
        ));
        let config = fx.config();
        assert!(config.agents_problem().is_some(), "{entry}");
        assert_eq!(
            config.agent_access(&personal("prod/db")),
            only(false, false, false)
        );
        assert_eq!(
            config.agent_cluster_access(&cluster("shop")),
            only(false, false, false)
        );
        assert_eq!(
            config.agent_container_access(&personal("lab/sandbox")),
            only(false, false, false)
        );
    }
}

/// Interactive shells (ADR-028) are turned on alone, beside a server itself: run commands does
/// not imply them, nor they run commands. An entry that turns them on for a server's containers
/// or a cluster's pods makes the file give nothing to anyone.
#[test]
fn interactive_shells_are_turned_on_alone_and_only_beside_a_server_itself() {
    let fx = Fixture::new();
    fx.agents(
        "schema_version = 1\n\n[[access]]\nserver = \"lab/sandbox\"\ninteractive_shells = true\n\n\
         [[access]]\nserver = \"prod/db\"\nrun_commands = true\n",
    );
    let config = fx.config();
    let shells = AgentAccess {
        interactive_shells: true,
        approve_in_app: false,
        ..AgentAccess::default()
    };
    assert_eq!(config.agent_access(&personal("lab/sandbox")), shells);
    assert_eq!(
        config.agent_access(&personal("prod/db")),
        only(true, false, false)
    );
    assert_eq!(
        config.agent_container_access(&personal("lab/sandbox")),
        AgentAccess::default()
    );
    let resolved = config
        .resolve_with(&personal("lab/sandbox"), &|_| None)
        .unwrap();
    assert_eq!(resolved.agent_access, shells);
    for entry in [
        "server = \"lab/sandbox\"\ncontainers = true\ninteractive_shells = true\n",
        "cluster = \"shop\"\ninteractive_shells = true\n",
    ] {
        let fx = Fixture::new();
        write(fx.personal.path(), "clusters/shop.toml", CLUSTER);
        fx.agents(&format!(
            "schema_version = 1\n\n[[access]]\nserver = \"prod/db\"\ninteractive_shells = true\n\n\
             [[access]]\n{entry}"
        ));
        let config = fx.config();
        assert!(
            config
                .agents_problem()
                .is_some_and(|problem| problem.to_string().contains("interactive_shells")),
            "{entry}"
        );
        assert_eq!(
            config.agent_access(&personal("prod/db")),
            AgentAccess::default()
        );
    }
}

#[test]
fn a_cluster_file_cannot_turn_agent_access_on() {
    let fx = Fixture::new();
    write(
        fx.personal.path(),
        "clusters/shop.toml",
        &format!("{CLUSTER}run_commands = true\n"),
    );
    let config = fx.config();
    assert_eq!(
        config.agent_cluster_access(&cluster("shop")),
        only(false, false, false)
    );
}

#[test]
fn turning_containers_and_clusters_on_and_off_keeps_every_other_entry() {
    use spelaionssh_config::{AgentTarget, set_agent_target_access};
    let fx = Fixture::new();
    write(fx.personal.path(), "clusters/shop.toml", CLUSTER);
    fx.agents(
        "schema_version = 1\n# mine\n\n[[access]]\nserver = \"lab/sandbox\"\nrun_commands = true\n",
    );
    let containers = AgentTarget::Containers(personal("lab/sandbox"));
    let shop = AgentTarget::Cluster(cluster("shop"));
    set_agent_target_access(fx.personal.path(), &containers, only(false, true, false)).unwrap();
    set_agent_target_access(fx.personal.path(), &shop, only(true, false, false)).unwrap();
    let config = fx.config();
    assert_eq!(
        config.agent_access(&personal("lab/sandbox")),
        only(true, false, false)
    );
    assert_eq!(
        config.agent_container_access(&personal("lab/sandbox")),
        only(false, true, false)
    );
    assert_eq!(
        config.agent_cluster_access(&cluster("shop")),
        only(true, false, false)
    );
    let text = fs::read_to_string(fx.personal.path().join(AGENTS_FILE)).unwrap();
    assert!(text.contains("# mine"), "{text}");

    // Off again: only that entry goes, never the server's own.
    set_agent_target_access(fx.personal.path(), &containers, only(false, false, false)).unwrap();
    set_agent_target_access(fx.personal.path(), &shop, only(false, false, false)).unwrap();
    let config = fx.config();
    assert_eq!(
        config.agent_access(&personal("lab/sandbox")),
        only(true, false, false)
    );
    assert_eq!(
        config.agent_container_access(&personal("lab/sandbox")),
        only(false, false, false)
    );
    assert_eq!(
        config.agent_cluster_access(&cluster("shop")),
        only(false, false, false)
    );
}

/// Approval in the app (ADR-034) goes beside a server itself only, and gives agents nothing on
/// its own: a server with only it is invisible. Set for a server's containers or a cluster's
/// pods, the file gives nothing to anyone. Two entries for a server never loosen each other.
#[test]
fn approval_in_the_app_goes_beside_a_server_itself_and_gives_nothing_alone() {
    let fx = Fixture::new();
    fx.agents(
        "schema_version = 1\n\n[[access]]\nserver = \"lab/sandbox\"\nrun_commands = true\n\n\
         [[access]]\nserver = \"lab/sandbox\"\napprove_in_app = true\n\n\
         [[access]]\nserver = \"prod/db\"\napprove_in_app = true\n",
    );
    let config = fx.config();
    assert_eq!(
        config.agent_access(&personal("lab/sandbox")),
        AgentAccess {
            approve_in_app: true,
            ..only(true, false, false)
        }
    );
    let resolved = config
        .resolve_with(&personal("lab/sandbox"), &|_| None)
        .unwrap();
    assert!(resolved.agent_access.approve_in_app);
    assert!(!config.agent_access(&personal("prod/db")).any());
    assert!(
        config
            .agent_connections()
            .iter()
            .all(|(key, _)| key != &personal("prod/db")),
        "approval alone lists a server"
    );
    for entry in [
        "server = \"lab/sandbox\"\ncontainers = true\nrun_commands = true\napprove_in_app = true\n",
        "cluster = \"shop\"\nrun_commands = true\napprove_in_app = true\n",
    ] {
        let fx = Fixture::new();
        write(fx.personal.path(), "clusters/shop.toml", CLUSTER);
        fx.agents(&format!(
            "schema_version = 1\n\n[[access]]\nserver = \"prod/db\"\nrun_commands = true\n\n\
             [[access]]\n{entry}"
        ));
        let config = fx.config();
        assert!(
            config
                .agents_problem()
                .is_some_and(|problem| problem.to_string().contains("approve_in_app")),
            "{entry}"
        );
        assert_eq!(
            config.agent_access(&personal("prod/db")),
            AgentAccess::default()
        );
    }
}
