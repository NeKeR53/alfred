//! Ce que Laya apprend des gestes de l’utilisateur (AP-112). Il ne corrige jamais lui-même, et seuls ses mots deviennent
//! des exemples :
//!
//! - **Pas sûr** : ses mots partent à l’agent avec une courte consigne. L’agent dit ce qu’ils voulaient
//!   (`alfred pill_gesture <geste>`) : Alfred fait le geste, et range la phrase dans `pastille/geste`.
//! - **Corrigé** : Laya a fait un geste, et l’utilisateur l’annule ou commence par « non, … » dans les secondes qui
//!   suivent. Sa première phrase vaut alors correction.

use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};

use super::gestures::{self, Act, Screen};
use super::questions::{self, Answer, Question};
use super::{consent, prepared, publish, run, Effect, Phase, Pill};
use crate::kernel::error::{arg, AppError, AppResult};
use super::ties::laya;
use crate::ai::api::{Decisions, Entry, Gesture, GestureDone, Named, Routing, Source, Status, GESTURE_ID, GESTURE_MAX_WORDS};
use crate::kernel::state::AppState;

/// Des mots dits après un geste le corrigent pendant ce temps.
const AFTER: Duration = Duration::from_secs(15);
/// Ce que l’agent dit d’une réponse libre à une vieille question. Laya n’en apprend rien.
const REPLY: &str = "repondre";
/// Phrases en attente d’un geste, au plus : une par question.
const MAX_UNCLEAR: usize = 20;

/// Des mots que Laya n’a pas compris, partis à l’agent avec ce qui était affiché.
#[derive(Debug, Clone)]
pub struct Unclear {
    screen: Screen,
    text: String,
    /// Dits devant une vieille question : une nouvelle demande, sauf si l’agent y lit une réponse (AP-117).
    behind: bool,
    /// Vieille question : l’agent qui traite ces mots.
    carrier: Option<String>,
}

/// Ce que le fil d’Alfred montre d’un geste de Laya, noté dans le journal de l’aiguilleur (AP-120).
#[derive(Debug, Clone, PartialEq)]
pub enum Noted {
    /// Elle l’a fait, pour ces mots, devant une question de cette conversation.
    Made { id: String, at: i64, text: String, gesture: Gesture, conversation: String },
    /// L’utilisateur l’a repris.
    TakenBack(String),
}

/// Le dernier geste fait par Laya, tant qu’il peut être corrigé.
#[derive(Debug, Clone)]
pub struct Made {
    /// Sa ligne dans le journal.
    id: String,
    question: Question,
    text: String,
    gesture: Gesture,
    at: std::time::Instant,
}

impl Unclear {
    pub(super) fn is_for(&self, question: &str) -> bool {
        self.screen.question.id == question
    }
}

impl Made {
    pub(super) fn conversation(&self) -> String {
        self.question.conversation.clone()
    }

    /// Ce que lit l’agent quand l’utilisateur corrige un geste déjà fait.
    pub(super) fn complaint(&self, words: &str) -> String {
        format!(
            "À propos de ta question dans la pastille (« {} ») : Alfred a lu « {} » comme « {} » et l’a fait. L’utilisateur corrige : « {words} ». Vois ce qui est déjà parti, répare si c’est possible, et dis-le en une phrase.",
            self.question.question,
            self.text,
            self.gesture.id()
        )
    }
}

/// Une phrase de l’utilisateur et le geste qu’elle voulait.
#[derive(Debug, Clone, PartialEq)]
pub struct Lesson {
    pub text: String,
    pub gesture: Gesture,
    pub source: Source,
}

impl Pill {
    /// Laya vient de faire ce geste pour ces mots.
    pub(super) fn made(&mut self, screen: &Screen, text: &str, gesture: Gesture) {
        // Devant une question d’Alfred, les mots portent des noms : ils ne s’apprennent pas.
        if screen.question.own.is_some() {
            return;
        }
        let id = uuid::Uuid::new_v4().to_string();
        let conversation = screen.question.conversation.clone();
        self.noted.push(Noted::Made { id: id.clone(), at: super::now_ms(), text: text.to_string(), gesture, conversation });
        self.made = Some(Made { id, question: screen.question.clone(), text: text.to_string(), gesture, at: std::time::Instant::now() });
    }

    /// De nouveaux mots arrivent : disent-ils que le geste d’avant était faux ? `now` : le geste qu’ils veulent, s’il est
    /// compris. Rend le geste corrigé.
    pub(super) fn corrected(&mut self, text: &str, now: Option<Gesture>) -> Option<Made> {
        let made = self.made.take().filter(|made| made.at.elapsed() < AFTER)?;
        if !consent::holds_back(text) {
            return None;
        }
        // Après « suivant », un simple « non » répond à la question affichée.
        let moved = matches!(made.gesture, Gesture::Next | Gesture::Previous | Gesture::See | Gesture::Close);
        if moved && matches!(now, Some(Gesture::Refuse) | None) {
            return None;
        }
        let gesture = now.filter(|now| *now != made.gesture && *now != Gesture::Refuse).unwrap_or(Gesture::Other);
        self.lessons.push(Lesson { text: made.text.clone(), gesture, source: Source::Correction });
        self.noted.push(Noted::TakenBack(made.id.clone()));
        Some(made)
    }

    /// « Annuler » : le geste de Laya sur cette question était faux.
    pub(super) fn undone(&mut self, question: &str) {
        if let Some(made) = self.made.take_if(|made| made.question.id == question) {
            self.noted.push(Noted::TakenBack(made.id));
            self.lessons.push(Lesson { text: made.text, gesture: Gesture::Other, source: Source::Correction });
        }
    }

