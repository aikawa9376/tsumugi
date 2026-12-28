use super::*;
use crate::bots;

impl Phone {
    fn secret_entries(
        &self,
        watch: &WorkWatch,
        generation: &str,
        project: &str,
        ask: Ask,
    ) -> Result<Vec<ProjectSecretEntry>, PhoneError> {
        let current = || watch.secret_route(generation, project);
        let changed = || failed("The project or connection changed");
        let route = current().ok_or_else(changed)?;
        let same = || current().is_some_and(|live| Arc::ptr_eq(&live, &route));
        let answer = self
            .runtime
            .block_on(link::direct_ask(&route.remote, &route.identity, ask, same))
            .map_err(failed)?;
        if !same() {
            return Err(changed());
        }
        match answer {
            Answer::ProjectSecrets { entries } => {
                Ok(entries.into_iter().map(project_secrets::view).collect())
            }
            Answer::Failed { text } => Err(failed(text)),
            _ => Err(failed(
                "The work machine did not return the project's entries",
            )),
        }
    }

    fn read_bot(
        &self,
        watch: &WorkWatch,
        generation: &str,
        target: &BotAddress,
        ask: Ask,
    ) -> Result<Answer, PhoneError> {
        let current = || watch.route_for_bot(generation, &target.project, &target.bot);
        let route =
            current().ok_or_else(|| failed("The bot or connection changed before reading"))?;
        self.runtime
            .block_on(link::direct_ask(
                &route.remote,
                &route.identity,
                ask,
                || current().is_some_and(|live| Arc::ptr_eq(&live, &route)),
            ))
            .map_err(failed)
    }
}

#[uniffi::export]
impl Phone {
    /// Open the addressed bot via the view the user acted on.
    pub fn open_bot(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        project: String,
        bot: String,
    ) -> Result<String, PhoneError> {
        let Some(route) = watch.route_for_bot(&generation, &project, &bot) else {
            return Err(failed("The bot or connection changed before opening"));
        };
        let session = self.runtime.block_on(link::open_bot(
            &route.remote,
            &route.identity,
            project.clone(),
            bot.clone(),
            || {
                watch
                    .route_for_bot(&generation, &project, &bot)
                    .is_some_and(|live| Arc::ptr_eq(&live, &route))
            },
        ));
        session.map_err(|why| {
            let via_bridge = route.bridge.is_some() && why.contains("127.0.0.1:");
            failed(connection_failure(why, via_bridge))
        })
    }

    /// The choices from the foreground watch, without settings files crossing UniFFI.
    pub fn bot_choices(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
    ) -> Result<BotChoices, PhoneError> {
        let state = watch.state.lock().unwrap();
        let live = state
            .live
            .as_ref()
            .filter(|live| live.route.generation == generation)
            .ok_or_else(|| failed("The connection changed before reading bot settings"))?;
        Ok(BotChoices::of(
            &live.config,
            &live.profile_models,
            live.bot_edit_supported,
            live.connector_login_supported,
            live.effort_supported,
            live.cross_project_read_supported,
            live.event_triggers_supported,
        ))
    }

    pub fn list_project_secrets(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        project: String,
    ) -> Result<Vec<ProjectSecretEntry>, PhoneError> {
        self.secret_entries(
            &watch,
            &generation,
            &project,
            project_secrets::list(project.clone()),
        )
    }

    pub fn save_project_secret(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        project: String,
        form: ProjectSecretDraft,
        value: String,
    ) -> Result<Vec<ProjectSecretEntry>, PhoneError> {
        let draft = form.draft(value);
        if !draft.is_ready() {
            return Err(failed("Complete the form before saving"));
        }
        let ask = draft.save(&project).map_err(failed)?;
        self.secret_entries(&watch, &generation, &project, ask)
    }

    pub fn delete_project_secret(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        project: String,
        name: String,
    ) -> Result<Vec<ProjectSecretEntry>, PhoneError> {
        self.secret_entries(
            &watch,
            &generation,
            &project,
            project_secrets::delete(project.clone(), name),
        )
    }

