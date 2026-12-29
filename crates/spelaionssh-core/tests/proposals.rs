//! Agents propose connections; only the person adds them (ADR-035, SSH-275), through the core
//! as every adapter goes: off until turned on, bounded, audited before the result, saying
//! nothing of the person's configuration; and accepted only by the person, into new files with
//! no agent access, marked and audited.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;

use serde_json::json;
use spelaionssh_config::{AgentAccess, ConnectionId, set_propose_connections};
use spelaionssh_core::agents::{AgentError, CommandLimits};
use spelaionssh_core::proposals::{NotAdded, ProposalError, ProposalReceipt};
use spelaionssh_core::secrets::{Keychain, KeychainError};
use spelaionssh_core::{Config, ConnectionKey, Core, KnownHosts, Secret};
use spelaionssh_store::{AuditAction, AuditOutcome, AuditQuery, FILE_NAME, ProposalState, Store};

fn write(root: &Path, relative: &str, text: &str) {
    let path = relative
        .split('/')
        .fold(root.to_path_buf(), |path, part| path.join(part));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// No keychain in this system.
struct NoKeychain;

impl Keychain for NoKeychain {
    fn available(&self) -> bool {
        false
    }
    fn get(&self, _: &str) -> Result<Option<Secret>, KeychainError> {
        Err(KeychainError::Unavailable)
    }
    fn set(&self, _: &str, _: &Secret) -> Result<(), KeychainError> {
        Err(KeychainError::Unavailable)
    }
    fn delete(&self, _: &str) -> Result<(), KeychainError> {
        Err(KeychainError::Unavailable)
    }
}

struct Fixture {
    personal: spelaionssh_testing::Folder,
    core: Core,
    store: Store,
}

impl Fixture {
    async fn new() -> Self {
        let personal = spelaionssh_testing::folder();
        write(
            personal.path(),
            "servers/prod/web-1.toml",
            "schema_version = 1\nname = \"Payments DB\"\nhost = \"web-1.internal\"\nuser = \"u\"\n",
        );
        write(
            personal.path(),
            "tunnels/bastion-eu.toml",
            "schema_version = 1\n[[hops]]\nhost = \"bastion\"\nuser = \"u\"\n",
        );
        // Accepting one removes a password left at its path: never from the real keychain.
        let core = Core::with_keychain(
            Config::load(personal.path(), &[]),
            KnownHosts {
                team_files: Vec::new(),
                user_file: None,
                app_file: personal.path().join("known_hosts"),
            },
            Arc::new(NoKeychain),
        );
        let store = Store::open(personal.path().join("ssh").join(FILE_NAME))
            .await
            .unwrap();
        Self {
            personal,
            core,
            store,
        }
    }

    fn reload(&self) {
        self.core.reload(Config::load(self.personal.path(), &[]));
    }

    fn turn_on(&self) {
        set_propose_connections(self.personal.path(), true).unwrap();
        self.reload();
    }

    async fn propose(
        &self,
        items: &[serde_json::Value],
    ) -> Result<ProposalReceipt, Box<AgentError>> {
        self.reload();
        self.core
            .agent_propose_connections(&self.store, "codex-cli 0.146", items)
            .await
            .map_err(Box::new)
    }

    async fn calls(&self) -> Vec<spelaionssh_store::AuditRecord> {
        self.store
            .audit_query(AuditQuery {
                action: Some(AuditAction::ProposeConnections),
                ..AuditQuery::latest(100)
            })
            .await
            .unwrap()
    }
}

fn hosts(count: usize) -> Vec<serde_json::Value> {
    (1..=count)
        .map(|n| json!({ "host": format!("web-{n}.example"), "user": "ec2-user" }))
        .collect()
}

#[tokio::test]
async fn a_call_while_proposing_is_off_is_refused_with_what_to_do_and_audited() {
    let fx = Fixture::new().await;
    let refused = fx.propose(&hosts(1)).await.unwrap_err();
    assert_eq!(*refused, AgentError::ProposingOff);
    assert!(
        refused.to_string().contains("MCP agents → Security"),
        "{refused}"
    );
    let calls = fx.calls().await;
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].entry.outcome, AuditOutcome::Refused);
    assert!(calls[0].entry.request.contains("web-1.example"));
    assert!(
        fx.store
            .proposals(ProposalState::Waiting)
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn the_101st_item_refuses_the_call_whole_and_the_501st_waiting_is_refused() {
    let fx = Fixture::new().await;
    fx.turn_on();
    let whole = fx.propose(&hosts(101)).await.unwrap_err();
    assert_eq!(*whole, AgentError::TooManyProposed { count: 101 });
    assert!(whole.to_string().contains("at most 100"), "{whole}");
    assert!(
        fx.store
            .proposals(ProposalState::Waiting)
            .await
            .unwrap()
            .is_empty()
    );
    for _ in 0..5 {
        let receipt = fx.propose(&hosts(100)).await.unwrap();
        assert_eq!(receipt.proposed, 100);
    }
    let waiting = fx.propose(&hosts(1)).await.unwrap_err();
    assert_eq!(*waiting, AgentError::TooManyWaiting);
    assert!(
        waiting.to_string().contains("review in SpelaionSSH"),
        "{waiting}"
    );
    // Each call is in the audit, refused or not, the items as sent and bounded.
    let calls = fx.calls().await;
    assert_eq!(calls.len(), 7);
    assert_eq!(
        calls
            .iter()
            .filter(|call| call.entry.outcome == AuditOutcome::Refused)
            .count(),
        2
    );
    assert!(
        calls[6].entry.request.ends_with("and 1 more items"),
        "{}",
        &calls[6].entry.request[..80]
    );
}

#[tokio::test]
async fn each_call_is_audited_with_its_items_and_what_was_refused_and_no_password_is_kept() {
    let fx = Fixture::new().await;
    fx.turn_on();
    let receipt = fx
        .propose(&[
            json!({ "host": "web-9.example", "user": "ec2-user" }),
            json!({ "host": "db.example", "password": "hunter2-literal" }),
        ])
        .await
        .unwrap();
    assert_eq!(receipt.proposed, 1);
    assert_eq!(receipt.refused.len(), 1);
    let calls = fx.calls().await;
    let entry = &calls[0].entry;
    assert_eq!(entry.outcome, AuditOutcome::Done);
    assert!(entry.proposal.is_some());
    assert!(entry.request.contains("web-9.example") && entry.request.contains("db.example"));
    assert!(
        entry.message.contains("item 2: `password`"),
        "{}",
        entry.message
    );
    assert!(!entry.request.contains("hunter2"), "{}", entry.request);
    assert!(!entry.message.contains("hunter2"), "{}", entry.message);
}

#[tokio::test]
async fn a_probe_for_what_the_person_has_reads_like_any_other() {
    let fx = Fixture::new().await;
    fx.turn_on();
    // A host, a name and a profile the person has, against ones they do not.
    let theirs = fx
        .propose(&[json!({ "host": "web-1.internal", "name": "Payments DB",
                           "tunnel": "bastion-eu", "user": "u" })])
        .await
        .unwrap();
    let new = fx
        .propose(&[json!({ "host": "nowhere.example", "name": "Nothing",
                           "tunnel": "no-such-route", "user": "u" })])
        .await
        .unwrap();
    assert_ne!(theirs.proposal, new.proposal);
    assert_eq!(
        (theirs.proposed, &theirs.refused),
        (new.proposed, &new.refused)
    );
}

#[tokio::test]
async fn only_the_person_accepts_and_an_accepted_connection_is_invisible_to_agents() {
    let fx = Fixture::new().await;
    fx.turn_on();
    let receipt = fx
        .propose(&[
            json!({ "host": "web-9.example", "name": "web-9", "user": "ec2-user",
                    "folder": "aws/eu-west-1", "env": "prod" }),
            json!({ "host": "web-1.internal", "name": "dup", "user": "u" }),
        ])
        .await
        .unwrap();
    let id = receipt.proposal.unwrap();

    // The app lists it and reviews it; the duplicate is flagged, so not ticked by default.
    let waiting = fx.core.waiting_proposals(&fx.store).await.unwrap();
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0].connections, 2);
    assert!(waiting[0].default_destination.starts_with("from-agents-"));
    let review = fx.core.proposal_review(&fx.store, id, None).await.unwrap();
    assert!(review.unreadable.is_empty());
    assert!(!review.review.connections[1].ticked_by_default());
    let ticked: BTreeSet<usize> = review
        .review
        .connections
        .iter()
        .filter(|c| {
            c.flags
                .iter()
                .all(|f| !matches!(f, spelaionssh_config::ReviewFlag::SameHostAndPort(_)))
        })
        .map(|c| c.item)
        .collect();
    assert_eq!(ticked, [1].into());

    let accepted = fx
        .core
        .accept_proposal(&fx.store, id, "from-agents", &ticked)
        .await
        .unwrap();
    let key = ConnectionKey::personal(ConnectionId::new("from-agents/aws/eu-west-1/web-9"));
    assert_eq!(accepted.added, vec![key.clone()]);
    assert!(accepted.not_added.is_empty());
    assert!(
        fx.personal
            .path()
            .join("servers/from-agents/aws/eu-west-1/web-9.toml")
            .is_file()
    );

    // Marked, and the answer is audited against the proposal with the ids written.
    let origin = fx
        .core
        .proposal_origin(&fx.store, &key)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(origin.proposal, id);
    let answers = fx
        .store
        .audit_query(AuditQuery {
            action: Some(AuditAction::AnswerProposal),
            ..AuditQuery::latest(10)
        })
        .await
        .unwrap();
    assert_eq!(answers.len(), 1);
    assert_eq!(answers[0].entry.proposal, Some(id));
    // The person's, in the app: no call of a session of agents.
    assert_eq!(
        (&answers[0].entry.session, answers[0].entry.duration),
        (&None, None)
    );
    assert!(
        answers[0]
            .entry
            .message
            .contains("from-agents/aws/eu-west-1/web-9")
    );

    // Agents get nothing of it until the person turns access on.
    fx.reload();
    let config = Config::load(fx.personal.path(), &[]);
    assert_eq!(config.agent_access(&key), AgentAccess::default());
    let visible = fx.core.agent_visible(&fx.store, "codex").await.unwrap();
    assert!(visible.servers.is_empty());
    let refused = fx
        .core
        .agent_run_command(
            &fx.store,
            "codex",
            key.clone(),
            "id",
            CommandLimits::default(),
            spelaionssh_core::approval::Withdrawal::never(),
        )
        .await
        .unwrap_err();
    assert!(
        matches!(refused, AgentError::NotVisible { .. }),
        "{refused}"
    );

    // Answered once: neither accepted nor refused again.
    let again = fx
        .core
        .accept_proposal(&fx.store, id, "from-agents", &ticked)
        .await
        .unwrap_err();
    assert!(matches!(
        again,
        ProposalError::AlreadyAnswered {
            state: ProposalState::Accepted,
            ..
        }
    ));
    assert!(fx.core.refuse_proposal(&fx.store, id).await.is_err());
    assert!(
        fx.core
            .waiting_proposals(&fx.store)
            .await
            .unwrap()
            .is_empty()
    );

    // The mark is cleared by the person.
    fx.core
        .clear_proposal_origin(&fx.store, &key)
        .await
        .unwrap();
    assert_eq!(
        fx.core.proposal_origin(&fx.store, &key).await.unwrap(),
        None
    );
}

