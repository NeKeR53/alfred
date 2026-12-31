//! Le contrat du domaine (`api`), tenu par son propre code.

use crate::space::api::plugs::{plugs, AgentDeclarations, PageFollowers};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::BoxFuture;
use serde_json::Value;

use super::api::{
    Agent, Approvals, ApprovalOption, AutomationPage, Conversations, Delegations, Harness, Kind, PageCheck, PendingAnswer, Roster, Routable,
    ModuleAgents, OptionKind, Running, Runs, Sessions, Traces, BUILDER, USER,
};
use crate::functions::api::EventFollowers;
use crate::skills::api::{AgentDesk, Allow, Choice, Gate, SessionGates};
use crate::kernel::app_db::AgentScope;
use crate::marketplace::api::PageAgents;
use crate::studio::api::Handover;
use crate::kernel::error::AppResult;
use crate::kernel::ports::Ports;
use crate::kernel::space::Space;
use crate::kernel::state::AppState;
use crate::voice::api::Cast;
use crate::memory::api::AgentSources;

use crate::ai::api::{AgentModels, ModelChoice, Workforce};

struct Fiches;

impl Roster for Fiches {
    fn all(&self, state: &AppState) -> AppResult<Vec<Agent>> {
        crate::agents::agent_roster::all(state)
    }
    fn find(&self, state: &AppState, id: &str) -> AppResult<Option<Agent>> {
        crate::agents::agent_roster::find(state, id)
    }
    fn agent_of(&self, state: &AppState, conversation: &str) -> String {
        crate::agents::agent_roster::agent_of(state, conversation)
    }
    fn bind_delegate(&self, state: &AppState, conversation: &str, agent: &str) -> AppResult<()> {
        crate::agents::agent_roster::bind_delegate(state, conversation, agent)
    }
    fn automation_problem(&self, state: &AppState, space: &Space, id: &str) -> AppResult<Option<String>> {
        let _ = state;
        Ok(crate::agents::agent_roster::automation_problem(space, id))
    }
    fn successor(&self, state: &AppState, id: &str) -> String {
        crate::agents::agent_roster::trash::successor(state, id)
    }
    fn applied_autonomy(&self, state: &AppState, conversation: &Value) -> Option<String> {
        crate::agents::agent_roster::applied_autonomy(state, conversation)
    }
}

struct Harnesses;

impl Sessions for Harnesses {
    fn harness_of(&self, state: &AppState, conversation: &str) -> Option<Harness> {
        super::session::harness_of(state, conversation)
    }
    fn turn_of(&self, state: &AppState, conversation: &str) -> Option<String> {
        super::session::turn_of(state, conversation)
    }
    fn cwd_of(&self, state: &AppState, conversation: &str) -> Option<String> {
        super::session::cwd_of(state, conversation)
    }
    fn file_to_show(&self, reference: &str) -> AppResult<(PathBuf, u64)> {
        crate::agents::conversations::file_to_show(reference)
    }
    fn image_to_show(&self, reference: &str) -> AppResult<PathBuf> {
        crate::agents::conversations::image_to_show(reference)
    }
}

struct Guards;

impl SessionGates for Guards {
    fn of_conversation(&self, state: &AppState, conversation: &str) -> Option<Gate> {
        super::session::skill_gate(state, conversation)
    }
    fn of_agent(&self, state: &AppState, agent: &str) -> AppResult<Gate> {
        super::session::agent_skill_gate(state, agent)
    }
}

struct Desk;

