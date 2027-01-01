//! L’envoi d’une demande : à l’agent choisi par l’aiguilleur, ou à Alfred, puis sa réponse dans la pastille.

use super::learning;
use super::activities::live_view;
use super::targets;
use super::speaking;
use super::answer;
use crate::ai::api::{Routed, Target};
use crate::ai::api::By;
use crate::kernel::error::AppResult;
use crate::kernel::state::AppState;
use serde_json::Value;
use serde_json::json;
use std::sync::Arc;
use std::time::Duration;
use super::{AGENT_REQUEST, Answer, CONVERSATION_SETTING, Effect, Handed, Phase, Pill, Question, Sent, background, now_ms, other_leader, pill, pill_context, pill_conversation, prepared, questions, shared, speak_reply, subject, voice_context, voiced, publish};

/// Un tour d’agent peut être long : au-delà, la pastille dit que la coquille n’a pas répondu.
const AGENT_WAIT: Duration = Duration::from_secs(60 * 60);

/// Lance l’action préparée (AP-111). Rend ce qu’Alfred en dit, et ce qu’il reste à faire : rien si elle est faite (le fil de
/// l’agent en garde la trace), sinon l’accord et l’erreur partent à l’agent, qui reprend la main.
pub(super) async fn perform(state: &Arc<AppState>, generation: u64, question: Question, answer: Answer, contexts: Vec<Value>) -> (Option<String>, Effect) {
    let outcome = prepared::run(state, &question, &answer).await;
    let label = questions::label_of(&question, &answer).unwrap_or_default();
    let (message, told) = match outcome {
        prepared::Outcome::Running => return (None, Effect::None),
        prepared::Outcome::Done | prepared::Outcome::Already => {
            pill().ran(&question, &answer);
            publish(state, false);
            let done = questions::done_text(&question, &answer).unwrap_or_else(|| crate::kernel::i18n::tr("C’est fait."));
            let text = questions::answer_told(&question, &answer, Some("Alfred a lancé l’action que tu avais préparée, et elle est faite : ne la refais pas."));
            let (state, said) = (state.clone(), done.clone());
            background(async move {
                let noted = ask_agent(&state, uuid::Uuid::new_v4().to_string(), &question.conversation, false, text, contexts, questions::said(&question, &answer), Some(&said)).await;
                if let Err(error) = noted {
                    log::warn!("Action préparée faite, sans trace dans le fil de l’agent : {}", error.message);
                }
            });
            return (Some(done), Effect::None);
        }
        prepared::Outcome::Failed(error) => (
            format!("{label} : {} {error}", crate::kernel::i18n::tr("ça n’a pas marché, l’agent s’en occupe.")),
            format!("Alfred a lancé l’action que tu avais préparée, et elle a échoué : {error}\nVérifie d’abord qu’elle n’a rien fait, puis fais-la, telle que montrée, et dis-le en une phrase."),
        ),
        prepared::Outcome::Unknown(error) => (
            format!("{label} : {} {error}", crate::kernel::i18n::tr("je ne sais pas si c’est fait, l’agent vérifie.")),
            format!("Alfred a lancé l’action que tu avais préparée, et personne ne sait si elle a eu lieu : {error}\nVérifie chez le service. Ne la refais que si elle n’a pas eu lieu, telle que montrée, puis dis en une phrase ce qu’il en est."),
        ),
    };
    pill().stumbled(generation, &question, message.clone());
    let rest = Effect::Send {
        conversation: Some(question.conversation.clone()),
        text: questions::answer_told(&question, &answer, Some(&told)),
        question: Some(question.id.clone()),
        contexts,
        said: questions::said(&question, &answer),
    };
    (Some(message), rest)
}

/// Dit le texte à l’agent par la coquille, puis montre sa réponse.
pub(crate) async fn send(
    state: &Arc<AppState>,
    generation: u64,
    conversation: Option<String>,
    text: String,
    question: Option<String>,
    contexts: Vec<Value>,
    said: answer::Said,
) {
    let pastille = conversation.is_none();
    // Une demande libre de la pastille passe d’abord par l’aiguilleur (AP-91) : sûr de lui, il la confie seule à
    // l’agent qui la couvre ; sinon, ou au-delà d’un court délai, Alfred la prend comme avant.
    let mut request = None;
    if pastille && question.is_none() {
        let routed = route_free(state, &text).await;
        let by = routed.by();
        if let Some(target) = routed.target {
            send_routed(state, generation, routed.request, text, contexts, said, target, by).await;
            return;
        }
        request = Some(FreeRequest { id: routed.request, rerouted: None });
    }
    send_to_alfred(state, generation, conversation, text, question, contexts, said, request).await;
}

