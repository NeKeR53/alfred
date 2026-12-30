//! Le contrat du domaine (`api`), tenu par son propre code.

use std::any::Any;
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::BoxFuture;
use serde_json::{json, Value};

use super::api::{
    Activity, Announced, Announcement, Attention, Consent, ConsentKind, Content, Exchanges, Gone, MeetingSign, News, Part, Presence, Showing, Task, Teller,
    TurnEnd, TurnOrigin,
};
use super::{activities, closing, hearing, questions::Question, tell};
use crate::error::AppResult;
use crate::ports::Ports;
use crate::state::AppState;

struct Notices;
struct Shows;
struct Busy;
struct Signs;
struct Talk;

/// Donne au reste d’Alfred ce que ce domaine sait faire.
pub fn register(ports: &Ports) {
    super::ties::keep(ports.get(), ports.get());
    ports.provide::<dyn Attention>(Arc::new(Notices));
    ports.provide::<dyn Showing>(Arc::new(Shows));
    ports.provide::<dyn Presence>(Arc::new(Busy));
    ports.provide::<dyn Activity>(Arc::new(Signs));
    ports.provide::<dyn Exchanges>(Arc::new(Talk));
}

/// Un contenu vient de [`Showing::prepare`] : lui seul en fabrique.
fn question(content: Option<Content>) -> Option<Question> {
    content.and_then(Content::into_inner)
}

impl Attention for Notices {
    fn tell(&self, state: &Arc<AppState>, news: News<'_>) -> Option<String> {
        let News { agent, title, body, say, voice, run, failed, open, bell, show } = news;
        tell::tell(state, tell::Told { agent, title, body, say, voice, run, failed, open, bell, show: question(show) })
    }

    fn announce<'a>(&'a self, state: &'a Arc<AppState>, announcement: Announcement<'a>) -> BoxFuture<'a, Announced> {
        Box::pin(async move {
            let Announcement { conversation, name, title, body, show, failed, open_now } = announcement;
            let show = question(show);
            let shows = show.is_some();
            let settled = !failed && !shows && super::answered_already(state, conversation);
            let content = tell::announce(state, conversation, name, title, body, show, settled);
            let (told, content) = (content.as_ref().is_some_and(|(_, told)| *told), content.map(|(id, _)| id));
            let opened = match content.as_deref().filter(|_| shows) {
                Some(id) => super::open_if_asked(state, conversation, id, told, open_now).await,
                None => false,
            };
            Announced { content, told, settled, opened }
        })
    }

    fn alert(&self, state: &AppState, title: &str, failed: bool) {
        tell::card(state, title, failed);
    }

    fn reply(&self, state: &Arc<AppState>, said: &str, aloud: bool) {
        super::orders::told(state, said, aloud);
    }

    fn news_of(&self, conversation: &str) -> Option<String> {
        super::news_of(conversation)
    }

    fn ask_for_automation<'a>(&'a self, state: &'a AppState, automation: &'a str, args: &'a Value, wait: Duration) -> BoxFuture<'a, AppResult<Option<String>>> {
        Box::pin(async move {
            let mut card = super::questions::parse(args, &format!("automation:{automation}"), "Alfred", chrono::Utc::now().timestamp_millis())?;
            card.automation = Some(automation.to_string());
            super::ask_and_wait(state, card, wait).await
        })
    }

    fn ask_consent(&self, state: &AppState, consent: Consent<'_>, always: bool) -> bool {
        use crate::agents::event::{ApprovalOption, OptionKind};
        let options: Vec<ApprovalOption> = consent
            .options
            .iter()
            .map(|option| {
                let kind = match option.kind {
                    ConsentKind::Allow => OptionKind::Allow,
                    ConsentKind::AllowAlways => OptionKind::AllowAlways,
                    ConsentKind::Deny => OptionKind::Deny,
                };
                ApprovalOption::new(option.id, option.label, kind)
            })
            .collect();
        super::mirror_approval(state, consent.conversation, consent.id, consent.title, consent.detail, &options, always)
    }

    fn consent_answered(&self, approval: &str) {
        super::approval_answered(approval);
    }

    fn consent_closed(&self, state: &AppState, approval: &str) {
        super::approval_closed(state, approval);
    }

    fn questions_of(&self, state: &AppState, agent: &str) -> Vec<Value> {
        closing::of_agent(state, agent)
    }

    fn withdraw(&self, state: &AppState, gone: Gone<'_>) {
        match gone {
            Gone::Conversation(id) => closing::drop_questions(state, |question| question.conversation == id),
            Gone::Agent(id) => closing::agent_removed(state, id),
            Gone::Automation(id) => closing::automation_gone(state, id),
        }
    }

    fn dictation_failed<'a>(&'a self, state: &'a Arc<AppState>, message: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(super::listening_failed(state, message))
    }

    fn listening_refused(&self, state: &Arc<AppState>, conversation: &str, reason: &str) {
        hearing::failed(state, conversation, reason);
    }
}

