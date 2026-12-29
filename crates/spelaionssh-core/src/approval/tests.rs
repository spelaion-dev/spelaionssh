//! The endpoint's rules, each tried against: what `spelaionssh mcp` takes as an approval, and
//! what the app lets through as a question. No SSH server is needed: these are the two sides of
//! the endpoint, and an endpoint of the test's own making where one must misbehave.

use std::path::Path;
use std::time::Duration;

use spelaionssh_config::{APPROVAL_WAIT_SECONDS, ClusterKey, ConnectionId, ConnectionKey};
use tokio::io::{BufReader, split};
use tokio::sync::oneshot;

use super::app::{ApprovalEnded, ApprovalEndpoint, ApprovalNotice, ApprovalNotices, NotWaiting};
use super::ask::{Withdrawal, ask};
use super::endpoint::{EndpointAddress, EndpointError, Listener, connect, key_file};
use super::wire::{self, Key, Side, ToApp, ToMcp, WireRequest};
use super::{
    ApprovalAnswer, ApprovalCall, ApprovalLimits, ApprovalTarget, MOST_WAITING, NotApproved,
};

fn limits() -> ApprovalLimits {
    ApprovalLimits {
        answer_within: Duration::from_secs(10),
        connect_within: Duration::from_secs(5),
    }
}

fn request(server: &str) -> WireRequest {
    WireRequest {
        id: wire::new_id().unwrap(),
        target: ApprovalTarget::Server {
            connection: ConnectionKey::personal(ConnectionId::new(server)),
            name: format!("{server} (its name)"),
        },
        client: "a test client 1".to_owned(),
        call: ApprovalCall::RunCommand {
            command: "touch /tmp/approved".to_owned(),
        },
        wait_ms: 10_000,
    }
}

/// The same call in a container of `server`, or in a pod of the cluster entry `cluster`.
fn in_container(server: &str) -> WireRequest {
    WireRequest {
        target: ApprovalTarget::Container {
            connection: ConnectionKey::personal(ConnectionId::new(server)),
            name: server.to_owned(),
            engine: None,
            container: "app".to_owned(),
        },
        ..request(server)
    }
}

fn in_pod(cluster: &str) -> WireRequest {
    WireRequest {
        target: ApprovalTarget::Pod {
            cluster: ClusterKey::personal(cluster),
            name: cluster.to_owned(),
            pod: "app-1".to_owned(),
            container: None,
        },
        ..request(cluster)
    }
}

async fn next_notice(notices: &mut ApprovalNotices) -> ApprovalNotice {
    tokio::time::timeout(Duration::from_secs(10), notices.recv())
        .await
        .expect("a notice within 10 s")
        .expect("the endpoint is open")
}

async fn no_notice(notices: &mut ApprovalNotices) {
    if let Ok(notice) = tokio::time::timeout(Duration::from_millis(300), notices.recv()).await {
        panic!("the app was told {notice:?}");
    }
}

async fn asked(notices: &mut ApprovalNotices) -> super::ApprovalRequest {
    match next_notice(notices).await {
        ApprovalNotice::Asked(request) => *request,
        other @ ApprovalNotice::Ended { .. } => panic!("expected a question, got {other:?}"),
    }
}

/// Withdrawn when the returned sender sends.
fn withdrawable() -> (oneshot::Sender<()>, Withdrawal) {
    let (withdraw, withdrawn) = oneshot::channel::<()>();
    (
        withdraw,
        Withdrawal::when(async move {
            let _ = withdrawn.await;
        }),
    )
}

#[tokio::test]
async fn with_no_app_nothing_is_approved() {
    let personal = spelaionssh_testing::folder();
    // No key: no app has run here.
    assert_eq!(
        ask(
            personal.path(),
            request("web"),
            limits(),
            &mut Withdrawal::never()
        )
        .await,
        Err(NotApproved::NoApp)
    );
    // A key an app left behind when it crashed, and nothing listening.
    Key::random()
        .unwrap()
        .write(&key_file(personal.path()))
        .unwrap();
    assert_eq!(
        ask(
            personal.path(),
            request("web"),
            limits(),
            &mut Withdrawal::never()
        )
        .await,
        Err(NotApproved::NoApp)
    );
}

