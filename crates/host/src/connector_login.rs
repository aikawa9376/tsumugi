//! The sign-in the bot sheet makes through the window: keeping the client the
//! user typed, beginning a login, finishing it with the address the browser
//! was redirected to, and signing out. The secrets stay in this process and
//! the private file of [`crate::connectors`]; an answer holds the address to
//! open and the redirect address, nothing else.
use std::path::Path;

use tsumugi_model::connector::{self, Connector, REDIRECT_URI};
use tsumugi_protocol::{Answer, Ask, Secret};

fn known(id: &str) -> Result<&'static Connector, String> {
    connector::find(id).ok_or_else(|| {
        format!(
            "No connector is called {id}; the connectors are {}",
            connector::CATALOG
                .iter()
                .map(|found| found.id)
                .collect::<Vec<_>>()
                .join(", ")
        )
    })
}

fn set_client(
    dir: &Path,
    bot: &str,
    connector: &str,
    client_id: &str,
    secret: &Secret,
) -> Result<(), String> {
    known(connector)?;
    crate::connectors::set_client(dir, bot, connector, client_id, secret.expose())
}

fn start(dir: &Path, bot: &str, connector: &str) -> Result<Answer, String> {
    let authorize_url = crate::connectors::login_url(dir, bot, known(connector)?)?;
    Ok(Answer::BotConnectorLogin {
        authorize_url,
        redirect_uri: REDIRECT_URI.to_owned(),
    })
}

fn finish(
    dir: &Path,
    bot: &str,
    connector: &str,
    redirected: &str,
    now_ms: u64,
    post: &dyn Fn(&str, &str) -> Result<String, String>,
) -> Result<(), String> {
    crate::connectors::finish_login(dir, bot, known(connector)?, redirected, now_ms, post)
}

fn sign_out(dir: &Path, bot: &str, connector: &str) -> Result<(), String> {
    known(connector)?;
    crate::connectors::sign_out(dir, bot, connector)
}

