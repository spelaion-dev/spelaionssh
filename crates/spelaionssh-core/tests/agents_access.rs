//! Turning agent access on and off from the app (SSH-64, MCP-2, MCP-8): the person's
//! `ssh/agents.toml` is written keeping what else it says, a guarded server is refused without
//! the second confirmation whoever calls, and the audit is read back by connection, tool and
//! outcome. Every rule tried from the side of whoever would get around it.

use std::path::Path;
use std::time::SystemTime;

use spelaionssh_config::{AGENTS_FILE, AgentAccess, ConnectionId, team_folder_root};
use spelaionssh_core::agents::{AgentAccessError, AuditQuery, GuardedConfirmation};
use spelaionssh_core::{Config, ConnectionKey, Core, KnownHosts};
use spelaionssh_store::{AuditAction, AuditEntry, AuditOutcome, ConnectionRef, FILE_NAME, Store};

fn write(root: &Path, relative: &str, text: &str) {
    let path = relative
        .split('/')
        .fold(root.to_path_buf(), |path, part| path.join(part));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

const SERVER: &str = "schema_version = 1\nhost = \"h\"\nuser = \"u\"\n";

/// A lab server, a production one (the built-in guarded type), one whose user is a variable
/// nobody gave (it does not resolve), and an untrusted team folder's server.
struct Fixture {
    personal: tempfile::TempDir,
    _team: tempfile::TempDir,
    team_root: spelaionssh_config::FolderRoot,
    core: Core,
}

impl Fixture {
    fn new() -> Self {
        let personal = tempfile::tempdir().unwrap();
        let team = tempfile::tempdir().unwrap();
        write(personal.path(), "servers/lab.toml", SERVER);
        write(
            personal.path(),
            "servers/prod-db.toml",
            &format!("{SERVER}env = \"prod\"\n"),
        );
        write(
            personal.path(),
            "servers/nameless.toml",
            "schema_version = 1\nhost = \"h\"\nuser = \"${user.nobody_gave}\"\n",
        );
        write(team.path(), ".spelaion/servers/web.toml", SERVER);
        let team_root = team_folder_root(team.path()).unwrap();
        let core = Core::new(
            Config::load(personal.path(), std::slice::from_ref(&team_root)),
            KnownHosts {
                team_files: Vec::new(),
                user_file: None,
                app_file: personal.path().join("known_hosts"),
            },
        );
        Self {
            personal,
            _team: team,
            team_root,
            core,
        }
    }

    /// The files read again, as the app does after it writes one.
    fn reload(&self) {
        self.core.reload(Config::load(
            self.personal.path(),
            std::slice::from_ref(&self.team_root),
        ));
    }

    fn access(&self, key: &ConnectionKey) -> AgentAccess {
        self.core
            .agent_servers()
            .servers
            .into_iter()
            .find(|server| &server.key == key)
            .unwrap()
            .access
    }

    fn file(&self) -> String {
        std::fs::read_to_string(self.personal.path().join(AGENTS_FILE)).unwrap_or_default()
    }
}

fn personal(id: &str) -> ConnectionKey {
    ConnectionKey::personal(ConnectionId::new(id))
}

const READ: AgentAccess = AgentAccess {
    run_commands: false,
    read_files: true,
    write_files: false,
    interactive_shells: false,
    approve_in_app: false,
};

const RUN: AgentAccess = AgentAccess {
    run_commands: true,
    read_files: false,
    write_files: false,
    interactive_shells: false,
    approve_in_app: false,
};

const NOTHING: AgentAccess = AgentAccess {
    run_commands: false,
    read_files: false,
    write_files: false,
    interactive_shells: false,
    approve_in_app: false,
};

#[test]
fn a_server_turned_on_is_written_to_the_persons_file_and_off_removes_it() {
    let fx = Fixture::new();
    fx.core
        .set_agent_access(&personal("lab"), READ, GuardedConfirmation::NotGiven)
        .unwrap();
    fx.reload();
    assert_eq!(fx.access(&personal("lab")), READ);
    assert!(fx.file().contains("server = \"lab\""), "{}", fx.file());

    fx.core
        .set_agent_access(&personal("lab"), NOTHING, GuardedConfirmation::NotGiven)
        .unwrap();
    fx.reload();
    assert_eq!(fx.access(&personal("lab")), NOTHING);
    assert!(!fx.file().contains("lab"), "{}", fx.file());
}

#[test]
fn what_else_the_file_says_is_kept_as_written() {
    let fx = Fixture::new();
    let team = ConnectionKey {
        folder: Some(fx.team_root.clone()),
        id: ConnectionId::new("web"),
    };
    write(
        fx.personal.path(),
        AGENTS_FILE,
        &format!(
            "schema_version = 1\n# Kept: the person's own note.\n\n[[access]]\nfolder = '{}'\n\
             server = \"web\"\nrun_commands = true\n\n[[access]]\nserver = \"lab\"\nread_files = true\n",
            fx.team_root
        ),
    );
    fx.reload();
    fx.core
        .set_agent_access(&personal("lab"), RUN, GuardedConfirmation::NotGiven)
        .unwrap();
    fx.reload();
    assert!(fx.file().contains("# Kept: the person's own note."));
    assert_eq!(fx.access(&team), RUN, "the team server's entry was kept");
    // The lab's old entry is replaced, not added to: reading files is off now.
    assert_eq!(fx.access(&personal("lab")), RUN);
    assert_eq!(fx.file().matches("server = \"lab\"").count(), 1);
}

#[test]
fn a_guarded_server_is_refused_without_the_second_confirmation() {
    let fx = Fixture::new();
    let prod = personal("prod-db");
    let refused = fx
        .core
        .set_agent_access(&prod, RUN, GuardedConfirmation::NotGiven)
        .unwrap_err();
    assert!(
        matches!(&refused, AgentAccessError::NeedsSecondConfirmation { environment, .. }
            if environment.as_ref().map(|name| name.english()) == Some("Production")),
        "{refused}"
    );
    assert!(
        refused
            .to_string()
            .contains("second, explicit confirmation")
    );
    fx.reload();
    assert_eq!(fx.access(&prod), NOTHING, "nothing was written");
    assert!(fx.file().is_empty(), "{}", fx.file());

    fx.core
        .set_agent_access(&prod, RUN, GuardedConfirmation::GivenTwice)
        .unwrap();
    fx.reload();
    assert_eq!(fx.access(&prod), RUN);

    // One more capability is turning it on again: asked again.
    let more = AgentAccess {
        read_files: true,
        ..RUN
    };
    assert!(matches!(
        fx.core
            .set_agent_access(&prod, more, GuardedConfirmation::NotGiven),
        Err(AgentAccessError::NeedsSecondConfirmation { .. })
    ));
    // Saving what it has, or turning a capability off, never asks.
    fx.core
        .set_agent_access(&prod, RUN, GuardedConfirmation::NotGiven)
        .unwrap();
    fx.core
        .set_agent_access(&prod, NOTHING, GuardedConfirmation::NotGiven)
        .unwrap();
    fx.reload();
    assert_eq!(fx.access(&prod), NOTHING);
}

#[test]
fn a_server_whose_type_cannot_be_told_asks_twice_too() {
    let fx = Fixture::new();
    // Its user is a variable nobody gave: it does not resolve, so its type is not known.
    let nameless = personal("nameless");
    assert!(matches!(
        fx.core
            .set_agent_access(&nameless, READ, GuardedConfirmation::NotGiven),
        Err(AgentAccessError::NeedsSecondConfirmation {
            environment: None,
            ..
        })
    ));
    // An untrusted team folder's server: the same.
    let team = ConnectionKey {
        folder: Some(fx.team_root.clone()),
        id: ConnectionId::new("web"),
    };
    assert!(matches!(
        fx.core
            .set_agent_access(&team, READ, GuardedConfirmation::NotGiven),
        Err(AgentAccessError::NeedsSecondConfirmation { .. })
    ));
}

#[test]
fn a_server_that_is_not_there_is_refused_and_nothing_is_written() {
    let fx = Fixture::new();
    let refused = fx
        .core
        .set_agent_access(&personal("ghost"), READ, GuardedConfirmation::GivenTwice)
        .unwrap_err();
    assert!(
        matches!(refused, AgentAccessError::UnknownServer(_)),
        "{refused}"
    );
    assert!(fx.file().is_empty());
}

#[test]
fn a_file_that_does_not_load_is_never_overwritten() {
    let fx = Fixture::new();
    let broken = "schema_version = 1\n[[access]]\nserver = \"lab\"\nrun_everything = true\n";
    write(fx.personal.path(), AGENTS_FILE, broken);
    fx.reload();
    assert!(fx.core.agent_servers().problem.is_some());
    let refused = fx
        .core
        .set_agent_access(&personal("lab"), READ, GuardedConfirmation::NotGiven)
        .unwrap_err();
    assert!(matches!(refused, AgentAccessError::Write(_)), "{refused}");
    assert_eq!(fx.file(), broken, "the person's file is as they wrote it");
}

#[tokio::test]
async fn the_audit_is_read_by_connection_tool_and_outcome() {
    let fx = Fixture::new();
    let store = Store::open(fx.personal.path().join("ssh").join(FILE_NAME))
        .await
        .unwrap();
    let entry = |id: &str, action, outcome| AuditEntry {
        at: SystemTime::now(),
        client: "test-client 1".into(),
        session: None,
        duration: None,
        connection: Some(ConnectionRef::personal(id)),
        cluster: None,
        inside: None,
        proposal: None,
        action,
        request: "uptime".into(),
        outcome,
        message: String::new(),
    };
    store
        .append_audit(entry("lab", AuditAction::RunCommand, AuditOutcome::Done))
        .await
        .unwrap();
    store
        .append_audit(entry(
            "prod-db",
            AuditAction::ReadFile,
            AuditOutcome::Refused,
        ))
        .await
        .unwrap();
    let all = fx.core.agent_audit(AuditQuery::latest(10)).await.unwrap();
    assert_eq!((all.records.len(), all.total), (2, 2));
    let lab = fx
        .core
        .agent_audit(AuditQuery {
            connection: Some(ConnectionRef::personal("lab")),
            ..AuditQuery::latest(10)
        })
        .await
        .unwrap();
    assert_eq!((lab.records.len(), lab.total), (1, 1));
    assert_eq!(lab.records[0].entry.action, AuditAction::RunCommand);
    let refused = fx
        .core
        .agent_audit(AuditQuery {
            outcome: Some(AuditOutcome::Refused),
            ..AuditQuery::latest(10)
        })
        .await
        .unwrap();
    assert_eq!(refused.records.len(), 1);
    assert_eq!(
        refused.records[0].entry.connection,
        Some(ConnectionRef::personal("prod-db"))
    );
    // Searched by the server's id, and paged after the latest entry (SSH-261).
    let found = fx
        .core
        .agent_audit(AuditQuery {
            search: Some("PROD".into()),
            ..AuditQuery::latest(10)
        })
        .await
        .unwrap();
    assert_eq!(found, refused);
    let older = fx
        .core
        .agent_audit(AuditQuery {
            older_than: Some(all.records[0].sequence),
            ..AuditQuery::latest(10)
        })
        .await
        .unwrap();
    assert_eq!(older.records, lab.records);
    assert_eq!(older.total, 2, "the total is of every page");
}

const SHELLS: AgentAccess = AgentAccess {
    run_commands: false,
    read_files: false,
    write_files: false,
    interactive_shells: true,
    approve_in_app: false,
};

/// Interactive shells (ADR-028) are a capability of their own: asked twice on a guarded
/// server like the others, written beside the server alone, and never for its containers or a
/// cluster's pods, whoever asks.
#[test]
fn interactive_shells_ask_twice_on_a_guarded_server_and_never_reach_containers_or_pods() {
    use spelaionssh_config::{AgentTarget, ClusterKey};
    let fx = Fixture::new();
    let prod = personal("prod-db");
    assert!(matches!(
        fx.core
            .set_agent_access(&prod, SHELLS, GuardedConfirmation::NotGiven),
        Err(AgentAccessError::NeedsSecondConfirmation { .. })
    ));
    assert!(fx.file().is_empty(), "{}", fx.file());
    // Shells added to commands already on is turning something on: asked again.
    fx.core
        .set_agent_access(&prod, RUN, GuardedConfirmation::GivenTwice)
        .unwrap();
    fx.reload();
    let both = AgentAccess {
        interactive_shells: true,
        approve_in_app: false,
        ..RUN
    };
    assert!(matches!(
        fx.core
            .set_agent_access(&prod, both, GuardedConfirmation::NotGiven),
        Err(AgentAccessError::NeedsSecondConfirmation { .. })
    ));
    fx.core
        .set_agent_access(&prod, both, GuardedConfirmation::GivenTwice)
        .unwrap();
    fx.reload();
    assert_eq!(fx.access(&prod), both);
    assert!(
        fx.file().contains("interactive_shells = true"),
        "{}",
        fx.file()
    );
    // A lab server asks once; turning shells off never asks.
    fx.core
        .set_agent_access(&personal("lab"), SHELLS, GuardedConfirmation::NotGiven)
        .unwrap();
    fx.core
        .set_agent_access(&prod, RUN, GuardedConfirmation::NotGiven)
        .unwrap();
    fx.reload();
    assert_eq!(fx.access(&personal("lab")), SHELLS);
    assert_eq!(fx.access(&prod), RUN);
    // Never for a server's containers or a cluster's pods, even confirmed twice.
    write(
        fx.personal.path(),
        "clusters/lab.toml",
        "schema_version = 1\ncontext = \"c\"\nnamespace = \"n\"\n",
    );
    fx.reload();
    let before = fx.file();
    for target in [
        AgentTarget::Containers(personal("lab")),
        AgentTarget::Cluster(ClusterKey::personal("lab")),
    ] {
        for confirmation in [
            GuardedConfirmation::NotGiven,
            GuardedConfirmation::GivenTwice,
        ] {
            assert!(matches!(
                fx.core
                    .set_agent_target_access(&target, SHELLS, confirmation),
                Err(AgentAccessError::ShellsOnAServerOnly { .. })
            ));
        }
    }
    assert_eq!(fx.file(), before);
    // The config's writer drops it there too, so the file always loads.
    spelaionssh_config::set_agent_target_access(
        fx.personal.path(),
        &AgentTarget::Containers(personal("lab")),
        AgentAccess {
            interactive_shells: true,
            approve_in_app: false,
            ..RUN
        },
    )
    .unwrap();
    fx.reload();
    assert!(fx.core.agent_servers().problem.is_none());
    let lab = fx
        .core
        .agent_servers()
        .servers
        .into_iter()
        .find(|server| server.key == personal("lab"))
        .unwrap();
    assert_eq!(lab.containers, RUN);
    assert_eq!(lab.access, SHELLS);
}

#[test]
fn a_guarded_servers_containers_and_a_guarded_cluster_ask_twice() {
    use spelaionssh_config::{AgentTarget, ClusterKey};
    let fx = Fixture::new();
    write(
        fx.personal.path(),
        "clusters/shop.toml",
        "schema_version = 1\ncontext = \"c\"\nnamespace = \"n\"\nenv = \"prod\"\n",
    );
    write(
        fx.personal.path(),
        "clusters/lab.toml",
        "schema_version = 1\ncontext = \"c\"\nnamespace = \"n\"\n",
    );
    fx.reload();
    // The page lists every cluster entry, which of them asks twice, and nothing on yet.
    let listed = fx.core.agent_servers().clusters;
    let guarded: Vec<(&str, bool)> = listed
        .iter()
        .map(|cluster| (cluster.key.id.as_str(), cluster.guarded))
        .collect();
    assert_eq!(guarded, [("lab", false), ("shop", true)]);
    assert!(listed.iter().all(|cluster| cluster.access == NOTHING));
    let shop = AgentTarget::Cluster(ClusterKey::personal("shop"));
    let containers = AgentTarget::Containers(personal("prod-db"));
    for target in [&shop, &containers] {
        assert!(matches!(
            fx.core
                .set_agent_target_access(target, RUN, GuardedConfirmation::NotGiven),
            Err(AgentAccessError::NeedsSecondConfirmation { .. })
        ));
        assert!(fx.file().is_empty(), "{}", fx.file());
    }
    fx.core
        .set_agent_target_access(&shop, RUN, GuardedConfirmation::GivenTwice)
        .unwrap();
    fx.core
        .set_agent_target_access(&containers, RUN, GuardedConfirmation::GivenTwice)
        .unwrap();
    fx.reload();
    // The server itself is still off: its containers' access is not its own.
    assert_eq!(fx.access(&personal("prod-db")), NOTHING);
    let listed = fx.core.agent_servers();
    assert_eq!(
        listed
            .clusters
            .iter()
            .find(|cluster| cluster.key.id == "shop")
            .unwrap()
            .access,
        RUN
    );
    assert_eq!(
        listed
            .servers
            .iter()
            .find(|server| server.key == personal("prod-db"))
            .unwrap()
            .containers,
        RUN
    );
    // Turning off never asks.
    fx.core
        .set_agent_target_access(&shop, NOTHING, GuardedConfirmation::NotGiven)
        .unwrap();
    // A cluster that is not guarded does not ask; one that is not there is refused.
    fx.core
        .set_agent_target_access(
            &AgentTarget::Cluster(ClusterKey::personal("lab")),
            READ,
            GuardedConfirmation::NotGiven,
        )
        .unwrap();
    assert!(matches!(
        fx.core.set_agent_target_access(
            &AgentTarget::Cluster(ClusterKey::personal("ghost")),
            READ,
            GuardedConfirmation::GivenTwice,
        ),
        Err(AgentAccessError::UnknownCluster(_))
    ));
}

/// Approval in the app (ADR-034) is a server's alone, and loosening it on a guarded server is
/// confirmed twice like turning a capability on: with it off, an agent's calls run with nobody
/// looking.
#[test]
fn approval_in_the_app_is_a_servers_alone_and_turning_it_off_on_a_guarded_one_asks_twice() {
    use spelaionssh_config::{AgentTarget, ClusterKey};
    let fx = Fixture::new();
    let prod = personal("prod-db");
    let asked = AgentAccess {
        approve_in_app: true,
        ..RUN
    };
    fx.core
        .set_agent_access(&prod, asked, GuardedConfirmation::GivenTwice)
        .unwrap();
    fx.reload();
    assert_eq!(fx.access(&prod), asked);
    assert!(fx.file().contains("approve_in_app = true"), "{}", fx.file());
    // Turning approval off, the capability kept, asks twice.
    assert!(matches!(
        fx.core
            .set_agent_access(&prod, RUN, GuardedConfirmation::NotGiven),
        Err(AgentAccessError::NeedsSecondConfirmation { .. })
    ));
    fx.reload();
    assert_eq!(fx.access(&prod), asked);
    // Turning it on never asks, nor does a lab server turning it off.
    fx.core
        .set_agent_access(&personal("lab"), asked, GuardedConfirmation::NotGiven)
        .unwrap();
    fx.core
        .set_agent_access(&personal("lab"), RUN, GuardedConfirmation::NotGiven)
        .unwrap();
    // Kept with no capability, so a capability turned off and on again finds it still asked.
    fx.core
        .set_agent_access(
            &personal("lab"),
            AgentAccess {
                approve_in_app: true,
                ..NOTHING
            },
            GuardedConfirmation::NotGiven,
        )
        .unwrap();
    fx.reload();
    assert_eq!(
        fx.access(&personal("lab")),
        AgentAccess {
            approve_in_app: true,
            ..NOTHING
        }
    );
    // Never for a server's containers or a cluster's pods, even confirmed twice.
    write(
        fx.personal.path(),
        "clusters/lab.toml",
        "schema_version = 1\ncontext = \"c\"\nnamespace = \"n\"\n",
    );
    fx.reload();
    let before = fx.file();
    for target in [
        AgentTarget::Containers(personal("lab")),
        AgentTarget::Cluster(ClusterKey::personal("lab")),
    ] {
        for confirmation in [
            GuardedConfirmation::NotGiven,
            GuardedConfirmation::GivenTwice,
        ] {
            assert!(matches!(
                fx.core
                    .set_agent_target_access(&target, asked, confirmation),
                Err(AgentAccessError::ApprovalOnAServerOnly { .. })
            ));
        }
    }
    assert_eq!(fx.file(), before);
}

/// Turning off what holds for every agent (ADR-039) lets agents change something again, or do it
/// unasked: where that reaches a guarded server, its containers or a guarded cluster it is
/// confirmed twice, and turning one on never is.
#[test]
fn turning_read_only_or_every_approval_off_asks_twice_where_a_guarded_place_is_loosened() {
    use spelaionssh_config::{AgentRule, AgentTarget, ClusterKey};
    fn needs(fx: &Fixture, rule: AgentRule) -> bool {
        let before = fx.file();
        match fx.core.set_agent_rule(rule, GuardedConfirmation::NotGiven) {
            Err(AgentAccessError::NeedsSecondConfirmation { .. }) => {
                assert_eq!(fx.file(), before, "refused, nothing is written");
                true
            }
            Ok(()) => {
                fx.reload();
                false
            }
            other => panic!("{other:?}"),
        }
    }
    let read_only = AgentRule::ReadOnly;
    let every_write = AgentRule::ApproveEveryWrite;
    let prod = AgentTarget::Server(personal("prod-db"));
    let asked = AgentAccess {
        approve_in_app: true,
        ..RUN
    };
    // What is on, on what, and whether turning off read-only and asking before every write ask.
    let cases = [
        (AgentTarget::Server(personal("lab")), RUN, false, false),
        (prod.clone(), READ, false, false),
        (prod.clone(), RUN, true, true),
        // Each command there is approved anyway.
        (prod, asked, true, false),
        (
            AgentTarget::Containers(personal("prod-db")),
            RUN,
            true,
            true,
        ),
        (
            AgentTarget::Cluster(ClusterKey::personal("prod")),
            RUN,
            true,
            true,
        ),
        (
            AgentTarget::Cluster(ClusterKey::personal("prod")),
            READ,
            false,
            false,
        ),
    ];
    for (target, access, by_read_only, by_every_write) in cases {
        let fx = Fixture::new();
        write(
            fx.personal.path(),
            "clusters/prod.toml",
            "schema_version = 1\ncontext = \"c\"\nnamespace = \"n\"\nenv = \"prod\"\n",
        );
        fx.reload();
        fx.core
            .set_agent_target_access(&target, access, GuardedConfirmation::GivenTwice)
            .unwrap();
        fx.reload();
        assert!(!needs(&fx, read_only(true)), "{target:?}");
        assert!(!needs(&fx, every_write(true)), "{target:?}");
        assert!(!needs(&fx, AgentRule::ApprovalWaitSeconds(60)));
        assert!(!needs(&fx, AgentRule::ApprovalNotice(false)));
        assert_eq!(needs(&fx, read_only(false)), by_read_only, "{target:?}");
        assert_eq!(needs(&fx, every_write(false)), by_every_write, "{target:?}");
        for rule in [read_only(false), every_write(false)] {
            fx.core
                .set_agent_rule(rule, GuardedConfirmation::GivenTwice)
                .unwrap();
        }
        fx.reload();
        let rules = fx.core.agent_servers().rules;
        assert!(!rules.read_only && !rules.approve_every_write);
        assert_eq!(rules.approval_wait_seconds, 60);
        assert!(!rules.approval_notice);
    }
}