/// An app too busy to answer is not one that is not there: it holds the endpoint. Nothing of the
/// call is sent to it before it proves the key.
#[tokio::test]
async fn an_app_that_does_not_answer_in_time_is_slow_and_gets_nothing_of_the_call() {
    let personal = spelaionssh_testing::folder();
    Key::random()
        .unwrap()
        .write(&key_file(personal.path()))
        .unwrap();
    let mut listener = Listener::bind(&EndpointAddress::of(personal.path())).unwrap();
    let short = ApprovalLimits {
        connect_within: Duration::from_millis(300),
        ..limits()
    };
    // It lets the call in, and never answers.
    let silent = async {
        let mut stream = listener.accept().await.unwrap();
        let mut heard = Vec::new();
        // Until the call gives up.
        let _ = tokio::io::AsyncReadExt::read_to_end(&mut stream, &mut heard).await;
        String::from_utf8_lossy(&heard).into_owned()
    };
    let mut never = Withdrawal::never();
    let (asked, heard) = tokio::join!(
        ask(personal.path(), request("web"), short, &mut never),
        silent
    );
    assert_eq!(asked, Err(NotApproved::AppTooSlow));
    assert!(!heard.is_empty(), "the call reached the endpoint");
    for part in ["web", "touch", "approved", "a test client"] {
        assert!(!heard.contains(part), "{part} was sent: {heard}");
    }
    // It does not even let the call in.
    assert_eq!(
        ask(personal.path(), request("web"), short, &mut never).await,
        Err(NotApproved::AppTooSlow)
    );
}

/// Windows lets a client into a pipe only while it has a free instance: an app too busy to make
/// the next one still holds the endpoint.
#[cfg(windows)]
#[tokio::test]
async fn an_app_with_no_room_for_one_more_call_is_slow_too() {
    let personal = spelaionssh_testing::folder();
    Key::random()
        .unwrap()
        .write(&key_file(personal.path()))
        .unwrap();
    let address = EndpointAddress::of(personal.path());
    let _listener = Listener::bind(&address).unwrap();
    let _other = connect(&address).await.unwrap();
    assert_eq!(
        ask(
            personal.path(),
            request("web"),
            limits(),
            &mut Withdrawal::never()
        )
        .await,
        Err(NotApproved::AppTooSlow)
    );
}

#[tokio::test]
async fn the_persons_answer_goes_to_the_request_it_was_for() {
    let personal = spelaionssh_testing::folder();
    let (endpoint, mut notices) = ApprovalEndpoint::open(personal.path()).unwrap();
    for (answer, expected) in [
        (ApprovalAnswer::Approve, Ok(())),
        (ApprovalAnswer::Refuse, Err(NotApproved::Refused)),
    ] {
        let sent = request("web");
        let folder = personal.path().to_path_buf();
        let call = tokio::spawn({
            let sent = sent.clone();
            async move { ask(&folder, sent, limits(), &mut Withdrawal::never()).await }
        });
        let question = asked(&mut notices).await;
        assert_eq!(question.id.as_str(), sent.id);
        assert_eq!(question.call, sent.call);
        assert_eq!(question.target, sent.target);
        assert_eq!(question.target.name(), "web (its name)");
        let left = question.time_left();
        assert!(
            left <= Duration::from_secs(10) && left > Duration::from_secs(5),
            "{left:?}"
        );
        assert_eq!(question.client, "a test client 1");
        assert_eq!(endpoint.waiting(), vec![question.clone()]);
        endpoint.answer(&question.id, answer).unwrap();
        assert_eq!(call.await.unwrap(), expected);
        assert_eq!(
            next_notice(&mut notices).await,
            ApprovalNotice::Ended {
                id: question.id.clone(),
                why: ApprovalEnded::Answered(answer)
            }
        );
        // Answered once: a second answer finds nothing to answer.
        assert_eq!(endpoint.answer(&question.id, answer), Err(NotWaiting));
        assert!(endpoint.waiting().is_empty());
    }
}

#[tokio::test]
async fn no_answer_in_time_is_refused_and_a_late_approval_runs_nothing() {
    let personal = spelaionssh_testing::folder();
    let (endpoint, mut notices) = ApprovalEndpoint::open(personal.path()).unwrap();
    let short = ApprovalLimits {
        answer_within: Duration::from_millis(400),
        ..limits()
    };
    let folder = personal.path().to_path_buf();
    let call =
        tokio::spawn(
            async move { ask(&folder, request("web"), short, &mut Withdrawal::never()).await },
        );
    let question = asked(&mut notices).await;
    assert_eq!(call.await.unwrap(), Err(NotApproved::TimedOut));
    assert_eq!(
        next_notice(&mut notices).await,
        ApprovalNotice::Ended {
            id: question.id.clone(),
            why: ApprovalEnded::Withdrawn
        }
    );
    assert_eq!(
        endpoint.answer(&question.id, ApprovalAnswer::Approve),
        Err(NotWaiting)
    );
}