    /// Ces mots partent à l’agent : il dira ce qu’ils voulaient. Rend la consigne à joindre.
    pub(super) fn unclear(&mut self, screen: &Screen, text: &str) -> Value {
        self.await_gesture(screen, text, false);
        context(screen)
    }

    fn await_gesture(&mut self, screen: &Screen, text: &str, behind: bool) {
        self.unclear.retain(|known| known.screen.question.id != screen.question.id && !(behind && known.behind));
        if self.unclear.len() >= MAX_UNCLEAR {
            self.unclear.remove(0);
        }
        self.unclear.push(Unclear { screen: screen.clone(), text: text.to_string(), behind, carrier: None });
    }

    /// Une demande part devant une vieille question, sans que Laya sache si elle y répond. Rend la consigne à joindre.
    pub(super) fn left_behind(&mut self, screen: &Screen, text: &str) -> Value {
        self.await_gesture(screen, text, true);
        behind_context(screen)
    }

    /// L’agent `agent` reçoit ces mots : lui seul peut dire qu’ils répondaient à la vieille question.
    pub(super) fn carried(&mut self, text: &str, agent: &str) {
        for known in self.unclear.iter_mut().filter(|known| known.behind && known.text == text) {
            known.carrier = Some(agent.to_string());
        }
    }

    /// Le tour est fini. L’agent n’y a pas lu de réponse : c’était une nouvelle demande, et Laya l’apprend. Des mots qui
    /// nomment un choix de la carte n’apprennent rien : l’agent a pu oublier de le dire.
    pub(super) fn sorted(&mut self, text: &str, finished: bool) {
        let Some(at) = self.unclear.iter().position(|known| known.behind && known.text == text) else { return };
        let Unclear { screen, text, .. } = self.unclear.remove(at);
        if finished && screen.question.own.is_none() && !gestures::names_something(&text, &screen) {
            self.lessons.push(Lesson { text, gesture: Gesture::Other, source: Source::Alfred });
        }
    }

    /// L’agent qui traite la demande y lit une réponse à la vieille question ; `None` : une réponse libre. `mine` : il l’a
    /// posée lui-même, dans ce fil. Rend le reste à faire, et ce que l’agent lit.
    pub(super) fn answered_behind(&mut self, unclear: &Unclear, gesture: Option<Gesture>, target: Option<&str>, mine: bool) -> AppResult<(Effect, String)> {
        let Unclear { screen, text, .. } = unclear;
        let question = &screen.question;
        let id = &question.id;
        if gesture == Some(Gesture::Other) {
            return Ok((Effect::None, "Compris : c’est une nouvelle demande, traite-la. La question reste en attente.".into()));
        }
        if self.answering.contains(id) || !self.queue.iter().any(|asked| asked.id == *id) {
            return Ok((Effect::None, "Cette question n’attend plus de réponse : traite ces mots comme une nouvelle demande.".into()));
        }
        if mine || question.own.is_some() {
            // Comme des mots dits devant une question fraîche : ce tour y répond.
            self.answering.insert(id.clone());
            self.drop_twin(question);
            let done = match gesture {
                Some(gesture) => self.gestured(unclear, gesture, target),
                None => Ok((Effect::None, "L’utilisateur répond à ta question avec ses mots. Continue avec cette réponse.".into())),
            };
            self.taken_back.remove(id);
            let (effect, next) = done.inspect_err(|_| {
                self.answering.remove(id);
            })?;
            if effect == Effect::None && self.answering.remove(id) {
                self.queue.retain(|asked| asked.id != *id);
            }
            return Ok((effect, next));
        }
        let act = match gesture {
            Some(gesture) => gestures::meant_by_agent(gesture, text, target, screen)?,
            None => Act::Answer(Answer::Words(text.clone())),
        };
        let shows = matches!(act, Act::Show(_));
        let effect = self.act(id, act, text.clone());
        let next = if shows {
            "Le contenu est ouvert à l’écran ; la question attend toujours. Termine ton tour sans rien dire.".to_string()
        } else {
            format!("Alfred transmet la réponse à {}, qui a posé la question. Termine ton tour sans rien dire.", question.agent)
        };
        Ok((effect, next))
    }

    /// L’agent a dit quel geste ces mots voulaient. Rend le reste à faire, et ce que l’agent lit.
    pub(super) fn gestured(&mut self, unclear: &Unclear, gesture: Gesture, target: Option<&str>) -> AppResult<(Effect, String)> {
        let Unclear { screen, text, .. } = unclear;
        let question = &screen.question;
        let act = gestures::meant_by_agent(gesture, text, target, screen)?;
        if question.own.is_some() {
            return Ok(self.gestured_own(screen, text, act));
        }
        let answer = match &act {
            Act::Approve(item) => Some(Answer::Approve(item.clone())),
            Act::Answer(answer) => Some(answer.clone()),
            _ => None,
        };
        if let Some(answer) = answer {
            if prepared::of(question, &answer).is_some() && self.take_back(screen) {
                return Ok((
                    self.act(&question.id, act, text.clone()),
                    "Alfred lance l’action que tu as préparée. Ne la fais pas toi-même : termine ton tour sans rien dire.".into(),
                ));
            }
            let label = questions::label_of(question, &answer);
            return Ok((
                Effect::None,
                match (&answer, label) {
                    (Answer::Approve(_), _) => "L’utilisateur est d’accord. Fais-le maintenant, tel que montré, puis dis-le en une phrase.".into(),
                    (_, Some(label)) => format!("L’utilisateur choisit « {label} ». Continue avec cette réponse."),
                    _ => "L’utilisateur a choisi. Continue avec cette réponse.".into(),
                },
            ));
        }
        Ok(match act {
            Act::Browse(_) | Act::Show(_) | Act::Close => {
                if !self.take_back(screen) {
                    return Ok((Effect::None, "Cette question n’est plus affichée : réponds à l’utilisateur.".into()));
                }
                let effect = self.act(&question.id, act, text.clone());
                let stuck = matches!(self.phase, Phase::Reply { .. });
                let next = if stuck { "Il n’y a rien de plus dans ce sens : Alfred l’a dit." } else { "C’est fait à l’écran." };
                (effect, format!("{next} Ta question attend toujours sa réponse : termine ton tour sans rien dire."))
            }
            Act::Decline(_) => (Effect::None, "L’utilisateur refuse : ne fais rien. Termine ton tour en une phrase courte.".into()),
            Act::Change { .. } | Act::AskChange(_) => (Effect::None, "Prépare la nouvelle version d’après ses mots, puis repose la question.".into()),
            _ => (Effect::None, "Compris. Réponds à ses mots.".into()),
        })
    }

