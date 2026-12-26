use super::*;

/// Why the phone is not connected.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LinkError {
    /// The machine answered and refused this phone: revoked, or never
    /// paired. Connecting again does not help.
    #[error("the work machine does not know this phone; pair it again")]
    NotPaired,
    #[error("the machine at this address is not the one paired")]
    OtherMachine,
    #[error("this app is too old for Tsumugi on the work machine; update the app")]
    AppTooOld,
    #[error("Tsumugi on the work machine is too old for this app; update it there")]
    HostTooOld,
    #[error(
        "The Tsumugi gateway answered, but the work host did not. Check the work and terminal hosts in Tsumugi on the PC"
    )]
    WorkUnavailable,
    /// Nothing answered, or the connection was lost: it may come back.
    #[error("{0}")]
    Lost(String),
}

impl LinkError {
    /// Whether connecting again may help.
    pub fn passing(&self) -> bool {
        matches!(self, LinkError::Lost(_) | LinkError::WorkUnavailable)
    }
}

impl From<tsumugi_net::Error> for LinkError {
    fn from(error: tsumugi_net::Error) -> Self {
        match error {
            tsumugi_net::Error::NotPaired => LinkError::NotPaired,
            tsumugi_net::Error::OtherServer => LinkError::OtherMachine,
            tsumugi_net::Error::Unreachable(address) => LinkError::Lost(format!(
                "Nothing answered at {address}. Check that the Tsumugi gateway is running and reachable"
            )),
            error => LinkError::Lost(error.to_string()),
        }
    }
}

impl From<std::io::Error> for LinkError {
    fn from(error: std::io::Error) -> Self {
        tsumugi_net::Error::from(error).into()
    }
}

/// Which side is to update, for versions that share none.
pub fn versions(ours: &[Version], theirs: &[Version]) -> Result<Version, LinkError> {
    agree(ours, theirs).ok_or_else(|| {
        if theirs.iter().max() > ours.iter().max() {
            LinkError::AppTooOld
        } else {
            LinkError::HostTooOld
        }
    })
}

type Stream = TlsStream<TcpStream>;

pub(super) fn hello(
    read: Result<std::io::Result<Option<String>>, tokio::time::error::Elapsed>,
) -> Result<Hello, LinkError> {
    use std::io::ErrorKind;
    match read {
        Ok(Ok(Some(line))) => decode(line).map_err(|error| LinkError::Lost(error.to_string())),
        Ok(Err(error))
            if !matches!(
                error.kind(),
                ErrorKind::UnexpectedEof | ErrorKind::ConnectionReset
            ) =>
        {
            Err(error.into())
        }
        Ok(Ok(None)) | Ok(Err(_)) | Err(_) => Err(LinkError::WorkUnavailable),
    }
}

/// A connection to the work host, welcomed in a version both speak.
pub struct Work<R = ReadHalf<Stream>, W = WriteHalf<Stream>> {
    pub(super) events: Frames<BufReader<R>>,
    pub(super) requests: W,
    pub(super) version: Version,
}

impl Work {
    pub async fn open(remote: &Remote) -> Result<(Self, Hello), LinkError> {
        Self::open_watch(remote, false).await
    }

    pub(crate) async fn open_ask(remote: &Remote) -> Result<(Self, Hello), LinkError> {
        Self::open_watch(remote, true).await
    }

    pub(super) async fn open_watch(
        remote: &Remote,
        notifications_only: bool,
    ) -> Result<(Self, Hello), LinkError> {
        let stream = remote.open(Channel::Work).await?;
        let (read, requests) = tokio::io::split(stream);
        let mut work = Self {
            events: Frames::new(BufReader::new(read)),
            requests,
            version: Version(0),
        };
        let hello = hello(tokio::time::timeout(STEP, work.events.next()).await)?;
        versions(SPOKEN, &hello.speaks)?;
        work.send(&greeting(notifications_only, &hello.speaks))
            .await?;
        loop {
            match work.next_timed().await? {
                Event::Welcome { version } => {
                    work.version = version;
                    return Ok((work, hello));
                }
                Event::Refused { versions: theirs } => {
                    return Err(versions(SPOKEN, &theirs)
                        .err()
                        .unwrap_or(LinkError::HostTooOld));
                }
                _ => {}
            }
        }
    }
}

impl<R: AsyncRead + Unpin, W: AsyncWrite + Unpin> Work<R, W> {
    pub async fn send(&mut self, request: &Request) -> Result<(), LinkError> {
        let line = encode(request);
        tokio::time::timeout(STEP, async {
            self.requests.write_all(line.as_bytes()).await?;
            self.requests.flush().await
        })
        .await
        .map_err(|_| LinkError::Lost("writing to the work host timed out".into()))?
        .map_err(LinkError::from)
    }

