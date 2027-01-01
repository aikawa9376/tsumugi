//! `tsumugi bot`: keep the bots of a project and open their Home Chats,
//! through the running work host that keeps them.

use std::io::Read;

use serde_json::json;
use tsumugi_model::bot::Bot;

use tsumugi_protocol::McpServerView;

use crate::bots::slack::{Action as Slack, Tokens};
use crate::command::Output;
use crate::delegation::Error;
use crate::delegation::store::BotChange;
use crate::watch::Watched;

pub(crate) const USAGE: &str = "usage: tsumugi bot <list | roles | show <bot> | create --name <name> [--description <text>] [--role <role>] [--profile <profile>] [--model <model>] [--effort <effort>] | edit <bot> [--name <name>] [--description <text>] [--role <role> | --no-role] [--profile <profile> | --default-profile] [--model <model> | --default-model] [--effort <effort> | --default-effort] [--cross-project-read | --no-cross-project-read] | delete <bot> | chat <bot> [--new] | tidy <bot> [--last | --on | --off | --new-chat | --keep-chat] | prompt <bot-id> [--slack-reply] | reply-draft <bot-id> --session <session-id> --reference <reference> [--slack-reply] | refresh-pull-request <bot-id> --url <pull-request-url> | slack <status|set|remove|on|off|allow|ignore|revoke|auto-reply> <bot> [member|on|off] | connector … | mcp <list <bot> | on <bot> <server> | off <bot> <server>>> --project <project> [--json] [--instance <name>]";

#[derive(Debug, PartialEq, Eq)]
struct Asked {
    json: bool,
    project: String,
    what: What,
}

#[derive(Debug, PartialEq, Eq)]
enum What {
    Slack(String, SlackCommand),
    List,
    Roles,
    Show(String),
    /// The user's MCP servers for selected bots, and which the bot has on.
    Mcp(String),
    SetMcp {
        bot: String,
        server: String,
        on: bool,
    },
    Create {
        name: String,
        description: Option<String>,
        role: Option<String>,
        profile: Option<String>,
        model: Option<String>,
        effort: Option<String>,
    },
    Edit(String, BotChange),
    Delete(String),
    Chat {
        bot: String,
        fresh: bool,
        /// End a Home Chat that waits for the user to open the new one.
        force: bool,
    },
    /// Tidy the bot's memory now, show what the last tidy changed, or turn
    /// its nightly tidy on or off.
    Tidy {
        bot: String,
        mode: Tidying,
    },
    Prompt {
        bot: String,
        slack_reply: bool,
    },
    RefreshPullRequest {
        bot: String,
        pull: tsumugi_model::github::PullKey,
    },
    ReplyDraft {
        bot: String,
        session: String,
        reference: String,
        slack_reply: bool,
    },
}

/// What `tidy` does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tidying {
    Now,
    Last,
    Nightly(bool),
    /// Whether a tidy that ended well is followed by a new Home Chat.
    NewChat(bool),
}

#[derive(Debug, PartialEq, Eq)]
enum SlackCommand {
    Set,
    Apply(Slack),
}

// Ask::Run includes its input in Debug. Send only the random basename of a
// one-use private file and keep its lifetime tied to the invoking CLI.
fn stage_slack(dir: &std::path::Path, reader: impl Read) -> Result<tempfile::TempPath, Error> {
    use std::io::Write;
    let mut text = String::new();
    reader
        .take(16385)
        .read_to_string(&mut text)
        .map_err(|_| Error::storage("Cannot read Slack tokens"))?;
    Tokens::parse(&text)?;
    crate::connectors::private_dir(dir).map_err(Error::storage)?;
    let mut file = tempfile::Builder::new()
        .prefix("slack-")
        .rand_bytes(24)
        .tempfile_in(dir)
        .map_err(Error::storage)?;
    file.write_all(text.as_bytes()).map_err(Error::storage)?;
    Ok(file.into_temp_path())
}

fn take_slack(dir: &std::path::Path, name: &str) -> Result<Tokens, Error> {
    if !name
        .strip_prefix("slack-")
        .is_some_and(|s| s.len() == 24 && s.bytes().all(|b| b.is_ascii_alphanumeric()))
    {
        return Err(Error::storage("Missing Slack token handoff"));
    }
    let path = dir.join(name);
    let text = std::fs::read_to_string(&path)
        .map_err(|_| Error::storage("Cannot read Slack token handoff"))?;
    std::fs::remove_file(path).map_err(Error::storage)?;
    Tokens::parse(&text)
}