    /// Alfred a posé cette question : il fait lui-même ce que l’agent a compris.
    fn gestured_own(&mut self, screen: &Screen, text: &str, act: Act) -> (Effect, String) {
        let id = &screen.question.id;
        if act == Act::Words {
            return (Effect::None, "Compris. Réponds à ses mots.".into());
        }
        if !self.take_back(screen) {
            return (Effect::None, "Cette question n’est plus affichée : réponds à l’utilisateur.".into());
        }
        let effect = self.act(id, act, text.to_string());
        let next = if effect == Effect::None && self.own(id).is_some() {
            "La question reste affichée : garder une voix demande un oui clair, un nom mal compris se vérifie. Termine ton tour sans rien dire."
        } else {
            "Alfred l’a fait. Termine ton tour sans rien dire."
        };
        (effect, next.into())
    }

    /// La question revient à l’écran pendant le tour de l’agent ; la fin de ce tour ne la retirera pas (`delivered`).
    fn take_back(&mut self, screen: &Screen) -> bool {
        let id = &screen.question.id;
        if !self.answering.contains(id) || !self.queue.iter().any(|question| question.id == *id) {
            return false;
        }
        self.release(id);
        self.taken_back.insert(id.clone());
        self.preview = screen.front.clone().map(|front| (id.clone(), front));
        true
    }
}

/// Consigne jointe aux mots que Laya n’a pas compris. Elle ne nomme que les gestes possibles à l’écran.
fn context(screen: &Screen) -> Value {
    if let Some(context) = super::voices::context(&screen.question) {
        return context;
    }
    let gestures: Vec<String> = gestures::possible(screen).into_iter().map(|gesture| format!("`{}`", gesture.id())).collect();
    json!({
        "title": "Mots dits devant ta question",
        "text": format!(
            "Alfred ne sait pas si ces mots actionnent ce qui est affiché. Commence par lui dire ce qu’ils veulent, une fois : `alfred pill_gesture <geste>`, avec {}. Pour `choisir` et `voir`, ajoute `--target` : le numéro ou le libellé. Alfred fait le geste, et comprendra seul la prochaine fois. Suis ensuite sa réponse.",
            gestures.join(", ")
        ),
    })
}

/// Ce que lit l’agent qui reçoit une demande dite devant une vieille question.
fn behind_context(screen: &Screen) -> Value {
    if let Some(context) = super::voices::context(&screen.question) {
        return context;
    }
    let question = &screen.question;
    let at = chrono::DateTime::from_timestamp_millis(question.asked_at).map(|at| at.with_timezone(&chrono::Local).format("%d/%m à %H:%M").to_string());
    let ranked = question.items.iter().map(|item| item.title.as_str()).chain(question.choices.iter().map(|choice| choice.label.as_str()));
    let mut offers: Vec<String> = ranked.enumerate().map(|(rank, title)| format!("{}. {title}", rank + 1)).collect();
    offers.extend(question.actions.iter().filter(|action| action.id != questions::SHOW_ACTION).map(|action| format!("« {} »", action.label)));
    let offers = if offers.is_empty() { String::new() } else { format!(" Réponses proposées : {}.", offers.join(" ; ")) };
    let gestures: Vec<String> =
        gestures::possible(screen).into_iter().filter(|gesture| *gesture != Gesture::Other).map(|gesture| format!("`{}`", gesture.id())).collect();
    let gestures = if gestures.is_empty() { String::new() } else { format!("{} ou ", gestures.join(", ")) };
    json!({
        "title": "Vieille question en attente",
        "text": format!(
            "Une question de {}{} attend encore dans la pastille : « {} ».{offers} Les mots de l’utilisateur sont une nouvelle demande : traite-la, sans parler de cette question. Seule exception : ils répondent clairement à cette question. Alors ne fais rien d’autre que `alfred pill_gesture <geste>`, avec {gestures}`{REPLY}` pour une réponse libre ; pour `choisir` et `voir`, ajoute `--target` : le numéro ou le libellé. Alfred s’occupe de la suite. Dans le doute : une nouvelle demande, la question reste en attente.",
            question.agent,
            at.map(|at| format!(", posée le {at},")).unwrap_or_default(),
            question.question,
        ),
    })
}