    /// The next event the host tells; an error once it hangs up.
    pub async fn next(&mut self) -> Result<Event, LinkError> {
        loop {
            match self.events.next().await? {
                Some(line) => {
                    if let Some(event) = read(&line)? {
                        return Ok(event);
                    }
                }
                None => return Err(LinkError::Lost("the work host hung up".into())),
            }
        }
    }

    pub(super) async fn next_timed(&mut self) -> Result<Event, LinkError> {
        tokio::time::timeout(STEP, self.next())
            .await
            .map_err(|_| LinkError::Lost("the work host did not answer".into()))?
    }

    pub(super) async fn next_with_keepalive(&mut self) -> Result<Event, LinkError> {
        match tokio::time::timeout(NOTIFICATION_IDLE, self.next()).await {
            Ok(event) => event,
            Err(_) => {
                self.send(&Request::Ping).await?;
                self.next_timed().await
            }
        }
    }

    /// What the host answers `ask`, asked as the only ask on this
    /// connection.
    pub(super) async fn ask(&mut self, ask: Ask) -> Result<Answer, LinkError> {
        self.ask_with_timeout(ask, STEP).await
    }

    pub(super) async fn ask_with_timeout(
        &mut self,
        ask: Ask,
        timeout: Duration,
    ) -> Result<Answer, LinkError> {
        let timeout = answer_wait(&ask, timeout);
        self.send(&Request::Ask {
            asked: 1,
            ask: Box::new(ask),
        })
        .await?;
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            if let Event::Answer { asked: 1, answer } =
                tokio::time::timeout_at(deadline, self.next())
                    .await
                    .map_err(|_| LinkError::Lost("the work host did not answer".into()))??
            {
                return Ok(answer);
            }
        }
    }
}

fn answer_wait(ask: &Ask, requested: Duration) -> Duration {
    let seconds = match ask {
        // Mutation dispatch can queue for 5 seconds and wait 15 for a result.
        Ask::Apply { .. } => 25,
        // The host allows 90 seconds for a GitHub refresh.
        Ask::ReadPullRequestComments { .. } => 95,
        // The connector token exchange has a 30-second curl limit.
        Ask::FinishBotConnectorLogin { .. } => 35,
        // Slack verification has six consecutive 15-second network waits.
        Ask::ChangeBotSlack {
            change: tsumugi_protocol::SlackChange::Connect { .. },
            ..
        } => 95,
        // These can chain several VCS reads, each limited to 30 seconds.
        Ask::ReadMobileReadiness { .. }
        | Ask::ReadMobileReview { .. }
        | Ask::Review { .. }
        | Ask::ReviewGuide { .. } => 95,
        _ => return requested,
    };
    requested.max(Duration::from_secs(seconds))
}

/// The event `line` tells, or none for one of a kind this app does not know,
/// which a newer host may send. The work itself is not skippable: an app that
/// cannot read a snapshot or a patch would wait for work that never comes, and
/// one that cannot read an answer would wait for it while the work flows on.
pub(super) fn read(line: &str) -> Result<Option<Event>, LinkError> {
    if let Ok(event) = decode(line) {
        return Ok(Some(event));
    }
    let carries_work = serde_json::from_str::<serde_json::Value>(line)
        .ok()
        .and_then(|value| {
            value
                .get("type")?
                .as_str()
                .map(|t| matches!(t, "snapshot" | "patch" | "answer"))
        })
        .unwrap_or(false);
    if carries_work {
        Err(LinkError::AppTooOld)
    } else {
        Ok(None)
    }
}

pub(super) fn greeting(notifications_only: bool, versions: &[Version]) -> Request {
    if notifications_only
        && agree(SPOKEN, versions).is_some_and(|version| version >= SESSION_STATES)
    {
        Request::HelloSessionStates {
            versions: SPOKEN.to_vec(),
        }
    } else {
        Request::Hello {
            versions: SPOKEN.to_vec(),
        }
    }
}

pub(super) fn same_hosts(hello: &Hello, info: &RemoteInfo) -> bool {
    hello.endpoint.as_ref() == Some(&info.work) && hello.terminal.as_ref() == Some(&info.terminal)
}

/// The hosts' identities, as the gateway tells them.
pub async fn info(remote: &Remote) -> Result<RemoteInfo, LinkError> {
    let read = tokio::time::timeout(STEP, remote.info())
        .await
        .map_err(|_| LinkError::Lost("the gateway did not answer".into()))?;
    read_info(read)
}

pub(super) fn read_info(
    read: Result<Vec<u8>, tsumugi_net::Error>,
) -> Result<RemoteInfo, LinkError> {
    let bytes = match read {
        Ok(bytes) if bytes.is_empty() => return Err(LinkError::WorkUnavailable),
        Err(tsumugi_net::Error::Io(error)) if error.kind() == std::io::ErrorKind::UnexpectedEof => {
            return Err(LinkError::WorkUnavailable);
        }
        other => other?,
    };
    let info: RemoteInfo =
        serde_json::from_slice(&bytes).map_err(|e| LinkError::Lost(e.to_string()))?;
    info.validate().map_err(LinkError::Lost)?;
    Ok(info)
}

