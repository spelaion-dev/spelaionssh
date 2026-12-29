//! Turning agent access on and off from the app (SSH-64, MCP-2, MCP-8): the person's
//! `ssh/agents.toml` is written keeping what else it says, a guarded server is refused without
//! the second confirmation whoever calls, and the audit is read back by connection, tool and
//! outcome. Every rule tried from the side of whoever would get around it.

use std::path::Path;
use std::time::SystemTime;

use spelaionssh_config::{
    AGENTS_FILE, AgentAccess, AgentChange, AgentSwitch, AgentTarget, AgentsWriteError,
    ConnectionId, team_folder_root,
};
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
    personal: spelaionssh_testing::Folder,
    _team: spelaionssh_testing::Folder,
    team_root: spelaionssh_config::FolderRoot,
    core: Core,
}

impl Fixture {
    fn new() -> Self {
        let personal = spelaionssh_testing::folder();
        let team = spelaionssh_testing::folder();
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

    /// One box of the page, ticked or unticked, with the files read as they were at the last
    /// [`Self::reload`].
    fn turn(
        &self,
        target: &AgentTarget,
        switch: AgentSwitch,
        on: bool,
        confirmation: GuardedConfirmation,
    ) -> Result<(), AgentAccessError> {
        self.core
            .change_agent_access(target, AgentChange { switch, on }, confirmation)
    }

    /// Every box of `target` that is not as `access` says, one after another until one is refused.
    fn set_target_access(
        &self,
        target: &AgentTarget,
        access: AgentAccess,
        confirmation: GuardedConfirmation,
    ) -> Result<(), AgentAccessError> {
        self.reload();
        let now = self.access_at(target);
        for (switch, on, was) in [
            (
                AgentSwitch::InteractiveShells,
                access.interactive_shells,
                now.interactive_shells,
            ),
            (
                AgentSwitch::ApproveInApp,
                access.approve_in_app,
                now.approve_in_app,
            ),
            (
                AgentSwitch::RunCommands,
                access.run_commands,
                now.run_commands,
            ),
            (AgentSwitch::ReadFiles, access.read_files, now.read_files),
            (AgentSwitch::WriteFiles, access.write_files, now.write_files),
        ] {
            if on != was {
                self.turn(target, switch, on, confirmation)?;
            }
        }
        Ok(())
    }

    fn set_access(
        &self,
        key: &ConnectionKey,
        access: AgentAccess,
        confirmation: GuardedConfirmation,
    ) -> Result<(), AgentAccessError> {
        self.set_target_access(&AgentTarget::Server(key.clone()), access, confirmation)
    }

    /// What the page shows of `target`: nothing on for one that is not there.
    fn access_at(&self, target: &AgentTarget) -> AgentAccess {
        let listed = self.core.agent_servers();
        match target {
            AgentTarget::Server(key) | AgentTarget::Containers(key) => listed
                .servers
                .into_iter()
                .find(|server| &server.key == key)
                .map(|server| match target {
                    AgentTarget::Containers(_) => server.containers,
                    AgentTarget::Server(_) | AgentTarget::Cluster(_) => server.access,
                }),
            AgentTarget::Cluster(key) => listed
                .clusters
                .into_iter()
                .find(|cluster| &cluster.key == key)
                .map(|cluster| cluster.access),
        }
        .unwrap_or_default()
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
    fx.set_access(&personal("lab"), READ, GuardedConfirmation::NotGiven)
        .unwrap();
    fx.reload();
    assert_eq!(fx.access(&personal("lab")), READ);
    assert!(fx.file().contains("server = \"lab\""), "{}", fx.file());

    fx.set_access(&personal("lab"), NOTHING, GuardedConfirmation::NotGiven)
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
    fx.set_access(&personal("lab"), RUN, GuardedConfirmation::NotGiven)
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
        .set_access(&prod, RUN, GuardedConfirmation::NotGiven)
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

    fx.set_access(&prod, RUN, GuardedConfirmation::GivenTwice)
        .unwrap();
    fx.reload();
    assert_eq!(fx.access(&prod), RUN);

    // One more capability is turning it on again: asked again.
    let more = AgentAccess {
        read_files: true,
        ..RUN
    };
    assert!(matches!(
        fx.set_access(&prod, more, GuardedConfirmation::NotGiven),
        Err(AgentAccessError::NeedsSecondConfirmation { .. })
    ));
    // Turning on what is on already, or a capability off, never asks.
    fx.turn(
        &AgentTarget::Server(prod.clone()),
        AgentSwitch::RunCommands,
        true,
        GuardedConfirmation::NotGiven,
    )
    .unwrap();
    fx.set_access(&prod, NOTHING, GuardedConfirmation::NotGiven)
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
        fx.set_access(&nameless, READ, GuardedConfirmation::NotGiven),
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
        fx.set_access(&team, READ, GuardedConfirmation::NotGiven),
        Err(AgentAccessError::NeedsSecondConfirmation { .. })
    ));
}