/// Range ce que les derniers mots ont appris, et note les gestes faits, en arrière-plan : la pastille n’attend pas.
pub(super) fn learn_later(state: &Arc<AppState>) {
    let (lessons, noted) = {
        let mut pill = super::pill();
        (std::mem::take(&mut pill.lessons), std::mem::take(&mut pill.noted))
    };
    if lessons.is_empty() && noted.is_empty() {
        return;
    }
    let state = state.clone();
    super::background(async move {
        for noted in noted {
            crate::kernel::blocking::run(|| note(&state, noted));
        }
        for lesson in &lessons {
            learn(&state, lesson);
        }
    });
}

/// Une ligne du journal de l’aiguilleur : le fil d’Alfred la montre à son heure.
fn note(state: &AppState, noted: Noted) {
    match noted {
        Noted::Made { id, at, text, gesture, conversation } => {
            // Alfred demandait : la ligne n’a pas d’autre agent à nommer.
            let agent = super::other_leader(state, &conversation).map(|(id, name)| Named { id, name });
            let gesture = Some(GestureDone { id: gesture.id().into(), agent });
            state.port::<dyn Routing>().journal_add(state, Entry { gesture, ..Entry::new(&id, at, &text, Status::Gesture) });
        }
        Noted::TakenBack(id) => state.port::<dyn Routing>().journal_refused(state, &id),
    }
}

/// Un accord retenu, déplacé ou nié n’apprend rien : Laya doit rester prudente devant ces mots.
fn learn(state: &AppState, lesson: &Lesson) -> bool {
    let text = lesson.text.trim();
    let risky = lesson.gesture == Gesture::Agree && !consent::is_plain(text);
    if risky || text.chars().count() > GESTURE_MAX_WORDS || text.contains('\n') {
        return false;
    }
    match crate::kernel::blocking::run(|| state.port::<dyn Decisions>().learn(state, GESTURE_ID, text, lesson.gesture.id(), lesson.source)) {
        Ok(_) => true,
        Err(error) => {
            log::warn!("Geste non appris : {}", error.message);
            false
        }
    }
}

/// Ce que l’agent peut répondre.
fn ids() -> Vec<&'static str> {
    laya().gesture_ids().into_iter().chain([REPLY]).collect()
}

/// Outil `pill_gesture`.
pub fn tool() -> Value {
    json!({
        "name": "pill_gesture",
        "group": "pastille",
        "description": "Dit à Alfred ce que voulaient les mots que l’utilisateur vient de dire devant ta question ou ton contenu (`ask_user`), quand un contexte te le demande. Alfred fait le geste à l’écran, lance ton action préparée (`run`) si c’est un accord, et retient la phrase : il comprendra seul la prochaine fois. `accord` seulement si l’utilisateur veut l’action telle quelle, maintenant ; `modifier` s’il change quelque chose ; `autre` pour une question, une attente ou une autre demande ; `repondre` pour une réponse libre à une vieille question.",
        "inputSchema": { "type": "object", "required": ["gesture"], "additionalProperties": false, "properties": {
            "gesture": { "enum": ids(), "description": "Ce que l’utilisateur veut." },
            "target": { "type": "string", "description": "Pour `choisir` et `voir` : le numéro ou le libellé." } } },
    })
}

/// L’agent dit quel geste voulaient les mots reçus.
pub async fn agent_tool(state: &Arc<AppState>, conversation: &str, args: &Value) -> AppResult<Value> {
    let id: String = arg(args, "gesture")?;
    let gesture = match Gesture::from_id(&id) {
        None if id == REPLY => None,
        None => return Err(AppError::new(format!("Geste inconnu : « {id} » ({}).", ids().join(", ")))),
        known => known,
    };
    let target = match &args["target"] {
        Value::Number(rank) => Some(rank.to_string()),
        value => value.as_str().map(|target| target.trim().to_string()).filter(|target| !target.is_empty()),
    };
    // La question d’un passage attend dans le fil de l’agent, sous son adresse.
    let agent = crate::kernel::blocking::run(|| state.port::<dyn crate::agents::api::Roster>().agent_of(state, conversation));
    let thread = format!("{}{agent}", super::tell::AGENT_TARGET);
    let (unclear, effect, next) = {
        let mut pill = super::pill();
        let mine = |known: &Unclear| known.screen.question.conversation == conversation || known.screen.question.conversation == thread;
        let carried = |known: &Unclear| if known.behind { known.carrier.as_deref() == Some(agent.as_str()) } else { mine(known) };
        let Some(at) = pill.unclear.iter().rposition(carried) else {
            return Err(AppError::new("Aucune phrase de l’utilisateur n’attend un geste dans cette conversation."));
        };
        let unclear = pill.unclear[at].clone();
        let (effect, next) = if unclear.behind {
            pill.answered_behind(&unclear, gesture, target.as_deref(), mine(&unclear))?
        } else {
            pill.gestured(&unclear, gesture.unwrap_or(Gesture::Other), target.as_deref())?
        };
        // Dite une fois : la même phrase n’actionne pas deux boutons.
        pill.unclear.remove(at);
        (unclear, effect, next)
    };
    let lesson = gesture.filter(|_| unclear.screen.question.own.is_none()).map(|gesture| Lesson { text: unclear.text, gesture, source: Source::Alfred });
    let learned = lesson.is_some_and(|lesson| learn(state, &lesson));
    match effect {
        Effect::None => publish(state, false),
        effect => run(state, effect).await,
    }
    Ok(json!({ "learned": learned, "next": next }))
}

/// `question` attend depuis la veille et `text` part comme une nouvelle demande, pour les tests des autres domaines.
#[cfg(test)]
pub fn left_since_yesterday(question: Question, text: &str) -> Value {
    let mut pill = super::pill();
    pill.queue.push(question.clone());
    pill.left_behind(&Screen { question, front: None, pages: 1 }, text)
}