pub(super) fn not_sent(why: impl ToString) -> Outcome {
    Outcome::NotSent {
        why: why.to_string(),
    }
}

pub(super) fn unknown(error: LinkError) -> Outcome {
    Outcome::Unknown {
        why: error.to_string(),
    }
}

pub(super) fn check_current(still_current: impl FnOnce() -> bool) -> Result<(), Outcome> {
    if still_current() {
        Ok(())
    } else {
        Err(not_sent("the session or connection changed before sending"))
    }
}

pub(super) async fn open_mutation(
    remote: &Remote,
    identity: &RemoteInfo,
) -> Result<(Work, u64), Outcome> {
    let (work, epoch, _) = open_mutation_hello(remote, identity).await?;
    Ok((work, epoch))
}

/// [`open_mutation`], with what the work host advertised, for a change that
/// needs an explicit advertisement.
pub(super) async fn open_mutation_hello(
    remote: &Remote,
    identity: &RemoteInfo,
) -> Result<(Work, u64, Hello), Outcome> {
    let (mut work, hello) = Work::open_ask(remote).await.map_err(not_sent)?;
    if !same_hosts(&hello, identity) {
        return Err(not_sent("the work or terminal host changed"));
    }
    let epoch = mutation_epoch(&mut work).await.map_err(not_sent)?;
    Ok((work, epoch, hello))
}

pub(super) async fn mutation_epoch(work: &mut Work) -> Result<u64, LinkError> {
    match work.ask(Ask::MutationEpoch).await? {
        Answer::MutationEpoch { epoch } => Ok(epoch),
        _ => Err(LinkError::Lost(
            "the work machine takes no replies from a phone".into(),
        )),
    }
}

pub(super) fn stamp(identity: &RemoteInfo, epoch: u64) -> MutationStamp {
    MutationStamp {
        instance: identity.instance.clone(),
        work: identity.work.generation.clone(),
        terminal: identity.terminal.generation.clone(),
        epoch,
        id: uuid::Uuid::new_v4().simple().to_string(),
    }
}

pub(super) async fn apply(
    work: &mut Work,
    stamp: MutationStamp,
    request: Request,
) -> Result<MutationState, LinkError> {
    let apply = Ask::Apply {
        stamp: stamp.clone(),
        request: Box::new(request),
    };
    tokio::time::timeout(OUTCOME, async {
        let mut answer = work.ask(apply).await?;
        loop {
            match answer {
                Answer::Mutation {
                    status: MutationState::Accepted,
                } => {
                    tokio::time::sleep(Duration::from_millis(200)).await;
                    answer = work
                        .ask(Ask::MutationStatus {
                            stamp: stamp.clone(),
                        })
                        .await?;
                }
                Answer::Mutation { status } => return Ok(status),
                _ => {
                    return Err(LinkError::Lost(
                        "the work machine did not confirm the request".into(),
                    ));
                }
            }
        }
    })
    .await
    .map_err(|_| LinkError::Lost("the work machine took too long to confirm the request".into()))?
}

#[tokio::test(start_paused = true)]
async fn passing_events_do_not_extend_an_asks_deadline() {
    let (read, mut host) = tokio::io::duplex(1024);
    let mut work = Work {
        events: Frames::new(BufReader::new(read)),
        requests: tokio::io::sink(),
        version: SPOKEN[0],
    };
    let start = tokio::time::Instant::now();
    let pushes = async {
        for _ in 0..4 {
            tokio::time::sleep(Duration::from_secs(3)).await;
            host.write_all(encode(&Event::Pong).as_bytes())
                .await
                .unwrap();
        }
    };
    let result = tokio::select! {
        result = work.ask_with_timeout(Ask::MutationEpoch, STEP) => result,
        () = pushes => panic!("events kept the ask alive past its deadline"),
    };
    assert_eq!(
        result.unwrap_err(),
        LinkError::Lost("the work host did not answer".into())
    );
    assert_eq!(start.elapsed(), STEP);
}

#[test]
fn slow_host_operations_have_room_to_report_their_own_timeouts() {
    let pull = PullKey {
        repository: "owner/repo".into(),
        number: 1,
    };
    assert!(answer_wait(&Ask::ReadPullRequestComments { pull }, OUTCOME) > Duration::from_secs(90));
    let stamp = MutationStamp {
        instance: "local".into(),
        work: "w".into(),
        terminal: "t".into(),
        epoch: 1,
        id: "id".into(),
    };
    let apply = Ask::Apply {
        stamp: stamp.clone(),
        request: Box::new(Request::Release { id: 1 }),
    };
    assert!(answer_wait(&apply, STEP) > Duration::from_secs(20));
    assert_eq!(answer_wait(&Ask::MutationStatus { stamp }, STEP), STEP);
}