#[tokio::test]
async fn a_withdrawn_call_closes_its_question_and_an_approval_afterwards_runs_nothing() {
    let personal = spelaionssh_testing::folder();
    let (endpoint, mut notices) = ApprovalEndpoint::open(personal.path()).unwrap();
    let (withdraw, mut withdrawal) = withdrawable();
    let folder = personal.path().to_path_buf();
    let call =
        tokio::spawn(async move { ask(&folder, request("web"), limits(), &mut withdrawal).await });
    let question = asked(&mut notices).await;
    withdraw.send(()).unwrap();
    assert_eq!(call.await.unwrap(), Err(NotApproved::Withdrawn));
    assert_eq!(
        next_notice(&mut notices).await,
        ApprovalNotice::Ended {
            id: question.id.clone(),
            why: ApprovalEnded::Withdrawn
        }
    );
    assert_eq!(
        endpoint.answer(&question.id, ApprovalAnswer::Approve),
        Err(NotWaiting)
    );
    // Withdrawn before it was asked: nothing is asked at all.
    let (withdraw, mut withdrawal) = withdrawable();
    withdraw.send(()).unwrap();
    assert_eq!(
        ask(personal.path(), request("web"), limits(), &mut withdrawal).await,
        Err(NotApproved::Withdrawn)
    );
    no_notice(&mut notices).await;
}

#[tokio::test]
async fn an_approval_that_comes_with_the_withdrawal_runs_nothing() {
    // The app's approval and the client's cancel arrive together: the request must still be
    // open when the approval is read, and a withdrawn one is not.
    let personal = spelaionssh_testing::folder();
    let (endpoint, mut notices) = ApprovalEndpoint::open(personal.path()).unwrap();
    let (withdraw, mut withdrawal) = withdrawable();
    let folder = personal.path().to_path_buf();
    let question = {
        let call =
            tokio::spawn(
                async move { ask(&folder, request("web"), limits(), &mut withdrawal).await },
            );
        let question = asked(&mut notices).await;
        withdraw.send(()).unwrap();
        let _ = endpoint.answer(&question.id, ApprovalAnswer::Approve);
        assert_eq!(call.await.unwrap(), Err(NotApproved::Withdrawn));
        question
    };
    assert!(endpoint.waiting().iter().all(|open| open.id != question.id));
}

#[tokio::test]
async fn an_app_that_closes_mid_request_approves_nothing_and_takes_its_key() {
    let personal = spelaionssh_testing::folder();
    let (endpoint, mut notices) = ApprovalEndpoint::open(personal.path()).unwrap();
    assert!(key_file(personal.path()).exists());
    let folder = personal.path().to_path_buf();
    let call = tokio::spawn(async move {
        ask(&folder, request("web"), limits(), &mut Withdrawal::never()).await
    });
    asked(&mut notices).await;
    drop(endpoint);
    assert_eq!(call.await.unwrap(), Err(NotApproved::AppClosed));
    assert!(
        !key_file(personal.path()).exists(),
        "the app's key goes with it"
    );
    assert_eq!(
        ask(
            personal.path(),
            request("web"),
            limits(),
            &mut Withdrawal::never()
        )
        .await,
        Err(NotApproved::NoApp)
    );
}

#[tokio::test]
async fn a_second_request_on_a_server_while_one_is_open_is_refused_at_once() {
    // Two `spelaionssh mcp` asking about the same server: the app asks one at a time.
    let personal = spelaionssh_testing::folder();
    let (endpoint, mut notices) = ApprovalEndpoint::open(personal.path()).unwrap();
    let folder = personal.path().to_path_buf();
    let first = tokio::spawn({
        let folder = folder.clone();
        async move { ask(&folder, request("web"), limits(), &mut Withdrawal::never()).await }
    });
    let question = asked(&mut notices).await;
    assert_eq!(
        ask(&folder, request("web"), limits(), &mut Withdrawal::never()).await,
        Err(NotApproved::Waiting)
    );
    no_notice(&mut notices).await;
    // Another server is asked beside it.
    let other = tokio::spawn({
        let folder = folder.clone();
        async move { ask(&folder, request("db"), limits(), &mut Withdrawal::never()).await }
    });
    let other_question = asked(&mut notices).await;
    assert_eq!(other_question.target.name(), "db (its name)");
    endpoint
        .answer(&other_question.id, ApprovalAnswer::Refuse)
        .unwrap();
    assert_eq!(other.await.unwrap(), Err(NotApproved::Refused));
    endpoint
        .answer(&question.id, ApprovalAnswer::Approve)
        .unwrap();
    assert_eq!(first.await.unwrap(), Ok(()));
}