/// L’aiguilleur lit une demande libre, en sachant quel agent vient de parler. Une suite garde l’échange ; une nouvelle
/// demande le finit.
async fn route_free(state: &Arc<AppState>, text: &str) -> Routed {
    let speaking = speaking::current(state);
    let routed = state.port::<dyn crate::ai::api::Routing>().route(state, text, speaking).await;
    if !routed.follows {
        pill().exchange = None;
    }
    routed
}

/// Une demande libre de la pastille, suivie par l’aiguilleur.
pub(super) struct FreeRequest {
    /// Sa ligne dans le journal de l’aiguilleur.
    pub(super) id: String,
    /// L’agent qui a dit qu’elle n’était pas pour lui.
    pub(super) rerouted: Option<String>,
}

impl FreeRequest {
    /// Alfred la prend, dictée, écrite ou dite dans la conversation vocale : elle se suit de la même façon. Rend la
    /// consigne à joindre.
    fn taken(&self, state: &AppState, turn: &str, conversation: &str, text: &str, started: i64) -> Option<Value> {
        let routing = state.port::<dyn crate::ai::api::Routing>();
        let missing = crate::kernel::blocking::run(|| routing.missing_examples(state));
        let context = routing.alfred_context(Some(&self.id), self.rerouted.as_deref(), &missing);
        routing.sent_to_alfred(conversation, &self.id, text, started, self.rerouted.is_some());
        // Le message garde cet identifiant dans le fil d’Alfred (`PILL_TURN`, `agentBridge.ts`).
        crate::kernel::blocking::run(|| routing.journal_in_turn(state, &self.id, &format!("pill-{turn}")));
        pill().carried(text, crate::agents::api::ALFRED);
        context
    }

    /// Le tour d’Alfred est fini : son choix devient un exemple.
    fn finished(&self, state: &Arc<AppState>, generation: u64, conversation: &str, text: &str, answer: &AppResult<Value>) {
        let done = answer.as_ref().is_ok_and(|answer| answer["status"].as_str().unwrap_or("done") == "done");
        pill().sorted(text, done);
        learning::learn_later(state);
        pill().alfred_done(generation);
        let used = answer.as_ref().ok().and_then(|answer| answer["conversation"].as_str()).unwrap_or(conversation);
        crate::kernel::blocking::run(|| state.port::<dyn crate::ai::api::Routing>().alfred_finished(state, conversation, &self.id, used, done));
    }
}

/// La demande n’a pas abouti : la pastille le montre.
fn not_done(generation: u64, question: Option<&str>, message: &str, conversation: Option<String>) {
    pill().failed(generation, question, message, conversation);
}

