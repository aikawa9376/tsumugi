//! `tsumugi bot connector`: turn a bot's connectors on and off and sign them
//! in, through the running work host that keeps the bot.
use std::io::Read;

use serde_json::json;
use tsumugi_model::bot::Bot;
use tsumugi_model::connector::{self, CATALOG, REDIRECT_URI};

use crate::command::Output;
use crate::delegation::{Code, Error};
use crate::watch::Watched;

pub(crate) const USAGE: &str = "usage: tsumugi bot connector <list <bot> | enable <bot> <connector> | disable <bot> <connector> | client <bot> <connector> --client-id <id> (secret on standard input) | login <bot> <connector> [--finish] (redirected address on standard input) | logout <bot> <connector>> --project <project> [--json] [--instance <name>]";

/// The longest secret or address read from standard input.
const MAX_INPUT: u64 = 8 * 1024;

#[derive(Debug, PartialEq, Eq)]
enum What {
    List(String),
    Enable(String, String),
    Disable(String, String),
    Client {
        bot: String,
        connector: String,
        client_id: String,
    },
    Login {
        bot: String,
        connector: String,
        finish: bool,
    },
    Logout(String, String),
    /// What an agent's MCP client asks for: the headers of a connector's
    /// server, answered from the work host's private data without a project.
    Headers(String, String),
    /// What an agent that can name a remote server only with headers fixed
    /// for its run starts as a local server: the bot's, the connector's and
    /// the remote server's name.
    Proxy(String, String, String),
    /// The same, for the session it runs in: the server's name alone, as an
    /// agent whose servers cannot be named per run declares it for all its
    /// sessions.
    SessionProxy(String),
}

#[derive(Debug, PartialEq, Eq)]
struct Asked {
    json: bool,
    /// How long, in seconds, a proxy waits for the user's approval at most.
    patience: Option<u64>,
    project: Option<String>,
    /// Where the sign-ins are kept, for a command run by an agent whose own
    /// environment does not say.
    root: Option<std::path::PathBuf>,
    what: What,
}

impl What {
    /// Whether standard input carries its secret or address.
    fn reads_input(&self) -> bool {
        matches!(self, What::Client { .. } | What::Login { finish: true, .. })
    }
}

fn parse(args: &[String]) -> Option<Asked> {
    let (verb, mut rest) = args.split_first()?;
    let (mut json, mut finish, mut session) = (false, false, false);
    let (mut project, mut client_id, mut root, mut patience) = (None, None, None, None);
    let mut words: Vec<String> = Vec::new();
    while let Some((word, after)) = rest.split_first() {
        rest = after;
        let mut value = || {
            let (value, after) = rest.split_first()?;
            rest = after;
            Some(value.clone())
        };
        match (verb.as_str(), word.as_str()) {
            (_, "--json") if !json => json = true,
            (_, "--instance") => {
                value().filter(|name| crate::paths::is_instance(name))?;
            }
            (_, "--project") if project.is_none() => project = Some(value()?),
            ("headers" | "proxy", "--root") if root.is_none() => {
                root = Some(std::path::PathBuf::from(value()?));
            }
            ("proxy", "--patience") if patience.is_none() => {
                patience = Some(
                    value()?
                        .parse::<u64>()
                        .ok()
                        .filter(|seconds| *seconds > 0)?,
                );
            }
            ("proxy", "--session") if !session => session = true,
            ("client", "--client-id") if client_id.is_none() => client_id = Some(value()?),
            ("login", "--finish") if !finish => finish = true,
            (_, flag) if flag.starts_with("--") => return None,
            (_, word) => words.push(word.to_owned()),
        }
    }
    let what = match (verb.as_str(), words.as_slice()) {
        ("list", [bot]) => What::List(bot.clone()),
        ("enable", [bot, connector]) => What::Enable(bot.clone(), connector.clone()),
        ("disable", [bot, connector]) => What::Disable(bot.clone(), connector.clone()),
        ("client", [bot, connector]) => What::Client {
            bot: bot.clone(),
            connector: connector.clone(),
            client_id: client_id?,
        },
        ("login", [bot, connector]) => What::Login {
            bot: bot.clone(),
            connector: connector.clone(),
            finish,
        },
        ("logout", [bot, connector]) => What::Logout(bot.clone(), connector.clone()),
        ("headers", [bot, connector]) => What::Headers(bot.clone(), connector.clone()),
        ("proxy", [bot, connector, server]) if !session => {
            What::Proxy(bot.clone(), connector.clone(), server.clone())
        }
        ("proxy", [server]) if session => What::SessionProxy(server.clone()),
        _ => return None,
    };
    if project.is_none()
        && !matches!(
            what,
            What::Headers(..) | What::Proxy(..) | What::SessionProxy(..)
        )
    {
        return None;
    }
    Some(Asked {
        json,
        patience,
        project,
        root,
        what,
    })
}