impl AgentDesk for Desk {
    fn agent_of(&self, state: &AppState, conversation: &str) -> String {
        Fiches.agent_of(state, conversation)
    }
    fn bind_delegate(&self, state: &AppState, conversation: &str, agent: &str) -> AppResult<()> {
        Fiches.bind_delegate(state, conversation, agent)
    }
    fn script_file(&self, state: &AppState, space: &Space, conversation: &str, named: &str) -> AppResult<PathBuf> {
        let runs = state.port::<dyn Runs>();
        runs.script_file(space, &runs.qualify_script(space, &Fiches.agent_of(state, conversation), named))
    }
    fn strict(&self, state: &AppState, conversation: &str) -> bool {
        Cards.strict(state, conversation)
    }
    fn record(&self, state: &AppState, conversation: &str, subject: &str, reason: &str) {
        Cards.record(state, conversation, subject, reason)
    }
    fn ask<'a>(&'a self, state: &'a AppState, conversation: &'a str, title: &'a str, detail: &'a str, choices: &'a [Choice], wait: Duration) -> BoxFuture<'a, Option<String>> {
        let options = choices
            .iter()
            .map(|choice| {
                let kind = match choice.allow {
                    Allow::Once => OptionKind::Allow,
                    Allow::Always => OptionKind::AllowAlways,
                    Allow::Deny => OptionKind::Deny,
                };
                ApprovalOption::new(choice.id, choice.label, kind)
            })
            .collect();
        Cards.ask(state, conversation, title, detail, options, wait, None)
    }
}

struct Kept;

impl Conversations for Kept {
    fn saved(&self, state: &AppState, id: &str, space: Option<&str>) -> Option<Value> {
        crate::agents::conversations::saved(state, id, space)
    }
    fn running(&self, state: &AppState, space: &str) -> AppResult<Vec<Running>> {
        crate::agents::conversations::running(&*state.app_db()?, space)
    }
}

struct Cards;

impl Approvals for Cards {
    fn strict(&self, state: &AppState, conversation: &str) -> bool {
        crate::agents::consents::strict(state, conversation)
    }
    fn record(&self, state: &AppState, conversation: &str, subject: &str, reason: &str) {
        crate::agents::consents::record(state, conversation, subject, reason)
    }
    fn ask<'a>(
        &'a self,
        state: &'a AppState,
        conversation: &'a str,
        title: &'a str,
        detail: &'a str,
        options: Vec<ApprovalOption>,
        wait: Duration,
        pill_after: Option<Duration>,
    ) -> BoxFuture<'a, Option<String>> {
        Box::pin(super::session::ask_in_conversation(state, conversation, title, detail, options, wait, pill_after))
    }
    fn expect(&self, id: &str) -> Option<PendingAnswer> {
        let waiting = super::session::expect_own(id)?;
        Some(Box::new(move |wait| Box::pin(waiting.answer(wait))))
    }
    fn answer(&self, approval: &str, option: &str) {
        super::session::answer_own(approval, option)
    }
}

struct Tasks;

impl Delegations for Tasks {
    fn root_coordinator(&self, state: &AppState, conversation: &str) -> Option<String> {
        super::delegation::root_coordinator(state, conversation)
    }
    fn answering_coordinator(&self, state: &AppState, conversation: &str) -> Option<String> {
        super::delegation::coordinator_of(state, conversation).filter(|coordinator| !super::delegation::runs_for_another(state, coordinator))
    }
    fn is_delegate(&self, state: &AppState, conversation: &str) -> bool {
        super::delegation::is_delegate_conversation(state, conversation)
    }
    fn task_title(&self, state: &AppState, task: &str) -> Option<String> {
        super::delegation::key_of(state, task)
    }
    fn task_turn(&self, state: &AppState, task: &str) -> Option<String> {
        super::delegation::asked_in(state, task)
    }
    fn passage_ended(&self, state: &AppState, conversation: &str) -> usize {
        super::delegation::passage_ended(state, conversation)
    }
    fn take_refusals(&self, conversation: &str) -> Option<String> {
        super::unattended::take(conversation)
    }
    fn lateral_informs(&self, state: &AppState, message: &str) -> bool {
        crate::agents::agent_roster::lateral_informs(state, message)
    }
}

/// Les suivis d’agent qui attendent un événement (`ai.watch`) partent.
impl EventFollowers for Tasks {
    fn event_published(&self, space: &Space, event: &str, payload: &Value) {
        super::watches::published(space, event, payload)
    }
}

impl Handover for Tasks {
    fn handed_by(&self, state: &AppState, conversation: &str) -> Option<String> {
        if Roster::agent_of(&Fiches, state, conversation) != BUILDER {
            return None;
        }
        self.answering_coordinator(state, conversation)
    }
}

struct Thread;

