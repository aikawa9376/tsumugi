use super::*;

impl Phone {
    pub(super) fn login_step(
        &self,
        watch: &WorkWatch,
        generation: &str,
        target: &BotAddress,
        ask: Ask,
    ) -> Result<Answer, String> {
        let route = watch.route_for_connector_login(generation, target)?;
        self.runtime.block_on(link::connector_login::run(
            &route.remote,
            &route.identity,
            ask,
            || {
                watch
                    .route_for_bot(generation, &target.project, &target.bot)
                    .is_some_and(|live| Arc::ptr_eq(&live, &route))
            },
        ))
    }
}

#[uniffi::export]
impl Phone {
    pub fn read_machine_settings(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
    ) -> Result<Option<MachineSettingsSnapshot>, PhoneError> {
        let route = watch
            .live_route(&generation)
            .ok_or_else(|| failed("The work machine is disconnected"))?;
        let result = self
            .runtime
            .block_on(link::settings::read(&route.remote, &route.identity))
            .map_err(failed)?;
        if !watch
            .live_route(&generation)
            .is_some_and(|live| Arc::ptr_eq(&live, &route))
        {
            return Err(failed(
                "The connection changed while reading work machine settings",
            ));
        }
        Ok(result)
    }

    pub fn save_machine_settings(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        expected_revision: String,
        was: MachineSettings,
        next: MachineSettings,
    ) -> MachineSettingsOutcome {
        let Some(route) = watch.live_route(&generation) else {
            return MachineSettingsOutcome::Failed {
                why: "The work machine is disconnected".into(),
            };
        };
        let effort_supported = watch
            .state
            .lock()
            .unwrap()
            .live
            .as_ref()
            .is_some_and(|live| live.route.generation == generation && live.effort_supported);
        let patch = match diff_machine_settings(&was, &next, effort_supported) {
            Ok(patch) => patch,
            Err(why) => return MachineSettingsOutcome::Failed { why },
        };
        let current = || {
            watch
                .live_route(&generation)
                .is_some_and(|live| Arc::ptr_eq(&live, &route))
        };
        self.runtime.block_on(link::settings::patch(
            &route.remote,
            &route.identity,
            expected_revision,
            patch,
            current,
        ))
    }

    /// The merge readiness of a session's working directory or of a project
    /// task's folder, as the work host judges it. A work machine that does not
    /// speak the ask answers `Unsupported`.
    pub fn read_readiness(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        path: String,
    ) -> ReadinessOutcome {
        let Some(route) = watch.live_route(&generation) else {
            return ReadinessOutcome::Failed {
                why: crate::readiness::DISCONNECTED.into(),
            };
        };
        let outcome =
            self.runtime
                .block_on(link::readiness::read(&route.remote, &route.identity, &path));
        if !watch
            .live_route(&generation)
            .is_some_and(|live| Arc::ptr_eq(&live, &route))
        {
            return ReadinessOutcome::Failed {
                why: "The connection changed while reading merge readiness".into(),
            };
        }
        outcome
    }

    /// The words of the file at `path`, which a project keeps.
    pub fn read_resource(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        path: String,
    ) -> ResourceOutcome {
        let Some(route) = watch.live_route(&generation) else {
            return ResourceOutcome::Failed {
                why: crate::readiness::DISCONNECTED.into(),
            };
        };
        let outcome =
            self.runtime
                .block_on(link::resources::read(&route.remote, &route.identity, &path));
        if !watch
            .live_route(&generation)
            .is_some_and(|live| Arc::ptr_eq(&live, &route))
        {
            return ResourceOutcome::Failed {
                why: "The connection changed while reading the file".into(),
            };
        }
        outcome
    }

    /// The words of the report `id`, in Markdown.
    pub fn read_report(&self, watch: Arc<WorkWatch>, generation: String, id: u64) -> ReportOutcome {
        let Some(route) = watch.live_route(&generation) else {
            return ReportOutcome::Failed {
                why: crate::readiness::DISCONNECTED.into(),
            };
        };
        let outcome =
            self.runtime
                .block_on(link::reports::read(&route.remote, &route.identity, id));
        if !watch
            .live_route(&generation)
            .is_some_and(|live| Arc::ptr_eq(&live, &route))
        {
            return ReportOutcome::Failed {
                why: "The connection changed while reading the report".into(),
            };
        }
        outcome
    }