fn parse(args: &[String]) -> Option<Asked> {
    let (verb, mut rest) = args.split_first()?;
    let (mut json, mut fresh, mut force) = (false, false, false);
    let mut tidying: Option<Tidying> = None;
    let mut slack_reply = false;
    let mut project = None;
    let (mut session, mut reference) = (None, None);
    let mut pull_url = None;
    let (mut name, mut description) = (None, None);
    let mut role: Option<Option<String>> = None;
    let (mut profile, mut model): (Option<Option<String>>, Option<Option<String>>) = (None, None);
    let mut effort: Option<Option<String>> = None;
    let mut cross_project_read = None;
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
            ("create" | "edit", "--name") if name.is_none() => name = Some(value()?),
            ("create" | "edit", "--description") if description.is_none() => {
                description = Some(value()?);
            }
            ("create" | "edit", "--role") if role.is_none() => role = Some(Some(value()?)),
            ("edit", "--no-role") if role.is_none() => role = Some(None),
            ("create" | "edit", "--profile") if profile.is_none() => {
                profile = Some(Some(value()?));
            }
            ("create" | "edit", "--model") if model.is_none() => model = Some(Some(value()?)),
            ("create" | "edit", "--effort") if effort.is_none() => effort = Some(Some(value()?)),
            ("edit", "--default-effort") if effort.is_none() => effort = Some(None),
            ("edit", "--default-profile") if profile.is_none() => profile = Some(None),
            ("edit", "--default-model") if model.is_none() => model = Some(None),
            ("edit", "--cross-project-read") if cross_project_read.is_none() => {
                cross_project_read = Some(true);
            }
            ("edit", "--no-cross-project-read") if cross_project_read.is_none() => {
                cross_project_read = Some(false);
            }
            ("chat", "--new") if !fresh => fresh = true,
            ("chat", "--force") if !force => force = true,
            ("tidy", "--last") if tidying.is_none() => tidying = Some(Tidying::Last),
            ("tidy", "--on") if tidying.is_none() => tidying = Some(Tidying::Nightly(true)),
            ("tidy", "--off") if tidying.is_none() => tidying = Some(Tidying::Nightly(false)),
            ("tidy", "--new-chat") if tidying.is_none() => tidying = Some(Tidying::NewChat(true)),
            ("tidy", "--keep-chat") if tidying.is_none() => tidying = Some(Tidying::NewChat(false)),
            ("refresh-pull-request", "--url") if pull_url.is_none() => pull_url = Some(value()?),
            ("reply-draft", "--session") if session.is_none() => session = Some(value()?),
            ("reply-draft", "--reference") if reference.is_none() => reference = Some(value()?),
            ("prompt" | "reply-draft", "--slack-reply") if !slack_reply => slack_reply = true,
            (_, flag) if flag.starts_with("--") => return None,
            (_, word) => words.push(word.to_owned()),
        }
    }
    let what = match (verb.as_str(), words.as_slice()) {
        ("list", []) => What::List,
        ("roles", []) => What::Roles,
        ("show", [bot]) => What::Show(bot.clone()),
        ("mcp", [verb, bot]) if verb == "list" => What::Mcp(bot.clone()),
        ("mcp", [verb, bot, server]) => What::SetMcp {
            bot: bot.clone(),
            server: server.clone(),
            on: match verb.as_str() {
                "on" | "enable" => true,
                "off" | "disable" => false,
                _ => return None,
            },
        },
        ("create", []) => What::Create {
            name: name?,
            description,
            role: role.flatten(),
            profile: profile.flatten(),
            model: model.flatten(),
            effort: effort.flatten(),
        },
        ("edit", [bot])
            if name.is_some()
                || description.is_some()
                || role.is_some()
                || profile.is_some()
                || model.is_some()
                || effort.is_some()
                || cross_project_read.is_some() =>
        {
            What::Edit(
                bot.clone(),
                BotChange {
                    name,
                    description,
                    role,
                    profile,
                    model,
                    effort,
                    cross_project_read,
                },
            )
        }
        ("delete", [bot]) => What::Delete(bot.clone()),
        ("chat", [_]) if force && !fresh => return None,
        ("chat", [bot]) => What::Chat {
            bot: bot.clone(),
            fresh,
            force,
        },
        ("tidy", [bot]) => What::Tidy {
            bot: bot.clone(),
            mode: tidying.unwrap_or(Tidying::Now),
        },
        ("slack", [verb, bot, rest @ ..]) => What::Slack(
            bot.clone(),
            match (verb.as_str(), rest) {
                ("set", []) => SlackCommand::Set,
                _ => SlackCommand::Apply(match (verb.as_str(), rest) {
                    ("status", []) => Slack::Status,
                    ("remove", []) => Slack::Remove,
                    ("on" | "off", []) => Slack::Enabled(verb == "on"),
                    ("allow", [u]) => Slack::Allow(u.clone()),
                    ("ignore", [u]) => Slack::Ignore(u.clone()),
                    ("revoke", [u]) => Slack::Revoke(u.clone()),
                    ("auto-reply", [v]) if v == "on" || v == "off" => Slack::AutoReply(v == "on"),
                    _ => return None,
                }),
            },
        ),
        ("prompt", [bot]) => What::Prompt {
            bot: bot.clone(),
            slack_reply,
        },
        ("refresh-pull-request", [bot]) => What::RefreshPullRequest {
            bot: bot.clone(),
            pull: tsumugi_vcs::github::pull_key_from_url(&pull_url?).ok()?,
        },
        ("reply-draft", [bot]) => What::ReplyDraft {
            bot: bot.clone(),
            session: session?,
            reference: reference?,
            slack_reply,
        },
        _ => return None,
    };
    Some(Asked {
        json,
        project: project?,
        what,
    })
}

