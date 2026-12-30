//! What the bot sheet of either window works out without drawing anything.
use tsumugi_model::mcp::McpScope;
use tsumugi_protocol::{
    Ask, BotConnector, McpServerList, McpServerView, ObsidianVaultStatus, Secret,
};

/// What the button that signs a connector in says: signing in again when it
/// is signed in already.
pub fn sign_in_label(row: &BotConnector) -> &'static str {
    if row.signed_in {
        "Sign in again…"
    } else {
        "Sign in…"
    }
}

/// How the last tidy ended, in a line.
pub fn tidied(last: &tsumugi_protocol::BotTidyLast) -> String {
    let mut text = if last.changed {
        "The last tidy changed the memory:".to_owned()
    } else {
        "The last tidy changed nothing.".to_owned()
    };
    if last.soul_restored {
        text.push_str(" It changed SOUL.md, which was put back.");
    }
    if last.chat_ended {
        text.push_str(" The Home Chat ended.");
    } else if last.chat_switched_ms.is_some() {
        text.push_str(" The Home Chat was switched to a new one after it.");
    } else if last.chat_left {
        text.push_str(
            " The Home Chat was busy, waiting or received input, so it was left as it was.",
        );
    }
    text
}

/// The description after the role changes from `before` to `after`: the one
/// typed stays unless it is empty or is the previous role's own, which the
/// new role's replaces, so a description the user wrote is never lost.
pub fn prefilled(typed: &str, before: Option<&str>, after: Option<&str>) -> String {
    let own = |role: Option<&str>| {
        role.and_then(tsumugi_model::bot::role)
            .map(|role| role.description)
    };
    if typed.trim().is_empty() || own(before).is_some_and(|d| d == typed.trim()) {
        own(after).unwrap_or_default().to_owned()
    } else {
        typed.to_owned()
    }
}

/// The Agent, Model and Effort a bot launches with, as the sheet compares
/// them: one left empty is Default.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launch {
    pub profile: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
}

impl Launch {
    pub fn of(profile: Option<&str>, model: Option<&str>, effort: Option<&str>) -> Self {
        let kept = |text: Option<&str>| {
            text.map(str::trim)
                .filter(|text| !text.is_empty())
                .map(str::to_owned)
        };
        Self {
            profile: kept(profile),
            model: kept(model),
            effort: kept(effort),
        }
    }
}

/// Whether a saved edit offers a switch to a new Home Chat: the Agent, Model or
/// Effort changed, to or from Default included, and the bot has a Home Chat
/// that runs or would be resumed, which keeps the launch it began with.
pub fn offers_switch(before: &Launch, after: &Launch, has_chat: bool) -> bool {
    has_chat && before != after
}

/// What the sheet holds of a bot to save, the model and effort as typed and
/// chosen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fields {
    pub name: String,
    pub description: String,
    pub role: Option<String>,
    pub profile: Option<String>,
    pub model: String,
    pub effort: String,
}

/// The text of a model or effort for the host: none when it is empty, which
/// is Default.
pub fn named(text: String) -> Option<String> {
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// What the host is asked to make or change a bot as: the effort goes with
/// every edit, since an edit that names none clears it.
pub fn bot_ask(made: bool, id: String, project: &str, fields: Fields) -> Ask {
    let Fields {
        name,
        description,
        role,
        profile,
        model,
        effort,
    } = fields;
    let (model, effort) = (named(model), named(effort));
    if made {
        Ask::EditBot {
            was: None,
            id,
            name,
            description,
            role,
            profile,
            model,
            effort,
        }
    } else {
        Ask::CreateBot {
            id,
            project: project.to_owned(),
            name,
            description,
            role,
            profile,
            model,
            effort,
        }
    }
}

/// The client to send before the login, if any: none when the one kept is
/// used, else the id and secret typed, which must both be there.
pub fn client_to_send(
    kept: bool,
    replace: bool,
    id: &str,
    secret: &str,
) -> Result<Option<(String, Secret)>, &'static str> {
    if kept && !replace {
        return Ok(None);
    }
    let id = id.trim();
    let secret = secret.trim();
    if id.is_empty() || secret.is_empty() {
        return Err("Enter both the Client ID and the Client Secret");
    }
    Ok(Some((id.to_owned(), Secret::new(secret))))
}