impl Traces for Thread {
    fn record(&self, state: &AppState, kind: Kind, from: &str, to: &str, text: &str, source: Option<&str>) {
        crate::agents::agent_traces::record_from(state, kind, from, to, text, source)
    }
    fn record_as(&self, state: &AppState, id: &str, kind: Kind, from: &str, to: &str, text: &str, source: Option<&str>) {
        crate::agents::agent_traces::record_as(state, id, kind, from, to, text, source)
    }
    fn record_asked(&self, state: &AppState, from: &str, conversation: &str, text: &str, source: Option<&str>) {
        crate::agents::agent_traces::record_asked(state, from, conversation, text, source)
    }
}

impl Cast for Thread {
    fn agent_of(&self, state: &AppState, conversation: &str) -> String {
        Roster::agent_of(&Fiches, state, conversation)
    }
    fn name_of(&self, state: &AppState, agent: &str) -> Option<String> {
        crate::agents::agent_roster::find(state, agent).ok().flatten().map(|found| found.definition.name)
    }
    fn names(&self, state: &AppState) -> AppResult<Vec<String>> {
        Ok(crate::agents::agent_roster::all(state)?.into_iter().map(|agent| agent.definition.name).collect())
    }
    fn asked_since(&self, state: &AppState, since: i64) -> AppResult<Vec<(String, String)>> {
        crate::agents::agent_traces::asked_since(state, since)
    }
    fn mark_said(&self, state: &AppState, id: &str, said: &str) -> AppResult<()> {
        crate::agents::agent_traces::mark_said(state, id, said)
    }
    fn write_spoken(&self, state: &AppState, agent: &str, text: &str, source: Option<&str>) {
        crate::agents::agent_traces::record_from(state, Kind::Spoken, agent, USER, text, source)
    }
}

struct Unattended;

impl Runs for Unattended {
    fn script_file(&self, space: &Space, reference: &str) -> AppResult<PathBuf> {
        crate::agents::agent_scripts::file(space, reference)
    }
    fn qualify_script(&self, space: &Space, caller: &str, reference: &str) -> String {
        crate::agents::agent_scripts::qualify(space, caller, reference)
    }
    fn run_script<'a>(
        &'a self,
        state: &'a Arc<AppState>,
        space: &'a Space,
        reference: &'a str,
        scope: AgentScope,
        input: Value,
    ) -> BoxFuture<'a, (AppResult<Value>, Vec<String>)> {
        Box::pin(crate::agents::agent_scripts::run(state, space, reference, scope, input))
    }
    fn script_catalog(&self, state: &AppState, space: &Space) -> Vec<Value> {
        crate::agents::agent_scripts::catalog(state, space)
    }
    fn page_problems(&self, page: &PageCheck<'_>, exists: &dyn Fn(&str, &str) -> bool) -> Vec<String> {
        crate::agents::agent_pages::declaration_problems(page, exists)
    }
    fn prepare_page_run(&self, state: &AppState, space: &Space, reference: &str, conversation: &str) -> AppResult<AutomationPage> {
        let db = state.app_db()?;
        let page = crate::agents::agent_pages::automation_page(&db, space, reference)?;
        crate::agents::agent_pages::adopt(&db, space, &page, conversation)?;
        Ok(page)
    }
    fn carry_page_conversations(&self, state: &AppState, space: &Space, rename: &dyn Fn(&str) -> Option<String>) -> AppResult<()> {
        crate::agents::agent_pages::carry_conversations(state, space, rename)
    }
    fn module_merged(&self, state: &AppState, space: &Space, source: &str, target: &str) -> AppResult<()> {
        crate::agents::agent_pages::module_merged(state, space, source, target)
    }
}

struct MarketplacePages;

impl PageAgents for MarketplacePages {
    fn page_problems(&self, module: &crate::space::api::ModuleManifest, page: &crate::space::api::PageDecl, exists: &dyn Fn(&str, &str) -> bool) -> Vec<String> {
        let Some(agent) = &page.agent else { return Vec::new() };
        let check = PageCheck {
            module: &module.id,
            functions: module.functions.iter().map(|function| function.id.as_str()).collect(),
            in_tab: matches!(page.placement, crate::space::api::Placement::Tab { .. }),
            per_instance: page.per_instance.as_ref().is_some_and(|need| !need.trim().is_empty()),
            agent,
        };
        crate::agents::agent_pages::declaration_problems(&check, exists)
    }
}