#[test]
fn a_server_that_is_not_there_is_refused_and_nothing_is_written() {
    let fx = Fixture::new();
    let refused = fx
        .set_access(&personal("ghost"), READ, GuardedConfirmation::GivenTwice)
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
        .set_access(&personal("lab"), READ, GuardedConfirmation::NotGiven)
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
    use spelaionssh_config::ClusterKey;
    let fx = Fixture::new();
    let prod = personal("prod-db");
    assert!(matches!(
        fx.set_access(&prod, SHELLS, GuardedConfirmation::NotGiven),
        Err(AgentAccessError::NeedsSecondConfirmation { .. })
    ));
    assert!(fx.file().is_empty(), "{}", fx.file());
    // Shells added to commands already on is turning something on: asked again.
    fx.set_access(&prod, RUN, GuardedConfirmation::GivenTwice)
        .unwrap();
    fx.reload();
    let both = AgentAccess {
        interactive_shells: true,
        approve_in_app: false,
        ..RUN
    };
    assert!(matches!(
        fx.set_access(&prod, both, GuardedConfirmation::NotGiven),
        Err(AgentAccessError::NeedsSecondConfirmation { .. })
    ));
    fx.set_access(&prod, both, GuardedConfirmation::GivenTwice)
        .unwrap();
    fx.reload();
    assert_eq!(fx.access(&prod), both);
    assert!(
        fx.file().contains("interactive_shells = true"),
        "{}",
        fx.file()
    );
    // A lab server asks once; turning shells off never asks.
    fx.set_access(&personal("lab"), SHELLS, GuardedConfirmation::NotGiven)
        .unwrap();
    fx.set_access(&prod, RUN, GuardedConfirmation::NotGiven)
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
                fx.set_target_access(&target, SHELLS, confirmation),
                Err(AgentAccessError::ShellsOnAServerOnly { .. })
            ));
        }
    }
    assert_eq!(fx.file(), before);
    // The config's writer drops it there too, so the file always loads.
    let containers = AgentTarget::Containers(personal("lab"));
    fx.turn(
        &containers,
        AgentSwitch::RunCommands,
        true,
        GuardedConfirmation::NotGiven,
    )
    .unwrap();
    spelaionssh_config::change_agent_access::<AgentsWriteError>(
        fx.personal.path(),
        &containers,
        AgentChange {
            switch: AgentSwitch::InteractiveShells,
            on: true,
        },
        |_| Ok(()),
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
    use spelaionssh_config::ClusterKey;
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
            fx.set_target_access(target, RUN, GuardedConfirmation::NotGiven),
            Err(AgentAccessError::NeedsSecondConfirmation { .. })
        ));
        assert!(fx.file().is_empty(), "{}", fx.file());
    }
    fx.set_target_access(&shop, RUN, GuardedConfirmation::GivenTwice)
        .unwrap();
    fx.set_target_access(&containers, RUN, GuardedConfirmation::GivenTwice)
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
    fx.set_target_access(&shop, NOTHING, GuardedConfirmation::NotGiven)
        .unwrap();
    // A cluster that is not guarded does not ask; one that is not there is refused.
    fx.set_target_access(
        &AgentTarget::Cluster(ClusterKey::personal("lab")),
        READ,
        GuardedConfirmation::NotGiven,
    )
    .unwrap();
    assert!(matches!(
        fx.set_target_access(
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
    use spelaionssh_config::ClusterKey;
    let fx = Fixture::new();
    let prod = personal("prod-db");
    let asked = AgentAccess {
        approve_in_app: true,
        ..RUN
    };
    fx.set_access(&prod, asked, GuardedConfirmation::GivenTwice)
        .unwrap();
    fx.reload();
    assert_eq!(fx.access(&prod), asked);
    assert!(fx.file().contains("approve_in_app = true"), "{}", fx.file());
    // Turning approval off, the capability kept, asks twice.
    assert!(matches!(
        fx.set_access(&prod, RUN, GuardedConfirmation::NotGiven),
        Err(AgentAccessError::NeedsSecondConfirmation { .. })
    ));
    fx.reload();
    assert_eq!(fx.access(&prod), asked);
    // Turning it on never asks, nor does a lab server turning it off.
    fx.set_access(&personal("lab"), asked, GuardedConfirmation::NotGiven)
        .unwrap();
    fx.set_access(&personal("lab"), RUN, GuardedConfirmation::NotGiven)
        .unwrap();
    // Kept with no capability, so a capability turned off and on again finds it still asked.
    fx.set_access(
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
                fx.set_target_access(&target, asked, confirmation),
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
    use spelaionssh_config::{AgentRule, ClusterKey};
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
        fx.set_target_access(&target, access, GuardedConfirmation::GivenTwice)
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

/// The places agents may be allowed in, guarded or not: a server, its containers and a cluster.
fn with_clusters() -> (Fixture, [(AgentTarget, bool); 6]) {
    use spelaionssh_config::ClusterKey;
    let fx = Fixture::new();
    for (id, env) in [("lab", ""), ("shop", "env = \"prod\"\n")] {
        write(
            fx.personal.path(),
            &format!("clusters/{id}.toml"),
            &format!("schema_version = 1\ncontext = \"c\"\nnamespace = \"n\"\n{env}"),
        );
    }
    fx.reload();
    let places = [
        (AgentTarget::Server(personal("lab")), false),
        (AgentTarget::Containers(personal("lab")), false),
        (AgentTarget::Cluster(ClusterKey::personal("lab")), false),
        (AgentTarget::Server(personal("prod-db")), true),
        (AgentTarget::Containers(personal("prod-db")), true),
        (AgentTarget::Cluster(ClusterKey::personal("shop")), true),
    ];
    (fx, places)
}

/// SSH-368: a change is one switch, applied to what the file says then, not to what the caller
/// last read: the core's files are not read again between the two here.
#[test]
fn two_changes_one_straight_after_the_other_are_both_kept() {
    let (fx, places) = with_clusters();
    for (target, guarded) in &places {
        let confirmation = if *guarded {
            GuardedConfirmation::GivenTwice
        } else {
            GuardedConfirmation::NotGiven
        };
        for switch in [AgentSwitch::ReadFiles, AgentSwitch::RunCommands] {
            fx.turn(target, switch, true, confirmation).unwrap();
        }
        fx.turn(target, AgentSwitch::ReadFiles, false, confirmation)
            .unwrap();
        fx.turn(target, AgentSwitch::WriteFiles, true, confirmation)
            .unwrap();
    }
    fx.reload();
    for (target, _) in &places {
        let expected = AgentAccess {
            write_files: true,
            ..RUN
        };
        assert_eq!(fx.access_at(target), expected, "{target:?}");
    }
}

/// The same at once, from several threads, as the app's commands run.
#[test]
fn changes_made_at_once_are_all_kept() {
    let (fx, places) = with_clusters();
    std::thread::scope(|scope| {
        for (target, _) in &places {
            for switch in [
                AgentSwitch::RunCommands,
                AgentSwitch::ReadFiles,
                AgentSwitch::WriteFiles,
            ] {
                let fx = &fx;
                scope.spawn(move || {
                    fx.turn(target, switch, true, GuardedConfirmation::GivenTwice)
                        .unwrap();
                });
            }
        }
    });
    fx.reload();
    for (target, _) in &places {
        let all = AgentAccess {
            read_files: true,
            write_files: true,
            ..RUN
        };
        assert_eq!(fx.access_at(target), all, "{target:?}");
    }
}

/// SSH-368, ADR-034: approval in the app turned on, then another change by a caller that never
/// saw it on. Nothing it sends takes the approval away, confirmed twice or not: only turning the
/// approval itself off does, and on a guarded server that is asked for itself.
#[test]
fn an_approval_the_caller_never_saw_is_not_lost_with_another_change() {
    for (id, confirmation) in [
        ("lab", GuardedConfirmation::NotGiven),
        ("lab", GuardedConfirmation::GivenTwice),
        ("prod-db", GuardedConfirmation::GivenTwice),
    ] {
        let fx = Fixture::new();
        let target = AgentTarget::Server(personal(id));
        fx.turn(
            &target,
            AgentSwitch::ApproveInApp,
            true,
            GuardedConfirmation::NotGiven,
        )
        .unwrap();
        for (switch, on) in [
            (AgentSwitch::RunCommands, true),
            (AgentSwitch::ReadFiles, true),
            (AgentSwitch::InteractiveShells, true),
            (AgentSwitch::ReadFiles, false),
        ] {
            fx.turn(&target, switch, on, confirmation).unwrap();
        }
        if id == "prod-db" {
            // The core has not read it on, and still finds it on: turning it off is asked.
            let refused = fx.turn(
                &target,
                AgentSwitch::ApproveInApp,
                false,
                GuardedConfirmation::NotGiven,
            );
            assert!(
                matches!(
                    refused,
                    Err(AgentAccessError::NeedsSecondConfirmation { .. })
                ),
                "{refused:?}"
            );
        }
        fx.reload();
        let expected = AgentAccess {
            interactive_shells: true,
            approve_in_app: true,
            ..RUN
        };
        assert_eq!(fx.access(&personal(id)), expected, "{id}, {confirmation:?}");
    }
}

/// A capability turned off by another hand since the core read the file is turned on again: on a
/// guarded server that is asked, though the core last read it on.
#[test]
fn a_capability_turned_off_since_is_asked_again_on_a_guarded_server() {
    let fx = Fixture::new();
    let target = AgentTarget::Server(personal("prod-db"));
    let run = |confirmation| fx.turn(&target, AgentSwitch::RunCommands, true, confirmation);
    run(GuardedConfirmation::GivenTwice).unwrap();
    fx.reload();
    write(fx.personal.path(), AGENTS_FILE, "schema_version = 1\n");
    assert!(matches!(
        run(GuardedConfirmation::NotGiven),
        Err(AgentAccessError::NeedsSecondConfirmation { .. })
    ));
    assert_eq!(fx.file(), "schema_version = 1\n");
}

/// The boxes of `target`: a server's own two are never its containers' nor a cluster's.
fn boxes(target: &AgentTarget) -> Vec<AgentSwitch> {
    let mut all = vec![
        AgentSwitch::RunCommands,
        AgentSwitch::ReadFiles,
        AgentSwitch::WriteFiles,
    ];
    match target {
        AgentTarget::Server(_) => {
            all.extend([AgentSwitch::InteractiveShells, AgentSwitch::ApproveInApp]);
        }
        AgentTarget::Containers(_) | AgentTarget::Cluster(_) => {}
    }
    all
}

/// Every row `target` can have.
fn rows(target: &AgentTarget) -> Vec<AgentAccess> {
    boxes(target)
        .into_iter()
        .fold(vec![NOTHING], |rows, switch| {
            rows.into_iter()
                .flat_map(|row| [false, true].map(|on| AgentChange { switch, on }.applied(row)))
                .collect()
        })
}

/// MCP-8, ADR-034: a confirmation is for the change the person was asked about. From every row a
/// guarded server, its containers or a guarded cluster can have, confirming one change makes that
/// one, turns nothing else on or off there or elsewhere, and leaves the next one to be asked.
#[test]
fn a_confirmation_makes_the_change_asked_about_and_no_other() {
    let (fx, places) = with_clusters();
    let guarded: Vec<&AgentTarget> = places
        .iter()
        .filter(|(_, guarded)| *guarded)
        .map(|(target, _)| target)
        .collect();
    for target in &guarded {
        for row in rows(target) {
            for switch in boxes(target) {
                for on in [true, false] {
                    fx.set_target_access(target, row, GuardedConfirmation::GivenTwice)
                        .unwrap();
                    fx.reload();
                    let others: Vec<AgentAccess> = places
                        .iter()
                        .map(|(place, _)| fx.access_at(place))
                        .collect();
                    fx.turn(target, switch, on, GuardedConfirmation::GivenTwice)
                        .unwrap();
                    fx.reload();
                    let expected = AgentChange { switch, on }.applied(row);
                    for ((place, _), before) in places.iter().zip(others) {
                        let expected = if place == *target { expected } else { before };
                        assert_eq!(fx.access_at(place), expected, "{target:?} {switch:?} {on}");
                    }
                    for next in boxes(target) {
                        let change = AgentChange {
                            switch: next,
                            on: next != AgentSwitch::ApproveInApp,
                        };
                        if change.loosens(expected) {
                            let refused =
                                fx.turn(target, next, change.on, GuardedConfirmation::NotGiven);
                            assert!(
                                matches!(
                                    refused,
                                    Err(AgentAccessError::NeedsSecondConfirmation { .. })
                                ),
                                "{target:?} {next:?} after {switch:?}: {refused:?}"
                            );
                        }
                    }
                }
            }
        }
    }
}

/// The same with every box changed between the question and its answer: each stays as it was left,
/// whatever the page showed when it asked, and the answer adds only its own.
#[test]
fn what_changes_between_the_question_and_its_answer_does_not_ride_on_it() {
    let (fx, places) = with_clusters();
    for (target, guarded) in &places {
        if !guarded {
            continue;
        }
        for asked in rows(target) {
            let meanwhile = boxes(target).into_iter().fold(asked, |row, switch| {
                let on = AgentChange { switch, on: true }.applied(row);
                if on == row {
                    AgentChange { switch, on: false }.applied(row)
                } else {
                    on
                }
            });
            fx.set_target_access(target, asked, GuardedConfirmation::GivenTwice)
                .unwrap();
            fx.reload();
            // The question: the core refuses the change until it is confirmed.
            let run = |confirmation| fx.turn(target, AgentSwitch::RunCommands, true, confirmation);
            assert_eq!(
                matches!(
                    run(GuardedConfirmation::NotGiven),
                    Err(AgentAccessError::NeedsSecondConfirmation { .. })
                ),
                !asked.run_commands
            );
            // Another window's changes, and then the answer.
            fx.set_target_access(target, meanwhile, GuardedConfirmation::GivenTwice)
                .unwrap();
            run(GuardedConfirmation::GivenTwice).unwrap();
            fx.reload();
            let expected = AgentAccess {
                run_commands: true,
                ..meanwhile
            };
            assert_eq!(fx.access_at(target), expected, "{target:?} {asked:?}");
        }
    }
}