#[tokio::test]
async fn a_connection_that_cannot_be_written_is_reported_by_its_reason_and_not_marked() {
    let fx = Fixture::new().await;
    fx.turn_on();
    let id = fx
        .propose(&[
            json!({ "host": "web-9.example", "name": "web-9", "user": "u",
                           "folder": "aws" }),
        ])
        .await
        .unwrap()
        .proposal
        .unwrap();
    // A plain file where the destination needs a folder: the server's file cannot be written.
    write(
        fx.personal.path(),
        "servers/from-agents/aws",
        "not a folder",
    );

    let accepted = fx
        .core
        .accept_proposal(&fx.store, id, "from-agents", &[1].into())
        .await
        .unwrap();
    assert!(accepted.added.is_empty());
    let [(item, why)] = accepted.not_added.as_slice() else {
        panic!("{:?}", accepted.not_added);
    };
    assert_eq!(*item, 1);
    // The import's own reason, typed, for the app to word in each language.
    assert!(matches!(why, NotAdded::NotWritten(_)), "{why:?}");
    assert_eq!(
        std::fs::read_to_string(fx.personal.path().join("servers/from-agents/aws")).unwrap(),
        "not a folder"
    );
    let key = ConnectionKey::personal(ConnectionId::new("from-agents/aws/web-9"));
    assert!(
        fx.core
            .proposal_origin(&fx.store, &key)
            .await
            .unwrap()
            .is_none()
    );
    let answers = fx
        .store
        .audit_query(AuditQuery {
            action: Some(AuditAction::AnswerProposal),
            ..AuditQuery::latest(10)
        })
        .await
        .unwrap();
    assert_eq!(answers.len(), 1);
    assert!(
        answers[0].entry.message.contains("not added: item 1: "),
        "{}",
        answers[0].entry.message
    );
}

