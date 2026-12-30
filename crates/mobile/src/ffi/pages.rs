//! What the Settings pages for the work machine's skills and MCP servers
//! call. Each method sends at most one ask on the live route, checks that
//! the route is still the live one before and after, and leaves every verdict
//! to the core modules, which the screen only draws.

use super::*;
use crate::manage::{self, Management, Reached, reached_change, reached_read};
use crate::mcp_servers::{
    self as mcp, McpChange, McpDiscoverOutcome, McpListPage, McpProbeOutcome, McpReadOutcome,
    McpRegistryOutcome, McpReviewRef, McpSaveOutcome,
};
use crate::skills::{
    self, ExternalSkillForm, ExternalSkillOutcome, LeftCopyRef, ShippedChange,
    ShippedChangeOutcome, SkillDeleteOutcome, SkillInstallOutcome, SkillPreviewOutcome,
    SkillSearchOutcome, SkillsReadOutcome,
};
use link::manage::Sent;

/// Which protocol the ask belongs to, and whether it changes the machine.
#[derive(Clone, Copy)]
enum Family {
    SkillsRead,
    SkillsChange,
    Mcp,
}

impl WorkWatch {
    /// What the pages hold of the connection `generation`.
    pub(super) fn manage<R>(&self, generation: &str, held: impl FnOnce(&mut Management) -> R) -> R {
        let mut pages = self.management.lock().unwrap();
        pages.with_pages(generation, self.live_generation().as_deref(), held)
    }
}

impl Phone {
    /// Send `ask` on the live route of `generation`, and whether that route
    /// is still the live one afterwards.
    fn send_page(
        &self,
        watch: &WorkWatch,
        generation: &str,
        family: Family,
        ask: Ask,
    ) -> (Sent, bool) {
        let Some(route) = watch.live_route(generation) else {
            return (Sent::Unsent(manage::DISCONNECTED.into()), false);
        };
        let current = || {
            watch
                .live_route(generation)
                .is_some_and(|live| Arc::ptr_eq(&live, &route))
        };
        let (remote, identity) = (&route.remote, &route.identity);
        let sent = self.runtime.block_on(async {
            match family {
                Family::SkillsRead => link::skills::read(remote, identity, ask, current).await,
                Family::SkillsChange => link::skills::change(remote, identity, ask, current).await,
                Family::Mcp => link::mcp_servers::send(remote, identity, ask, current).await,
            }
        });
        (sent, current())
    }

    fn read_via(&self, watch: &WorkWatch, generation: &str, family: Family, ask: Ask) -> Reached {
        let (sent, current) = self.send_page(watch, generation, family, ask);
        reached_read(sent, current)
    }

    fn change_via(&self, watch: &WorkWatch, generation: &str, family: Family, ask: Ask) -> Reached {
        reached_change(self.send_page(watch, generation, family, ask).0)
    }
}

#[uniffi::export]
impl Phone {
    // ------------------------------------------------------------ skills

    /// The skills on the work machine, by place. Asked when the page opens or
    /// the user asks, never on its own.
    pub fn read_skills(&self, watch: Arc<WorkWatch>, generation: String) -> SkillsReadOutcome {
        let reached = self.read_via(&watch, &generation, Family::SkillsRead, Ask::ListSkills);
        watch.manage(&generation, |m| m.skills.finish_read(reached))
    }

    /// A skill's `SKILL.md`, cut at the host's cap, which the outcome says.
    pub fn preview_skill(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        place: String,
        name: String,
    ) -> SkillPreviewOutcome {
        let ask = Ask::PreviewSkill { place, name };
        skills::finish_preview(self.read_via(&watch, &generation, Family::SkillsRead, ask))
    }

    /// Install or update shipped skills. A copy that was changed is left, and
    /// the outcome names it; `replace_left_skills` replaces it.
    pub fn change_shipped_skills(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        change: ShippedChange,
    ) -> ShippedChangeOutcome {
        let ask = match skills::change_ask(&change) {
            Ok(ask) => ask,
            Err(why) => return ShippedChangeOutcome::Failed { why },
        };
        let reached = self.change_via(&watch, &generation, Family::SkillsChange, ask);
        watch.manage(&generation, |m| m.skills.finish_change(reached))
    }