impl Showing for Shows {
    fn prepare(&self, state: &AppState, conversation: &str, agent: &str, title: &str, args: &Value, voice: Option<Teller<'_>>) -> AppResult<Content> {
        let mut shown = super::contents::of_shows(state, conversation, agent, title, args)?;
        if let Some(voice) = voice {
            let (id, name) = (voice.id.map(str::to_string), voice.name.map(str::to_string));
            shown.told_by(&crate::voice::library::Wanted { id, name, hint: None });
        }
        Ok(Content::new(shown))
    }

    fn show_meeting(&self, state: &AppState, conversation: &str, meeting: &str, title: &str, part: Option<Part>) -> bool {
        let direct = super::request::take(state, conversation, false, false).is_some() && hearing::open_asked(state, meeting, part);
        direct || hearing::offer(state, meeting, title, part)
    }

    fn close_meeting(&self, state: &AppState) {
        hearing::enlarge(state, None, None);
    }

    fn meeting_changed(&self, state: &AppState, meeting: &str) {
        super::voices::follow(state, meeting);
    }

    fn offer_voice(&self, state: &Arc<AppState>, meeting: &str, name: &str) {
        super::voices::offer_and_show(state, meeting, name);
    }

    fn forget_meeting(&self, state: &AppState, meeting: &str) {
        hearing::forget(state, meeting);
    }

    fn recording_kept(&self, state: &AppState, meeting: &str) {
        let kept = super::live::recorded(meeting).unwrap_or_else(|| crate::i18n::tr("Réunion gardée."));
        super::followup::kept(state, meeting, &kept);
    }

    fn follow_up_ready(&self, state: &Arc<AppState>, meeting: &str, proposals: usize, failed: bool) {
        super::followup::ready(state, meeting, crate::meetings::api::Ready { proposals, failed });
    }

    fn restore_follow_up(&self, state: &AppState, meeting: &str) {
        super::followup::restore(state, meeting);
    }

    fn meeting_says(&self, state: &AppState, meeting: &str, phrase: &str) {
        super::followup::kept(state, meeting, phrase);
    }

    fn withdraw_follow_up(&self, state: &AppState, meeting: &str) {
        super::followup::withdraw(state, meeting);
    }

    fn accept_follow_up<'a>(&'a self, state: &'a Arc<AppState>, meeting: String, checked: Vec<String>) -> BoxFuture<'a, AppResult<Value>> {
        Box::pin(super::followup::accept(state, meeting, checked))
    }

    fn mail_follow_up<'a>(&'a self, state: &'a Arc<AppState>, meeting: String) -> BoxFuture<'a, AppResult<Value>> {
        Box::pin(super::followup::mail(state, meeting))
    }
}

impl Presence for Busy {
    fn in_meeting_reply(&self) -> bool {
        super::meeting::active()
    }

    fn answering_in_meeting(&self, conversation: &str) -> bool {
        super::meeting::answering(conversation)
    }

    fn in_live_conversation(&self) -> bool {
        super::live::active()
    }

    fn say_in_live(&self, phrase: &str) -> bool {
        super::live::announce(phrase)
    }

    fn presenting(&self) -> bool {
        super::has_tale()
    }

    fn media_playing(&self) -> bool {
        super::player::playing()
    }

    fn user_name(&self) -> String {
        super::live::user_name()
    }

    fn is_user(&self, name: &str, user: &str) -> bool {
        super::live::is_user(name, user)
    }
}

impl Activity for Signs {
    fn view(&self) -> Value {
        activities::view_value()
    }

    fn tasks_of(&self, agent: &str) -> Vec<Task> {
        activities::tasks_of(agent)
    }

    fn entrusted(&self, coordinator: &str) {
        activities::entrusted(coordinator);
    }

    fn delegations(&self, state: &AppState, working: Vec<(String, usize, usize)>) {
        activities::sync_delegation(state, working);
    }

    fn automation_running(&self, state: &AppState, automation: &str, name: &str, conversation: &str) -> Box<dyn Any + Send> {
        Box::new(activities::automation(state, automation, name, conversation))
    }

    fn turn_ended(&self, state: &AppState, conversation: &str) {
        activities::turn_ended(state, conversation);
    }