/// La demande va chez Alfred (ou chez l’agent qui a posé la question). `request` : une demande libre de la pastille ; le
/// choix final d’Alfred est noté pour l’aiguilleur.
#[allow(clippy::too_many_arguments)]
pub(super) async fn send_to_alfred(
    state: &Arc<AppState>,
    generation: u64,
    conversation: Option<String>,
    text: String,
    question: Option<String>,
    mut contexts: Vec<Value>,
    said: answer::Said,
    request: Option<FreeRequest>,
) -> bool {
    let pastille = conversation.is_none();
    let conversation = match conversation {
        Some(conversation) => conversation,
        None => match pill_conversation(state) {
            Ok(id) => id,
            Err(error) => {
                pill().failed(generation, None, &error.message, None);
                publish(state, false);
                return false;
            }
        },
    };
    let started = now_ms();
    let voiced = voiced(&contexts);
    let turn = uuid::Uuid::new_v4().to_string();
    // Une réponse à une question : ce que ce tour en fait n’est pas à garder (AP-182).
    if question.is_some() {
        pill().settle_turn(&format!("pill-{turn}"));
    }
    if let Some(request) = &request {
        contexts.extend(request.taken(state, &turn, &conversation, &text, started));
        if request.rerouted.is_some() {
            given_back(state, generation, &text);
        }
    }
    // Un autre agent avait posé la question : c’est lui qui tourne, pas Alfred (AP-120).
    if (pastille || crate::kernel::blocking::run(|| other_leader(state, &conversation)).is_none()) && pill().takes(generation) {
        publish(state, false);
    }
    let asked = text.clone();
    let answer = ask_agent(state, turn, &conversation, pastille, text, contexts, said, None).await;
    if let Some(request) = &request {
        request.finished(state, generation, &conversation, &asked, &answer);
    }
    match answer {
        Ok(answer) => {
            let used = answer["conversation"].as_str().unwrap_or(&conversation).to_string();
            let status = answer["status"].as_str().unwrap_or("done");
            // Le tour a pu commencer après la demande (il attendait le précédent) : son début compte.
            let since = answer["startedAt"].as_i64().unwrap_or(started).max(started);
            let text = answer["text"].as_str().unwrap_or_default();
            // « C’est confié à Mails » passe dans la barre (AP-145) et ne se dit pas : le résultat viendra (AP-58).
            let entrusts = status == "done" && live_view::only_entrusts(&used, since, text);
            // De quoi elle parle (AP-143) : écrit par l’agent, sinon les premiers mots de sa demande.
            let about = subject::resolve(subject::About {
                written: subject::written(&answer),
                summary: subject::summary(&answer),
                request: (pastille && question.is_none()).then(|| asked.clone()),
                ..Default::default()
            });
            // Un autre agent a répondu : son nom paraît et se dit, et le fil d’Alfred en garde la trace (AP-64).
            let other = crate::kernel::blocking::run(|| other_leader(state, &used));
            if let (Some((agent, _)), "done", false) = (&other, status, text.trim().is_empty()) {
                crate::kernel::blocking::run(|| {
                    state.port::<dyn crate::agents::api::Traces>().record(state, crate::agents::api::Kind::Answer, agent, crate::agents::api::ALFRED, text, None);
                });
            }
            {
                let mut pill = pill();
                if let Some(question) = &question {
                    pill.delivered(question, status == "done");
                }
                if status == "done" {
                    let from = other.as_ref().map(|(agent, name)| (agent.as_str(), name.as_str()));
                    pill.answered(generation, answer["turn"].as_str(), &used, from, text, started, about);
                }
            }
            if status == "error" {
                pill().broke(generation, answer["turn"].as_str(), &used, &unfinished(&answer));
            } else if status != "done" {
                not_done(generation, None, &unfinished(&answer), Some(used.clone()));
            }
            publish(state, false);
            if status == "done" && voiced {
                let from = other.as_ref().map(|(_, name)| name.as_str());
                speak_reply(state, generation, &used, text, started, entrusts, still_working(&answer), from, answer["turn"].as_str()).await;
            }
            status == "done"
        }
        Err(error) => {
            not_done(generation, question.as_deref(), &error.message, None);
            publish(state, false);
            false
        }
    }
}