    /// Replace the copies the last run left alone because they were changed,
    /// each moved to a backup first. Only the user's explicit yes to the
    /// outcome's `replace_question` calls this; a copy that run did not leave
    /// is refused.
    pub fn replace_left_skills(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        copies: Vec<LeftCopyRef>,
    ) -> ShippedChangeOutcome {
        let asks = match watch.manage(&generation, |m| m.skills.replace_asks(&copies)) {
            Ok(asks) => asks,
            Err(why) => return ShippedChangeOutcome::Failed { why },
        };
        let mut reached = Vec::new();
        for ask in asks {
            let step = self.change_via(&watch, &generation, Family::SkillsChange, ask);
            let stop = !matches!(step, Reached::Answer(Answer::ShippedSkills { .. }));
            reached.push(step);
            if stop {
                break;
            }
        }
        watch.manage(&generation, |m| m.skills.finish_replace(reached))
    }

    pub fn check_skill_update(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        place: String,
        name: String,
    ) -> ExternalSkillOutcome {
        let reached = self.read_via(
            &watch,
            &generation,
            Family::SkillsRead,
            Ask::CheckSkillUpdate { place, name },
        );
        if matches!(reached, Reached::Unsupported) {
            return ExternalSkillOutcome::Failed {
                why: "Update the work host to check for skill updates.".into(),
            };
        }
        watch.manage(&generation, |m| m.skills.finish_resolve(reached))
    }

    /// Search skills.sh. An empty query asks nothing.
    pub fn search_skills(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        query: String,
    ) -> SkillSearchOutcome {
        let Some(ask) = skills::search_ask(&query) else {
            return SkillSearchOutcome::Found { hits: Vec::new() };
        };
        skills::finish_search(self.read_via(&watch, &generation, Family::SkillsRead, ask))
    }

    /// Read the repository the form names: a proposal, which writes nothing,
    /// or the skills to choose from.
    pub fn resolve_external_skill(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        form: ExternalSkillForm,
    ) -> ExternalSkillOutcome {
        let ask = match skills::resolve_ask(&form) {
            Ok(ask) => ask,
            Err(why) => return ExternalSkillOutcome::Failed { why },
        };
        let reached = self.read_via(&watch, &generation, Family::SkillsRead, ask);
        watch.manage(&generation, |m| m.skills.finish_resolve(reached))
    }

    /// Install the proposal `proposal_id` showed, once the user confirmed it.
    /// Only a proposal the core holds and nothing blocks is installed, and
    /// `confirmed` must be true.
    pub fn install_external_skill(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        proposal_id: String,
        confirmed: bool,
    ) -> SkillInstallOutcome {
        let ask = match watch.manage(&generation, |m| {
            m.skills.install_ask(&proposal_id, confirmed)
        }) {
            Ok(ask) => ask,
            Err(why) => return SkillInstallOutcome::Failed { why },
        };
        let reached = self.change_via(&watch, &generation, Family::SkillsChange, ask);
        watch.manage(&generation, |m| {
            m.skills.finish_install(&proposal_id, reached)
        })
    }

    /// Delete a skill the page lists, once the user confirmed the wording of
    /// `SkillEntryView::delete`.
    pub fn delete_skill(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        place: String,
        name: String,
        confirmed: bool,
    ) -> SkillDeleteOutcome {
        let ask = match watch.manage(&generation, |m| {
            m.skills.delete_ask(&place, &name, confirmed)
        }) {
            Ok(ask) => ask,
            Err(why) => return SkillDeleteOutcome::Failed { why },
        };
        let reached = self.change_via(&watch, &generation, Family::SkillsChange, ask);
        watch.manage(&generation, |m| {
            m.skills.finish_delete(&place, &name, reached)
        })
    }

    // ------------------------------------------------------- MCP servers

    /// The MCP servers the work machine keeps, with no secret value.
    pub fn read_mcp_servers(&self, watch: Arc<WorkWatch>, generation: String) -> McpReadOutcome {
        let reached = self.read_via(&watch, &generation, Family::Mcp, mcp::read_ask());
        let scopes = watch.supports_bot_mcp(&generation);
        watch.manage(&generation, |m| {
            m.mcp.offer_scopes(scopes);
            m.mcp.finish_read(reached)
        })
    }

    /// Make `change` to the list last read and save it whole. A stale list is
    /// refused with the fresh one; what the work host asks to be confirmed
    /// is answered as `NeedsConfirmation` and is not saved.
    pub fn save_mcp_servers(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        change: McpChange,
    ) -> McpSaveOutcome {
        let ask = match watch.manage(&generation, |m| m.mcp.save_ask(&change)) {
            Ok(ask) => ask,
            Err(outcome) => return *outcome,
        };
        let reached = self.change_via(&watch, &generation, Family::Mcp, ask);
        watch.manage(&generation, |m| m.mcp.finish_save(&change, reached))
    }

