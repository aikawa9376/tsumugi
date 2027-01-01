use super::*;

#[uniffi::export]
impl Phone {
    /// Answer the question the selected session waits on, once, via the view
    /// the user acted on. Called off the main thread.
    pub fn send_choice(&self, watch: Arc<WorkWatch>, choice: OutgoingChoice) -> ReplyOutcome {
        self.send_choice_on(&watch, &choice, false)
    }

    /// Keep typed values separate from the choice used to locate the wait.
    pub fn answer_secrets(
        &self,
        watch: Arc<WorkWatch>,
        choice: OutgoingChoice,
        typed: Vec<String>,
    ) -> ReplyOutcome {
        let current = || watch.route_for_choice(&choice, false);
        let changed = || ReplyOutcome::NotSent {
            why: "The question or connection changed".into(),
        };
        let Some((route, questions)) = current() else {
            return changed();
        };
        let [question] = questions.as_slice() else {
            return changed();
        };
        if question.secrets.is_empty() {
            return changed();
        }
        let ask = match tsumugi_core::project_secrets::answer(
            &choice.session,
            choice.wait,
            &question.secrets,
            &typed,
        ) {
            Ok(ask) => ask,
            Err(why) => return ReplyOutcome::NotSent { why },
        };
        drop(typed);
        let same =
            || current().is_some_and(|(live, now)| Arc::ptr_eq(&live, &route) && now == questions);
        match self
            .runtime
            .block_on(link::direct_ask(&route.remote, &route.identity, ask, same))
        {
            Ok(Answer::Done) => ReplyOutcome::Sent,
            Ok(Answer::Failed { text }) => ReplyOutcome::Refused { why: text },
            Err(why) => ReplyOutcome::Unknown { why },
            _ => ReplyOutcome::Unknown {
                why: "The work machine did not confirm the answer".into(),
            },
        }
    }

    /// Answer the question the machine's background watch still shows.
    /// Called off the main thread.
    pub fn send_notification_choice(
        &self,
        watch: Arc<WorkWatch>,
        machine: String,
        choice: OutgoingChoice,
    ) -> ReplyOutcome {
        if key(&machine).ok() != Some(watch.key) {
            return ReplyOutcome::NotSent {
                why: "the watch is for a different machine".into(),
            };
        }
        self.send_choice_on(&watch, &choice, true)
    }

    /// Answer the permission dialog the selected session waits on, once, via
    /// the view the user acted on. Called off the main thread.
    pub fn send_permission(
        &self,
        watch: Arc<WorkWatch>,
        permission: OutgoingPermission,
    ) -> ReplyOutcome {
        let OutgoingPermission {
            generation,
            session,
            agent,
            wait,
            request,
            choice,
        } = permission;
        let not_sent = |why: &str| ReplyOutcome::NotSent { why: why.into() };
        let Some(route) = watch.route_for_permission(&generation, &session, &agent, wait, request)
        else {
            return not_sent("the request or connection changed before answering");
        };
        let Some(kind) = Agent::parse(&agent) else {
            return not_sent("the session's agent cannot take the answer");
        };
        let reply = ReplyKey {
            machine: watch.key,
            generation: route.host_generation(),
            session: session.clone(),
            wait,
        };
        if let Err(held) = self.replies.lock().unwrap().begin(&reply) {
            return ReplyOutcome::Held {
                why: held.to_string(),
            };
        }
        let outcome = self.runtime.block_on(link::send_permission(
            &route.remote,
            &route.identity,
            (&session, kind, wait, request),
            choice.into(),
            || {
                watch
                    .route_for_permission(&generation, &session, &agent, wait, request)
                    .is_some_and(|live| Arc::ptr_eq(&live, &route))
            },
        ));
        self.replies.lock().unwrap().end(reply, &outcome);
        outcome.into()
    }