    pub fn bot_slack(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        target: BotAddress,
    ) -> Result<Option<BotSlackView>, PhoneError> {
        if !watch.supports_slack(&generation) {
            return Ok(None);
        }
        let ask = Ask::ReadBotSlack {
            project: target.project.clone(),
            bot: target.bot.clone(),
        };
        match self.read_bot(&watch, &generation, &target, ask)? {
            Answer::BotSlack { state } => Ok(Some(slack::view(state))),
            other => Err(failed(bots::read_failed(other))),
        }
    }

    pub fn change_bot_slack(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        target: BotAddress,
        action: SlackAction,
        app_token: String,
        bot_token: String,
    ) -> SlackOutcome {
        let answer = if watch.supports_slack(&generation) {
            let ask = Ask::ChangeBotSlack {
                project: target.project.clone(),
                bot: target.bot.clone(),
                change: action.change(&app_token, &bot_token),
            };
            // Like connector login, this must bypass the mutation journal.
            self.read_bot(&watch, &generation, &target, ask)
                .map_err(|e| e.to_string())
        } else {
            Err("The connection changed".into())
        };
        slack::outcome(&action, answer)
    }

    pub fn bot_connectors(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        target: BotAddress,
    ) -> Result<Vec<BotConnectorState>, PhoneError> {
        let ask = Ask::ReadBotConnectors {
            project: target.project.clone(),
            bot: target.bot.clone(),
        };
        bots::connectors(self.read_bot(&watch, &generation, &target, ask)?).map_err(failed)
    }

    /// The servers for selected bots, offered to the bot; none where the work
    /// host does not keep which bot has which.
    pub fn bot_mcp_servers(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        target: BotAddress,
    ) -> Result<Option<Vec<bots::BotMcpServer>>, PhoneError> {
        if !watch.supports_bot_mcp(&generation) {
            return Ok(None);
        }
        let answer = self.read_bot(&watch, &generation, &target, Ask::ReadMcpServers)?;
        let state = watch.state.lock().unwrap();
        let live = state
            .live
            .as_ref()
            .filter(|live| live.route.generation == generation)
            .ok_or_else(|| failed("The connection changed before reading bot settings"))?;
        let profile = live
            .projects
            .iter()
            .find(|row| row.id == target.project)
            .and_then(|row| row.bots.iter().find(|bot| bot.id == target.bot))
            .and_then(|bot| bot.fields.profile.as_deref());
        bots::mcp_servers(answer, &live.config, profile)
            .map(Some)
            .map_err(failed)
    }

    pub fn bot_tidy(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        target: BotAddress,
    ) -> Result<BotTidyState, PhoneError> {
        let ask = Ask::ReadBotTidy {
            id: target.bot.clone(),
        };
        bots::tidy(self.read_bot(&watch, &generation, &target, ask)?).map_err(failed)
    }

    pub fn bot_has_home_chat(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        target: BotAddress,
    ) -> Result<bool, PhoneError> {
        let ask = Ask::ReadBotChat {
            id: target.bot.clone(),
        };
        bots::chat(self.read_bot(&watch, &generation, &target, ask)?).map_err(failed)
    }

    pub fn change_project(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        change: crate::projects::ProjectChange,
    ) -> crate::projects::ProjectOutcome {
        let Some(route) = watch.live_route(&generation) else {
            return crate::projects::ProjectOutcome::Failed {
                why: "The connection changed before saving".into(),
            };
        };
        self.runtime.block_on(link::change_project(
            &route.remote,
            &route.identity,
            change,
            || {
                watch
                    .live_route(&generation)
                    .is_some_and(|live| Arc::ptr_eq(&live, &route))
            },
        ))
    }