/// La demande part seule dans le fil de l’agent choisi par l’aiguilleur (AP-91), avec la marque « demande de
/// l’utilisateur » (AP-83 : un tour de la pastille, ses mots notés). Le fil d’Alfred garde « Confié à … » ; la réponse
/// paraît et se dit comme celle d’un agent (AP-64), par la voix d’Alfred. Si l’agent dit qu’elle n’est pas pour lui,
/// Alfred la reprend, et son choix vaut correction. `by` : l’aiguilleur, ou Alfred qui le corrige (`learned_correct`) ;
/// la seconde ne compte pas comme une route de l’aiguilleur.
#[allow(clippy::too_many_arguments)]
pub(super) async fn send_routed(
    state: &Arc<AppState>,
    generation: u64,
    request: String,
    text: String,
    mut contexts: Vec<Value>,
    said: answer::Said,
    target: Target,
    by: By,
) -> bool {
    handed_to(state, generation, &text, &target);
    let asked = text.clone();
    let kept_contexts = contexts.clone();
    let kept_said = said.clone();
    let routing = state.port::<dyn crate::ai::api::Routing>();
    {
        let (name, trace) = (&target.name, uuid::Uuid::new_v4().to_string());
        crate::kernel::blocking::run(|| {
            let told = match by {
                By::Router | By::Follow => {
                    routing.routed(state, &text);
                    routing.journal_in_trace(state, &request, &trace);
                    crate::kernel::i18n::fr(format!("Confié à {name} par l’aiguilleur de la pastille : « {text} »"))
                }
                By::Alfred => crate::kernel::i18n::fr(format!("Confié à {name} par Alfred, qui corrige l’aiguilleur de la pastille : « {text} »")),
            };
            state.port::<dyn crate::agents::api::Traces>().record_as(state, &trace, crate::agents::api::Kind::Mission, crate::agents::api::ALFRED, &target.id, &told, None);
        });
    }
    routing.routed_to(state, &target.id, &request);
    contexts.push(routing.routed_context(by));
    let conversation = format!("{}{}", targets::AGENT_TARGET, target.id);
    let started = now_ms();
    let voiced = voiced(&contexts);
    pill().carried(&text, &target.id);
    let answer = ask_agent(state, uuid::Uuid::new_v4().to_string(), &conversation, false, text.clone(), contexts, said, None).await;
    if routing.routed_finished(state, &target.id, &request) {
        log::info!("Aiguilleur : {} rend la demande, Alfred la reprend", target.name);
        return Box::pin(send_to_alfred(state, generation, None, text, None, kept_contexts, kept_said, Some(FreeRequest { id: request, rerouted: Some(target.name) }))).await;
    }
    pill().sorted(&text, answer.as_ref().is_ok_and(|answer| answer["status"].as_str().unwrap_or("done") == "done"));
    learning::learn_later(state);
    pill().settle(&target.id);
    match answer {
        Ok(answer) => {
            let used = answer["conversation"].as_str().unwrap_or(&conversation).to_string();
            let status = answer["status"].as_str().unwrap_or("done");
            let text = answer["text"].as_str().unwrap_or_default();
            let words = subject::About {
                written: subject::written(&answer),
                summary: subject::summary(&answer),
                request: Some(asked.clone()),
                ..Default::default()
            };
            let about = subject::resolve(words);
            if status == "done" && !text.trim().is_empty() {
                crate::kernel::blocking::run(|| {
                    state.port::<dyn crate::agents::api::Traces>().record(state, crate::agents::api::Kind::Answer, &target.id, crate::agents::api::ALFRED, text, None);
                });
            }
            if status == "done" {
                pill().answered(generation, answer["turn"].as_str(), &used, Some((&target.id, &target.name)), text, started, about);
            } else if status == "error" {
                pill().broke(generation, answer["turn"].as_str(), &used, &unfinished(&answer));
            } else {
                not_done(generation, None, &unfinished(&answer), Some(used.clone()));
            }
            publish(state, false);
            if status == "done" && voiced {
                speak_reply(state, generation, &used, text, started, false, still_working(&answer), Some(&target.name), answer["turn"].as_str()).await;
            }
            status == "done"
        }
        Err(error) => {
            not_done(generation, None, &error.message, None);
            publish(state, false);
            false
        }
    }
}

/// La réponse est là, et un sous-agent du harnais travaille encore : la suite viendra dans un autre tour (AP-87).
fn still_working(answer: &Value) -> bool {
    answer["working"] == true
}

/// Pourquoi le tour n’a pas abouti.
fn unfinished(answer: &Value) -> String {
    answer["error"].as_str().map(str::to_string).unwrap_or_else(|| crate::kernel::i18n::tr("L’agent n’a pas fini sa réponse."))
}

/// « → Mails » : la demande est chez cet agent, sans tour d’Alfred (AP-91).
fn handed_to(state: &AppState, generation: u64, text: &str, target: &Target) {
    #[cfg(test)]
    arrows::note(text, Some(&target.id));
    pill().hand_to(generation, text, &target.id, &target.name);
    publish(state, false);
}

/// L’agent rend la demande : la flèche s’en va, Alfred réfléchit.
fn given_back(state: &AppState, generation: u64, text: &str) {
    #[cfg(test)]
    arrows::note(text, None);
    pill().give_back(generation, text);
    publish(state, false);
}

/// Alfred confie à `agent` une demande qu’un autre agent a rendue : la flèche suit son choix (AP-91).
pub(crate) fn follows(text: &str, agent: &str) {
    #[cfg(test)]
    arrows::note(text, Some(agent));
    let Some(state) = shared() else { return };
    let name = state.port::<dyn crate::agents::api::Roster>().find(&state, agent).ok().flatten().map(|found| found.definition.name);
    if pill().follow(text, agent, name.as_deref().unwrap_or(agent)) {
        publish(&state, false);
    }
}