#[cfg(test)]
mod tests {
    use super::super::{now_ms, Heard};
    use super::*;
    use crate::accounts::clients::testing::test_state;
    use crate::ai::learned::{gestes, journal};

    fn asked(id: &str, conversation: &str, args: Value) -> Question {
        let mut question = questions::parse(&args, conversation, "Mails", now_ms()).unwrap();
        question.id = id.into();
        question
    }

    /// Un mail à lire, puis une réponse à envoyer.
    fn mails(id: &str, conversation: &str) -> Question {
        let show = |label: &str| json!({ "label": label, "body": "Bonjour." });
        let mut reply = show("Réponse à Boris");
        reply["action"] = json!({ "label": "Envoyer", "done": "Envoyé à Boris" });
        asked(id, conversation, json!({ "question": "J’envoie ?", "items": [
            { "id": "a", "title": "Boris", "show": show("Son mail") }, { "id": "b", "title": "Réponse", "show": reply } ] }))
    }

    fn with_run(mut question: Question, key: &str) -> Question {
        let runs = [(key.to_string(), prepared::Prepared { command: vec!["x".into()], ..Default::default() })].into();
        question.plan = Some(prepared::Plan { conversation: "c1".into(), agent: "mails".into(), runs });
        question
    }

    /// La pastille devant `question`, le contenu `front` ouvert.
    fn facing(question: Question, front: Option<&str>) -> Pill {
        let mut pill = Pill::default();
        let id = question.id.clone();
        pill.enqueue(question).unwrap();
        pill.preview = front.map(|front| (id, front.to_string()));
        pill
    }

    /// Dit `text` : Laya n’est pas sûre, les mots partent à l’agent avec la consigne.
    fn unsure(pill: &mut Pill, text: &str) -> (Unclear, String) {
        let Effect::Send { contexts, .. } = pill.route(text) else { panic!("{text}") };
        let rule = contexts.last().unwrap()["text"].as_str().unwrap().to_string();
        assert!(rule.contains("alfred pill_gesture"), "{rule}");
        (pill.unclear.last().unwrap().clone(), rule)
    }

    #[test]
    fn the_agent_is_asked_only_about_what_the_screen_can_do() {
        let (_, rule) = unsure(&mut facing(mails("q", "c1"), Some("b")), "mouais, à voir");
        for gesture in ["accord", "refus", "modifier", "suivant", "precedent", "voir", "fermer", "autre"] {
            assert!(rule.contains(&format!("`{gesture}`")), "{gesture} : {rule}");
        }
        let days = asked("q", "c1", json!({ "question": "Quel jour ?", "choices": ["Mardi", "Jeudi"] }));
        let (_, rule) = unsure(&mut facing(days.clone(), None), "celui d’après le marché");
        assert!(rule.contains("avec `choisir`, `autre`."), "{rule}");
        // Une longue réponse n’est pas un geste : l’agent la lit, sans rien de plus.
        let long = "Dis-lui que je passerai la semaine prochaine, ".repeat(6);
        assert!(matches!(facing(days, None).route(&long), Effect::Send { contexts, .. } if contexts.is_empty()));
    }

    /// L’agent dit « accord » : son action préparée part, avec son « Annuler » ; la fin de son tour n’y touche pas.
    #[test]
    fn an_agreement_told_by_the_agent_starts_the_prepared_action() {
        let mut pill = facing(with_run(mails("q", "c1"), "item:b"), Some("b"));
        let (unclear, _) = unsure(&mut pill, "mouais, ça ira comme ça");
        let (effect, next) = pill.gestured(&unclear, Gesture::Agree, None).unwrap();
        assert_eq!(effect, Effect::Delay { id: "q".into() });
        assert!(next.contains("Ne la fais pas toi-même"));
        pill.delivered("q", true);
        assert!(matches!(pill.undo_expired("q"), Effect::Run { .. }), "le tour fini, l’action part quand même");
        // Sans action préparée, l’agent la fait.
        let mut pill = facing(mails("q", "c1"), Some("b"));
        let (unclear, _) = unsure(&mut pill, "mouais, ça ira comme ça");
        let (effect, next) = pill.gestured(&unclear, Gesture::Agree, None).unwrap();
        assert!(effect == Effect::None && next.contains("Fais-le maintenant"), "{next}");
        pill.delivered("q", true);
        assert!(pill.shown().is_none());
    }

    #[test]
    fn a_page_turned_by_the_agent_keeps_the_question() {
        let mut pill = facing(mails("q", "c1"), Some("a"));
        let (unclear, _) = unsure(&mut pill, "et l’autre, il dit quoi");
        let (_, next) = pill.gestured(&unclear, Gesture::See, Some("2")).unwrap();
        assert!(next.contains("attend toujours"), "{next}");
        assert_eq!(pill.preview, Some(("q".into(), "b".into())));
        pill.delivered("q", true);
        assert_eq!(pill.shown().map(|question| question.id.as_str()), Some("q"));
        // Une cible absente est dite ; la phrase attend encore son geste.
        let (unclear, _) = unsure(&mut pill, "et le troisième alors");
        assert!(pill.gestured(&unclear, Gesture::See, Some("7")).unwrap_err().message.contains("« 7 »"));
        assert!(pill.gestured(&unclear, Gesture::Choose, None).unwrap_err().message.contains("target"));
    }

    fn laya(pill: &mut Pill, text: &str, gesture: Gesture, act: Act) -> Effect {
        let screen = pill.screen().unwrap();
        let heard = Heard::of(gesture, act, &screen.question.id, screen.front.as_deref());
        pill.route_heard(text, Some(&heard))
    }

