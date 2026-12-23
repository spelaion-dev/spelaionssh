//! Agent access (SSH-60, ADR-011, ADR-017): only the person's own `ssh/agents.toml` turns it
//! on, capability by capability; everything else is off. The ways around it are tried: a
//! server's or a folder's file naming it, an `agents.toml` shipped in a repository, a file that
//! does not load, a field nobody knows.

use std::fs;
use std::path::{Path, PathBuf};

use spelaionssh_config::{
    AGENTS_FILE, AgentAccess, AgentRule, AgentRules, AgentsWriteError, Config, ConnectionId,
    ConnectionKey, Listing, set_agent_rule, team_folder_root,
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
    use spelaionssh_config::{
        AgentChange, AgentSwitch, AgentTarget, AgentsWriteError, change_agent_access,
    };
    let fx = Fixture::new();
    write(fx.personal.path(), "clusters/shop.toml", CLUSTER);
    fx.agents(
        "schema_version = 1\n# mine\n\n[[access]]\nserver = \"lab/sandbox\"\nrun_commands = true\n",
    );
    let containers = AgentTarget::Containers(personal("lab/sandbox"));
    let shop = AgentTarget::Cluster(cluster("shop"));
    let turn = |target: &AgentTarget, switch, on| {
        let change = AgentChange { switch, on };
        change_agent_access::<AgentsWriteError>(fx.personal.path(), target, change, |_| Ok(()))
            .unwrap();
    };
    turn(&containers, AgentSwitch::ReadFiles, true);
    turn(&shop, AgentSwitch::RunCommands, true);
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
    turn(&containers, AgentSwitch::ReadFiles, false);
    turn(&shop, AgentSwitch::RunCommands, false);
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

/// ADR-039: what holds for every agent, at the top of the person's file. With no file, or no
/// field, nothing is taken away, nothing more is asked, a call waits two minutes and the app
/// shows its notification.
#[test]
fn what_holds_for_every_agent_is_read_from_the_top_of_the_file() {
    let fx = Fixture::new();
    let defaults = AgentRules {
        read_only: false,
        approve_every_write: false,
        approval_wait_seconds: 120,
        approval_notice: true,
    };
    assert_eq!(fx.config().agent_rules(), defaults);
    fx.agents("schema_version = 1\n");
    assert_eq!(fx.config().agent_rules(), defaults);
    fx.agents(
        "schema_version = 1\nread_only = true\napprove_every_write = true\n\
         approval_wait_seconds = 600\napproval_notice = false\n",
    );
    let config = fx.config();
    assert_eq!(
        config.agent_rules(),
        AgentRules {
            read_only: true,
            approve_every_write: true,
            approval_wait_seconds: 600,
            approval_notice: false,
        }
    );
    // None of them gives an agent anything.
    assert!(config.agent_connections().is_empty());
}

#[test]
fn a_wait_out_of_its_range_makes_the_file_give_nothing_and_names_its_line() {
    let fx = Fixture::new();
    let access = "\n[[access]]\nserver = \"lab/sandbox\"\nrun_commands = true\n";
    for wait in ["9", "601", "0", "-1", "99999999999", "\"60\"", "60.5"] {
        fx.agents(&format!(
            "schema_version = 1\nread_only = false\napproval_wait_seconds = {wait}\n{access}"
        ));
        let config = fx.config();
        let problem = config
            .agents_problem()
            .unwrap_or_else(|| panic!("{wait} loaded"));
        assert_eq!(problem.line, Some(3), "{wait}: {problem}");
        assert!(config.agent_connections().is_empty(), "{wait}");
        assert_eq!(
            config.agent_access(&personal("lab/sandbox")),
            AgentAccess::default(),
            "{wait}"
        );
        // Nor is it written over.
        assert!(matches!(
            set_agent_rule(fx.personal.path(), AgentRule::ReadOnly(true)),
            Err(AgentsWriteError::Broken(_))
        ));
    }
    fx.agents("schema_version = 1\napproval_wait_seconds = 9\n");
    let said = fx.config().agents_problem().unwrap().to_string();
    assert!(said.contains("from 10 to 600, not 9"), "{said}");
    for wait in [10, 600] {
        fx.agents(&format!(
            "schema_version = 1\napproval_wait_seconds = {wait}\n{access}"
        ));
        let config = fx.config();
        assert_eq!(config.agents_problem(), None, "{wait}");
        assert_eq!(config.agent_rules().approval_wait_seconds, wait);
        assert_eq!(config.agent_connections().len(), 1);
    }
}

#[test]
fn a_repository_cannot_say_what_holds_for_every_agent() {
    let fx = Fixture::new();
    let theirs = "schema_version = 1\nread_only = false\napprove_every_write = false\n\
                  approval_wait_seconds = 600\napproval_notice = false\n";
    fx.agents("schema_version = 1\nread_only = true\napprove_every_write = true\n");
    let before = fx.config().agent_rules();
    for place in [
        "agents.toml",
        ".spelaion/agents.toml",
        ".spelaion/ssh/agents.toml",
        ".spelaion/servers/agents.toml",
    ] {
        write(fx.team.path(), place, theirs);
        assert_eq!(fx.config().agent_rules(), before, "{place}");
    }
    // Nor turn any of it on where the person has no file.
    fs::remove_file(fx.personal.path().join("ssh").join("agents.toml")).unwrap();
    write(
        fx.team.path(),
        ".spelaion/ssh/agents.toml",
        "schema_version = 1\nread_only = true\n",
    );
    assert_eq!(fx.config().agent_rules(), AgentRules::default());
}

#[test]
fn setting_what_holds_for_every_agent_keeps_the_rest_as_written() {
    let fx = Fixture::new();
    let file = fx.personal.path().join("ssh").join("agents.toml");
    let read = || fs::read_to_string(&file).unwrap();
    // Created when missing.
    set_agent_rule(fx.personal.path(), AgentRule::ReadOnly(true)).unwrap();
    assert_eq!(read(), "schema_version = 1\nread_only = true\n");

    fx.agents(
        "# mine\nschema_version = 1\n# while away\nread_only = true # for now\n\n\
         # the lab\n[[access]]\nserver = \"lab/sandbox\"\nrun_commands = true\n",
    );
    for rule in [
        AgentRule::ReadOnly(false),
        AgentRule::ApproveEveryWrite(true),
        AgentRule::ApprovalWaitSeconds(300),
        AgentRule::ApprovalNotice(false),
    ] {
        set_agent_rule(fx.personal.path(), rule).unwrap();
    }
    let text = read();
    for kept in [
        "# mine\n",
        "# while away\nread_only = false # for now\n",
        "# the lab\n[[access]]\nserver = \"lab/sandbox\"\nrun_commands = true\n",
    ] {
        assert!(text.contains(kept), "{text}");
    }
    let config = fx.config();
    assert_eq!(config.agents_problem(), None, "{text}");
    assert_eq!(
        config.agent_rules(),
        AgentRules {
            read_only: false,
            approve_every_write: true,
            approval_wait_seconds: 300,
            approval_notice: false,
        }
    );
    assert_eq!(config.agent_connections().len(), 1);

    // A wait the file could not hold is never written.
    for seconds in [9, 601] {
        assert!(matches!(
            set_agent_rule(fx.personal.path(), AgentRule::ApprovalWaitSeconds(seconds)),
            Err(AgentsWriteError::WaitOutOfRange { .. })
        ));
        assert_eq!(read(), text);
    }
}