    /// The summary of the ended session that keeps `code`.
    pub fn read_ended_session(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        code: String,
    ) -> EndedOutcome {
        let Some(route) = watch.live_route(&generation) else {
            return EndedOutcome::Failed {
                why: crate::readiness::DISCONNECTED.into(),
            };
        };
        let outcome =
            self.runtime
                .block_on(link::ended::read(&route.remote, &route.identity, &code));
        if !watch
            .live_route(&generation)
            .is_some_and(|live| Arc::ptr_eq(&live, &route))
        {
            return EndedOutcome::Failed {
                why: "The connection changed while reading the session".into(),
            };
        }
        outcome
    }

    /// A few lines a model on the work machine writes of the ended session
    /// that keeps `code`.
    pub fn summarize_ended_session(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        code: String,
    ) -> AiSummaryOutcome {
        let Some(route) = watch.live_route(&generation) else {
            return AiSummaryOutcome::Failed {
                why: crate::readiness::DISCONNECTED.into(),
            };
        };
        let outcome = self.runtime.block_on(link::ended::summarize(
            &route.remote,
            &route.identity,
            &code,
        ));
        if !watch
            .live_route(&generation)
            .is_some_and(|live| Arc::ptr_eq(&live, &route))
        {
            return AiSummaryOutcome::Failed {
                why: "The connection changed while the summary was written".into(),
            };
        }
        outcome
    }

    #[allow(clippy::too_many_arguments)]
    pub fn start_session(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        dir: String,
        prompt: String,
        agent: String,
        profile: Option<String>,
        preset: Option<String>,
    ) -> ResumeOutcome {
        let Some(route) = watch.live_route(&generation) else {
            return ResumeOutcome::Failed {
                why: crate::readiness::DISCONNECTED.into(),
            };
        };
        let Ok(profile) = profile.map(|v| v.parse()).transpose() else {
            return ResumeOutcome::Failed {
                why: "Invalid profile".into(),
            };
        };
        if !std::path::Path::new(&dir).is_absolute()
            || prompt.trim().is_empty()
            || (profile.is_some() && preset.is_some())
        {
            return ResumeOutcome::Failed {
                why: "Choose one launch, an absolute directory and a prompt".into(),
            };
        }
        let start = tsumugi_protocol::SessionStart {
            agent: tsumugi_model::Agent::parse(&agent).unwrap_or_default(),
            profile,
            preset,
            cwd: tsumugi_protocol::HostPath::local(dir),
            name: prompt
                .trim()
                .lines()
                .next()
                .unwrap_or_default()
                .chars()
                .take(48)
                .collect(),
            prompt,
            cols: 120,
            rows: 40,
            ..Default::default()
        };
        self.runtime.block_on(link::ended::launch(
            &route.remote,
            &route.identity,
            link::ended::Launch::New(Box::new(start)),
            || {
                watch
                    .live_route(&generation)
                    .is_some_and(|live| Arc::ptr_eq(&live, &route))
            },
        ))
    }

    /// Go on with the conversation of the ended session that keeps `code`.
    pub fn resume_ended_session(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        code: String,
    ) -> ResumeOutcome {
        let Some(route) = watch.live_route(&generation) else {
            return ResumeOutcome::Failed {
                why: crate::readiness::DISCONNECTED.into(),
            };
        };
        let current = || {
            watch
                .live_route(&generation)
                .is_some_and(|live| Arc::ptr_eq(&live, &route))
        };
        self.runtime.block_on(link::ended::resume(
            &route.remote,
            &route.identity,
            &code,
            current,
        ))
    }