/// `tsumugi bot <args>`. Returns the process exit code.
pub fn cli(args: &[String]) -> i32 {
    if let Some((verb, rest)) = args.split_first()
        && verb == "connector"
    {
        return crate::bot_connector_cli::cli(rest, args);
    }
    let Some(parsed) = parse(args) else {
        eprintln!("{USAGE}");
        return 2;
    };
    if let What::RefreshPullRequest { bot, pull } = parsed.what {
        return refresh_pull_request(
            parsed.json,
            tsumugi_protocol::Ask::RefreshPullRequestComments {
                project: parsed.project,
                bot,
                pull,
            },
        );
    }
    let ticket;
    let input = if matches!(parsed.what, What::Slack(_, SlackCommand::Set)) {
        ticket = match stage_slack(
            &crate::connectors::root().join(".handoff"),
            std::io::stdin(),
        ) {
            Ok(t) => t,
            Err(e) => {
                eprintln!("{}", e.message);
                return 2;
            }
        };
        Some(ticket.file_name().unwrap().to_string_lossy().into_owned())
    } else if matches!(parsed.what, What::Prompt { .. }) {
        let mut text = String::new();
        let input = std::io::stdin()
            .take(crate::bots::MAX_MESSAGE as u64 + 1)
            .read_to_string(&mut text);
        if input.is_err() || text.len() > crate::bots::MAX_MESSAGE {
            eprintln!("Supply a UTF-8 message of up to 16 KiB on standard input");
            return 2;
        }
        Some(text)
    } else {
        None
    };
    let mut ask = vec!["bot".to_owned()];
    ask.extend(args.iter().cloned());
    crate::work_host::run_command(ask, input)
}

fn refresh_pull_request(as_json: bool, ask: tsumugi_protocol::Ask) -> i32 {
    use tsumugi_protocol::Answer;

    let answer = crate::cli::block_on(crate::work_host::asked(&crate::work_host::socket(), ask))
        .map_err(|error| error.to_string())
        .and_then(|answer| answer);
    match answer {
        Ok(Answer::Done) => {
            if as_json {
                println!("{}", json!({"ok": true, "result": {}}));
            }
            0
        }
        Ok(Answer::Failed { text }) | Err(text) => {
            if as_json {
                println!("{}", json!({"ok": false, "error": {"message": text}}));
            } else {
                eprintln!("tsumugi: {text}");
            }
            1
        }
        Ok(answer) => {
            eprintln!("tsumugi: the work host answered {answer:?}");
            1
        }
    }
}