    pub fn set_session_auto_nudge(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        session: String,
        enabled: bool,
        idle_minutes: u32,
        max_nudges: u32,
    ) -> Result<(), PhoneError> {
        let route = watch
            .live_route(&generation)
            .ok_or_else(|| failed("The connection changed"))?;
        let ask = tsumugi_protocol::Ask::SetSessionAutoNudge {
            session,
            enabled,
            idle_minutes,
            max_nudges,
        };
        self.runtime
            .block_on(link::set_auto_nudge(
                &route.remote,
                &route.identity,
                ask,
                || watch.is_route(&generation, &route),
            ))
            .map_err(failed)
    }

    pub fn delete_schedule(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        id: String,
    ) -> Result<(), PhoneError> {
        let route = watch
            .live_route(&generation)
            .ok_or_else(|| failed("The connection changed"))?;
        self.runtime
            .block_on(link::delete_schedule(
                &route.remote,
                &route.identity,
                id,
                || watch.is_route(&generation, &route),
            ))
            .map_err(failed)
    }

    pub fn dismiss_reply_wait(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        session: String,
    ) -> Result<(), PhoneError> {
        let current = || watch.route_for_reply_dismiss(&generation, &session);
        let route = current().ok_or_else(|| failed("The reply wait or connection changed"))?;
        self.runtime
            .block_on(link::dismiss_reply_wait(
                &route.remote,
                &route.identity,
                session.clone(),
                || current().is_some_and(|live| Arc::ptr_eq(&live, &route)),
            ))
            .map_err(failed)
    }

    pub fn start_side_chat(
        &self,
        watch: Arc<WorkWatch>,
        prompt: OutgoingPrompt,
        item: Option<u64>,
    ) -> Result<String, PhoneError> {
        let current = || watch.route_for(&prompt.generation, &prompt.session, &prompt.agent, None);
        let route =
            current().ok_or_else(|| failed("The session or connection changed before sending"))?;
        self.runtime
            .block_on(link::start_side_chat(
                &route.remote,
                &route.identity,
                &prompt,
                item,
                || current().is_some_and(|live| Arc::ptr_eq(&live, &route)),
            ))
            .map_err(|why| {
                let via_bridge = route.bridge.is_some() && why.contains("127.0.0.1:");
                failed(connection_failure(why, via_bridge))
            })
    }

    /// Send what waits in the session's queue now, via the view the user
    /// acted on. Called off the main thread.
    pub fn send_queued_now(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        session: String,
        agent: String,
    ) -> ReplyOutcome {
        let not_sent = |why: &str| ReplyOutcome::NotSent { why: why.into() };
        let Some(route) = watch.route_for(&generation, &session, &agent, None) else {
            return not_sent("the session or connection changed before sending");
        };
        let Some(kind) = Agent::parse(&agent) else {
            return not_sent("the session's agent has no queue");
        };
        self.runtime
            .block_on(link::send_queued_now(
                &route.remote,
                &route.identity,
                &session,
                kind,
                || {
                    watch
                        .route_for(&generation, &session, &agent, None)
                        .is_some_and(|live| Arc::ptr_eq(&live, &route))
                },
            ))
            .into()
    }

    /// Send via the view the user acted on. Called off the main thread.
    pub fn send_prompt(&self, watch: Arc<WorkWatch>, prompt: OutgoingPrompt) -> ReplyOutcome {
        let OutgoingPrompt {
            generation,
            session,
            agent,
            wait,
            text,
            images,
            files,
        } = &prompt;
        let wait = *wait;
        let not_sent = |why: &str| ReplyOutcome::NotSent { why: why.into() };
        let Some(route) = watch.route_for(generation, session, agent, wait) else {
            return not_sent("the session or connection changed before sending");
        };
        let Some(kind) = Agent::parse(agent) else {
            return not_sent("the session's agent cannot take the message");
        };
        if text.trim().is_empty() && images.is_empty() && files.is_empty() {
            return not_sent("the message is empty");
        }
        let reply = wait.map(|wait| ReplyKey {
            machine: watch.key,
            generation: route.host_generation(),
            session: session.clone(),
            wait,
        });
        if let Some(reply) = &reply
            && let Err(held) = self.replies.lock().unwrap().begin(reply)
        {
            return ReplyOutcome::Held {
                why: held.to_string(),
            };
        }

        let mut outcome = self.runtime.block_on(link::send_prompt(
            &route.remote,
            &route.identity,
            &prompt,
            kind,
            || {
                watch
                    .route_for(generation, session, agent, wait)
                    .is_some_and(|live| Arc::ptr_eq(&live, &route))
            },
        ));
        mark_bridge(&mut outcome, &route);
        if let Some(reply) = reply {
            self.replies.lock().unwrap().end(reply, &outcome);
        }
        outcome.into()
    }
}