    /// Approve the lesson candidate `id` as `edit` says, or dismiss it
    /// without one, through the view the user acted on. Called off the main
    /// thread.
    pub fn settle_lesson(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        id: u64,
        edit: Option<crate::lessons::LessonEdit>,
    ) -> crate::lessons::LessonOutcome {
        let Some(route) = watch.live_route(&generation) else {
            return crate::lessons::LessonOutcome::Failed {
                why: crate::readiness::DISCONNECTED.into(),
            };
        };
        self.runtime.block_on(link::lessons::settle(
            &route.remote,
            &route.identity,
            crate::lessons::settle_ask(id, edit),
            || {
                watch
                    .live_route(&generation)
                    .is_some_and(|live| Arc::ptr_eq(&live, &route))
            },
        ))
    }

    pub fn read_catch_up(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
    ) -> Result<Option<CatchUpSnapshot>, PhoneError> {
        let route = watch
            .live_route(&generation)
            .ok_or_else(|| failed("The work machine is disconnected"))?;
        let result = self
            .runtime
            .block_on(link::catch_up::read(&route.remote, &route.identity))
            .map_err(failed)?;
        if !watch
            .live_route(&generation)
            .is_some_and(|live| Arc::ptr_eq(&live, &route))
        {
            return Err(failed("The connection changed during the Catch Up read"));
        }
        Ok(result.map(CatchUpSnapshot::from))
    }

    pub fn acknowledge_catch_up(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        through: u64,
    ) -> Result<Option<CatchUpAcknowledgment>, PhoneError> {
        let route = watch
            .live_route(&generation)
            .ok_or_else(|| failed("The work machine is disconnected"))?;
        let current = || {
            watch
                .live_route(&generation)
                .is_some_and(|live| Arc::ptr_eq(&live, &route))
        };
        let result = self
            .runtime
            .block_on(link::catch_up::acknowledge(
                &route.remote,
                &route.identity,
                through,
                current,
            ))
            .map_err(failed)?;
        if !current() {
            return Err(failed(
                "The connection changed before acknowledgment was confirmed",
            ));
        }
        Ok(result.map(|ack| CatchUpAcknowledgment {
            checkpoint: ack.checkpoint,
            through: ack.through,
        }))
    }

    pub fn read_pull_feedback(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        repository: String,
        number: u64,
    ) -> Result<PullFeedback, PhoneError> {
        let route = watch
            .pull_feedback_route(&generation)
            .ok_or_else(|| failed("Review comments are unavailable on this connection"))?;
        let pull = PullKey { repository, number };
        self.runtime
            .block_on(link::read_pull_feedback(
                &route.remote,
                &route.identity,
                pull,
            ))
            .map_err(|why| {
                failed(connection_failure(
                    why.clone(),
                    route.bridge.is_some() && why.contains("127.0.0.1:"),
                ))
            })
    }

    pub fn send_pull_feedback(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        repository: String,
        number: u64,
        entries: Vec<PullFeedbackSelection>,
    ) -> PullFeedbackDelivery {
        let Some(route) = watch.pull_feedback_route(&generation) else {
            return PullFeedbackDelivery::Failed {
                why: "Review comments are unavailable on this connection".into(),
            };
        };
        let pull = PullKey { repository, number };
        let mut delivery = self.runtime.block_on(link::send_pull_feedback(
            &route.remote,
            &route.identity,
            pull,
            entries,
            || {
                watch
                    .pull_feedback_route(&generation)
                    .is_some_and(|live| Arc::ptr_eq(&live, &route))
            },
        ));
        if route.bridge.is_some() {
            match &mut delivery {
                PullFeedbackDelivery::Failed { why }
                | PullFeedbackDelivery::Unconfirmed { why }
                    if why.contains("127.0.0.1:") =>
                {
                    *why = connection_failure(std::mem::take(why), true);
                }
                _ => {}
            }
        }
        delivery
    }

    /// The changed file count, or none when the session is outside Git.
    pub fn review_count(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        session: String,
    ) -> Result<Option<u32>, PhoneError> {
        let route = watch
            .review_route(&generation, &session)
            .ok_or_else(|| failed("The selected session's review is unavailable"))?;
        self.runtime
            .block_on(link::review::count(
                &route.remote,
                &route.identity,
                &session,
            ))
            .map_err(failed)
    }