/// Les flèches demandées, par texte : la pastille est commune à tous les tests, son état ne se lit pas entre eux.
impl Pill {
    /// L’utilisateur attend encore la réponse à cette demande dans la pastille.
    pub(super) fn waits_for(&self, generation: u64) -> bool {
        generation == self.generation && self.dismissed != Some(generation)
    }

    /// Alfred prend la demande, que Laya n’a confiée à personne. `true` : ce que montre la pastille change.
    pub(super) fn takes(&mut self, generation: u64) -> bool {
        let current = self.phase == Phase::Thinking;
        if !current || !self.waits_for(generation) || self.took {
            return false;
        }
        self.took = true;
        self.thinks()
    }

    /// Alfred a confié le travail : il attend le compte rendu, au repos. `true` : ce que montre la pastille change.
    pub(super) fn entrusts(&mut self) -> bool {
        let thought = self.reflects();
        self.took = false;
        self.hand_over() || thought
    }

    /// La demande dont les mots se montrent : Alfred y réfléchit, ou un agent l’a reçue.
    pub(super) fn sent(&self) -> Option<&Sent> {
        self.sent.as_ref().filter(|sent| {
            let handed = !sent.to.is_empty() || sent.given_back;
            self.waits_for(sent.generation) && (self.phase == Phase::Thinking || (handed && self.phase == Phase::Closed))
        })
    }

    /// La pastille attend la réponse à sa demande, chez Alfred ou chez l’agent qui l’a reçue.
    pub(super) fn awaits_reply(&self) -> bool {
        self.thinks() || self.sent().is_some()
    }

    /// L’utilisateur parle, écrit ou écoute déjà autre chose.
    pub(super) fn is_taken(&self) -> bool {
        matches!(self.phase, Phase::Listening | Phase::Typing { .. } | Phase::Meeting { .. })
    }

    /// La demande est confiée sans tour d’Alfred (aiguilleur sûr de lui, ou correction) : « → Mails », et la barre
    /// d’Alfred se repose (AP-91).
    pub(super) fn hand_to(&mut self, generation: u64, text: &str, id: &str, name: &str) {
        if !self.waits_for(generation) || self.is_taken() {
            return;
        }
        let to = vec![Handed { id: id.to_string(), name: name.to_string(), worked: false }];
        self.sent = Some(Sent { generation, text: text.to_string(), to, given_back: false, told: false });
        self.hand_over();
    }

    /// L’agent dit que la demande n’est pas pour lui : Alfred la reprend, la flèche s’en va.
    pub(super) fn give_back(&mut self, generation: u64, text: &str) {
        if !self.waits_for(generation) || self.is_taken() {
            return;
        }
        self.sent = Some(Sent { generation, text: text.to_string(), to: Vec::new(), given_back: true, told: false });
        if self.phase == Phase::Closed {
            self.phase = Phase::Thinking;
        }
        self.took = true;
    }

    /// Alfred confie à un agent la demande qu’il a reprise : la flèche suit. `true` : ce que montre la pastille change.
    pub(super) fn follow(&mut self, text: &str, id: &str, name: &str) -> bool {
        let Some(sent) = self.sent.as_mut().filter(|sent| sent.given_back && sent.text == text) else { return false };
        if sent.to.iter().any(|known| known.id == id) {
            return false;
        }
        sent.to.push(Handed { id: id.to_string(), name: name.to_string(), worked: false });
        sent.told = false;
        true
    }

    /// L’agent a rendu sa réponse, ou s’est arrêté : il n’a plus la demande.
    pub(super) fn settle(&mut self, id: &str) -> bool {
        let Some(sent) = self.sent.as_mut() else { return false };
        let before = sent.to.len();
        sent.to.retain(|known| known.id != id);
        let changed = sent.to.len() != before;
        if changed && sent.to.is_empty() {
            self.sent = None;
        }
        changed
    }

    /// Le travail d’un agent change. Celui à qui Alfred a confié la demande reprise et qui s’arrête a fini.
    pub(super) fn agent_works(&mut self, id: &str, busy: bool) -> bool {
        let Some(sent) = self.sent.as_mut().filter(|sent| sent.given_back) else { return false };
        let Some(agent) = sent.to.iter_mut().find(|known| known.id == id) else { return false };
        if busy {
            agent.worked = true;
            return false;
        }
        agent.worked && self.settle(id)
    }

    /// Le tour d’Alfred est fini : sans agent, la demande n’attend plus personne.
    pub(super) fn alfred_done(&mut self, generation: u64) {
        if self.sent.as_ref().is_some_and(|sent| sent.generation == generation && sent.to.is_empty()) {
            self.sent = None;
        }
    }