    /// « Annuler », ou « non, … » juste après : la première phrase est corrigée. L’utilisateur n’a rien fait de plus.
    #[test]
    fn the_next_words_correct_the_gesture_before() {
        let wrong = |gesture| vec![Lesson { text: "ça me va bien".into(), gesture, source: Source::Correction }];
        let agree = || Act::Approve("b".into());
        let mut pill = facing(mails("q", "c1"), Some("b"));
        laya(&mut pill, "ça me va bien", Gesture::Agree, agree());
        pill.undo("q");
        assert_eq!(pill.lessons, wrong(Gesture::Other));

        let mut pill = facing(mails("q", "c1"), Some("b"));
        laya(&mut pill, "ça me va bien", Gesture::Agree, agree());
        pill.route("non, attends");
        assert!(pill.pending_undo.is_none(), "l’envoi est retenu");
        assert_eq!(pill.lessons, wrong(Gesture::Other));

        // « Non, le précédent » dit ce qu’elle voulait.
        let mut pill = facing(mails("q", "c1"), Some("a"));
        laya(&mut pill, "ça me va bien", Gesture::Next, Act::Browse(questions::Browse::Next));
        laya(&mut pill, "non pas ça, recule", Gesture::Previous, Act::Browse(questions::Browse::Previous));
        assert_eq!(pill.lessons, wrong(Gesture::Previous));
        assert_eq!(pill.preview, Some(("q".into(), "a".into())));

        // Répondre à la question suivante, continuer, ou parler plus tard : rien n’est corrigé.
        for (said, late) in [("non", false), ("suivant", false), ("quel temps fait-il", false), ("non, recule", true)] {
            let mut pill = facing(mails("q", "c1"), Some("a"));
            laya(&mut pill, "ça me va bien", Gesture::Next, Act::Browse(questions::Browse::Next));
            if late {
                pill.made.as_mut().unwrap().at -= AFTER;
            }
            pill.route(said);
            assert_eq!(pill.lessons, [], "{said}");
        }
    }

    /// Le fil d’Alfred montre chaque geste de Laya et sa reprise ; il n’entre dans aucun taux (AP-120).
    #[test]
    fn a_gesture_has_its_line_in_the_thread_of_alfred() {
        let (state, _dir) = test_state();
        crate::agents::agent_roster::save_by_user(&state, &json!({ "id": "mails", "name": "Mails", "mission": "Mes mails.", "instructions": "Lis.", "skills": [] })).unwrap();
        crate::agents::agent_roster::bind(&state, "c1", "mails").unwrap();
        let mut pill = facing(mails("q", "c1"), Some("b"));
        laya(&mut pill, "ça me va bien", Gesture::Agree, Act::Approve("b".into()));
        pill.undo("q");
        // Une phrase exacte ne passe pas par Laya : pas de ligne.
        let mut exact = facing(mails("q2", "c1"), Some("a"));
        exact.route("suivant");
        assert_eq!(exact.noted, []);
        assert_eq!(pill.noted.len(), 2, "le geste, puis sa reprise");
        for noted in std::mem::take(&mut pill.noted) {
            note(&state, noted);
        }
        let read = journal::read(&state, &json!({})).unwrap();
        let line = &read["entries"][0];
        assert_eq!((&line["status"], &line["text"], &line["refused"]), (&json!("gesture"), &json!("ça me va bien"), &json!(true)));
        assert_eq!(line["gesture"], json!({ "id": "accord", "agent": { "id": "mails", "name": "Mails" } }));
        assert_eq!((&line["rate"]["of"], &line["solo"]["count"]), (&json!(0), &json!(0)));
        assert_eq!(read["entries"].as_array().unwrap().len(), 1);
    }

    /// Le geste est déjà fait : la correction va à l’agent qui avait demandé, avec ce qui s’est passé.
    #[test]
    fn a_late_correction_goes_to_the_agent_who_asked() {
        let days = asked("q", "c7", json!({ "question": "Quel jour ?", "choices": [{ "id": "ma", "label": "Mardi" }, { "id": "je", "label": "Jeudi" }] }));
        let mut pill = facing(days, None);
        laya(&mut pill, "disons mardi", Gesture::Choose, Act::Answer(Answer::Choice("ma".into())));
        pill.delivered("q", true);
        let Effect::Send { conversation, text, question, .. } = pill.route("non, pas mardi") else { panic!() };
        assert_eq!((conversation.as_deref(), question), (Some("c7"), None));
        assert!(text.contains("« disons mardi »") && text.contains("« non, pas mardi »"), "{text}");
        assert_eq!(pill.lessons.len(), 1);
    }

    const NEW: &str = "montre-moi mon dernier mail";
    const SECOND: &str = "oui, la deuxième";

    fn days(id: &str) -> Question {
        asked(id, "c7", json!({ "question": "Quel jour ?", "choices": [{ "id": "ma", "label": "Mardi" }, { "id": "je", "label": "Jeudi" }] }))
    }

    /// La pastille après un redémarrage, ou devant une question de la veille.
    fn old(question: Question) -> Pill {
        let mut pill = facing(question, None);
        pill.posed.clear();
        // Rangée : hors de l’écran (AP-150).
        pill.fold_stack();
        pill
    }

    /// Partie comme une nouvelle demande : la question attend, intacte, dans l’icône. Rend la consigne jointe.
    fn sent_as_new(pill: &mut Pill, text: &str, heard: Option<&Heard>) -> Option<String> {
        let kept = pill.queue.clone();
        let Effect::Send { conversation, text: sent, question, contexts, said } = pill.route_heard(text, heard) else { panic!("{text}") };
        assert_eq!((conversation, sent.as_str(), question, said.words.as_deref()), (None, text, None, Some(text)));
        assert!(pill.queue == kept && pill.answering.is_empty() && pill.shown().is_none() && pill.waiting() == kept.len(), "{text}");
        assert_eq!(contexts[0]["title"], "Pastille");
        contexts.get(1).map(|context| context["text"].as_str().unwrap().to_string())
    }