    /// The review of the worktree's whole change, or of its uncommitted
    /// changes alone. The latter is for a review whose snapshot said
    /// `range_choosable`, and fails for a work machine that reads no other.
    #[uniffi::method(default(uncommitted_only = false))]
    pub fn review_overview(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        session: String,
        uncommitted_only: bool,
    ) -> Result<ReviewSnapshot, PhoneError> {
        let route = watch
            .review_route(&generation, &session)
            .ok_or_else(|| failed("The selected session's review is unavailable"))?;
        let snapshot = self
            .runtime
            .block_on(link::review::overview(
                &route.remote,
                &route.identity,
                &session,
                range_of(uncommitted_only),
            ))
            .map_err(failed)?;
        // The navigations of the review are made in the guide this shows.
        watch.manage(&generation, |m| {
            m.review.show_guide(&session, snapshot.guide.as_ref());
        });
        Ok(snapshot)
    }

    pub fn review_patch(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        session: String,
        target: ReviewTarget,
        path: String,
    ) -> Result<ReviewPatch, PhoneError> {
        let route = watch
            .review_route(&generation, &session)
            .ok_or_else(|| failed("The selected session's review is unavailable"))?;
        self.runtime
            .block_on(link::review::patch(
                &route.remote,
                &route.identity,
                &session,
                target.clone().into(),
                target.range(),
                path,
            ))
            .map_err(failed)
    }

    pub fn change_review(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        session: String,
        target: ReviewTarget,
        action: ReviewAction,
    ) -> ReplyOutcome {
        let Some(route) = watch.review_route(&generation, &session) else {
            return ReplyOutcome::NotSent {
                why: "The selected session's review is unavailable".into(),
            };
        };
        self.runtime
            .block_on(link::review::mutate(
                &route.remote,
                &route.identity,
                session.clone(),
                target.clone().into(),
                target.range(),
                action,
                || {
                    watch
                        .review_route(&generation, &session)
                        .is_some_and(|live| Arc::ptr_eq(&live, &route))
                },
            ))
            .into()
    }

    /// Messages the current session's agent kept in its working directory.
    /// Called off the main thread when opening the history picker.
    pub fn prompt_history(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        session: String,
    ) -> Result<Vec<String>, PhoneError> {
        let (route, revision, context) = watch
            .history_route(&generation, &session)
            .ok_or_else(|| failed("The session or connection changed before reading history"))?;
        let mut phase = watch.display.subscribe();
        let display_revision = phase.borrow().revision;
        self.runtime
            .block_on(async {
                while_foreground(
                    &mut phase,
                    display_revision,
                    link::prompt_history(&route.remote, &route.identity, &context, || {
                        watch.history_route(&generation, &session).is_some_and(
                            |(live, current, _)| current == revision && Arc::ptr_eq(&live, &route),
                        )
                    }),
                )
                .await
                .unwrap_or_else(|| {
                    Err(LinkError::Lost(
                        "The display stopped reading history".into(),
                    ))
                })
            })
            .map_err(|error| {
                let why = error.to_string();
                let via_bridge = route.bridge.is_some() && why.contains("127.0.0.1:");
                failed(connection_failure(why, via_bridge))
            })
    }

    /// Download the offered APK to the app's private cache. The caller
    /// still verifies the package's signer before offering installation.
    pub fn download_update(
        &self,
        watch: Arc<WorkWatch>,
        revision: u64,
        offer: UpdateOffer,
        output: String,
    ) -> Result<(), PhoneError> {
        let mut phase = watch.display.subscribe();
        let mut routes = watch.update_routes.clone();
        let route = routes
            .borrow_and_update()
            .clone()
            .ok_or_else(|| failed("No connection to the paired gateway"))?;
        let offer = AndroidUpdate {
            version_code: offer.version_code,
            size: offer.size,
            sha256: offer
                .sha256
                .try_into()
                .map_err(|_| failed("Invalid APK hash"))?,
        };
        let output = PathBuf::from(output);
        self.runtime.block_on(async {
            tokio::select! {
                biased;
                _ = phase.wait_for(|p| !p.foreground || p.revision != revision) => Err(failed("The update download was interrupted")),
                _ = routes.wait_for(|_| false) => Err(failed("The update download was interrupted")),
                result = route.remote.download_android_update(offer, &output) => result.map_err(|error| {
                    if route.bridge.is_some() && error.to_string().contains("127.0.0.1:") {
                        failed("Cannot reach the work machine through Tailcat")
                    } else {
                        failed(error)
                    }
                }),
            }
        })
    }

