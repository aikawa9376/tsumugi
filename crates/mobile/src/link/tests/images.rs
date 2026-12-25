use std::sync::Arc;

use tokio::net::{TcpListener, UnixListener};
use tsumugi_net::{Enroll, Gateway, Hosts, HostsNow, Identity, Pairing, PeerFile};
use tsumugi_protocol::RemoteEndpoint;

use super::*;
use crate::{OutgoingPrompt, PromptImage};

struct TestHost(RemoteInfo);

impl Hosts for TestHost {
    fn current(&self) -> Result<HostsNow, String> {
        Ok(HostsNow {
            info: Vec::new(),
            work: self.0.work.socket.clone(),
            terminal: self.0.terminal.socket.clone(),
        })
    }
}

/// The asks a work host is shown, in order, through a paired gateway, while
/// `act` calls the phone's link on the route to it, and what `act` came to.
pub(super) async fn through_gateway_with<F, Fut>(
    expected_asks: Vec<(Ask, Answer)>,
    act: F,
) -> Outcome
where
    F: FnOnce(Remote, RemoteInfo) -> Fut,
    Fut: std::future::Future<Output = Outcome>,
{
    through_gateway_at(SPOKEN[0], expected_asks, act).await
}

/// The same, with a work host that agrees `version` with the phone.
pub(super) async fn through_gateway_at<F, Fut>(
    version: Version,
    expected_asks: Vec<(Ask, Answer)>,
    act: F,
) -> Outcome
where
    F: FnOnce(Remote, RemoteInfo) -> Fut,
    Fut: std::future::Future<Output = Outcome>,
{
    through_gateway_asks(version, expected_asks, true, false, act).await
}

pub(super) async fn through_gateway_reads_at<F, Fut, T>(
    version: Version,
    expected_asks: Vec<(Ask, Answer)>,
    act: F,
) -> T
where
    F: FnOnce(Remote, RemoteInfo) -> Fut,
    Fut: std::future::Future<Output = T>,
{
    through_gateway_asks(version, expected_asks, false, false, act).await
}

pub(super) async fn through_gateway_mutations_at<F, Fut, T>(
    version: Version,
    expected_asks: Vec<(Ask, Answer)>,
    act: F,
) -> T
where
    F: FnOnce(Remote, RemoteInfo) -> Fut,
    Fut: std::future::Future<Output = T>,
{
    through_gateway_asks(version, expected_asks, true, false, act).await
}

/// The same, but the work host goes away on the last stamped ask without
/// answering it, as a connection lost on the way does.
pub(super) async fn through_gateway_hanging_up_at<F, Fut>(
    version: Version,
    expected_asks: Vec<(Ask, Answer)>,
    act: F,
) -> Outcome
where
    F: FnOnce(Remote, RemoteInfo) -> Fut,
    Fut: std::future::Future<Output = Outcome>,
{
    through_gateway_asks(version, expected_asks, true, true, act).await
}

async fn through_gateway_asks<F, Fut, T>(
    version: Version,
    expected_asks: Vec<(Ask, Answer)>,
    mutation: bool,
    hang_up: bool,
    act: F,
) -> T
where
    F: FnOnce(Remote, RemoteInfo) -> Fut,
    Fut: std::future::Future<Output = T>,
{
    let dir = tempfile::tempdir().unwrap();
    let endpoint = |name: &str| RemoteEndpoint {
        instance: "local".into(),
        generation: name.into(),
        pid: 1,
        socket: dir.path().join(name),
        build: "test".into(),
        protocols: vec![SPOKEN[0].0],
    };
    let identity = RemoteInfo {
        instance: "local".into(),
        work: endpoint("work"),
        terminal: endpoint("term"),
    };
    let work = UnixListener::bind(&identity.work.socket).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let server = Identity::generate().unwrap();
    let client = Identity::generate().unwrap();
    let peers = Arc::new(PeerFile::open(dir.path().join("peers.json")).unwrap());
    peers.enroll(client.fingerprint(), "phone").unwrap();
    let pairing = Arc::new(Pairing::new(server.fingerprint(), peers.clone()));
    let gateway = Gateway::new(
        &server,
        peers,
        pairing,
        Arc::new(TestHost(identity.clone())),
        None,
    )
    .unwrap();
    let remote = Remote::new(
        client,
        server.fingerprint(),
        listener.local_addr().unwrap().to_string(),
    );
    let gateway = tokio::spawn(async move { gateway.listen(listener).await });
    let host_identity = identity.clone();
    let host = tokio::spawn(async move {
        let (stream, _) = work.accept().await.unwrap();
        let (read, mut write) = stream.into_split();
        let mut read = Frames::new(BufReader::new(read));
        let hello = Hello {
            speaks: SPOKEN.iter().copied().filter(|v| *v <= version).collect(),
            build: "test".into(),
            endpoint: Some(host_identity.work.clone()),
            terminal: Some(host_identity.terminal.clone()),
            mutation_epoch: None,
        };
        write.write_all(encode(&hello).as_bytes()).await.unwrap();
        let request: Request = decode(read.next().await.unwrap().unwrap()).unwrap();
        if version >= SESSION_STATES {
            assert!(matches!(request, Request::HelloSessionStates { .. }));
        } else {
            assert!(matches!(request, Request::Hello { .. }));
        }
        write
            .write_all(encode(&Event::Welcome { version }).as_bytes())
            .await
            .unwrap();

        if mutation {
            let Request::Ask { asked, ask } = decode(read.next().await.unwrap().unwrap()).unwrap()
            else {
                panic!("expected an ask")
            };
            assert!(matches!(*ask, Ask::MutationEpoch));
            let answer = Answer::MutationEpoch { epoch: 4 };
            write
                .write_all(encode(&Event::Answer { asked, answer }).as_bytes())
                .await
                .unwrap();
        }
        let mut stamps = BTreeSet::new();
        let last = expected_asks.len().saturating_sub(1);
        for (at, (expected, result)) in expected_asks.into_iter().enumerate() {
            let Request::Ask { asked, ask } = decode(read.next().await.unwrap().unwrap()).unwrap()
            else {
                panic!("expected an ask");
            };
            // What a change reads on its way is asked as any read is.
            let answer = if mutation && expected.mutates() {
                let Ask::Apply { stamp, request } = *ask else {
                    panic!("remote changes require a stamped mutation")
                };
                assert_eq!(stamp.epoch, 4);
                assert_eq!(stamp.instance, host_identity.instance);
                assert_eq!(stamp.work, host_identity.work.generation);
                assert_eq!(stamp.terminal, host_identity.terminal.generation);
                assert!(stamps.insert(stamp.id));
                assert!(request.mutates());
                assert!(serde_json::to_vec(&request).unwrap().len() <= 1024 * 1024);
                let Request::Ask { ask, .. } = *request else {
                    panic!("expected a stamped ask")
                };
                assert!(expected == *ask, "unexpected stamped ask");
                Answer::Mutation {
                    status: MutationState::Result {
                        answer: Box::new(result),
                    },
                }
            } else {
                assert!(expected == *ask, "unexpected read ask");
                assert!(!ask.mutates());
                result
            };
            if hang_up && at == last {
                return;
            }
            write
                .write_all(encode(&Event::Answer { asked, answer }).as_bytes())
                .await
                .unwrap();
        }
        let mut next = read.next().await.unwrap();
        // A session started is let go once it is confirmed.
        if let Some(line) = next {
            let Request::Ask { asked, ask } = decode(line).unwrap() else {
                panic!("expected an ask");
            };
            let Ask::Apply { stamp, request } = *ask else {
                panic!("remote changes require a stamped mutation")
            };
            assert!(stamps.insert(stamp.id));
            assert!(
                matches!(*request, Request::Release { .. }),
                "an unexpected change"
            );
            let status = MutationState::Result {
                answer: Box::new(Answer::Done),
            };
            let answer = Answer::Mutation { status };
            write
                .write_all(encode(&Event::Answer { asked, answer }).as_bytes())
                .await
                .unwrap();
            next = read.next().await.unwrap();
        }
        assert!(next.is_none());
    });

    let outcome = act(remote, identity).await;
    tokio::time::timeout(STEP, host).await.unwrap().unwrap();
    gateway.abort();
    outcome
}

