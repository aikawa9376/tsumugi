//! One private login process at a time, with progress addressed by attempt key.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::{Semaphore, mpsc, watch};
use tsumugi_agents::AgentContext;
use tsumugi_agents::login::{self, PhoneChallenge, PhonePrompt};
use tsumugi_model::Agent;
use tsumugi_model::profile::{LoginStanding, ProfileId};
use tsumugi_protocol::{
    Answer, PhoneLoginAsk, PhoneLoginProfile, PhoneLoginProgress, is_generation,
};

use PhoneLoginProgress as Progress;

const DEADLINE: Duration = Duration::from_secs(15 * 60);
const PROBE_WINDOW: Duration = Duration::from_secs(8);
const MAX_LINE: usize = 16 * 1024;
const RECENT_RESULTS: usize = 32;

#[derive(Clone)]
pub(crate) struct Service {
    state: Arc<Mutex<State>>,
    probes: Arc<Semaphore>,
}

impl Default for Service {
    fn default() -> Self {
        Self {
            state: Arc::default(),
            probes: Arc::new(Semaphore::new(8)),
        }
    }
}

#[derive(Default)]
struct State {
    stopping: bool,
    active: Option<Attempt>,
    recent: VecDeque<(String, ProfileId, Progress)>,
}

struct Attempt {
    agent: Agent,
    key: String,
    profile: ProfileId,
    progress: Progress,
    code: mpsc::Sender<String>,
    cancel: watch::Sender<bool>,
}

impl Service {
    pub(crate) async fn answer(&self, request: PhoneLoginAsk) -> Answer {
        let result = match request {
            PhoneLoginAsk::Profiles => {
                return Answer::PhoneLoginProfiles {
                    profiles: self.profiles().await,
                };
            }
            PhoneLoginAsk::Start { profile, attempt } => {
                let settings = crate::settings::current();
                if let Ok(context) = crate::programs::for_profile(&settings, &profile) {
                    self.start(attempt.as_str(), context, crate::paths::home(), DEADLINE)
                } else {
                    Err("The profile is no longer available")
                }
            }
            PhoneLoginAsk::Read { attempt } => Ok(self.status(attempt.as_str())),
            PhoneLoginAsk::Submit { attempt, code } => self.submit(attempt.as_str(), code.as_str()),
            PhoneLoginAsk::Cancel { attempt } => Ok(self.cancel(attempt.as_str())),
        };
        match result {
            Ok(progress) => Answer::PhoneLogin(progress),
            Err(text) => Answer::Failed { text: text.into() },
        }
    }

    pub(crate) async fn shutdown(&self) {
        let cancel = {
            let mut state = self.state.lock().unwrap();
            state.stopping = true;
            state.active.as_mut().map(|active| {
                active.progress = Progress::Cancelling;
                active.cancel.clone()
            })
        };
        if let Some(cancel) = cancel {
            cancel.send_replace(true);
            cancel.closed().await;
        }
    }

    async fn profiles(&self) -> Vec<PhoneLoginProfile> {
        let settings = crate::settings::current();
        let cwd = crate::paths::home();
        let mut profiles = Vec::new();
        let mut probes = tokio::task::JoinSet::new();
        for profile in tsumugi_core::profiles::startable(&settings) {
            let agent = profile.agent();
            if !login::supports_phone(agent) {
                continue;
            }
            if let Ok(context) = crate::programs::for_profile(&settings, &profile.id) {
                let (at, cwd, permits) = (profiles.len(), cwd.clone(), self.probes.clone());
                probes.spawn(async move {
                    let standing = async {
                        let _permit = permits.acquire().await.ok()?;
                        Some(login::standing(&context, &cwd).await)
                    };
                    let standing = tokio::time::timeout(PROBE_WINDOW, standing)
                        .await
                        .ok()
                        .flatten();
                    (at, standing.unwrap_or(LoginStanding::Unknown))
                });
            }
            profiles.push(PhoneLoginProfile {
                name: profile.label().into(),
                id: profile.id,
                agent,
                standing: LoginStanding::Unknown,
            });
        }
        while let Some(Ok((at, standing))) = probes.join_next().await {
            profiles[at].standing = standing;
        }
        profiles
    }