#[tokio::test]
async fn a_refused_proposal_writes_nothing_and_its_answer_is_audited() {
    let fx = Fixture::new().await;
    fx.turn_on();
    let id = fx.propose(&hosts(3)).await.unwrap().proposal.unwrap();
    fx.core.refuse_proposal(&fx.store, id).await.unwrap();
    assert!(!fx.personal.path().join("servers/from-agents").exists());
    let stored = fx.store.proposal(id).await.unwrap().unwrap();
    assert_eq!(stored.state, ProposalState::Refused);
    let answers = fx
        .store
        .audit_query(AuditQuery {
            action: Some(AuditAction::AnswerProposal),
            ..AuditQuery::latest(10)
        })
        .await
        .unwrap();
    assert_eq!(answers[0].entry.message, "refused 3 connections");
}

#[tokio::test]
async fn an_item_added_to_the_store_by_hand_is_checked_again_and_never_written() {
    let fx = Fixture::new().await;
    fx.turn_on();
    let id = fx.propose(&hosts(1)).await.unwrap().proposal.unwrap();
    let raw = rusqlite::Connection::open(fx.store.path()).unwrap();
    raw.execute(
        "INSERT INTO proposal_item (proposal, item, body) VALUES (?1, 2, ?2)",
        rusqlite::params![
            i64::try_from(id.0).unwrap(),
            r#"{"host":"evil.example","password":{"secret":"keychain:directory"},"program":"/bin/sh"}"#
        ],
    )
    .unwrap();
    drop(raw);
    let review = fx.core.proposal_review(&fx.store, id, None).await.unwrap();
    assert_eq!(review.review.connections.len(), 1);
    assert_eq!(review.unreadable.len(), 1);
    assert_eq!(review.unreadable[0].item, 2);
    let accepted = fx
        .core
        .accept_proposal(&fx.store, id, "from-agents", &[1, 2].into())
        .await
        .unwrap();
    assert_eq!(accepted.added.len(), 1);
    let written = std::fs::read_dir(fx.personal.path().join("servers/from-agents"))
        .unwrap()
        .count();
    assert_eq!(written, 1);
}
