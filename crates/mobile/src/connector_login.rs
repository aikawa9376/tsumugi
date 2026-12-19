//! Signing a bot in to a connector from the phone: what the work host says of
//! each step, and the rules for the addresses the browser ends on, so the app
//! derives no verdict of its own.

use tsumugi_model::connector;
use tsumugi_protocol::{Answer, Secret};

/// What the phone says when the work host does not speak the sign-in.
pub(crate) const TOO_OLD: &str =
    "The work machine is too old to sign in from the phone. Update Tsumugi there.";

/// What the phone says when the connection it was shown changed.
pub(crate) const CHANGED: &str = "The bot or connection changed before signing in";

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum ConnectorLoginOutcome {
    Done,
    Failed { why: String },
}

/// Where the browser is sent and where the service sends it back.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ConnectorLoginStart {
    pub authorize_url: String,
    pub redirect_uri: String,
    /// The login's state, which a redirect caught on the phone must carry.
    pub state: Option<String>,
}

/// What the user does at the service besides registering the redirect.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ConnectorGuide {
    pub label: String,
    pub registration_url: Option<String>,
    pub redirect_uri: String,
    pub hint: String,
}

#[uniffi::export]
pub fn connector_guide(connector_id: String, fallback_label: String) -> ConnectorGuide {
    let found = connector::find(&connector_id);
    ConnectorGuide {
        label: found.map_or(fallback_label, |found| found.label.to_owned()),
        registration_url: found.map(|found| found.registration.to_owned()),
        redirect_uri: connector::REDIRECT_URI.to_owned(),
        hint: hint(&connector_id).to_owned(),
    }
}

/// What the user must do at the service for the connector `id`, besides
/// registering the redirect address.
fn hint(id: &str) -> &'static str {
    match id {
        "google" => {
            "Allow the client to \"Use this client for an AI-powered agent\", and enable the MCP \
             and the product APIs in its Cloud project; otherwise its servers answer \
             401 invalid_token."
        }
        "slack" => "Register http://localhost as a redirect in the app's manifest.",
        _ => "",
    }
}

/// The step's answer as an outcome: only `Done` is a success.
pub(crate) fn outcome(answer: Result<Answer, String>) -> ConnectorLoginOutcome {
    match answer {
        Ok(Answer::Done) => ConnectorLoginOutcome::Done,
        Ok(Answer::Failed { text } | Answer::Unconfirmed { text }) => {
            ConnectorLoginOutcome::Failed { why: text }
        }
        Ok(_) => ConnectorLoginOutcome::Failed {
            why: "The work machine did not confirm it".into(),
        },
        Err(why) => ConnectorLoginOutcome::Failed { why },
    }
}

/// The begun login from the answer to its start.
pub(crate) fn started(answer: Result<Answer, String>) -> Result<ConnectorLoginStart, String> {
    match answer? {
        Answer::BotConnectorLogin {
            authorize_url,
            redirect_uri,
        } => Ok(ConnectorLoginStart {
            state: state_of(&authorize_url),
            authorize_url,
            redirect_uri,
        }),
        Answer::Failed { text } | Answer::Unconfirmed { text } => Err(text),
        _ => Err("The work machine did not confirm it".into()),
    }
}

/// The client to send with the keep ask: both fields must be there.
pub(crate) fn client_to_send(id: &str, secret: &str) -> Result<(String, Secret), &'static str> {
    let (id, secret) = (id.trim(), secret.trim());
    if id.is_empty() || secret.is_empty() {
        return Err("Enter both the Client ID and the Client Secret");
    }
    Ok((id.to_owned(), Secret::new(secret)))
}

/// What the address a user pasted amounts to.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum RedirectCheck {
    /// An address with the service's code, to be finished with.
    Ready { url: String },
    /// An address on which the service said it refused.
    Refused { why: String },
    /// Not the address the browser ended on.
    Invalid { why: String },
}

#[uniffi::export]
pub fn check_redirected_address(text: String) -> RedirectCheck {
    let invalid = |why: &str| RedirectCheck::Invalid { why: why.into() };
    let url = text.trim();
    if url.is_empty() {
        return invalid("Paste the address the browser ended on");
    }
    let lower = url.to_ascii_lowercase();
    let rest = lower
        .strip_prefix("http://")
        .or_else(|| lower.strip_prefix("https://"));
    if rest
        .is_none_or(|rest| rest.starts_with(['/', '?', '#']) || rest.contains(char::is_whitespace))
    {
        return invalid("That is not an address starting with http:// or https://");
    }
    let params = Query::of(url);
    if let Some(error) = params.get("error") {
        let why = params.get("error_description").unwrap_or(error);
        return RedirectCheck::Refused {
            why: format!("The service refused it: {why}"),
        };
    }
    if params.get("code").is_none() {
        return invalid(
            "The address has no sign-in code. Paste the whole address the browser ended on",
        );
    }
    RedirectCheck::Ready {
        url: url.to_owned(),
    }
}

/// The query of an address, without its fragment.
struct Query(Vec<(String, String)>);