async fn through_gateway(
    images: Vec<PromptImage>,
    mut expected_asks: Vec<(Ask, Answer)>,
    current_after_upload: bool,
    sent_paths: Option<Vec<std::path::PathBuf>>,
) -> Outcome {
    if let Some(paths) = sent_paths {
        expected_asks.push((
            Ask::SubmitPrompt {
                session: "the session".into(),
                agent: Agent::Codex,
                text: String::new(),
                images: paths,
                wait: Some(7),
            },
            Answer::Done,
        ));
    }
    through_gateway_with(expected_asks, |remote, identity| async move {
        let prompt = OutgoingPrompt {
            generation: "work".into(),
            session: "the session".into(),
            agent: "codex".into(),
            wait: Some(7),
            text: String::new(),
            images,
            files: Vec::new(),
        };
        let mut checks = 0;
        send_prompt(&remote, &identity, &prompt, Agent::Codex, || {
            checks += 1;
            checks == 1 || current_after_upload
        })
        .await
    })
    .await
}

#[tokio::test]
async fn uploads_fit_the_work_host_s_mutation_limit_and_their_paths_go_in_the_reply() {
    let mime = "image/jpeg";
    let photo = PromptImage {
        mime: mime.into(),
        bytes: vec![b'x'; 750 * 1024],
    };
    let next = PromptImage {
        mime: "image/png".into(),
        bytes: b"png".into(),
    };
    let paths: Vec<PathBuf> = vec!["/kept/one image.jpg".into(), "/kept/two.png".into()];
    let uploads = vec![
        (
            Ask::KeepImage {
                mime: mime.into(),
                data: "eHh4".repeat(250 * 1024),
            },
            Answer::Kept {
                path: paths[0].clone(),
            },
        ),
        (
            Ask::KeepImage {
                mime: next.mime.clone(),
                data: "cG5n".into(),
            },
            Answer::Kept {
                path: paths[1].clone(),
            },
        ),
    ];
    assert_eq!(
        through_gateway(vec![photo, next], uploads, true, Some(paths)).await,
        Outcome::Sent
    );
}

#[tokio::test]
async fn a_refused_upload_leaves_the_prompt_unsent() {
    let mime = "image/jpeg";
    let image = PromptImage {
        mime: mime.into(),
        bytes: b"jpg".into(),
    };
    let why = "The image could not be saved".to_string();
    let uploads = vec![(
        Ask::KeepImage {
            mime: mime.into(),
            data: "anBn".into(),
        },
        Answer::Failed { text: why.clone() },
    )];
    assert_eq!(
        through_gateway(vec![image], uploads, true, None).await,
        Outcome::NotSent { why }
    );
}

#[tokio::test]
async fn a_changed_session_after_upload_leaves_the_prompt_unsent() {
    let mime = "image/jpeg";
    let image = PromptImage {
        mime: mime.into(),
        bytes: b"jpg".into(),
    };
    let uploads = vec![(
        Ask::KeepImage {
            mime: mime.into(),
            data: "anBn".into(),
        },
        Answer::Kept {
            path: "/kept/photo.jpg".into(),
        },
    )];
    assert!(matches!(
        through_gateway(vec![image], uploads, false, None).await,
        Outcome::NotSent { .. }
    ));
}