    /// Une demande ne se perd jamais dans une vieille question. Laya absente ou pas sûre : le modèle tranche.
    #[test]
    fn a_request_is_never_lost_in_an_old_question() {
        let mut long = asked("l", "c7", json!({ "question": "Je réponds quoi à Paul ?", "actions": ["Plus tard"] }));
        long.asked_at = 0;
        for question in [days("q"), mails("q", "c7"), long] {
            for text in [NEW, "affiche le mail", "change la date de ma réunion de demain", "et la suite du projet, ça donne quoi"] {
                let mut pill = old(question.clone());
                let rule = sent_as_new(&mut pill, text, None).expect("la consigne");
                assert!(rule.contains(&question.question) && rule.contains("`repondre`") && rule.contains("Dans le doute : une nouvelle demande"), "{rule}");
                // L’agent traite la demande sans parler de la question : Laya l’apprend.
                pill.carried(text, "alfred");
                pill.sorted(text, true);
                // « Dernier » est aussi un rang de la carte, « mail » un mot de son titre : rien n’est appris.
                let screen = Screen { question: question.clone(), front: None, pages: 1 };
                let other = Lesson { text: text.into(), gesture: Gesture::Other, source: Source::Alfred };
                assert_eq!(pill.lessons, if gestures::names_something(text, &screen) { vec![] } else { vec![other] });
                assert!(pill.unclear.is_empty());
            }
        }
        let rule = sent_as_new(&mut old(days("q")), NEW, None).unwrap();
        assert!(rule.contains("1. Mardi ; 2. Jeudi") && rule.contains("`choisir` ou `repondre`") && rule.contains("Mails, posée le "), "{rule}");
        assert!(!gestures::names_something("change la date de ma réunion de demain", &Screen { question: days("q"), front: None, pages: 1 }));
        // Laya est sûre que c’est autre chose : rien à demander.
        let mut pill = old(days("q"));
        let other = Heard::of(Gesture::Other, Act::Words, "q", None);
        assert_eq!(sent_as_new(&mut pill, NEW, Some(&other)), None);
        assert!(pill.unclear.is_empty() && pill.lessons.is_empty() && pill.made.is_none());
        // Un tour en panne n’apprend rien, ni des mots qui nomment un choix.
        for (text, finished) in [(NEW, false), (SECOND, true)] {
            let mut pill = old(days("q"));
            sent_as_new(&mut pill, text, None);
            pill.sorted(text, finished);
            assert!(pill.lessons.is_empty() && pill.unclear.is_empty(), "{text}");
        }
    }

    /// « Oui, la deuxième » répond à la question de la veille : par Laya, ou par l’agent qui a reçu les mots.
    #[test]
    fn an_old_question_is_still_answered_by_the_voice() {
        let answered = |effect: &Effect, id: &str| matches!(effect, Effect::Send { conversation, text, question, .. } if conversation.as_deref() == Some("c7") && question.as_deref() == Some(id) && text.contains("« Jeudi »"));
        let mut pill = old(days("q"));
        let effect = laya(&mut pill, SECOND, Gesture::Choose, Act::Answer(Answer::Choice("je".into())));
        assert!(answered(&effect, "q"), "{effect:?}");
        assert!(answered(&old(days("q")).route("jeudi"), "q"), "le libellé exact");
        // Laya absente : l’agent le dit, Alfred transmet à celui qui a demandé.
        let mut pill = old(days("q"));
        sent_as_new(&mut pill, SECOND, None);
        let unclear = pill.unclear[0].clone();
        assert!(pill.answered_behind(&unclear, Some(Gesture::Choose), Some("7"), false).is_err());
        let (effect, next) = pill.answered_behind(&unclear, Some(Gesture::Choose), Some("2"), false).unwrap();
        assert!(answered(&effect, "q") && next.contains("transmet la réponse à Mails"), "{next} {effect:?}");
        // Une réponse libre part mot pour mot.
        let mut pill = old(days("q"));
        sent_as_new(&mut pill, "plutôt en fin de semaine", None);
        let unclear = pill.unclear[0].clone();
        let (effect, _) = pill.answered_behind(&unclear, None, None, false).unwrap();
        assert!(matches!(&effect, Effect::Send { text, .. } if text.contains("plutôt en fin de semaine")), "{effect:?}");
        // La question a eu sa réponse par un bouton entre-temps.
        let (effect, next) = pill.answered_behind(&unclear, None, None, false).unwrap();
        assert!(effect == Effect::None && next.contains("nouvelle demande"), "{next}");
        // L’agent qui reçoit les mots a posé la question : il continue, sans second message.
        let mut pill = old(days("q"));
        sent_as_new(&mut pill, SECOND, None);
        let unclear = pill.unclear[0].clone();
        assert!(pill.answered_behind(&unclear, Some(Gesture::Choose), None, true).is_err() && pill.queue.len() == 1 && pill.answering.is_empty());
        let (effect, next) = pill.answered_behind(&unclear, Some(Gesture::Choose), Some("2"), true).unwrap();
        assert!(effect == Effect::None && next.contains("« Jeudi »") && pill.queue.is_empty() && pill.answering.is_empty(), "{next}");
        // « Autre » : rien ne bouge.
        let mut pill = old(days("q"));
        sent_as_new(&mut pill, NEW, None);
        let unclear = pill.unclear[0].clone();
        let (effect, _) = pill.answered_behind(&unclear, Some(Gesture::Other), None, false).unwrap();
        assert!(effect == Effect::None && pill.queue.len() == 1);
        // Un accord lance l’action préparée du bouton, comme un clic.
        let send = asked("q", "c7", json!({ "question": "J’envoie ?", "actions": [{ "label": "Envoyer", "primary": true }, "Plus tard"] }));
        let mut pill = old(with_run(send, "action:1"));
        sent_as_new(&mut pill, "mouais, ça ira comme ça", None);
        let unclear = pill.unclear[0].clone();
        for mine in [false, true] {
            let mut pill = Pill { queue: pill.queue.clone(), ..Pill::default() };
            let effect = pill.answered_behind(&unclear, Some(Gesture::Agree), None, mine).unwrap().0;
            assert!(matches!(&effect, Effect::Run { answer: Answer::Action { id, .. }, .. } if id == "1"), "{mine} : {effect:?}");
        }
    }