impl Phone {
    fn send_choice_on(
        &self,
        watch: &WorkWatch,
        choice: &OutgoingChoice,
        notification: bool,
    ) -> ReplyOutcome {
        let not_sent = |why: &str| ReplyOutcome::NotSent { why: why.into() };
        let Some((route, questions)) = watch.route_for_choice(choice, notification) else {
            return not_sent("the question or connection changed before answering");
        };
        let Some(kind) = Agent::parse(&choice.agent) else {
            return not_sent("the session's agent cannot take the answer");
        };
        let answers = match sessions::replies(&questions, &choice.choices) {
            Ok(answers) => answers,
            Err(why) => return not_sent(&why),
        };
        let reply = ReplyKey {
            machine: watch.key,
            generation: route.host_generation(),
            session: choice.session.clone(),
            wait: choice.wait,
        };
        if let Err(held) = self.replies.lock().unwrap().begin(&reply) {
            return ReplyOutcome::Held {
                why: held.to_string(),
            };
        }
        let outcome = self.runtime.block_on(link::send_answer(
            &route.remote,
            &route.identity,
            &choice.session,
            kind,
            choice.wait,
            answers,
            || {
                watch
                    .route_for_choice(choice, notification)
                    .is_some_and(|(live, _)| Arc::ptr_eq(&live, &route))
            },
        ));
        self.replies.lock().unwrap().end(reply, &outcome);
        outcome.into()
    }
}

// Edits keep their own socket so that a closed editor releases only its row.
#[derive(uniffi::Object)]
pub struct QueuedEdit {
    work: Mutex<Option<link::Work>>,
    session: String,
    item: u64,
}

#[uniffi::export]
impl Phone {
    pub fn hold_queued(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        session: String,
        agent: String,
        item: u64,
    ) -> Result<Arc<QueuedEdit>, PhoneError> {
        let current = || watch.route_for(&generation, &session, &agent, None);
        let route = current().ok_or_else(|| failed("The session or connection changed"))?;
        let work = self
            .runtime
            .block_on(link::hold_queued(
                &route.remote,
                &route.identity,
                session.clone(),
                item,
                || current().is_some_and(|live| Arc::ptr_eq(&live, &route)),
            ))
            .map_err(failed)?;
        Ok(Arc::new(QueuedEdit {
            work: Mutex::new(Some(work)),
            session,
            item,
        }))
    }

    pub fn finish_queued(
        &self,
        edit: Arc<QueuedEdit>,
        text: Option<String>,
    ) -> Result<(), PhoneError> {
        let work = edit
            .work
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
            .ok_or_else(|| failed("This edit has ended"))?;
        self.runtime
            .block_on(link::finish_queued(
                work,
                edit.session.clone(),
                edit.item,
                text,
            ))
            .map_err(failed)
    }

    pub fn cancel_queued(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        session: String,
        agent: String,
        item: u64,
    ) -> Result<(), PhoneError> {
        let current = || watch.route_for(&generation, &session, &agent, None);
        let route = current().ok_or_else(|| failed("The session or connection changed"))?;
        self.runtime
            .block_on(link::cancel_queued(
                &route.remote,
                &route.identity,
                session.clone(),
                item,
                || current().is_some_and(|live| Arc::ptr_eq(&live, &route)),
            ))
            .map_err(failed)
    }
}