/// `tsumugi bot connector <args>`; `all` is the whole of `tsumugi bot`'s
/// arguments. Returns the process exit code.
pub fn cli(args: &[String], all: &[String]) -> i32 {
    let Some(parsed) = parse(args) else {
        eprintln!("{USAGE}");
        return 2;
    };
    let root = parsed.root.as_deref();
    let asked_of_an_agent = match &parsed.what {
        What::Headers(bot, connector) => Some(
            crate::connectors::headers_for(bot, connector, root)
                .map(|headers| println!("{headers}")),
        ),
        What::Proxy(bot, connector, server) => Some(crate::connectors::serve_proxy(
            crate::connectors::Whom::Bot {
                bot,
                connector,
                server,
            },
            root,
            parsed.patience.map(std::time::Duration::from_secs),
        )),
        What::SessionProxy(server) => Some(crate::connectors::serve_proxy(
            crate::connectors::Whom::Session { server },
            root,
            parsed.patience.map(std::time::Duration::from_secs),
        )),
        _ => None,
    };
    if let Some(answered) = asked_of_an_agent {
        return match answered {
            Ok(()) => 0,
            Err(error) => {
                eprintln!("{error}");
                1
            }
        };
    }
    let input = if parsed.what.reads_input() {
        let mut text = String::new();
        let read = std::io::stdin()
            .take(MAX_INPUT + 1)
            .read_to_string(&mut text);
        if read.is_err() || text.len() as u64 > MAX_INPUT {
            eprintln!("Supply UTF-8 text of up to 8 KiB on standard input");
            return 2;
        }
        Some(text)
    } else {
        None
    };
    let mut ask = vec!["bot".to_owned()];
    ask.extend(all.iter().cloned());
    crate::work_host::run_command(ask, input)
}

/// `tsumugi bot connector <args>` as the work host runs it.
pub(crate) async fn run(watched: &Watched, args: &[String], input: Option<String>) -> Output {
    let Some(asked) = parse(args).filter(|asked| asked.project.is_some()) else {
        return Output {
            wrote: Err(USAGE.into()),
            code: 2,
            effects_possible: false,
        };
    };
    let json = asked.json;
    let effects_possible = !matches!(asked.what, What::List(_));
    match carry_out(
        watched,
        asked.project.unwrap_or_default(),
        asked.what,
        input.unwrap_or_default(),
    )
    .await
    {
        Ok((text, value)) => Output {
            wrote: Ok(if json {
                json!({"ok": true, "result": value}).to_string()
            } else {
                text
            }),
            code: 0,
            effects_possible,
        },
        Err(error) if json => Output {
            wrote: Ok(
                json!({"ok": false, "error": {"code": error.code, "message": error.message}})
                    .to_string(),
            ),
            code: 1,
            effects_possible,
        },
        Err(error) => Output {
            wrote: Err(error.message),
            code: 1,
            effects_possible,
        },
    }
}

fn known(id: &str) -> Result<&'static connector::Connector, Error> {
    connector::find(id).ok_or_else(|| {
        Error::new(
            Code::Invalid,
            format!(
                "No connector is called {id}; the connectors are {}",
                CATALOG.iter().map(|c| c.id).collect::<Vec<_>>().join(", ")
            ),
        )
    })
}