    /// Save the same change again, with the review the user saw and said yes
    /// to (`McpConfirmation::refs`). Never to be called without that yes.
    pub fn confirm_mcp_save(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        change: McpChange,
        shown: Vec<McpReviewRef>,
    ) -> McpSaveOutcome {
        let ask = match watch.manage(&generation, |m| m.mcp.confirm_ask(&change, &shown)) {
            Ok(ask) => ask,
            Err(outcome) => return *outcome,
        };
        let reached = self.change_via(&watch, &generation, Family::Mcp, ask);
        watch.manage(&generation, |m| m.mcp.finish_save(&change, reached))
    }

    /// The list as the core holds it, to show again after an outcome that
    /// carries none.
    pub fn held_mcp_servers(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
    ) -> Option<McpListPage> {
        watch.manage(&generation, |m| m.mcp.page())
    }

    /// Search the official registry. A query of fewer than three characters
    /// asks nothing; `cursor` is the `next_cursor` of the page before and
    /// appends to what was found for the same query.
    pub fn search_mcp_registry(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        query: String,
        cursor: Option<String>,
    ) -> McpRegistryOutcome {
        let ask = match watch.manage(&generation, |m| m.mcp.search_ask(&query, cursor)) {
            Ok(ask) => ask,
            Err(outcome) => return outcome,
        };
        let reached = self.read_via(&watch, &generation, Family::Mcp, ask);
        watch.manage(&generation, |m| m.mcp.finish_search(&query, reached))
    }

    pub fn remote_auth(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        id: String,
        request: mcp::RemoteAuthRequest,
    ) -> mcp::RemoteAuthResult {
        let Some(ask) = request.ask(id) else {
            return mcp::RemoteAuthResult::Failed {
                why: "Review the client again.".into(),
            };
        };
        mcp::auth_result(self.read_via(&watch, &generation, Family::Mcp, ask))
    }

    /// Ask whether a kept server answers. Only when the user presses Check.
    pub fn probe_mcp_server(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        id: String,
    ) -> McpProbeOutcome {
        let ask = match watch.manage(&generation, |m| m.mcp.probe_ask(&id)) {
            Ok(ask) => ask,
            Err(why) => return McpProbeOutcome::Failed { why },
        };
        mcp::finish_probe(self.read_via(&watch, &generation, Family::Mcp, ask))
    }