#[tokio::test]
async fn a_servers_containers_wait_with_it_and_a_cluster_entrys_pods_with_each_other() {
    let personal = spelaionssh_testing::folder();
    let (endpoint, mut notices) = ApprovalEndpoint::open(personal.path()).unwrap();
    let folder = personal.path().to_path_buf();
    for (waiting, beside, busy) in [
        (request("web"), in_container("web"), true),
        (in_container("web"), request("web"), true),
        (in_container("web"), in_container("web"), true),
        (in_pod("shop"), in_pod("shop"), true),
        // A cluster entry named as a server is another place, and so is another entry.
        (request("web"), in_pod("web"), false),
        (in_pod("shop"), in_pod("lab"), false),
    ] {
        let what = format!("{:?} beside {:?}", beside.target, waiting.target);
        let first = tokio::spawn({
            let folder = folder.clone();
            async move { ask(&folder, waiting, limits(), &mut Withdrawal::never()).await }
        });
        let question = asked(&mut notices).await;
        if busy {
            assert_eq!(
                ask(&folder, beside, limits(), &mut Withdrawal::never()).await,
                Err(NotApproved::Waiting),
                "{what}"
            );
            no_notice(&mut notices).await;
        } else {
            let second = tokio::spawn({
                let folder = folder.clone();
                async move { ask(&folder, beside, limits(), &mut Withdrawal::never()).await }
            });
            let other = asked(&mut notices).await;
            endpoint.answer(&other.id, ApprovalAnswer::Refuse).unwrap();
            assert_eq!(second.await.unwrap(), Err(NotApproved::Refused), "{what}");
        }
        endpoint
            .answer(&question.id, ApprovalAnswer::Approve)
            .unwrap();
        assert_eq!(first.await.unwrap(), Ok(()), "{what}");
        while let Ok(Some(ApprovalNotice::Ended { .. })) =
            tokio::time::timeout(Duration::from_millis(50), notices.recv()).await
        {}
    }
}

#[tokio::test]
async fn a_sixth_call_is_refused_whichever_mcp_asks_until_one_is_answered() {
    let personal = spelaionssh_testing::folder();
    let (endpoint, mut notices) = ApprovalEndpoint::open(personal.path()).unwrap();
    let folder = personal.path().to_path_buf();
    let ask_about = |sent: WireRequest| {
        let folder = folder.clone();
        tokio::spawn(async move { ask(&folder, sent, limits(), &mut Withdrawal::never()).await })
    };
    let mut open = Vec::new();
    for number in 0..MOST_WAITING {
        let call = ask_about(match number {
            0 => in_pod("shop"),
            1 => in_container("host"),
            number => request(&format!("web-{number}")),
        });
        open.push((asked(&mut notices).await, call));
    }
    assert_eq!(endpoint.waiting().len(), 5);
    assert_eq!(
        ask_about(request("sixth")).await.unwrap(),
        Err(NotApproved::TooManyWaiting)
    );
    no_notice(&mut notices).await;
    assert_eq!(endpoint.waiting().len(), 5);
    // Its own reason, not the one of a server already waiting.
    let said = NotApproved::TooManyWaiting.said(limits());
    assert!(said.starts_with("5 other calls are waiting"), "{said}");

    let (question, call) = open.remove(0);
    endpoint
        .answer(&question.id, ApprovalAnswer::Refuse)
        .unwrap();
    assert_eq!(call.await.unwrap(), Err(NotApproved::Refused));
    while let Ok(Some(ApprovalNotice::Ended { .. })) =
        tokio::time::timeout(Duration::from_millis(50), notices.recv()).await
    {}
    let sixth = ask_about(request("sixth"));
    let question = asked(&mut notices).await;
    endpoint
        .answer(&question.id, ApprovalAnswer::Approve)
        .unwrap();
    assert_eq!(sixth.await.unwrap(), Ok(()));
}