/// What the user must do at the service for the connector `id`, besides
/// registering the redirect address.
pub fn hint(id: &str) -> &'static str {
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

/// How far the panel is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// The guide and the client, before the browser.
    Guide,
    /// The work host is asked, before the browser opens.
    Starting,
    /// The browser was sent to `url`; `listening` when the redirect is caught
    /// here, else it is pasted.
    Waiting { url: String, listening: bool },
    /// The work host exchanges the code.
    Finishing,
}

/// Where the panel goes back to when finishing failed: for a pasted address,
/// the wait, which the paste ended the listening of; else the start.
pub fn after_failure(before: Step, from_paste: bool) -> Step {
    match before {
        Step::Waiting { url, .. } if from_paste => Step::Waiting {
            url,
            listening: false,
        },
        _ => Step::Guide,
    }
}

pub fn selected_bots(list: McpServerList) -> Vec<McpServerView> {
    list.servers
        .into_iter()
        .filter(|view| view.server.scope() == McpScope::Bots)
        .collect()
}

/// How the Obsidian vault of a work host stands, in words.
pub fn vault_status(status: ObsidianVaultStatus) -> &'static str {
    use ObsidianVaultStatus::*;
    match status {
        Unset => "No folder selected",
        Ready => "Available for reading and saving",
        Missing => "Folder missing or link dangling",
        Unmounted => "Backing mount unavailable",
        PermissionDenied => "Permission denied for reading",
        ReadOnly => "Available for reading. The filesystem is read-only",
        WriteDenied => "Available for reading. Permission denied for saving",
        Unavailable => "Could not verify availability",
        Unsupported => "Mount verification is unsupported on this work host",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsumugi_model::bot::Bot;

    impl Fields {
        /// What `bot` has, which saving the sheet unchanged sends again.
        fn of(bot: &Bot) -> Self {
            Self {
                name: bot.name.clone(),
                description: bot.description.clone(),
                role: bot.role.clone(),
                profile: bot.profile.clone(),
                model: bot.model.clone().unwrap_or_default(),
                effort: bot.effort.clone().unwrap_or_default(),
            }
        }
    }

    #[test]
    fn saving_the_sheet_sends_the_effort_the_bot_has_so_an_edit_does_not_clear_it() {
        let mut bot: Bot = serde_json::from_str(
            r#"{"id":"b","project":"p","name":"Ops","home":"/h","effort":"high"}"#,
        )
        .unwrap();
        bot.model = Some("opus".into());
        let renamed = Fields {
            name: "Ops 2".into(),
            ..Fields::of(&bot)
        };
        let Ask::EditBot { effort, model, .. } = bot_ask(true, "b".into(), "p", renamed.clone())
        else {
            panic!("an existing bot is edited");
        };
        assert_eq!(
            (effort.as_deref(), model.as_deref()),
            (Some("high"), Some("opus"))
        );
        // Cleared in the sheet, it is cleared by the edit; a new bot has its own.
        let cleared = Fields {
            effort: " ".into(),
            ..renamed.clone()
        };
        assert!(matches!(
            bot_ask(true, "b".into(), "p", cleared),
            Ask::EditBot { effort: None, .. }
        ));
        assert!(matches!(
            bot_ask(false, "b".into(), "p", renamed),
            Ask::CreateBot {
                effort: Some(_),
                ..
            }
        ));
    }
}

#[cfg(test)]
mod sheet_tests {
    use super::*;
    #[test]
    fn the_bot_sheet_offers_the_roles_and_fills_in_the_description_of_the_one_chosen() {
        let reviewer = tsumugi_model::bot::role("reviewer").unwrap().description;
        let ops = tsumugi_model::bot::role("ops").unwrap().description;
        assert_eq!(prefilled("", None, Some("reviewer")), reviewer);
        assert_eq!(prefilled(reviewer, Some("reviewer"), Some("ops")), ops);
        assert_eq!(prefilled(reviewer, Some("reviewer"), None), "");
        assert_eq!(prefilled("Mine", Some("reviewer"), Some("ops")), "Mine");
        assert_eq!(prefilled("Mine", None, Some("ops")), "Mine");
    }