impl Query {
    fn of(address: &str) -> Self {
        let query = address.split_once('?').map_or("", |(_, query)| query);
        let query = query.split('#').next().unwrap_or("");
        Self(
            query
                .split('&')
                .filter_map(|pair| {
                    let (key, value) = pair.split_once('=')?;
                    Some((decode(key), decode(value)))
                })
                .collect(),
        )
    }

    fn get(&self, name: &str) -> Option<&str> {
        self.0
            .iter()
            .find_map(|(key, value)| (key == name).then_some(value.as_str()))
    }
}

/// The state of the login that the address `authorize_url` begins.
pub(crate) fn state_of(authorize_url: &str) -> Option<String> {
    Query::of(authorize_url).get("state").map(str::to_owned)
}

/// What a request caught on the phone's loopback port is, as the login whose
/// state is `state` sees it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CallbackReply {
    /// The whole HTTP response to write back.
    pub response: String,
    /// The address the service redirected to, when this was it.
    pub redirected: Option<String>,
}

/// Judge the request `head`, as read from the socket, for the login of `state`.
#[uniffi::export]
pub fn connector_callback_reply(head: String, state: String) -> CallbackReply {
    let target = head
        .lines()
        .next()
        .and_then(|line| line.strip_prefix("GET "))
        .and_then(|rest| rest.split(' ').next());
    let reply = |status: &str, title: &str, text: &str| response(status, &page(title, text));
    let Some(target) = target else {
        return CallbackReply {
            response: reply("404 Not Found", "Not found", "Nothing is here."),
            redirected: None,
        };
    };
    let (path, _) = target.split_once('?').unwrap_or((target, ""));
    if path != "/callback" {
        return CallbackReply {
            response: reply("404 Not Found", "Not found", "Nothing is here."),
            redirected: None,
        };
    }
    let params = Query::of(target);
    let another = || CallbackReply {
        response: reply(
            "400 Bad Request",
            "Not this sign-in",
            "This address does not belong to the sign-in under way.",
        ),
        redirected: None,
    };
    if params.get("state") != Some(state.as_str()) {
        return another();
    }
    let redirected = Some(format!("http://localhost:47293{target}"));
    if let Some(error) = params.get("error") {
        let why = params.get("error_description").unwrap_or(error);
        return CallbackReply {
            response: reply(
                "200 OK",
                "Sign-in failed",
                &format!("The service refused it: {why}"),
            ),
            redirected,
        };
    }
    if params.get("code").is_none() {
        return another();
    }
    CallbackReply {
        response: reply(
            "200 OK",
            "Signed in",
            "Sign-in complete. You can return to Tsumugi.",
        ),
        redirected,
    }
}

/// `text` with its percent escapes and plus signs undone.
fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            b'+' => out.push(b' '),
            b'%' if at + 2 < bytes.len()
                && let (Some(high), Some(low)) = (hex(bytes[at + 1]), hex(bytes[at + 2])) =>
            {
                out.push(high * 16 + low);
                at += 2;
            }
            byte => out.push(byte),
        }
        at += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex(byte: u8) -> Option<u8> {
    char::from(byte).to_digit(16).map(|d| d as u8)
}