    /// Une question tout juste posée, ou en jeu dans la conversation vocale : ses mots y répondent, comme avant.
    #[test]
    fn a_fresh_question_takes_the_words() {
        let ago = |pill: &mut Pill, minutes: u64| {
            let then = std::time::Instant::now().checked_sub(Duration::from_secs(minutes * 60)).unwrap();
            pill.posed.insert("q".into(), then);
            then
        };
        let taken = |mut pill: Pill| matches!(pill.route("disons en fin de semaine"), Effect::Send { question: Some(id), .. } if id == "q");
        assert!(taken(facing(days("q"), None)));
        let mut pill = facing(days("q"), None);
        let then = ago(&mut pill, 10);
        assert!(!taken({
            let mut pill = facing(days("q"), None);
            pill.posed.insert("q".into(), then);
            pill
        }));
        // Posée pendant la conversation vocale, ou juste avant qu’elle s’ouvre : dix minutes n’y changent rien.
        pill.live_since = Some(then + Duration::from_secs(60));
        assert!(taken(pill));
        let mut pill = facing(days("q"), None);
        ago(&mut pill, 10);
        pill.live_since = Some(std::time::Instant::now());
        assert!(!taken(pill), "la conversation s’ouvre devant une vieille question");
        // Un contenu ouvert en grand est sous ses yeux.
        let mut pill = facing(mails("q", "c7"), Some("b"));
        pill.posed.clear();
        assert!(matches!(pill.route("mouais, à voir"), Effect::Send { question: Some(_), .. }));
    }

    /// Une carte d’autorisation garde ses phrases exactes ; ancienne, elle ne retient plus les autres mots.
    #[test]
    fn an_old_permission_card_lets_a_request_go() {
        let mut card = days("q");
        card.choices.clear();
        card.approval = serde_json::from_value(json!({ "id": "a", "detail": "git push", "options": [{ "id": "ok", "label": "Autoriser", "kind": "allow" }, { "id": "no", "label": "Refuser", "kind": "deny" }] })).unwrap();
        let mut pill = facing(card.clone(), None);
        assert!(pill.route(NEW) == Effect::None && matches!(pill.phase, Phase::Reply { .. }));
        assert_eq!(sent_as_new(&mut old(card.clone()), NEW, None), None);
        assert_eq!(old(card).route("autoriser"), Effect::Approval { id: "a".into(), option: "ok".into() });
    }

    /// Seuls les mots de l’utilisateur se rangent, et jamais un accord retenu, déplacé ou nié.
    #[test]
    fn only_plain_words_teach_an_agreement() {
        let (state, _dir) = test_state();
        let lesson = |text: &str, gesture| Lesson { text: text.into(), gesture, source: Source::Alfred };
        assert!(learn(&state, &lesson("c’est nickel, expédie", Gesture::Agree)));
        for said in ["oui mais pas tout de suite", "envoie-le lundi", "envoie-le à Marie", "ok ?"] {
            assert!(!learn(&state, &lesson(said, Gesture::Agree)), "{said}");
        }
        assert!(learn(&state, &lesson("envoie-le lundi", Gesture::Other)));
        assert!(!learn(&state, &lesson(&"mot ".repeat(60), Gesture::Other)));
        let kept = crate::ai::learned::store(&state, gestes::ID).unwrap().examples().unwrap();
        let kept: Vec<(&str, &str)> = kept.iter().map(|example| (example.text.as_str(), example.label.as_str())).collect();
        assert_eq!(kept, [("c’est nickel, expédie", "accord"), ("envoie-le lundi", "autre")]);
    }

    /// L’outil, par le chemin de l’agent : une phrase, un geste, une fois.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_tool_answers_once_for_each_sentence() {
        let (state, _dir) = test_state();
        let gesture = |id: &str| json!({ "gesture": id });
        let call = |args: Value| {
            let state = state.clone();
            async move { crate::entry::agent_tools::run_tool(&state, "gestes-outil", "pill_gesture", &args).await }
        };
        assert!(call(gesture("autre")).await.unwrap_err().message.contains("n’attend un geste"));
        let question = mails("gestes-outil-q", "gestes-outil");
        let screen = Screen { question, front: Some("b".into()), pages: 1 };
        super::super::pill().unclear(&screen, "bof, refais-la plus courte");
        assert!(call(gesture("danser")).await.is_err());
        let told = call(gesture("modifier")).await.unwrap();
        assert!(told["learned"] == true && told["next"].as_str().unwrap().contains("nouvelle version"), "{told}");
        assert!(call(gesture("modifier")).await.is_err());
    }
}