async fn carry_out(
    watched: &Watched,
    project: String,
    what: What,
    input: String,
) -> Result<(String, serde_json::Value), Error> {
    use crate::bots;
    let dir = crate::connectors::root();
    let refused = |message: String| Error::new(Code::Refused, message);
    Ok(match what {
        What::List(bot) => listing(&bots::named(project, bot).await?).await,
        What::Enable(bot, connector) => toggled(watched, project, bot, connector, true).await?,
        What::Disable(bot, connector) => toggled(watched, project, bot, connector, false).await?,
        What::Client {
            bot,
            connector,
            client_id,
        } => {
            known(&connector)?;
            let found = bots::named(project, bot).await?;
            crate::connectors::set_client(&dir, &found.id, &connector, &client_id, &input)
                .map_err(refused)?;
            (
                format!(
                    "Kept the client. Register {REDIRECT_URI} as its redirect address, then run `tsumugi bot connector login {} {connector}`.",
                    found.name
                ),
                json!({"redirect_uri": REDIRECT_URI}),
            )
        }
        What::Login {
            bot,
            connector,
            finish,
        } => {
            let found = known(&connector)?;
            let kept = bots::named(project.clone(), bot).await?;
            if finish {
                let (dir, id) = (dir.clone(), kept.id.clone());
                tokio::task::spawn_blocking(move || {
                    crate::connectors::finish_login(
                        &dir,
                        &id,
                        found,
                        &input,
                        tsumugi_model::time::now_ms(),
                        &crate::connectors::post_form,
                    )
                })
                .await
                .map_err(|e| Error::new(Code::Refused, e.to_string()))?
                .map_err(refused)?;
                (
                    format!("{} is signed in for {}", found.label, kept.name),
                    json!({"signed_in": true}),
                )
            } else {
                let url = crate::connectors::login_url(&dir, &kept.id, found).map_err(refused)?;
                (
                    format!(
                        "Open this address in a browser and allow access:\n\n{url}\n\nThe browser then ends on a page that does not load, at {REDIRECT_URI}. Copy that page's whole address and run\n\n  tsumugi bot connector login {} {connector} --project <project> --finish\n\nand paste it.",
                        kept.name
                    ),
                    json!({"url": url, "redirect_uri": REDIRECT_URI}),
                )
            }
        }
        What::Logout(bot, connector) => {
            known(&connector)?;
            let found = bots::named(project, bot).await?;
            crate::connectors::sign_out(&dir, &found.id, &connector).map_err(refused)?;
            (
                format!("Signed {} out of {connector}", found.name),
                json!({"signed_in": false}),
            )
        }
        What::Headers(..) | What::Proxy(..) | What::SessionProxy(..) => {
            return Err(refused(USAGE.into()));
        }
    })
}

/// The bot with `connector` turned on or off, as `list` shows it.
async fn toggled(
    watched: &Watched,
    project: String,
    bot: String,
    connector: String,
    on: bool,
) -> Result<(String, serde_json::Value), Error> {
    known(&connector)?;
    let found = crate::bots::named(project, bot).await?;
    let changed = crate::bots::set_connector(watched, found.id, connector, on).await?;
    Ok(listing(&changed).await)
}