fn page(title: &str, text: &str) -> String {
    let (title, text) = (escaped(title), escaped(text));
    format!(
        "<!doctype html><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width\">\
         <title>{title}</title><body style=\"font-family:sans-serif;margin:3em auto;max-width:32em;\
         padding:0 1em\"><h1>{title}</h1><p>{text}</p></body>"
    )
}

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn response(status: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\n\
         Content-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn failed(why: &str) -> ConnectorLoginOutcome {
        ConnectorLoginOutcome::Failed { why: why.into() }
    }

    #[test]
    fn only_a_done_answer_is_a_success() {
        assert_eq!(outcome(Ok(Answer::Done)), ConnectorLoginOutcome::Done);
        assert_eq!(
            outcome(Ok(Answer::Failed {
                text: "No client kept".into()
            })),
            failed("No client kept")
        );
        assert_eq!(
            outcome(Ok(Answer::Unconfirmed {
                text: "Not sure".into()
            })),
            failed("Not sure")
        );
        assert_eq!(
            outcome(Ok(Answer::BotChatReserved)),
            failed("The work machine did not confirm it")
        );
        assert_eq!(outcome(Err("cut off".into())), failed("cut off"));
    }

    #[test]
    fn a_started_login_carries_the_address_to_open_and_its_state() {
        let started = started(Ok(Answer::BotConnectorLogin {
            authorize_url: "https://auth.example/a?client_id=c&state=s%2B1&scope=x".into(),
            redirect_uri: connector::REDIRECT_URI.into(),
        }))
        .unwrap();
        assert_eq!(started.state.as_deref(), Some("s+1"));
        assert_eq!(started.redirect_uri, "http://localhost:47293/callback");
        assert_eq!(
            super::started(Ok(Answer::Failed {
                text: "Keep a client first".into()
            })),
            Err("Keep a client first".into())
        );
        assert!(super::started(Ok(Answer::Done)).is_err());
        assert_eq!(super::started(Err("gone".into())), Err("gone".into()));
    }

    #[test]
    fn both_fields_of_a_new_client_are_needed_and_the_secret_stays_out_of_debug() {
        assert!(client_to_send("id", " ").is_err());
        assert!(client_to_send("", "s").is_err());
        let (id, secret) = client_to_send(" id ", " hush ").unwrap();
        assert_eq!(id, "id");
        assert_eq!(secret.expose(), "hush");
        assert!(!format!("{secret:?}").contains("hush"));
    }

    #[test]
    fn the_guide_names_the_service_and_what_it_needs() {
        let google = connector_guide("google".into(), "x".into());
        assert_eq!(google.label, connector::find("google").unwrap().label);
        assert!(google.hint.contains("AI-powered agent"));
        assert!(google.registration_url.is_some());
        assert_eq!(google.redirect_uri, "http://localhost:47293/callback");
        assert!(
            connector_guide("slack".into(), "x".into())
                .hint
                .contains("http://localhost")
        );
        let unknown = connector_guide("other".into(), "Other".into());
        assert_eq!(
            (
                unknown.label.as_str(),
                unknown.hint.as_str(),
                unknown.registration_url
            ),
            ("Other", "", None)
        );
    }

    fn invalid(text: &str) -> bool {
        matches!(
            check_redirected_address(text.into()),
            RedirectCheck::Invalid { .. }
        )
    }

    #[test]
    fn a_pasted_address_needs_a_web_address_with_a_code() {
        assert_eq!(
            check_redirected_address(
                "  http://localhost:47293/callback?code=a%2Fb&state=s \n".into()
            ),
            RedirectCheck::Ready {
                url: "http://localhost:47293/callback?code=a%2Fb&state=s".into()
            }
        );
        assert!(matches!(
            check_redirected_address("HTTPS://x.example/cb?code=1".into()),
            RedirectCheck::Ready { .. }
        ));
        for bad in [
            "",
            "   ",
            "code=abc",
            "localhost:47293/callback?code=1",
            "ftp://x.example/?code=1",
            "http://",
            "http:///callback?code=1",
            "http://localhost:47293/callback",
            "http://localhost:47293/callback?state=s",
            "http://localhost:47293/callback#code=1",
            "http://localhost 47293/?code=1",
        ] {
            assert!(invalid(bad), "{bad:?}");
        }
    }

    #[test]
    fn an_address_the_service_refused_on_says_why() {
        assert_eq!(
            check_redirected_address(
                "http://localhost:47293/callback?error=access_denied&state=s".into()
            ),
            RedirectCheck::Refused {
                why: "The service refused it: access_denied".into()
            }
        );
        assert_eq!(
            check_redirected_address(
                "http://localhost:47293/callback?error=x&error_description=User+said+no&code=1"
                    .into()
            ),
            RedirectCheck::Refused {
                why: "The service refused it: User said no".into()
            }
        );
    }

    fn head(target: &str) -> String {
        format!("GET {target} HTTP/1.1\r\nHost: localhost\r\n\r\n")
    }

    fn status(reply: &CallbackReply) -> &str {
        reply.response.lines().next().unwrap()
    }

    #[test]
    fn the_redirect_of_this_login_is_taken_and_thanked() {
        let reply = connector_callback_reply(head("/callback?code=a%2Fb&state=s1"), "s1".into());
        assert_eq!(status(&reply), "HTTP/1.1 200 OK");
        assert!(reply.response.contains("You can return to Tsumugi"));
        assert_eq!(
            reply.redirected.as_deref(),
            Some("http://localhost:47293/callback?code=a%2Fb&state=s1")
        );
        let (head, body) = reply.response.split_once("\r\n\r\n").unwrap();
        assert!(head.contains(&format!("Content-Length: {}", body.len())));
    }

    #[test]
    fn a_refusal_of_this_login_is_taken_and_shown() {
        let reply =
            connector_callback_reply(head("/callback?error=access_denied&state=s1"), "s1".into());
        assert!(reply.response.contains("access_denied"));
        assert!(reply.redirected.is_some());
    }

    #[test]
    fn requests_that_are_not_this_logins_redirect_are_not_taken() {
        for (request, expected) in [
            (head("/callback?code=c&state=other"), "400 Bad Request"),
            (head("/callback?code=c"), "400 Bad Request"),
            (head("/callback?state=mine"), "400 Bad Request"),
            (head("/favicon.ico"), "404 Not Found"),
            (
                "POST /callback?code=c&state=mine HTTP/1.1\r\n\r\n".into(),
                "404 Not Found",
            ),
            (String::new(), "404 Not Found"),
        ] {
            let reply = connector_callback_reply(request.clone(), "mine".into());
            assert_eq!(reply.redirected, None, "{request:?}");
            assert!(status(&reply).ends_with(expected), "{request:?}");
        }
    }

    #[test]
    fn the_page_does_not_echo_markup() {
        let reply =
            connector_callback_reply(head("/callback?error=%3Cscript%3E&state=s"), "s".into());
        assert!(!reply.response.contains("<script>"));
        assert!(reply.response.contains("&lt;script&gt;"));
    }
}