    fn stop_agent(&self, state: &Arc<AppState>, agent: &str) {
        let (state, agent) = (state.clone(), agent.to_string());
        super::background(async move {
            let target = format!("{}{agent}", super::api::AGENT_TARGET);
            if let Err(error) = state.ask_ui(super::api::STOP_REQUEST, json!({ "conversation": target }), Duration::from_secs(10)).await {
                log::info!("Aiguilleur : tâche de {agent} non arrêtée : {}", error.message);
            }
        });
    }

    fn meeting(&self, state: &AppState, meeting: &str, sign: MeetingSign<'_>) {
        match sign {
            MeetingSign::Opening { title } => activities::meeting_opening(state, meeting, title),
            MeetingSign::Started { title, continuous } => activities::meeting_started(state, meeting, title, continuous),
            MeetingSign::Page(page) => activities::meeting_page(state, meeting, page),
            MeetingSign::Conversation(conversation) => activities::meeting_conversation(state, meeting, conversation),
            MeetingSign::Mic(heard) => activities::meeting_mic(state, meeting, heard),
            MeetingSign::Ended => activities::meeting_ended(state, meeting),
        }
    }

    fn heard(&self, meeting: &str, start_ms: u64, end_ms: u64, track: usize, text: &str) {
        super::live::heard(meeting, start_ms, end_ms, track, text);
    }

    fn passage_of(&self, state: &AppState, conversation: &str) -> Option<String> {
        tell::passage_of(state, conversation)
    }

    fn passage_ended(&self, automation: &str) {
        tell::passage_ended(automation);
    }

    fn declare_failure(&self, conversation: &str, cause: String) {
        tell::declare_failure(conversation, cause);
    }

    fn take_failure(&self, conversation: &str) -> Option<String> {
        tell::take_failure(conversation)
    }

    fn take_told(&self, run: &str) -> bool {
        tell::take_told(run)
    }

    fn schedules_changed(&self, state: &Arc<AppState>) {
        super::launch::watch(state);
    }

    fn sound_changed(&self) {
        super::refresh_icon();
    }
}

impl Exchanges for Talk {
    fn request_for_user(&self, state: Arc<AppState>, text: String, contexts: Vec<Value>, routed: Option<crate::ai::api::Routed>) -> BoxFuture<'static, bool> {
        Box::pin(super::followup::request(state, text, contexts, routed))
    }

    fn said_by_user(&self, state: &AppState, conversation: &str, text: &str) {
        super::request::spoke(state, conversation, text);
    }

    fn outgoing(&self, state: &AppState, conversation: Option<&str>, message: Option<&str>, text: String) -> String {
        let text = super::contents::with_hint(text);
        let Some(conversation) = conversation else { return text };
        super::request::delivered(state, conversation, message);
        let text = closing::with_open(state, conversation, message, text);
        super::typed::with_notes(conversation, text)
    }

    fn mission_asked_again(&self, state: &AppState, coordinator: &str, mission: &str) {
        super::settled::asked_again(state, coordinator, mission);
    }

    fn conversation_deleted(&self, state: &AppState, conversation: &str) {
        super::conversation_deleted(state, conversation);
    }

    fn in_alfred_thread(&self, state: &AppState, conversation: &str) -> bool {
        super::in_alfred_thread(state, conversation)
    }

    fn follows(&self, text: &str, agent: &str) {
        super::follows(text, agent);
    }

    fn resend(&self, state: &Arc<AppState>, request: String, text: String, agent: String, name: String) {
        super::send_corrected_later(state, request, text, crate::ai::api::Target { id: agent, name });
    }

    fn closing_phrase(&self, state: &AppState, turn: TurnEnd<'_>) -> Option<String> {
        use crate::voice::reply::Origin;
        let origin = match turn.origin {
            TurnOrigin::Voice => Origin::Voice,
            TurnOrigin::Typed => Origin::Typed,
            TurnOrigin::Background => Origin::Background,
        };
        super::end_of_turn(state, turn.conversation, turn.since, turn.text, turn.asked, origin, turn.working)
            .filter(|_| super::first_aloud(turn.conversation, turn.turn))
    }

    fn said_aloud(&self, phrase: &str) {
        super::orders::said_aloud(phrase);
    }

    fn without_marks(&self, reply: &str) -> String {
        super::subject::strip(reply).0
    }

    fn marked_say(&self, reply: &str) -> Option<String> {
        super::subject::said(reply)
    }

    fn marked_aloud(&self, reply: &str) -> Option<String> {
        super::subject::said_aloud(reply)
    }

    fn marked_voice(&self, reply: &str) -> Option<String> {
        super::subject::said_voice(reply)
    }

    fn order_words(&self, text: &str) -> String {
        super::orders::bare(text)
    }

    fn names_music(&self, said: &str) -> bool {
        super::orders::names_music(said)
    }
}