    #[test]
    fn a_connector_row_says_how_far_its_sign_in_is_and_offers_to_make_it_again_once_made() {
        let row = |client, signed_in| BotConnector {
            id: "google".into(),
            label: "Google Workspace".into(),
            enabled: true,
            client,
            signed_in,
            sign_in: String::new(),
        };
        assert_eq!(sign_in_label(&row(true, false)), "Sign in…");
        assert_eq!(sign_in_label(&row(true, true)), "Sign in again…");
    }

    #[test]
    fn the_last_tidy_is_told_with_whether_the_soul_was_put_back_and_what_became_of_the_home_chat() {
        let last = |changed, soul_restored| tsumugi_protocol::BotTidyLast {
            started_ms: 1,
            ended_ms: 2,
            changed,
            soul_restored,
            chat_switched_ms: None,
            chat_ended: false,
            chat_left: false,
        };
        assert_eq!(
            tidied(&last(true, false)),
            "The last tidy changed the memory:"
        );
        assert_eq!(
            tidied(&last(false, false)),
            "The last tidy changed nothing."
        );
        assert!(tidied(&last(false, true)).ends_with("SOUL.md, which was put back."));
        let ended = tsumugi_protocol::BotTidyLast {
            chat_ended: true,
            ..last(false, false)
        };
        assert!(tidied(&ended).contains("Home Chat ended"));
        let switched = tsumugi_protocol::BotTidyLast {
            chat_switched_ms: Some(3),
            ..last(true, false)
        };
        assert!(tidied(&switched).ends_with("switched to a new one after it."));
        let left = tsumugi_protocol::BotTidyLast {
            chat_left: true,
            ..last(true, false)
        };
        assert!(tidied(&left).ends_with("so it was left as it was."));
    }

    #[test]
    fn a_saved_change_of_agent_or_model_offers_a_new_home_chat_only_where_one_runs_or_would_be_resumed()
     {
        let launch = |profile, model| Launch::of(profile, model, None);
        let same = launch(Some("claude"), Some("opus"));
        assert!(!offers_switch(&same, &same, true), "only the name changed");
        assert!(offers_switch(&same, &launch(Some("codex"), None), true));
        assert!(
            offers_switch(&same, &launch(Some("claude"), Some("sonnet")), true),
            "a model within the same agent"
        );
        assert!(offers_switch(&same, &launch(Some("claude"), None), true));
        assert!(offers_switch(&same, &launch(None, Some("opus")), true));
        assert!(offers_switch(&launch(None, None), &same, true));
        assert!(
            !offers_switch(&same, &launch(Some("codex"), None), false),
            "no Home Chat to switch"
        );
        assert_eq!(
            launch(Some(" "), Some("")),
            launch(None, None),
            "empty is Default"
        );
    }
}

#[cfg(test)]
mod sign_in_tests {
    use super::*;
    #[test]
    fn a_kept_client_is_reused_unless_the_user_replaces_it() {
        assert_eq!(client_to_send(true, false, "", ""), Ok(None));
        assert_eq!(
            client_to_send(true, true, " id ", " secret "),
            Ok(Some(("id".into(), Secret::new("secret"))))
        );
        assert!(client_to_send(true, true, "id", "").is_err());
        assert!(client_to_send(false, false, "", "s").is_err());
        assert!(client_to_send(false, false, "id", "s").unwrap().is_some());
    }

    #[test]
    fn a_pasted_address_that_fails_leaves_the_wait_for_another_paste_and_a_redirect_that_fails_ends_it()
     {
        let waiting = Step::Waiting {
            url: "u".into(),
            listening: true,
        };
        assert_eq!(
            after_failure(waiting.clone(), true),
            Step::Waiting {
                url: "u".into(),
                listening: false
            }
        );
        assert_eq!(after_failure(waiting, false), Step::Guide);
    }

    #[test]
    fn the_guide_hints_at_what_the_service_needs() {
        assert!(hint("google").contains("AI-powered agent"));
        assert!(hint("slack").contains("http://localhost"));
        assert_eq!(hint("other"), "");
    }
}