/// `tsumugi bot <args>` as the work host runs it.
pub(crate) async fn run(watched: &Watched, args: &[String], input: Option<String>) -> Output {
    if let Some((verb, rest)) = args.split_first()
        && verb == "connector"
    {
        return crate::bot_connector_cli::run(watched, rest, input).await;
    }
    let Some(asked) = parse(args) else {
        return Output {
            wrote: Err(USAGE.into()),
            code: 2,
            effects_possible: false,
        };
    };
    let effects_possible = !matches!(
        asked.what,
        What::List
            | What::Slack(_, SlackCommand::Apply(Slack::Status))
            | What::Roles
            | What::Show(_)
            | What::Mcp(_)
            | What::ReplyDraft { .. }
            | What::Tidy {
                mode: Tidying::Last,
                ..
            }
    );
    let json = asked.json;
    match carry_out(watched, asked.project, asked.what, input).await {
        Ok(shown) => Output {
            wrote: Ok(render(&shown, json)),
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

enum Shown {
    Slack(crate::bots::slack::State),
    All(Vec<Bot>),
    Roles,
    One(Bot),
    /// A bot with its schedules and the names of its MCP servers that are
    /// still kept for selected bots.
    Detail(Bot, Vec<tsumugi_model::Schedule>, Vec<String>),
    /// The servers for selected bots, with the bot that may have them on.
    Mcp(Bot, Vec<McpServerView>),
    Gone(Bot),
    Chat(Bot, crate::bots::Chat),
    /// A new Home Chat is reserved for the end of the one running's turn.
    Reserved(Bot),
    Prompt(crate::bots::Delivered),
    ReplyDraft(Option<String>),
    /// A tidy started, as the session it is.
    Tidy(Bot, tsumugi_model::SessionCode),
    /// How the last tidy ended, and what it changed.
    TidyLast(Bot, Option<(crate::bots::tidy::Last, String)>),
    /// Whether the nightly tidy is on now.
    Nightly(Bot, bool),
    /// Whether a tidy is followed by a new Home Chat now.
    NewChat(Bot, bool),
}

async fn carry_out(
    watched: &Watched,
    project: String,
    what: What,
    input: Option<String>,
) -> Result<Shown, Error> {
    use crate::bots;
    use crate::bots::chat::NewChat;
    use crate::delegation::Code;
    use crate::delegation::app::{root, with_store};
    let refused = |message| Error::new(Code::Refused, message);
    if crate::remote::active()
        && matches!(
            what,
            What::Slack(..) | What::Prompt { .. } | What::ReplyDraft { .. }
        )
    {
        return Err(refused(
            "Use the bot integration command on the work machine".into(),
        ));
    }
    Ok(match what {
        What::Slack(selector, cmd) => {
            let bot = bots::named(project, selector).await?;
            let action = match cmd {
                SlackCommand::Set => Slack::Set(take_slack(
                    &crate::connectors::root().join(".handoff"),
                    input.as_deref().unwrap_or_default(),
                )?),
                SlackCommand::Apply(action) => action,
            };
            Shown::Slack(bots::slack::apply(watched, bot.project, bot.id, action).await?)
        }
        What::RefreshPullRequest { .. } => {
            return Err(Error::new(
                crate::delegation::Code::Refused,
                "The review bridge must use the local refresh command",
            ));
        }
        What::List => {
            let mut found = with_store(&root(), move |store| store.project_named(&project)).await?;
            bots::homed(&mut found, &crate::projects::projects_root());
            Shown::All(found.bots)
        }
        What::Roles => Shown::Roles,
        What::Show(bot) => {
            let bot = bots::named(project, bot).await?;
            let id = bot.id.clone();
            let now = tsumugi_model::time::now_ms();
            let schedules = with_store(&root(), move |store| {
                Ok(crate::schedules::listed(store, now)?
                    .into_iter()
                    .filter(|s| s.target.bot_mode(&id).is_some())
                    .collect())
            })
            .await?;
            let granted = selected_bots_servers()
                .await?
                .into_iter()
                .filter(|view| bot.mcp_servers.contains(&view.server.id))
                .map(|view| view.server.name)
                .collect();
            Shown::Detail(bot, schedules, granted)
        }
        What::Mcp(bot) => {
            let bot = bots::named(project, bot).await?;
            Shown::Mcp(bot, selected_bots_servers().await?)
        }
        What::SetMcp { bot, server, on } => {
            let found = bots::named(project, bot).await?;
            let servers = selected_bots_servers().await?;
            // By name or id; turning off an id that is gone still works.
            let id = servers
                .iter()
                .find(|view| view.server.name == server || view.server.id == server)
                .map(|view| view.server.id.clone());
            let id = match id {
                Some(id) => id,
                None if !on => server,
                None => {
                    return Err(Error::new(
                        Code::Invalid,
                        format!("No server for selected bots is called {server}"),
                    ));
                }
            };
            let changed = bots::set_mcp_server(watched, found.id, id, on).await?;
            Shown::Mcp(changed, servers)
        }
        What::Create {
            name,
            description,
            role,
            profile,
            model,
            effort,
        } => Shown::One(
            bots::create(
                watched,
                tsumugi_model::SessionId::new().to_string(),
                project,
                name,
                description.unwrap_or_default(),
                role,
                profile,
                model,
                effort,
            )
            .await?,
        ),
        What::Edit(bot, change) => {
            let found = bots::named(project, bot).await?;
            Shown::One(bots::change(watched, found.id, change).await?)
        }
        What::Delete(bot) => {
            let found = bots::named(project, bot).await?;
            Shown::Gone(bots::delete(watched, found.id).await?)
        }
        What::Chat { bot, fresh, force } => {
            let found = bots::named(project, bot).await?;
            if !fresh {
                let opened = bots::open_chat(watched, found.id.clone(), false, None).await?;
                return Ok(Shown::Chat(found, opened.chat));
            }
            match bots::chat::new_chat(watched, found.id.clone(), None, force).await? {
                NewChat::Opened(opened) => Shown::Chat(found, opened.chat),
                NewChat::Reserved => Shown::Reserved(found),
                NewChat::Waits(what) => {
                    return Err(Error::new(
                        Code::Refused,
                        format!(
                            "{}'s Home Chat waits for {what}, so it was left as it is; answer it, or pass --force to end it anyway",
                            found.name
                        ),
                    ));
                }
            }
        }
        What::Tidy { bot, mode } => {
            let found = bots::named(project, bot).await?;
            match mode {
                Tidying::Now => {
                    let chat = bots::tidy::start(watched, found.id.clone(), None, false).await?;
                    Shown::Tidy(found, chat.code)
                }
                Tidying::Last => {
                    let last = bots::tidy::last(&found)
                        .map(|last| (last, bots::tidy::last_diff(&found).unwrap_or_default()));
                    Shown::TidyLast(found, last)
                }
                Tidying::Nightly(on) => {
                    let id = found.clone();
                    with_store(&root(), move |store| {
                        bots::tidy::set_nightly(store, &id, on, tsumugi_model::time::now_ms())
                    })
                    .await?;
                    crate::schedules::publish(watched)
                        .await
                        .map_err(Error::storage)?;
                    Shown::Nightly(found, on)
                }
                Tidying::NewChat(on) => {
                    bots::set_new_chat(found.id.clone(), on).await?;
                    Shown::NewChat(found, on)
                }
            }
        }
        What::Prompt { bot, slack_reply } => Shown::Prompt(
            bots::prompt(
                watched,
                project,
                bot,
                &input.unwrap_or_default(),
                slack_reply,
                async || Ok(()),
            )
            .await
            .map_err(refused)?,
        ),
        What::ReplyDraft {
            bot,
            session,
            reference,
            slack_reply,
        } => Shown::ReplyDraft(
            bots::draft(watched, project, bot, &session, reference, slack_reply)
                .await
                .map_err(refused)?,
        ),
    })
}

async fn selected_bots_servers() -> Result<Vec<McpServerView>, Error> {
    tokio::task::spawn_blocking(|| {
        crate::mcp_servers::for_selected_bots(&crate::mcp_servers::root())
    })
    .await
    .map_err(Error::storage)?
    .map_err(Error::storage)
}

fn mcp_rows(bot: &Bot, servers: &[McpServerView]) -> Vec<serde_json::Value> {
    let agent = crate::bots::agent_of(bot);
    servers
        .iter()
        .map(|view| {
            json!({
                "id": view.server.id,
                "name": view.server.name,
                "enabled": bot.mcp_servers.contains(&view.server.id),
                "holds": view.holds(agent).iter().map(|hold| hold.label()).collect::<Vec<_>>(),
            })
        })
        .collect()
}

fn mcp_text(bot: &Bot, servers: &[McpServerView]) -> String {
    if servers.is_empty() {
        return "No MCP server is kept for selected bots".into();
    }
    let agent = crate::bots::agent_of(bot);
    servers
        .iter()
        .map(|view| {
            let holds: Vec<_> = view.holds(agent).iter().map(|hold| hold.label()).collect();
            let on = if bot.mcp_servers.contains(&view.server.id) {
                "on"
            } else {
                "off"
            };
            let note = if holds.is_empty() {
                String::new()
            } else {
                format!("  ({})", holds.join(", "))
            };
            format!("{:<32} {on:<3}{note}", view.server.name)
                .trim_end()
                .to_owned()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn render(shown: &Shown, json: bool) -> String {
    use crate::bots::{Chat, view};
    if json {
        let result = match shown {
            Shown::All(all) => json!({"bots": all.iter().map(view).collect::<Vec<_>>()}),
            Shown::Roles => json!({"roles": roles_view()}),
            Shown::One(bot) => json!({"bot": view(bot)}),
            Shown::Detail(bot, schedules, servers) => json!({
                "bot": view(bot),
                "schedules": schedules.iter().map(crate::schedules::view).collect::<Vec<_>>(),
                "mcp_servers": servers,
            }),
            Shown::Mcp(bot, servers) => json!({"servers": mcp_rows(bot, servers)}),
            Shown::Gone(bot) => json!({"deleted": view(bot)}),
            Shown::Chat(bot, chat) => json!({"bot": view(bot), "chat": chat.word()}),
            Shown::Reserved(bot) => json!({"bot": view(bot), "chat": "reserved"}),
            Shown::Slack(s) => json!(s),
            Shown::Prompt(delivery) => json!(delivery),
            Shown::ReplyDraft(text) => json!({"text": text}),
            Shown::Tidy(bot, code) => json!({"bot": view(bot), "tidy": {"code": code}}),
            Shown::TidyLast(bot, last) => json!({
                "bot": view(bot),
                "last": last.as_ref().map(|(last, diff)| json!({
                    "started_ms": last.started_ms,
                    "ended_ms": last.ended_ms,
                    "changed": last.changed,
                    "soul_restored": last.soul_restored,
                    "chat_switched_ms": last.chat_switched_ms,
                    "chat_left": last.chat_left,
                    "chat_ended": last.chat_ended,
                    "diff": diff,
                })),
            }),
            Shown::Nightly(bot, on) => json!({"bot": view(bot), "nightly_tidy": on}),
            Shown::NewChat(bot, on) => json!({"bot": view(bot), "new_chat_after_tidy": on}),
        };
        return json!({"ok": true, "result": result}).to_string();
    }
    match shown {
        Shown::All(all) if all.is_empty() => "No bots".into(),
        Shown::All(all) => all.iter().map(line).collect::<Vec<_>>().join("\n"),
        Shown::Roles => tsumugi_model::bot::roles()
            .iter()
            .map(|role| format!("{}  {}", role.id, role.description))
            .collect::<Vec<_>>()
            .join("\n"),
        Shown::One(bot) => detail(bot),
        Shown::Mcp(bot, servers) => mcp_text(bot, servers),
        Shown::Detail(bot, schedules, servers) => {
            let mut text = detail(bot);
            if !servers.is_empty() {
                text.push_str(&format!("\nMCP servers: {}", servers.join(", ")));
            }
            if !schedules.is_empty() {
                text.push_str("\n\nSchedules");
                for schedule in schedules {
                    text.push('\n');
                    text.push_str(&crate::schedule_cli::line(schedule, Some(&bot.name)));
                }
            }
            text
        }
        Shown::Gone(bot) => format!("Deleted {} and its home", bot.name),
        Shown::Chat(bot, Chat::Running(_)) => format!("{}'s Home Chat runs already", bot.name),
        Shown::Chat(bot, Chat::Resume(_)) => format!("Resumed {}'s Home Chat", bot.name),
        Shown::Chat(bot, Chat::Start) => format!("Started a Home Chat of {}", bot.name),
        Shown::Reserved(bot) => format!(
            "{}'s Home Chat is in a turn: reserved, it switches to a new one when the turn ends",
            bot.name
        ),
        Shown::Slack(s) => serde_json::to_string_pretty(s).unwrap(),
        Shown::Prompt(delivery) => format!(
            "Sent to {} (reference {})",
            delivery.code, delivery.reference
        ),
        Shown::ReplyDraft(text) => text.clone().unwrap_or_else(|| "No reply available".into()),
        Shown::Tidy(bot, code) => {
            format!("Started tidying {}'s memory in session {code}", bot.name)
        }
        Shown::TidyLast(bot, None) => format!("{} has not been tidied yet", bot.name),
        Shown::TidyLast(bot, Some((last, diff))) => {
            let mut text = format!(
                "The last tidy of {}'s memory {}",
                bot.name,
                if last.changed {
                    "changed it:"
                } else {
                    "changed nothing"
                }
            );
            if last.soul_restored {
                text.push_str("\nIt changed SOUL.md, which was put back.");
            }
            if last.chat_ended {
                text.push_str("\nThe Home Chat ended.");
            } else if last.chat_switched_ms.is_some() {
                text.push_str("\nThe Home Chat was switched to a new one after it.");
            } else if last.chat_left {
                text.push_str("\nThe Home Chat was busy, waiting or received input, so it was left as it was.");
            }
            if !diff.is_empty() {
                text.push('\n');
                text.push_str(diff.trim_end());
            }
            text
        }
        Shown::Nightly(bot, true) => format!("{}'s memory is tidied each night", bot.name),
        Shown::Nightly(bot, false) => {
            format!("{}'s memory is no longer tidied each night", bot.name)
        }
        Shown::NewChat(bot, true) => {
            format!("{} moves to a new Home Chat after each tidy", bot.name)
        }
        Shown::NewChat(bot, false) => {
            format!("{} keeps its Home Chat after a tidy", bot.name)
        }
    }
}

fn roles_view() -> Vec<serde_json::Value> {
    tsumugi_model::bot::roles()
        .iter()
        .map(|r| json!({"id": r.id, "name": r.name, "description": r.description}))
        .collect()
}

fn launch(bot: &Bot) -> String {
    let profile = bot.profile.as_deref().unwrap_or("default profile");
    match &bot.model {
        Some(model) => format!("{profile}:{model}"),
        None => profile.to_owned(),
    }
}

fn line(bot: &Bot) -> String {
    format!(
        "{}  {}{}  [{}]",
        &bot.id[..bot.id.len().min(8)],
        bot.name,
        bot.role
            .as_deref()
            .map(|role| format!(" ({role})"))
            .unwrap_or_default(),
        launch(bot)
    )
}

fn detail(bot: &Bot) -> String {
    let mut text = format!("{}\nid: {}\nstarts as: {}", bot.name, bot.id, launch(bot));
    if let Some(role) = &bot.role {
        text.push_str(&format!("\nrole: {role}"));
    }
    if !bot.description.is_empty() {
        text.push_str(&format!("\n\n{}", bot.description));
    }
    text.push_str(&format!(
        "\n\nsoul: {}\nmemory: {}",
        bot.soul().display(),
        bot.memory().display()
    ));
    if !bot.connectors.is_empty() {
        text.push_str(&format!("\nconnectors: {}", bot.connectors.join(", ")));
    }
    if bot.cross_project_read {
        text.push_str("\nreads all projects' progress");
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(words: &[&str]) -> Option<What> {
        let args: Vec<String> = words.iter().map(|w| w.to_string()).collect();
        parse(&args).map(|asked| asked.what)
    }

    #[test]
    fn the_mcp_verbs_take_a_bot_and_for_a_switch_a_server() {
        let of = |words: &[&str]| asked(&[words, &["--project", "p"]].concat());
        assert_eq!(of(&["mcp", "list", "rev"]), Some(What::Mcp("rev".into())));
        for (verb, on) in [("on", true), ("enable", true), ("off", false)] {
            assert_eq!(
                of(&["mcp", verb, "rev", "linear"]),
                Some(What::SetMcp {
                    bot: "rev".into(),
                    server: "linear".into(),
                    on,
                })
            );
        }
        assert_eq!(of(&["mcp", "toggle", "rev", "linear"]), None);
        assert_eq!(of(&["mcp", "on", "rev"]), None);
        assert_eq!(asked(&["mcp", "list", "rev"]), None);
    }

    #[test]
    fn each_verb_takes_what_it_names_and_a_project() {
        assert_eq!(asked(&["list", "--project", "ec"]), Some(What::List));
        assert_eq!(asked(&["list"]), None, "a bot is always of a project");
        assert_eq!(
            asked(&["show", "rev", "--project", "ec"]),
            Some(What::Show("rev".into()))
        );
        assert_eq!(
            asked(&[
                "create",
                "--project",
                "ec",
                "--name",
                "Reviewer",
                "--profile",
                "claude",
                "--model",
                "opus"
            ]),
            Some(What::Create {
                name: "Reviewer".into(),
                description: None,
                role: None,
                profile: Some("claude".into()),
                model: Some("opus".into()),
                effort: None
            })
        );
        assert_eq!(asked(&["create", "--project", "ec"]), None);
        assert_eq!(asked(&["edit", "rev", "--project", "ec"]), None);
        assert_eq!(
            asked(&["edit", "rev", "--project", "ec", "--default-profile"]),
            Some(What::Edit(
                "rev".into(),
                BotChange {
                    profile: Some(None),
                    ..Default::default()
                }
            ))
        );
        for (flag, on) in [
            ("--cross-project-read", true),
            ("--no-cross-project-read", false),
        ] {
            assert_eq!(
                asked(&["edit", "rev", "--project", "ec", flag]),
                Some(What::Edit(
                    "rev".into(),
                    BotChange {
                        cross_project_read: Some(on),
                        ..Default::default()
                    }
                ))
            );
        }
        assert_eq!(
            asked(&["delete", "rev", "--project", "ec"]),
            Some(What::Delete("rev".into()))
        );
        assert_eq!(
            asked(&["chat", "rev", "--project", "ec", "--new"]),
            Some(What::Chat {
                bot: "rev".into(),
                fresh: true,
                force: false,
            })
        );
        assert_eq!(
            asked(&["chat", "rev", "--project", "ec", "--new", "--force"]),
            Some(What::Chat {
                bot: "rev".into(),
                fresh: true,
                force: true,
            })
        );
        assert_eq!(
            asked(&["chat", "rev", "--project", "ec", "--force"]),
            None,
            "--force ends a Home Chat for a new one, so it needs --new"
        );
        assert_eq!(asked(&["create", "--project", "ec", "--new"]), None);
        assert_eq!(
            asked(&["prompt", "rev", "--project", "ec", "--slack-reply"]),
            Some(What::Prompt {
                bot: "rev".into(),
                slack_reply: true,
            })
        );
        assert_eq!(
            asked(&[
                "reply-draft",
                "rev",
                "--project",
                "ec",
                "--session",
                "abc",
                "--reference",
                "reference",
                "--slack-reply",
            ]),
            Some(What::ReplyDraft {
                bot: "rev".into(),
                session: "abc".into(),
                reference: "reference".into(),
                slack_reply: true,
            })
        );
        assert_eq!(
            asked(&["chat", "rev", "--project", "ec", "--slack-reply"]),
            None
        );
        assert_eq!(asked(&["frobnicate", "--project", "ec"]), None);
    }

    #[test]
    fn a_bot_s_effort_is_set_or_returned_to_the_default_from_the_command_line() {
        let create = asked(&[
            "create",
            "--project",
            "ec",
            "--name",
            "R",
            "--effort",
            "high",
        ]);
        assert!(matches!(
            create,
            Some(What::Create { effort: Some(ref e), .. }) if e == "high"
        ));
        let change = |flag: &[&str]| {
            let mut words = vec!["edit", "rev", "--project", "ec"];
            words.extend(flag);
            asked(&words)
        };
        assert_eq!(
            change(&["--effort", "max"]),
            Some(What::Edit(
                "rev".into(),
                BotChange {
                    effort: Some(Some("max".into())),
                    ..Default::default()
                }
            ))
        );
        assert_eq!(
            change(&["--default-effort"]),
            Some(What::Edit(
                "rev".into(),
                BotChange {
                    effort: Some(None),
                    ..Default::default()
                }
            ))
        );
    }

    #[test]
    fn a_bot_is_made_and_changed_with_a_role_from_the_command_line() {
        assert_eq!(asked(&["roles", "--project", "ec"]), Some(What::Roles));
        assert_eq!(
            asked(&[
                "create",
                "--project",
                "ec",
                "--name",
                "R",
                "--role",
                "reviewer"
            ]),
            Some(What::Create {
                name: "R".into(),
                description: None,
                role: Some("reviewer".into()),
                profile: None,
                model: None,
                effort: None,
            })
        );
        assert_eq!(
            asked(&["edit", "rev", "--project", "ec", "--role", "ops"]),
            Some(What::Edit(
                "rev".into(),
                BotChange {
                    role: Some(Some("ops".into())),
                    ..Default::default()
                }
            ))
        );
        assert_eq!(
            asked(&["edit", "rev", "--project", "ec", "--no-role"]),
            Some(What::Edit(
                "rev".into(),
                BotChange {
                    role: Some(None),
                    ..Default::default()
                }
            ))
        );
        assert_eq!(
            asked(&["create", "--project", "ec", "--name", "R", "--no-role"]),
            None
        );
        assert_eq!(
            asked(&["edit", "rev", "--project", "ec", "--role", "a", "--no-role"]),
            None
        );
    }

    #[test]
    fn the_role_is_shown_in_a_bot_s_listing() {
        let bot = Bot {
            id: "0123456789abcdef".into(),
            project: "p1".into(),
            name: "Reviewer".into(),
            description: String::new(),
            role: Some("reviewer".into()),
            connectors: Vec::new(),
            mcp_servers: Vec::new(),
            picture: None,
            cross_project_read: false,
            profile: None,
            model: None,
            effort: None,
            home: "/h".into(),
        };
        assert_eq!(
            line(&bot),
            "01234567  Reviewer (reviewer)  [default profile]"
        );
        assert!(detail(&bot).contains("role: reviewer"));
        let listed = render(&Shown::Roles, false);
        assert!(listed.contains("reviewer  Reviews changes"), "{listed}");
        let json: serde_json::Value =
            serde_json::from_str(&render(&Shown::One(bot), true)).unwrap();
        assert_eq!(json["result"]["bot"]["role"], "reviewer");
    }

    #[test]
    fn a_bot_is_shown_with_its_launch_and_files() {
        let bot = Bot {
            id: "0123456789abcdef".into(),
            project: "p1".into(),
            name: "Reviewer".into(),
            description: "Reviews".into(),
            role: None,
            profile: Some("claude".into()),
            model: Some("opus".into()),
            effort: None,
            connectors: Vec::new(),
            mcp_servers: Vec::new(),
            picture: None,
            cross_project_read: false,
            home: "/data/projects/p1/bots/0123456789abcdef".into(),
        };
        assert_eq!(line(&bot), "01234567  Reviewer  [claude:opus]");
        let shown = detail(&bot);
        assert!(shown.contains("Reviews"));
        assert!(shown.contains("/data/projects/p1/bots/0123456789abcdef/SOUL.md"));
        let json: serde_json::Value =
            serde_json::from_str(&render(&Shown::One(bot), true)).unwrap();
        assert_eq!(json["result"]["bot"]["name"], "Reviewer");
    }

    #[test]
    fn a_tidy_is_started_shown_or_turned_on_and_off() {
        let tidy = |mode| {
            Some(What::Tidy {
                bot: "rev".into(),
                mode,
            })
        };
        assert_eq!(
            asked(&["tidy", "rev", "--project", "ec"]),
            tidy(Tidying::Now)
        );
        assert_eq!(
            asked(&["tidy", "rev", "--project", "ec", "--last"]),
            tidy(Tidying::Last)
        );
        assert_eq!(
            asked(&["tidy", "rev", "--project", "ec", "--off"]),
            tidy(Tidying::Nightly(false))
        );
        assert_eq!(
            asked(&["tidy", "rev", "--project", "ec", "--on"]),
            tidy(Tidying::Nightly(true))
        );
        assert_eq!(
            asked(&["tidy", "rev", "--project", "ec", "--keep-chat"]),
            tidy(Tidying::NewChat(false))
        );
        assert_eq!(
            asked(&["tidy", "rev", "--project", "ec", "--new-chat"]),
            tidy(Tidying::NewChat(true))
        );
        assert_eq!(
            asked(&["tidy", "rev", "--project", "ec", "--on", "--off"]),
            None
        );
        assert_eq!(
            asked(&["tidy", "rev", "--project", "ec", "--on", "--keep-chat"]),
            None
        );
        assert_eq!(asked(&["chat", "rev", "--project", "ec", "--off"]), None);
    }

    #[test]
    fn bot_show_lists_its_schedules_beside_its_details() {
        use tsumugi_model::{BotScheduleMode, Cadence, Schedule, ScheduleTarget};
        let bot = Bot {
            id: "b1".into(),
            project: "p1".into(),
            name: "Reviewer".into(),
            description: String::new(),
            profile: None,
            model: None,
            effort: None,
            role: None,
            connectors: Vec::new(),
            mcp_servers: Vec::new(),
            picture: None,
            cross_project_read: false,
            home: "/h".into(),
        };
        let schedule = Schedule {
            id: "schedule".into(),
            number: 7,
            name: "Look around".into(),
            prompt: "look".into(),
            dir: Default::default(),
            profile: None,
            timezone: "UTC".into(),
            cadence: Cadence::Every { minutes: 30 },
            target: ScheduleTarget::Bot {
                bot: bot.id.clone(),
                mode: BotScheduleMode::Chat,
            },
            enabled: true,
            grace_minutes: 12,
            next_ms: None,
            last: None,
            held_ms: None,
        };
        let shown = Shown::Detail(bot, vec![schedule], vec!["linear".into()]);
        let text = render(&shown, false);
        assert!(
            text.contains("Reviewer") && text.contains("#7  enabled"),
            "{text}"
        );
        assert!(
            text.contains("Look around  -> bot Reviewer (chat)"),
            "{text}"
        );
        let json: serde_json::Value = serde_json::from_str(&render(&shown, true)).unwrap();
        assert_eq!(json["result"]["schedules"][0]["number"], 7);
        assert!(text.contains("MCP servers: linear"), "{text}");
        assert_eq!(json["result"]["mcp_servers"][0], "linear");
    }

    #[test]
    fn the_last_tidy_is_shown_with_what_it_changed() {
        let bot = Bot {
            id: "b1".into(),
            project: "p1".into(),
            name: "Reviewer".into(),
            description: String::new(),
            profile: None,
            model: None,
            effort: None,
            role: None,
            connectors: Vec::new(),
            mcp_servers: Vec::new(),
            picture: None,
            cross_project_read: false,
            home: "/h".into(),
        };
        let last = crate::bots::tidy::Last {
            started_ms: 1,
            ended_ms: 2,
            changed: true,
            soul_restored: true,
            chat_switched_ms: Some(3),
            chat_ended: false,
            chat_left: false,
        };
        let shown = render(
            &Shown::TidyLast(bot.clone(), Some((last, "- a\n+ b\n".into()))),
            false,
        );
        assert!(
            shown.contains("changed it") && shown.contains("- a\n+ b"),
            "{shown}"
        );
        assert!(shown.contains("SOUL.md"), "{shown}");
        assert!(shown.contains("switched to a new one"), "{shown}");
        assert!(render(&Shown::TidyLast(bot, None), false).contains("not been tidied"));
    }
}

#[test]
fn slack_set_keeps_tokens_out_of_protocol_debug() {
    let dir = tempfile::tempdir().unwrap();
    let secret = "xapp-secret\nxoxb-secret";
    let ticket = stage_slack(dir.path(), secret.as_bytes()).unwrap();
    let input = ticket.file_name().unwrap().to_str().unwrap().to_string();
    let args = |s: &str| s.split_whitespace().map(String::from).collect::<Vec<_>>();
    assert!(parse(&args("slack set b xapp-secret --project p")).is_none());
    assert!(parse(&args("slack set b --project p")).is_some());
    let ask = tsumugi_protocol::Ask::Run {
        args: args("bot slack set b --project p"),
        cwd: dir.path().into(),
        input: Some(input.clone()),
    };
    assert!(!format!("{ask:?}").contains("secret"));
    assert!(take_slack(dir.path(), &input).is_ok());
    assert!(take_slack(dir.path(), &input).is_err());
    assert!(take_slack(dir.path(), "../bad").is_err());
}