#[test]
fn the_app_keeps_the_longest_wait_open() {
    let longest = Duration::from_secs((*APPROVAL_WAIT_SECONDS.end()).into());
    assert_eq!(longest, Duration::from_secs(600));
    assert!(super::app::LONGEST_OPEN >= longest + Duration::from_secs(30));
}

#[tokio::test]
async fn a_second_app_of_the_same_folder_is_refused_and_leaves_the_first_ones_key() {
    let personal = spelaionssh_testing::folder();
    let (_first, _notices) = ApprovalEndpoint::open(personal.path()).unwrap();
    let written = std::fs::read(key_file(personal.path())).unwrap();
    assert!(matches!(
        ApprovalEndpoint::open(personal.path()),
        Err(EndpointError::Taken { .. })
    ));
    assert_eq!(std::fs::read(key_file(personal.path())).unwrap(), written);
}

/// An endpoint of the test's own at the app's address, with `key`: it proves it, reads the
/// request, then answers as `answer` says. What it read after the proof is returned.
async fn own_endpoint(
    personal: &Path,
    key: Key,
    answer: impl FnOnce(&wire::Session, &WireRequest) -> Option<String> + Send + 'static,
) -> tokio::task::JoinHandle<Option<WireRequest>> {
    let mut listener = Listener::bind(&EndpointAddress::of(personal)).unwrap();
    tokio::spawn(async move {
        let stream = listener.accept().await.unwrap();
        let (reader, mut writer) = split(stream);
        let mut reader = BufReader::new(reader);
        let session = wire::prove_as_app(&key, &mut reader, &mut writer)
            .await
            .ok()?;
        let line = wire::read_line(&mut reader).await.ok()??;
        let ToApp::Request(request) = session.open::<ToApp>(Side::Mcp, &line).ok()? else {
            return None;
        };
        if let Some(line) = answer(&session, &request) {
            wire::write_line(&mut writer, &line).await.unwrap();
        }
        // Held open until the client goes.
        let _ = wire::read_line(&mut reader).await;
        Some(*request)
    })
}

#[tokio::test]
async fn an_endpoint_without_the_key_gets_nothing_of_the_call() {
    let personal = spelaionssh_testing::folder();
    // The person's app wrote a key; whoever holds the endpoint has another.
    Key::random()
        .unwrap()
        .write(&key_file(personal.path()))
        .unwrap();
    let mut listener = Listener::bind(&EndpointAddress::of(personal.path())).unwrap();
    let squatter = tokio::spawn(async move {
        let stream = listener.accept().await.unwrap();
        let (reader, mut writer) = split(stream);
        let mut reader = BufReader::new(reader);
        let _ = wire::prove_as_app(&Key::random().unwrap(), &mut reader, &mut writer).await;
        // Everything else the client sent: nothing.
        let mut rest = Vec::new();
        while let Ok(Some(line)) = wire::read_line(&mut reader).await {
            rest.push(line);
        }
        rest
    });
    let sent = request("web");
    assert_eq!(
        ask(
            personal.path(),
            sent.clone(),
            limits(),
            &mut Withdrawal::never()
        )
        .await,
        Err(NotApproved::Unproven)
    );
    let rest = squatter.await.unwrap();
    assert!(
        rest.iter()
            .all(|line| !line.contains("touch") && !line.contains(&sent.id)),
        "the squatter read {rest:?}"
    );
}