impl AgentSources for Fiches {
    fn memory_sources(&self, state: &AppState) -> Vec<(String, String)> {
        crate::agents::agent_roster::memory_sources(state)
    }
}

struct PerModule;

impl ModuleAgents for PerModule {
    fn agent_problems(&self, agent: &crate::space::api::ModuleAgent) -> Vec<String> {
        crate::agents::module_agent::agent_problems(agent)
    }
}

impl AgentDeclarations for PerModule {
    fn page_problems(&self, page: &PageCheck<'_>, exists: &dyn Fn(&str, &str) -> bool) -> Vec<String> {
        Runs::page_problems(&Unattended, page, exists)
    }
    fn agent_problems(&self, agent: &crate::space::api::ModuleAgent) -> Vec<String> {
        ModuleAgents::agent_problems(self, agent)
    }
}

impl PageFollowers for Unattended {
    fn carry_page_conversations(&self, state: &AppState, space: &Space, rename: &dyn Fn(&str) -> Option<String>) -> AppResult<()> {
        Runs::carry_page_conversations(self, state, space, rename)
    }
    fn module_merged(&self, state: &AppState, space: &Space, source: &str, target: &str) -> AppResult<()> {
        Runs::module_merged(self, state, space, source, target)
    }
}

struct Stamped;

fn choice(harness: Harness) -> ModelChoice {
    ModelChoice { provider: harness.provider, model: harness.model }
}

impl AgentModels for Stamped {
    fn of_conversation(&self, state: &AppState, conversation: &str) -> Option<ModelChoice> {
        super::session::harness_of(state, conversation).map(choice)
    }
    fn of_module(&self, state: &AppState, module: &str) -> Option<ModelChoice> {
        crate::agents::module_agent::module_harness(state, module).map(choice)
    }
    fn of_agent(&self, state: &AppState, agent: &str) -> AppResult<ModelChoice> {
        let definition = crate::agents::agent_roster::usable(state, agent)?.definition;
        Ok(ModelChoice { provider: definition.provider, model: definition.model })
    }
}

struct Crew;

impl Workforce for Crew {
    fn routable(&self, state: &AppState) -> AppResult<Vec<Routable>> {
        crate::agents::agent_roster::routable(state)
    }
    fn name_of(&self, state: &AppState, agent: &str) -> Option<String> {
        crate::agents::agent_roster::find(state, agent).ok().flatten().map(|found| found.definition.name)
    }
    fn agent_of(&self, state: &AppState, conversation: &str) -> String {
        crate::agents::agent_roster::agent_of(state, conversation)
    }
}

/// Donne au reste d’Alfred ce que ce domaine sait faire.
pub fn register(ports: &Ports) {
    ports.provide::<dyn SessionGates>(Arc::new(Guards));
    ports.provide::<dyn AgentDesk>(Arc::new(Desk));
    ports.provide::<dyn PageAgents>(Arc::new(MarketplacePages));
    ports.provide::<dyn AgentModels>(Arc::new(Stamped));
    ports.provide::<dyn Workforce>(Arc::new(Crew));
    ports.provide::<dyn Roster>(Arc::new(Fiches));
    ports.provide::<dyn AgentSources>(Arc::new(Fiches));
    ports.provide::<dyn Sessions>(Arc::new(Harnesses));
    ports.provide::<dyn Conversations>(Arc::new(Kept));
    ports.provide::<dyn Approvals>(Arc::new(Cards));
    ports.provide::<dyn Delegations>(Arc::new(Tasks));
    ports.provide::<dyn EventFollowers>(Arc::new(Tasks));
    ports.provide::<dyn Handover>(Arc::new(Tasks));
    ports.provide::<dyn Traces>(Arc::new(Thread));
    ports.provide::<dyn Cast>(Arc::new(Thread));
    ports.provide::<dyn Runs>(Arc::new(Unattended));
    ports.provide::<dyn PageFollowers>(Arc::new(Unattended));
    ports.provide::<dyn ModuleAgents>(Arc::new(PerModule));
    plugs().provide::<dyn AgentDeclarations>(Arc::new(PerModule));
}
