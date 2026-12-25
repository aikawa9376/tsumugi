use super::*;

const FIRST: &str = "00000000000000000000000000000001";
const SECOND: &str = "00000000000000000000000000000002";

fn fake(agent: Agent, dir: &Path, script: &str) -> AgentContext {
    let path = dir.join("login");
    std::fs::write(path.as_path(), script).unwrap();
    let mut context = AgentContext::builtin(agent);
    context.launch.command = vec!["sh".into(), path.to_str().unwrap().into()];
    context
        .launch
        .env
        .insert("LOGIN_PROFILE".into(), "isolated".into());
    context
}

async fn until(
    service: &Service,
    key: &str,
    predicate: impl Fn(&PhoneLoginProgress) -> bool,
) -> PhoneLoginProgress {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let state = service.status(key);
            if predicate(&state) {
                return state;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn a_fake_claude_cli_receives_one_complete_code_in_its_profiles_environment() {
    let dir = tempfile::tempdir().unwrap();
    let context = fake(
        Agent::Claude,
        dir.path(),
        r#"
if [ "$*" = 'auth status --json' ]; then
    printf '%s\n' '{"loggedIn":false}'
    exit 1
fi
[ "$*" = 'auth login' ] && [ "$LOGIN_PROFILE" = isolated ] || exit 2
printf '%s\n' 'https://unrelated.example/' "If the browser didn't open, visit:"
printf '\033]8;;https://claude.ai/oauth/authorize?private\033\\https://claude.ai/oauth/authorize?private\033]8;;\033\\\n'
printf '%s' 'Paste code here if prompted > '
IFS= read -r code
[ "$code" = 'fake-code#fake-state' ] || exit 3
printf '%s' "$LOGIN_PROFILE" > logged-in
"#,
    );
    let service = Service::default();
    assert_eq!(
        service.start(
            FIRST,
            context.clone(),
            dir.path().into(),
            Duration::from_secs(10)
        ),
        Ok(PhoneLoginProgress::Preparing)
    );
    assert_eq!(
        until(&service, FIRST, |state| matches!(
            state,
            PhoneLoginProgress::PasteCode { .. }
        ))
        .await,
        PhoneLoginProgress::PasteCode {
            url: "https://claude.ai/oauth/authorize?private".into()
        }
    );
    assert!(service.submit(FIRST, "one\ntwo#state").is_err());
    assert!(service.submit(FIRST, "short").is_err());
    assert_eq!(service.status(SECOND), PhoneLoginProgress::Expired);
    assert!(service.submit(SECOND, "fake-code#fake-state").is_err());
    assert_eq!(service.cancel(SECOND), PhoneLoginProgress::Expired);
    assert!(
        service
            .start(SECOND, context, dir.path().into(), Duration::from_secs(5))
            .is_err()
    );
    assert_eq!(
        service.submit(FIRST, " fake-code#fake-state "),
        Ok(PhoneLoginProgress::Verifying)
    );
    assert!(service.submit(FIRST, "fake-code#fake-state").is_err());
    assert_eq!(
        until(&service, FIRST, PhoneLoginProgress::finished).await,
        PhoneLoginProgress::Succeeded
    );
    assert_eq!(
        std::fs::read_to_string(dir.path().join("logged-in")).unwrap(),
        "isolated"
    );
}

#[tokio::test]
async fn a_fake_codex_cli_supplies_a_device_code_and_takes_completion_from_the_browser() {
    let dir = tempfile::tempdir().unwrap();
    let context = fake(
        Agent::Codex,
        dir.path(),
        r#"
if [ "$*" = 'login status' ]; then exit 1; fi
[ "$*" = 'login --device-auth' ] || exit 2
printf '1. Open this link in your browser and sign in to your account\n'
printf ' \033[94mhttps://auth.openai.com/codex/device\033[0m\n'
printf '2. Enter this one-time code \033[90m(expires in 15 minutes)\033[0m\n'
printf ' \033[94mFAKE-1234\033[0m\n'
while [ ! -f browser-completed ]; do sleep .02; done
"#,
    );
    let service = Service::default();
    service
        .start(FIRST, context, dir.path().into(), Duration::from_secs(10))
        .unwrap();
    assert_eq!(
        until(&service, FIRST, |state| matches!(
            state,
            PhoneLoginProgress::DeviceCode { .. }
        ))
        .await,
        PhoneLoginProgress::DeviceCode {
            url: "https://auth.openai.com/codex/device".into(),
            code: "FAKE-1234".into(),
        }
    );
    assert!(service.submit(FIRST, "fake-code#fake-state").is_err());
    std::fs::write(dir.path().join("browser-completed"), "").unwrap();
    assert_eq!(
        until(&service, FIRST, PhoneLoginProgress::finished).await,
        PhoneLoginProgress::Succeeded
    );
}

#[tokio::test]
async fn cancelling_or_timing_out_clears_the_challenge_and_releases_the_host() {
    let dir = tempfile::tempdir().unwrap();
    let context = fake(
        Agent::Claude,
        dir.path(),
        r#"
if [ "$*" = 'auth status --json' ]; then
    printf '%s\n' '{"loggedIn":false}'
    exit 1
fi
printf 'Sign in at:\nhttps://claude.ai/oauth/authorize?private\n'
IFS= read -r code
"#,
    );
    let service = Service::default();
    service
        .start(
            FIRST,
            context.clone(),
            dir.path().into(),
            Duration::from_secs(10),
        )
        .unwrap();
    until(&service, FIRST, |state| {
        matches!(state, PhoneLoginProgress::PasteCode { .. })
    })
    .await;
    assert_eq!(service.cancel(FIRST), PhoneLoginProgress::Cancelling);
    assert_eq!(
        until(&service, FIRST, PhoneLoginProgress::finished).await,
        PhoneLoginProgress::Cancelled
    );
    service
        .start(
            SECOND,
            context,
            dir.path().into(),
            Duration::from_millis(100),
        )
        .unwrap();
    assert_eq!(
        until(&service, SECOND, PhoneLoginProgress::finished).await,
        PhoneLoginProgress::TimedOut
    );
    assert_eq!(service.status(FIRST), PhoneLoginProgress::Cancelled);
}

#[tokio::test]
async fn a_cli_that_is_already_signed_in_never_starts_a_new_login() {
    let dir = tempfile::tempdir().unwrap();
    let context = fake(
        Agent::Codex,
        dir.path(),
        r#"
if [ "$*" = 'login status' ]; then exit 0; fi
touch login-started
"#,
    );
    let service = Service::default();
    service
        .start(FIRST, context, dir.path().into(), Duration::from_secs(5))
        .unwrap();
    assert_eq!(
        until(&service, FIRST, PhoneLoginProgress::finished).await,
        PhoneLoginProgress::Succeeded
    );
    assert!(!dir.path().join("login-started").exists());
}

#[tokio::test]
async fn stopping_the_host_cancels_the_login_before_it_releases_the_socket() {
    let dir = tempfile::tempdir().unwrap();
    let context = fake(
        Agent::Claude,
        dir.path(),
        r#"
if [ "$*" = 'auth status --json' ]; then
    printf '%s\n' '{"loggedIn":false}'
    exit 1
fi
printf 'Sign in at:\nhttps://claude.ai/oauth/authorize?private\n'
IFS= read -r code
"#,
    );
    let service = Service::default();
    service
        .start(
            FIRST,
            context.clone(),
            dir.path().into(),
            Duration::from_secs(10),
        )
        .unwrap();
    until(&service, FIRST, |state| {
        matches!(state, Progress::PasteCode { .. })
    })
    .await;
    service.shutdown().await;
    assert_eq!(
        until(&service, FIRST, Progress::finished).await,
        Progress::Cancelled
    );
    assert!(
        service
            .start(SECOND, context, dir.path().into(), Duration::from_secs(10))
            .is_err()
    );
}

#[tokio::test]
async fn an_agent_failure_returns_a_reason_without_the_cli_output() {
    let dir = tempfile::tempdir().unwrap();
    let context = fake(
        Agent::Codex,
        dir.path(),
        r#"
if [ "$*" = 'login status' ]; then exit 1; fi
printf '%s\n' 'private diagnostic' >&2
exit 2
"#,
    );
    let service = Service::default();
    service
        .start(FIRST, context, dir.path().into(), Duration::from_secs(5))
        .unwrap();
    assert_eq!(
        until(&service, FIRST, Progress::finished).await,
        Progress::Failed {
            why: "The login program exited without signing in".into()
        },
    );
}

#[tokio::test]
async fn antigravity_receives_a_single_token_without_a_state_suffix() {
    let dir = tempfile::tempdir().unwrap();
    let context = fake(
        Agent::Antigravity,
        dir.path(),
        r#"
[ "$*" = 'login --status' ] && exit 1
[ "$*" = 'login --no-browser' ] || exit 2
printf 'Open this URL in a browser to sign in with Google:\n\n  https://example.org/login\n\nPaste the authorization code (or full callback URL) and press Enter:\n'
IFS= read -r code && [ "$code" = '4/fake-code' ]
"#,
    );
    let service = Service::default();
    service
        .start(FIRST, context, dir.path().into(), Duration::from_secs(10))
        .unwrap();
    assert_eq!(
        until(&service, FIRST, |p| !matches!(p, Progress::Preparing)).await,
        Progress::PasteCode {
            url: "https://example.org/login".into()
        }
    );
    for bad in ["", " ", "a b", "a\nb", "code\r", "\tcode", "a\0b"] {
        assert!(service.submit(FIRST, bad).is_err());
    }
    assert_eq!(
        service.submit(FIRST, "4/fake-code"),
        Ok(Progress::Verifying)
    );
    assert_eq!(
        until(&service, FIRST, Progress::finished).await,
        Progress::Succeeded
    );
}