#[tokio::test]
async fn an_answer_for_another_request_forged_or_replayed_approves_nothing() {
    let personal = spelaionssh_testing::folder();
    let key = Key::random().unwrap();
    key.write(&key_file(personal.path())).unwrap();

    // An approval bound to another request's id.
    let endpoint = own_endpoint(personal.path(), key.clone(), |session, _| {
        session
            .seal(
                Side::App,
                &ToMcp::Answer {
                    id: wire::new_id().unwrap(),
                    approved: true,
                },
            )
            .ok()
    })
    .await;
    assert_eq!(
        ask(
            personal.path(),
            request("web"),
            limits(),
            &mut Withdrawal::never()
        )
        .await,
        Err(NotApproved::Untrusted)
    );
    endpoint.await.unwrap();

    // A refusal whose body was changed to an approval, its seal kept.
    let endpoint = own_endpoint(personal.path(), key.clone(), |session, request| {
        session
            .seal(
                Side::App,
                &ToMcp::Answer {
                    id: request.id.clone(),
                    approved: false,
                },
            )
            .ok()
            .map(|line| line.replace("false", "true"))
    })
    .await;
    assert_eq!(
        ask(
            personal.path(),
            request("web"),
            limits(),
            &mut Withdrawal::never()
        )
        .await,
        Err(NotApproved::Untrusted)
    );
    endpoint.await.unwrap();

    // An approval sealed as if `spelaionssh mcp` had written it: sent back to it.
    let endpoint = own_endpoint(personal.path(), key.clone(), |session, request| {
        session
            .seal(
                Side::Mcp,
                &ToMcp::Answer {
                    id: request.id.clone(),
                    approved: true,
                },
            )
            .ok()
    })
    .await;
    assert_eq!(
        ask(
            personal.path(),
            request("web"),
            limits(),
            &mut Withdrawal::never()
        )
        .await,
        Err(NotApproved::Untrusted)
    );
    endpoint.await.unwrap();

    // A real approval of one request, captured, and replayed for the same id on a new
    // connection: its seal belongs to the first connection only.
    let (captured, capture) = oneshot::channel::<(String, String)>();
    let endpoint = own_endpoint(personal.path(), key.clone(), move |session, request| {
        let line = session
            .seal(
                Side::App,
                &ToMcp::Answer {
                    id: request.id.clone(),
                    approved: true,
                },
            )
            .ok()?;
        let _ = captured.send((request.id.clone(), line.clone()));
        Some(line)
    })
    .await;
    let first = request("web");
    assert_eq!(
        ask(
            personal.path(),
            first.clone(),
            limits(),
            &mut Withdrawal::never()
        )
        .await,
        Ok(())
    );
    endpoint.await.unwrap();
    let (id, line) = capture.await.unwrap();
    let endpoint = own_endpoint(personal.path(), key, move |_, _| Some(line)).await;
    let again = WireRequest { id, ..first };
    assert_eq!(
        ask(personal.path(), again, limits(), &mut Withdrawal::never()).await,
        Err(NotApproved::Untrusted)
    );
    endpoint.await.unwrap();
}

#[tokio::test]
async fn a_client_that_does_not_prove_the_key_or_does_not_seal_its_request_asks_nothing() {
    let personal = spelaionssh_testing::folder();
    let (endpoint, mut notices) = ApprovalEndpoint::open(personal.path()).unwrap();
    let address = endpoint.address().clone();

    // No key: it answers the challenge with another key's HMAC, then sends a request anyway.
    let stream = connect(&address).await.unwrap();
    let (reader, mut writer) = split(stream);
    let mut reader = BufReader::new(reader);
    let proved = wire::prove_as_mcp(&Key::random().unwrap(), &mut reader, &mut writer).await;
    // The app proved itself; this client could not check that, and sends on regardless.
    assert!(proved.is_err());
    let _ = wire::write_line(
        &mut writer,
        &serde_json::to_string(&ToApp::Request(Box::new(request("web")))).unwrap(),
    )
    .await;
    no_notice(&mut notices).await;

    // The key proved, and the request sent unsealed, then sealed by a key of its own making.
    let key = Key::read(&key_file(personal.path())).unwrap();
    for sealing in [None, Some(Key::random().unwrap())] {
        let stream = connect(&address).await.unwrap();
        let (reader, mut writer) = split(stream);
        let mut reader = BufReader::new(reader);
        let session = wire::prove_as_mcp(&key, &mut reader, &mut writer)
            .await
            .unwrap();
        let line = match sealing {
            None => serde_json::to_string(&ToApp::Request(Box::new(request("web")))).unwrap(),
            Some(other) => {
                // Another key's connection: a seal the app cannot open.
                let (a, b) = tokio::io::duplex(64 * 1024);
                let (ar, mut aw) = split(a);
                let (br, mut bw) = split(b);
                let (mut ar, mut br) = (BufReader::new(ar), BufReader::new(br));
                let (theirs, _) = tokio::join!(
                    wire::prove_as_mcp(&other, &mut ar, &mut aw),
                    wire::prove_as_app(&other, &mut br, &mut bw)
                );
                drop(session);
                theirs
                    .unwrap()
                    .seal(Side::Mcp, &ToApp::Request(Box::new(request("web"))))
                    .unwrap()
            }
        };
        let _ = wire::write_line(&mut writer, &line).await;
        no_notice(&mut notices).await;
    }
    assert!(endpoint.waiting().is_empty());
}