    /// The servers the user's other tools have, with names and no values.
    /// Only when the user asks to scan.
    pub fn discover_mcp_servers(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
    ) -> McpDiscoverOutcome {
        mcp::finish_discover(self.read_via(&watch, &generation, Family::Mcp, mcp::discover_ask()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mcp_servers::McpDefinitionInput;
    use tokio::sync::watch;

    struct NoBridge;
    impl Tailcat for NoBridge {
        fn start(&self, _: String) -> u16 {
            0
        }
        fn stop(&self, _: u16) {}
    }

    /// A watch with no live route, as one is while the machine is away.
    fn disconnected() -> (tempfile::TempDir, Arc<Phone>, Arc<WorkWatch>) {
        let dir = tempfile::tempdir().unwrap();
        let phone = Phone::new(dir.path().display().to_string(), Arc::new(NoBridge)).unwrap();
        let task = phone.runtime.spawn(std::future::pending::<()>());
        let (_routes, update_routes) = watch::channel(None);
        let watch = Arc::new(WorkWatch {
            key: Fingerprint::of(b"test"),
            task: task.abort_handle(),
            display: watch::channel(DisplayPhase::default()).0,
            selection: watch::channel(None).0,
            usage_shown: watch::channel(false).0,
            machine_ports_shown: watch::channel(false).0,
            session_usage_shown: watch::channel(false).0,
            task_usage_shown: watch::channel(None).0,
            earlier_shown: watch::channel(None).0,
            issue_pulls_shown: watch::channel(BTreeSet::new()).0,
            update_routes,
            state: Arc::default(),
            management: Mutex::default(),
        });
        (dir, phone, watch)
    }

    fn form() -> McpDefinitionInput {
        McpDefinitionInput {
            id: String::new(),
            name: "files".into(),
            enabled: false,
            agents: Vec::new(),
            bots_only: None,
            origin: crate::mcp_servers::McpOriginInput::Custom,
            transport: crate::mcp_servers::McpTransportInput::Remote {
                url: "https://example.com/mcp".into(),
                headers: Vec::new(),
            },
        }
    }

    #[test]
    fn every_ask_of_the_pages_on_a_watch_with_no_route_fails_as_disconnected() {
        let (_dir, phone, watch) = disconnected();
        let g = || "gen".to_string();
        let gone = |why: &str| assert_eq!(why, manage::DISCONNECTED);
        let SkillsReadOutcome::Failed { why } = phone.read_skills(watch.clone(), g()) else {
            panic!("not failed")
        };
        gone(&why);
        let SkillPreviewOutcome::Failed { why } =
            phone.preview_skill(watch.clone(), g(), "claude".into(), "pdf".into())
        else {
            panic!("not failed")
        };
        gone(&why);
        let SkillSearchOutcome::Failed { why } =
            phone.search_skills(watch.clone(), g(), "pdf".into())
        else {
            panic!("not failed")
        };
        gone(&why);
        let form = ExternalSkillForm {
            source: "acme/skills".into(),
            skill: None,
            reference: None,
            name: String::new(),
            target: "claude".into(),
        };
        let ExternalSkillOutcome::Failed { why } =
            phone.resolve_external_skill(watch.clone(), g(), form)
        else {
            panic!("not failed")
        };
        gone(&why);
        let change = ShippedChange {
            skills: vec!["start-session".into()],
            places: vec!["claude".into()],
            update: false,
        };
        let ShippedChangeOutcome::Failed { why } =
            phone.change_shipped_skills(watch.clone(), g(), change)
        else {
            panic!("not failed")
        };
        gone(&why);
        let McpReadOutcome::Failed { why } = phone.read_mcp_servers(watch.clone(), g()) else {
            panic!("not failed")
        };
        gone(&why);
        let McpRegistryOutcome::Failed { why } =
            phone.search_mcp_registry(watch.clone(), g(), "files".into(), None)
        else {
            panic!("not failed")
        };
        gone(&why);
        let McpDiscoverOutcome::Failed { why } = phone.discover_mcp_servers(watch.clone(), g())
        else {
            panic!("not failed")
        };
        gone(&why);
    }

    #[test]
    fn a_change_with_nothing_read_is_refused_before_any_route_is_asked() {
        let (_dir, phone, watch) = disconnected();
        let g = || "gen".to_string();
        assert!(matches!(
            phone.install_external_skill(watch.clone(), g(), "made up".into(), true),
            SkillInstallOutcome::Failed { .. }
        ));
        assert!(matches!(
            phone.delete_skill(watch.clone(), g(), "claude".into(), "pdf".into(), true),
            SkillDeleteOutcome::Failed { .. }
        ));
        assert!(matches!(
            phone.save_mcp_servers(watch.clone(), g(), McpChange::Save { definition: form() }),
            McpSaveOutcome::Failed { .. }
        ));
        assert!(matches!(
            phone.confirm_mcp_save(watch.clone(), g(), McpChange::Confirm, Vec::new()),
            McpSaveOutcome::Failed { .. }
        ));
        assert!(matches!(
            phone.probe_mcp_server(watch.clone(), g(), "a".into()),
            McpProbeOutcome::Failed { .. }
        ));
        assert!(matches!(
            phone.replace_left_skills(watch.clone(), g(), Vec::new()),
            ShippedChangeOutcome::Failed { .. }
        ));
    }

    #[test]
    fn a_registry_search_of_two_characters_asks_nothing_even_when_disconnected() {
        let (_dir, phone, watch) = disconnected();
        assert!(matches!(
            phone.search_mcp_registry(watch.clone(), "gen".into(), "ab".into(), None),
            McpRegistryOutcome::TooShort { min: 3, .. }
        ));
        assert!(matches!(
            phone.search_skills(watch, "gen".into(), "  ".into()),
            SkillSearchOutcome::Found { hits } if hits.is_empty()
        ));
    }

    #[test]
    fn what_is_held_belongs_to_one_connection() {
        let (_dir, _phone, watch) = disconnected();
        let list = tsumugi_protocol::McpServerList {
            revision: "r1".into(),
            servers: Vec::new(),
            reserved: Vec::new(),
            agents: Vec::new(),
        };
        watch.manage("one", |m| {
            m.mcp
                .finish_read(Reached::Answer(Answer::McpServers(Box::new(list))))
        });
        assert!(watch.manage("one", |m| m.mcp.page()).is_some());
        assert!(watch.manage("two", |m| m.mcp.page()).is_none());
        assert!(watch.manage("one", |m| m.mcp.page()).is_none());
    }
}