    fn start(
        &self,
        key: &str,
        context: AgentContext,
        cwd: PathBuf,
        deadline: Duration,
    ) -> Result<Progress, &'static str> {
        if !is_generation(key) {
            return Err("Invalid sign-in attempt");
        }
        if !login::supports_phone(context.agent()) {
            return Err("This agent does not support sign-in from the phone");
        }
        let mut state = self.state.lock().unwrap();
        if state.stopping {
            return Err("The work host is stopping");
        }
        if let Some(active) = state.active.as_ref().filter(|active| active.key == key) {
            return repeated(&active.profile, &context.profile, &active.progress);
        }
        if let Some((_, profile, progress)) =
            state.recent.iter().find(|(attempt, ..)| attempt == key)
        {
            return repeated(profile, &context.profile, progress);
        }
        if state.active.is_some() {
            return Err("Another agent sign-in is already running on the work machine");
        }
        let (code, codes) = mpsc::channel(1);
        let (cancel, cancelled) = watch::channel(false);
        state.active = Some(Attempt {
            agent: context.agent(),
            key: key.into(),
            profile: context.profile.clone(),
            progress: Progress::Preparing,
            code,
            cancel,
        });
        let service = self.clone();
        crate::environment::spawn(async move {
            let result = service.run(context, &cwd, codes, cancelled, deadline).await;
            debug_assert!(result.finished());
            let mut state = service.state.lock().unwrap();
            let Some(active) = state.active.take() else {
                return;
            };
            state
                .recent
                .push_front((active.key, active.profile, result));
            state.recent.truncate(RECENT_RESULTS);
        });
        Ok(Progress::Preparing)
    }

    fn status(&self, key: &str) -> Progress {
        let state = self.state.lock().unwrap();
        if let Some(active) = state.active.as_ref().filter(|active| active.key == key) {
            return active.progress.clone();
        }
        state.previous(key)
    }

    fn submit(&self, key: &str, code: &str) -> Result<Progress, &'static str> {
        let mut state = self.state.lock().unwrap();
        let active = state
            .active
            .as_mut()
            .filter(|active| active.key == key)
            .ok_or("This sign-in attempt has ended")?;
        if !matches!(active.progress, Progress::PasteCode { .. }) {
            return Err("This sign-in is no longer waiting for a pasted code");
        }
        let token = if active.agent == Agent::Claude {
            code.trim()
        } else {
            code
        };
        if code.len() > 2048
            || token.chars().any(char::is_control)
            || (active.agent == Agent::Antigravity
                && (token.is_empty() || token.chars().any(char::is_whitespace)))
        {
            return Err("Paste the complete authorization code on one line");
        }
        if active.agent == Agent::Claude
            && !token.split_once('#').is_some_and(|(value, state)| {
                !value.is_empty()
                    && !state.is_empty()
                    && !state.contains('#')
                    && !token.chars().any(char::is_whitespace)
            })
        {
            return Err("Paste the full authorization code, including the # in the middle");
        }
        active
            .code
            .try_send(token.into())
            .map_err(|_| "The login program has stopped accepting input")?;
        active.progress = Progress::Verifying;
        Ok(Progress::Verifying)
    }

    fn cancel(&self, key: &str) -> Progress {
        let mut state = self.state.lock().unwrap();
        let Some(active) = state.active.as_mut().filter(|active| active.key == key) else {
            return state.previous(key);
        };
        active.progress = Progress::Cancelling;
        active.cancel.send_replace(true);
        Progress::Cancelling
    }

    async fn run(
        &self,
        context: AgentContext,
        cwd: &Path,
        codes: mpsc::Receiver<String>,
        mut cancelled: watch::Receiver<bool>,
        deadline: Duration,
    ) -> Progress {
        let deadline = tokio::time::sleep(deadline);
        tokio::pin!(deadline);
        let standing = tokio::select! {
            biased;
            _ = cancelled.wait_for(|value| *value) => return Progress::Cancelled,
            _ = &mut deadline => return Progress::TimedOut,
            standing = login::standing(&context, cwd) => standing,
        };
        match standing {
            LoginStanding::LoggedIn => return Progress::Succeeded,
            LoginStanding::LoggedOut => {}
            _ => return failed("The agent's login status could not be confirmed"),
        }
        let Some((program, args, env)) = login::from_phone(&context) else {
            return failed("This agent does not support sign-in from the phone");
        };
        let mut command = Command::new(program);
        command
            .args(args)
            .envs(env)
            .current_dir(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        #[cfg(unix)]
        command.process_group(0);
        #[cfg(target_os = "linux")]
        {
            let parent = std::process::id();
            // SAFETY: the callback uses only async-signal-safe Linux syscalls before exec.
            unsafe {
                command.pre_exec(move || {
                    if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) == -1 {
                        return Err(std::io::Error::last_os_error());
                    }
                    // The parent may have died between fork and installing the signal.
                    if libc::getppid() as u32 != parent {
                        return Err(std::io::ErrorKind::BrokenPipe.into());
                    }
                    Ok(())
                });
            }
        }
        tsumugi_sys::spawned::count(tsumugi_sys::spawned::Kind::program(context.agent().key()));
        let Ok(mut child) = command.spawn() else {
            return failed("The login program could not start");
        };
        let result = tokio::select! {
            biased;
            // Prefer a completed login if it settled as the cancellation arrived.
            result = self.exchange(context.agent(), &mut child, codes) => result,
            _ = cancelled.wait_for(|value| *value) => Progress::Cancelled,
            _ = &mut deadline => Progress::TimedOut,
        };
        if child.id().is_some() {
            stop(&mut child).await;
        }
        result
    }

    async fn exchange(
        &self,
        agent: Agent,
        child: &mut Child,
        mut codes: mpsc::Receiver<String>,
    ) -> Progress {
        let mut stdin = child.stdin.take().expect("piped input");
        let mut stdout = BufReader::new(child.stdout.take().expect("piped output"));
        let mut output = PhonePrompt::default();
        let mut line = Vec::new();
        let mut reading = true;
        loop {
            let remaining = MAX_LINE + 1 - line.len();
            let mut bounded = (&mut stdout).take(remaining as u64);
            tokio::select! {
                result = child.wait() => return match result {
                    Ok(status) if status.success() => Progress::Succeeded,
                    _ => failed("The login program exited without signing in"),
                },
                code = codes.recv() => {
                    let Some(mut code) = code else {
                        return failed("The login attempt ended");
                    };
                    code.push('\n');
                    if stdin.write_all(code.as_bytes()).await.is_err() {
                        return failed("The login program could not receive the code");
                    }
                }
                read = bounded.read_until(b'\n', &mut line), if reading => {
                    match read {
                        Ok(0) => reading = false,
                        Ok(_) if line.len() <= MAX_LINE => {
                            if let Some(progress) = output.read(agent, &line)
                                && let Some(active) = self.state.lock().unwrap().active.as_mut()
                                && active.progress == Progress::Preparing
                            {
                                active.progress = match progress {
                                    PhoneChallenge::PasteCode { url } => Progress::PasteCode { url: url.into() },
                                    PhoneChallenge::DeviceCode { url, code } => {
                                        Progress::DeviceCode { url: url.into(), code: code.into() }
                                    }
                                };
                            }
                            line.clear();
                        }
                        _ => return failed("The login program returned an unreadable challenge"),
                    }
                }
            }
        }
    }
}

impl State {
    fn previous(&self, key: &str) -> Progress {
        self.recent
            .iter()
            .find(|(attempt, ..)| attempt == key)
            .map_or(Progress::Expired, |(_, _, progress)| progress.clone())
    }
}

fn repeated(
    profile: &ProfileId,
    requested: &ProfileId,
    progress: &Progress,
) -> Result<Progress, &'static str> {
    if profile == requested {
        Ok(progress.clone())
    } else {
        Err("This attempt belongs to another profile")
    }
}

fn failed(why: &str) -> Progress {
    Progress::Failed { why: why.into() }
}

async fn stop(child: &mut Child) {
    #[cfg(unix)]
    if let Some(pid) = child.id().and_then(|pid| i32::try_from(pid).ok()) {
        // SAFETY: this child was started as the leader of a private process group.
        unsafe { libc::kill(-pid, libc::SIGKILL) };
    }
    let _ = child.kill().await;
}

#[cfg(all(test, unix))]
mod tests;