    /// Profiles the selected work host can sign in from a phone. Older hosts
    /// continue to serve work and return no sign-in feature.
    pub fn agent_login_profiles(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
    ) -> Result<Option<Vec<AgentLoginProfile>>, PhoneError> {
        match self.login_ask(&watch, &generation, PhoneLoginAsk::Profiles)? {
            Some(Answer::PhoneLoginProfiles { profiles }) => {
                Ok(Some(profiles.into_iter().map(Into::into).collect()))
            }
            None => Ok(None),
            _ => Err(failed("The work machine could not list agent sign-ins")),
        }
    }

    /// The profiles whose agent has usage limits, as the selected work host
    /// lists them; none from a host too old to.
    pub fn usage_profiles(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
    ) -> Result<Option<Vec<UsageProfileEntry>>, PhoneError> {
        let route = watch
            .live_route(&generation)
            .ok_or_else(|| failed("The connection changed before listing the profiles"))?;
        self.runtime
            .block_on(link::usage_profiles(&route.remote, &route.identity, || {
                watch
                    .live_route(&generation)
                    .is_some_and(|live| Arc::ptr_eq(&live, &route))
            }))
            .map(|profiles| profiles.map(|p| p.into_iter().map(Into::into).collect()))
            .map_err(|why| {
                let via_bridge = route.bridge.is_some() && why.contains("127.0.0.1:");
                failed(connection_failure(why, via_bridge))
            })
    }

    /// An image on the selected work machine, whole or as the small copy a
    /// list draws; none when it cannot be read there. Called off the main
    /// thread.
    pub fn picture(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        path: String,
        whole: bool,
    ) -> Result<Option<Vec<u8>>, PhoneError> {
        let route = watch
            .live_route(&generation)
            .ok_or_else(|| failed("The connection changed before the picture was read"))?;
        self.runtime
            .block_on(link::picture(
                &route.remote,
                &route.identity,
                path.into(),
                whole,
                || {
                    watch
                        .live_route(&generation)
                        .is_some_and(|live| Arc::ptr_eq(&live, &route))
                },
            ))
            .map_err(|why| {
                let via_bridge = route.bridge.is_some() && why.contains("127.0.0.1:");
                failed(connection_failure(why, via_bridge))
            })
    }

    pub fn agent_login(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        attempt: String,
        action: AgentLoginAction,
    ) -> Result<AgentLoginProgress, PhoneError> {
        let request = action.request(attempt).map_err(failed)?;
        match self.login_ask(&watch, &generation, request)? {
            Some(Answer::PhoneLogin(progress)) => Ok(progress.into()),
            Some(Answer::Failed { text }) => Ok(AgentLoginProgress::Refused { why: text }),
            _ => Err(failed(
                "The work machine could not confirm the sign-in status",
            )),
        }
    }
}

impl Phone {
    fn login_ask(
        &self,
        watch: &WorkWatch,
        generation: &str,
        request: PhoneLoginAsk,
    ) -> Result<Option<Answer>, PhoneError> {
        let route = watch
            .live_route(generation)
            .ok_or_else(|| failed("The connection changed before contacting the login program"))?;
        self.runtime
            .block_on(link::phone_login(
                &route.remote,
                &route.identity,
                request,
                || {
                    watch
                        .live_route(generation)
                        .is_some_and(|live| Arc::ptr_eq(&live, &route))
                },
            ))
            .map_err(|why| {
                let via_bridge = route.bridge.is_some() && why.contains("127.0.0.1:");
                failed(connection_failure(why, via_bridge))
            })
    }
}