    pub fn read_bot_drawing(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        target: BotAddress,
    ) -> Result<bots::BotDrawing, PhoneError> {
        use base64::Engine;
        let ask = Ask::ReadBotDrawing {
            id: target.bot.clone(),
        };
        match self.read_bot(&watch, &generation, &target, ask)? {
            Answer::BotDrawing {
                profiles,
                run,
                png,
                error,
            } => Ok(bots::BotDrawing {
                profiles: profiles
                    .into_iter()
                    .map(|(id, label)| bots::choice(id, label))
                    .collect(),
                run,
                png: png
                    .map(|data| base64::engine::general_purpose::STANDARD.decode(data))
                    .transpose()
                    .map_err(|_| failed("Invalid picture preview"))?,
                error,
            }),
            other => Err(failed(bots::read_failed(other))),
        }
    }

    pub fn read_bot_picture(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        target: BotAddress,
        hash: String,
    ) -> Result<Option<Vec<u8>>, PhoneError> {
        match self.read_bot(&watch, &generation, &target, Ask::ReadBotPicture { hash })? {
            Answer::Picture { url } => Ok(url.as_deref().and_then(link::from_data_url)),
            other => Err(failed(bots::read_failed(other))),
        }
    }

    pub fn change_bot(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        target: BotAddress,
        action: BotAction,
    ) -> BotEditOutcome {
        let Some(route) = watch.route_for_bot(&generation, &target.project, &target.bot) else {
            return BotEditOutcome::Failed {
                why: "The bot or connection changed before saving".into(),
            };
        };
        let ask = match action.ask(&target) {
            Ok(ask) => ask,
            Err(why) => return BotEditOutcome::Failed { why },
        };
        self.runtime.block_on(link::change_bot(
            &route.remote,
            &route.identity,
            ask,
            || {
                watch
                    .route_for_bot(&generation, &target.project, &target.bot)
                    .is_some_and(|live| Arc::ptr_eq(&live, &route))
            },
        ))
    }

    /// Keep the OAuth client typed for a connector of the bot. The secret goes
    /// into the ask and nowhere else. Called off the main thread.
    pub fn set_bot_connector_client(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        target: BotAddress,
        connector: String,
        client_id: String,
        client_secret: String,
    ) -> ConnectorLoginOutcome {
        let (client_id, client_secret) =
            match connector_login::client_to_send(&client_id, &client_secret) {
                Ok(client) => client,
                Err(why) => return ConnectorLoginOutcome::Failed { why: why.into() },
            };
        let ask = Ask::SetBotConnectorClient {
            project: target.project.clone(),
            bot: target.bot.clone(),
            connector,
            client_id,
            client_secret,
        };
        connector_login::outcome(self.login_step(&watch, &generation, &target, ask))
    }

    /// Begin the login of a connector with the client kept. Called off the
    /// main thread.
    pub fn start_bot_connector_login(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        target: BotAddress,
        connector: String,
    ) -> Result<ConnectorLoginStart, PhoneError> {
        let ask = Ask::StartBotConnectorLogin {
            project: target.project.clone(),
            bot: target.bot.clone(),
            connector,
        };
        connector_login::started(self.login_step(&watch, &generation, &target, ask)).map_err(failed)
    }

    /// Finish the login begun with the address the browser was redirected to.
    /// Called off the main thread.
    pub fn finish_bot_connector_login(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        target: BotAddress,
        connector: String,
        redirected: String,
    ) -> ConnectorLoginOutcome {
        let ask = Ask::FinishBotConnectorLogin {
            project: target.project.clone(),
            bot: target.bot.clone(),
            connector,
            redirected,
        };
        connector_login::outcome(self.login_step(&watch, &generation, &target, ask))
    }

    /// Forget the tokens of a connector of the bot, keeping its client.
    /// Called off the main thread.
    pub fn sign_out_bot_connector(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        target: BotAddress,
        connector: String,
    ) -> ConnectorLoginOutcome {
        let ask = Ask::SignOutBotConnector {
            project: target.project.clone(),
            bot: target.bot.clone(),
            connector,
        };
        connector_login::outcome(self.login_step(&watch, &generation, &target, ask))
    }
}