    /// Un autre agent travaille à la demande : Alfred ne réfléchit plus, sa barre attend, au repos. La réponse se
    /// montrera quand même. Rend `true` si la pastille a changé.
    pub(super) fn hand_over(&mut self) -> bool {
        if self.phase != Phase::Thinking {
            return false;
        }
        self.phase = Phase::Closed;
        true
    }
}

/// Une question fermée sans réponse : la pastille le montre, son agent l’apprend en arrière-plan.
pub(super) fn tell_closed(state: &Arc<AppState>, conversation: String, text: String) {
    publish(state, false);
    let state = state.clone();
    background(async move {
        let told = ask_agent(&state, uuid::Uuid::new_v4().to_string(), &conversation, false, text, Vec::new(), answer::Said::default(), None).await;
        if let Err(error) = told {
            log::warn!("Question fermée, sans trace chez l’agent : {}", error.message);
        }
    });
}

#[cfg(test)]
pub(crate) mod arrows {
    use std::sync::Mutex;

    static NOTED: Mutex<Vec<(String, Option<String>)>> = Mutex::new(Vec::new());

    pub fn note(text: &str, agent: Option<&str>) {
        NOTED.lock().unwrap().push((text.to_string(), agent.map(str::to_string)));
    }

    pub fn of(text: &str) -> Vec<Option<String>> {
        NOTED.lock().unwrap().iter().filter(|(known, _)| known == text).map(|(_, agent)| agent.clone()).collect()
    }
}

/// Une demande corrigée repart seule vers le bon agent (`learned_correct`), en arrière-plan.
pub(crate) fn send_corrected_later(state: &Arc<AppState>, request: String, text: String, target: Target) {
    let state = state.clone();
    let generation = pill().generation;
    // Tout de suite : la flèche suit la correction avant même que la demande reparte.
    handed_to(&state, generation, &text, &target);
    background(async move {
        let said = questions::Said { words: Some(text.clone()), mockup: None };
        let mut contexts = vec![pill_context()];
        // Dans la conversation vocale, la réponse du bon agent se dit aussi.
        contexts.extend(super::live_session::active().then(voice_context));
        send_routed(&state, generation, request, text, contexts, said, target, By::Alfred).await;
    });
}

/// Dit le texte à l’agent de `conversation` par la coquille et attend sa réponse. La coquille a pu recréer la
/// conversation « Pastille » (supprimée ou archivée) : son nouvel identifiant est gardé.
///
/// `said` : l’avis donné sur une maquette est noté avant l’envoi, sinon l’agent créerait la page trop tôt et serait
/// refusé. Les mots de l’utilisateur partent avec le message : la coquille connaît la conversation qui les reçoit.
/// `id` : l’identifiant de la demande, que le message garde dans son fil.
/// `done` : Alfred a déjà fait ce que dit le texte ; le fil le garde, sans tour d’agent.
#[allow(clippy::too_many_arguments)]
pub(super) async fn ask_agent(
    state: &Arc<AppState>,
    id: String,
    conversation: &str,
    pastille: bool,
    text: String,
    contexts: Vec<Value>,
    said: questions::Said,
    done: Option<&str>,
) -> AppResult<Value> {
    if let Some((image, accepted)) = &said.mockup {
        let noted = crate::kernel::blocking::run(|| state.port::<dyn crate::studio::api::Mockups>().judged_by_image(state, std::path::Path::new(image), *accepted));
        if let Err(error) = noted {
            // La réponse part quand même : `place_page` redemandera l’accord.
            log::warn!("Avis sur la maquette non noté : {}", error.message);
        }
    }
    let payload = json!({
        "said": said.words,
        "conversation": conversation,
        "text": text,
        "contexts": contexts,
        "pastille": pastille,
        "done": done,
    });
    let answer = state.ask_ui_as(id, AGENT_REQUEST, payload, AGENT_WAIT).await?;
    let used = answer["conversation"].as_str().unwrap_or(conversation).to_string();
    if pastille && used != conversation {
        crate::kernel::blocking::run(|| {
            if let Ok(db) = state.app_db.lock() {
                let _ = crate::kernel::app_db::set_setting(&db, CONVERSATION_SETTING, &json!(used));
            }
        });
    }
    Ok(answer)
}