/// Answer one of the sign-in asks for the bot of its project, with the
/// connectors' folder of the work host. Any other ask is none of its.
pub(crate) async fn answer(ask: Ask) -> Result<Answer, String> {
    let dir = crate::connectors::root();
    match ask {
        Ask::SetBotConnectorClient {
            project,
            bot,
            connector,
            client_id,
            client_secret,
        } => {
            let bot = crate::bots::editor_bot(project, bot)
                .await
                .map_err(|error| error.message)?;
            set_client(&dir, &bot.id, &connector, &client_id, &client_secret).map(|()| Answer::Done)
        }
        Ask::StartBotConnectorLogin {
            project,
            bot,
            connector,
        } => {
            let bot = crate::bots::editor_bot(project, bot)
                .await
                .map_err(|error| error.message)?;
            start(&dir, &bot.id, &connector)
        }
        Ask::FinishBotConnectorLogin {
            project,
            bot,
            connector,
            redirected,
        } => {
            let bot = crate::bots::editor_bot(project, bot)
                .await
                .map_err(|error| error.message)?;
            // The token exchange is a blocking request.
            tokio::task::spawn_blocking(move || {
                finish(
                    &dir,
                    &bot.id,
                    &connector,
                    &redirected,
                    tsumugi_model::time::now_ms(),
                    &crate::connectors::post_form,
                )
            })
            .await
            .map_err(|error| error.to_string())?
            .map(|()| Answer::Done)
        }
        Ask::SignOutBotConnector {
            project,
            bot,
            connector,
        } => {
            let bot = crate::bots::editor_bot(project, bot)
                .await
                .map_err(|error| error.message)?;
            sign_out(&dir, &bot.id, &connector).map(|()| Answer::Done)
        }
        _ => Err("Not a connector sign-in".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connectors::{Status, status};

    fn state_of(address: &str) -> String {
        address
            .split(['?', '&'])
            .find_map(|part| part.strip_prefix("state="))
            .unwrap()
            .to_owned()
    }

    fn started(dir: &Path) -> String {
        set_client(
            dir,
            "b1",
            "slack",
            "the-client-id",
            &Secret::new("the-secret"),
        )
        .unwrap();
        let Answer::BotConnectorLogin { authorize_url, .. } = start(dir, "b1", "slack").unwrap()
        else {
            panic!("no login answer");
        };
        authorize_url
    }

    const TOKENS: &str =
        r#"{"ok":true,"access_token":"xoxp-1","refresh_token":"r-1","expires_in":3600}"#;

    #[test]
    fn a_client_is_kept_from_the_sheet_and_the_sheets_read_of_it_shows_it_kept() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            status(dir.path(), "b1", "slack"),
            Status {
                client: false,
                signed_in: false
            }
        );
        set_client(dir.path(), "b1", "slack", "id", &Secret::new("secret")).unwrap();
        assert_eq!(
            status(dir.path(), "b1", "slack"),
            Status {
                client: true,
                signed_in: false
            }
        );
        let error =
            set_client(dir.path(), "b1", "slack", " ", &Secret::new("hunter2")).unwrap_err();
        assert!(!error.contains("hunter2"), "{error}");
        assert!(set_client(dir.path(), "b1", "nowhere", "id", &Secret::new("s")).is_err());
    }

    #[test]
    fn a_login_begun_from_the_sheet_answers_an_address_with_the_client_id_and_a_state_and_never_the_secret()
     {
        let dir = tempfile::tempdir().unwrap();
        let error = start(dir.path(), "b1", "slack").unwrap_err();
        assert!(error.contains("OAuth client first"), "{error}");
        set_client(
            dir.path(),
            "b1",
            "slack",
            "the-client-id",
            &Secret::new("the-secret"),
        )
        .unwrap();
        let answer = start(dir.path(), "b1", "slack").unwrap();
        let Answer::BotConnectorLogin {
            authorize_url,
            redirect_uri,
        } = &answer
        else {
            panic!("{answer:?}");
        };
        assert_eq!(redirect_uri, REDIRECT_URI);
        assert!(
            authorize_url.contains("client_id=the-client-id"),
            "{authorize_url}"
        );
        assert!(!state_of(authorize_url).is_empty());
        let wire = serde_json::to_string(&answer).unwrap();
        assert!(!wire.contains("the-secret"), "{wire}");
        assert!(start(dir.path(), "b1", "nowhere").is_err());
    }

    #[test]
    fn a_redirect_address_with_another_state_does_not_spend_the_login() {
        let dir = tempfile::tempdir().unwrap();
        let address = started(dir.path());
        let never = |_: &str, _: &str| -> Result<String, String> { panic!("no exchange") };
        let error = finish(
            dir.path(),
            "b1",
            "slack",
            "http://localhost:47293/callback?code=c&state=other",
            0,
            &never,
        )
        .unwrap_err();
        assert!(error.contains("does not belong"), "{error}");
        assert!(!status(dir.path(), "b1", "slack").signed_in);
        let redirected = format!("{REDIRECT_URI}?code=c&state={}", state_of(&address));
        finish(dir.path(), "b1", "slack", &redirected, 0, &|_, _| {
            Ok(TOKENS.into())
        })
        .unwrap();
        assert!(status(dir.path(), "b1", "slack").signed_in);
    }

    #[test]
    fn a_redirect_address_that_carries_an_error_reports_the_services_refusal() {
        let dir = tempfile::tempdir().unwrap();
        let address = started(dir.path());
        let never = |_: &str, _: &str| -> Result<String, String> { panic!("no exchange") };
        let redirected = format!(
            "{REDIRECT_URI}?error=access_denied&state={}",
            state_of(&address)
        );
        let error = finish(dir.path(), "b1", "slack", &redirected, 0, &never).unwrap_err();
        assert!(error.contains("access_denied"), "{error}");
        assert!(!status(dir.path(), "b1", "slack").signed_in);
    }

    #[test]
    fn a_login_finished_with_the_right_state_keeps_its_tokens_and_asks_for_them_with_the_secret() {
        let dir = tempfile::tempdir().unwrap();
        let address = started(dir.path());
        let sent = std::sync::Mutex::new(Vec::new());
        let redirected = format!("{REDIRECT_URI}?code=a%2Fb&state={}", state_of(&address));
        finish(dir.path(), "b1", "slack", &redirected, 5, &|url, body| {
            sent.lock().unwrap().push((url.to_owned(), body.to_owned()));
            Ok(TOKENS.into())
        })
        .unwrap();
        let sent = sent.into_inner().unwrap();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].0, connector::find("slack").unwrap().oauth.token_url);
        for part in ["code=a%2Fb", "client_secret=the-secret", "code_verifier="] {
            assert!(sent[0].1.contains(part), "{part} in {}", sent[0].1);
        }
        assert_eq!(
            status(dir.path(), "b1", "slack"),
            Status {
                client: true,
                signed_in: true
            }
        );
    }

    #[test]
    fn signing_out_forgets_the_tokens_and_keeps_the_client() {
        let dir = tempfile::tempdir().unwrap();
        let address = started(dir.path());
        let redirected = format!("{REDIRECT_URI}?code=c&state={}", state_of(&address));
        finish(dir.path(), "b1", "slack", &redirected, 0, &|_, _| {
            Ok(TOKENS.into())
        })
        .unwrap();
        sign_out(dir.path(), "b1", "slack").unwrap();
        assert_eq!(
            status(dir.path(), "b1", "slack"),
            Status {
                client: true,
                signed_in: false
            }
        );
        assert!(sign_out(dir.path(), "b1", "nowhere").is_err());
    }
}