/// The connectors of `bot`, each with whether it is on, whether its client
/// and sign-in are kept, and whether this bot's sessions are given it.
async fn listing(bot: &Bot) -> (String, serde_json::Value) {
    let dir = crate::connectors::root();
    let agent = crate::bots::agent_of(bot);
    let given = agent.is_some_and(connector::taken_by);
    let rows: Vec<_> = CATALOG
        .iter()
        .map(|c| {
            let status = crate::connectors::status(&dir, &bot.id, c.id);
            (c, bot.connectors.iter().any(|on| on == c.id), status)
        })
        .collect();
    let text = rows
        .iter()
        .map(|(c, on, status)| {
            format!(
                "{:<8} {:<4} client: {:<7} signed in: {}",
                c.id,
                if *on { "on" } else { "off" },
                if status.client { "kept" } else { "missing" },
                if status.signed_in { "yes" } else { "no" },
            )
        })
        .chain((!given && !bot.connectors.is_empty()).then(|| {
            "These tools are given to Claude Code, Codex and OpenCode sessions only; this bot's agent is another."
                .to_owned()
        }))
        .collect::<Vec<_>>()
        .join("\n");
    let value = json!({
        "given_to_sessions": given,
        "connectors": rows.iter().map(|(c, on, status)| json!({
            "id": c.id,
            "label": c.label,
            "enabled": on,
            "client": status.client,
            "signed_in": status.signed_in,
        })).collect::<Vec<_>>(),
    });
    (text, value)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(words: &[&str]) -> Option<What> {
        let args: Vec<String> = words.iter().map(|w| w.to_string()).collect();
        parse(&args).map(|asked| asked.what)
    }

    #[test]
    fn each_verb_takes_what_it_names_and_a_project() {
        assert_eq!(
            asked(&["list", "rev", "--project", "ec"]),
            Some(What::List("rev".into()))
        );
        assert_eq!(
            asked(&["list", "rev"]),
            None,
            "a bot is always of a project"
        );
        assert_eq!(
            asked(&["enable", "rev", "slack", "--project", "ec"]),
            Some(What::Enable("rev".into(), "slack".into()))
        );
        assert_eq!(asked(&["enable", "rev", "--project", "ec"]), None);
        assert_eq!(
            asked(&[
                "client",
                "rev",
                "google",
                "--project",
                "ec",
                "--client-id",
                "i"
            ]),
            Some(What::Client {
                bot: "rev".into(),
                connector: "google".into(),
                client_id: "i".into()
            })
        );
        assert_eq!(asked(&["client", "rev", "google", "--project", "ec"]), None);
        assert_eq!(
            asked(&["login", "rev", "slack", "--project", "ec", "--finish"]),
            Some(What::Login {
                bot: "rev".into(),
                connector: "slack".into(),
                finish: true
            })
        );
        assert_eq!(
            asked(&["login", "rev", "slack", "--project", "ec", "--bogus"]),
            None
        );
    }

    #[test]
    fn the_headers_command_needs_no_project_and_the_others_do() {
        assert_eq!(
            asked(&["headers", "b1", "slack"]),
            Some(What::Headers("b1".into(), "slack".into()))
        );
    }

    #[test]
    fn what_an_agent_runs_names_where_the_sign_ins_are_kept_and_needs_no_project() {
        let parsed = |words: &[&str]| {
            let args: Vec<String> = words.iter().map(|w| w.to_string()).collect();
            parse(&args)
        };
        let headers = parsed(&["headers", "b1", "slack", "--root", "/d"]).unwrap();
        assert_eq!(headers.root.as_deref(), Some(std::path::Path::new("/d")));
        let proxy = parsed(&["proxy", "b1", "google", "google_gmail", "--root", "/d"]).unwrap();
        assert_eq!(
            proxy.what,
            What::Proxy("b1".into(), "google".into(), "google_gmail".into())
        );
        assert!(parsed(&["proxy", "b1", "google"]).is_none());
        assert!(parsed(&["list", "b1", "--project", "p", "--root", "/d"]).is_none());
    }

    #[test]
    fn a_proxy_takes_how_long_it_waits_for_an_approval_and_may_serve_the_session_it_runs_in() {
        let parsed = |words: &[&str]| {
            let args: Vec<String> = words.iter().map(|w| w.to_string()).collect();
            parse(&args)
        };
        let bot = parsed(&["proxy", "b1", "google", "google_gmail", "--patience", "840"]).unwrap();
        assert_eq!(bot.patience, Some(840));
        let session = parsed(&["proxy", "--session", "google_drive", "--patience", "150"]).unwrap();
        assert_eq!(session.what, What::SessionProxy("google_drive".into()));
        assert_eq!(session.patience, Some(150));
        assert_eq!(
            parsed(&["proxy", "--session", "slack"]).unwrap().patience,
            None
        );
        for refused in [
            &["proxy", "--session", "b1", "google", "google_gmail"][..],
            &["proxy", "--session"],
            &["proxy", "b1", "google", "google_gmail", "--patience", "0"],
            &[
                "proxy",
                "b1",
                "google",
                "google_gmail",
                "--patience",
                "soon",
            ],
            &["headers", "b1", "slack", "--patience", "9"],
        ] {
            assert!(parsed(refused).is_none(), "{refused:?}");
        }
    }

    #[test]
    fn only_a_secret_and_a_redirected_address_are_read_from_standard_input() {
        let reads = |words: &[&str]| {
            let args: Vec<String> = words.iter().map(|w| w.to_string()).collect();
            parse(&args).unwrap().what.reads_input()
        };
        assert!(reads(&[
            "client",
            "b",
            "slack",
            "--project",
            "p",
            "--client-id",
            "i"
        ]));
        assert!(reads(&[
            "login",
            "b",
            "slack",
            "--project",
            "p",
            "--finish"
        ]));
        assert!(!reads(&["login", "b", "slack", "--project", "p"]));
        assert!(!reads(&["list", "b", "--project", "p"]));
    }
}
