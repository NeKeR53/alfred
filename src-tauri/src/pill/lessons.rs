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
use crate::error::{arg, AppError, AppResult};
use crate::learned::gestes::{self, Gesture};
use crate::learned::store::Source;
use crate::state::AppState;

/// Des mots dits après un geste le corrigent pendant ce temps.
const AFTER: Duration = Duration::from_secs(15);
/// Phrases en attente d’un geste, au plus : une par question.
const MAX_UNCLEAR: usize = 20;

/// Des mots que Laya n’a pas compris, partis à l’agent avec ce qui était affiché.
#[derive(Debug, Clone)]
pub struct Unclear {
    screen: Screen,
    text: String,
}

/// Le dernier geste fait par Laya, tant qu’il peut être corrigé.
#[derive(Debug, Clone)]
pub struct Made {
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
        self.made = Some(Made { question: screen.question.clone(), text: text.to_string(), gesture, at: std::time::Instant::now() });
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
        Some(made)
    }

    /// « Annuler » : le geste de Laya sur cette question était faux.
    pub(super) fn undone(&mut self, question: &str) {
        if let Some(made) = self.made.take_if(|made| made.question.id == question) {
            self.lessons.push(Lesson { text: made.text, gesture: Gesture::Other, source: Source::Correction });
        }
    }

    /// Ces mots partent à l’agent : il dira ce qu’ils voulaient. Rend la consigne à joindre.
    pub(super) fn unclear(&mut self, screen: &Screen, text: &str) -> Value {
        self.unclear.retain(|known| known.screen.question.id != screen.question.id);
        if self.unclear.len() >= MAX_UNCLEAR {
            self.unclear.remove(0);
        }
        self.unclear.push(Unclear { screen: screen.clone(), text: text.to_string() });
        context(screen)
    }

    /// L’agent a dit quel geste ces mots voulaient. Rend le reste à faire, et ce que l’agent lit.
    pub(super) fn gestured(&mut self, unclear: &Unclear, gesture: Gesture, target: Option<&str>) -> AppResult<(Effect, String)> {
        let Unclear { screen, text } = unclear;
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

/// Range ce que les derniers mots ont appris, en arrière-plan : la pastille n’attend pas.
pub(super) fn learn_later(state: &Arc<AppState>) {
    let lessons = std::mem::take(&mut super::pill().lessons);
    if lessons.is_empty() {
        return;
    }
    let state = state.clone();
    super::background(async move {
        for lesson in &lessons {
            learn(&state, lesson);
        }
    });
}

/// Un accord retenu, déplacé ou nié n’apprend rien : Laya doit rester prudente devant ces mots.
fn learn(state: &AppState, lesson: &Lesson) -> bool {
    let text = lesson.text.trim();
    let risky = lesson.gesture == Gesture::Agree && !consent::is_plain(text);
    if risky || text.chars().count() > gestes::MAX_WORDS || text.contains('\n') {
        return false;
    }
    match crate::blocking::run(|| crate::learned::learn(state, gestes::ID, text, lesson.gesture.id(), lesson.source)) {
        Ok(_) => true,
        Err(error) => {
            log::warn!("Geste non appris : {}", error.message);
            false
        }
    }
}

/// Outil `pill_gesture`.
pub fn tool() -> Value {
    json!({
        "name": "pill_gesture",
        "group": "pastille",
        "description": "Dit à Alfred ce que voulaient les mots que l’utilisateur vient de dire devant ta question ou ton contenu (`ask_user`), quand un contexte te le demande. Alfred fait le geste à l’écran, lance ton action préparée (`run`) si c’est un accord, et retient la phrase : il comprendra seul la prochaine fois. `accord` seulement si l’utilisateur veut l’action telle quelle, maintenant ; `modifier` s’il change quelque chose ; `autre` pour une question, une attente ou une autre demande.",
        "inputSchema": { "type": "object", "required": ["gesture"], "additionalProperties": false, "properties": {
            "gesture": { "enum": gestes::ids(), "description": "Ce que l’utilisateur veut." },
            "target": { "type": "string", "description": "Pour `choisir` et `voir` : le numéro ou le libellé." } } },
    })
}

/// L’agent dit quel geste voulaient les mots reçus.
pub async fn agent_tool(state: &Arc<AppState>, conversation: &str, args: &Value) -> AppResult<Value> {
    let id: String = arg(args, "gesture")?;
    let gesture = Gesture::from_id(&id).ok_or_else(|| AppError::new(format!("Geste inconnu : « {id} » ({}).", gestes::ids().join(", "))))?;
    let target = match &args["target"] {
        Value::Number(rank) => Some(rank.to_string()),
        value => value.as_str().map(|target| target.trim().to_string()).filter(|target| !target.is_empty()),
    };
    // La question d’un passage attend dans le fil de l’agent, sous son adresse.
    let thread = format!("{}{}", super::tell::AGENT_TARGET, crate::blocking::run(|| crate::agent_roster::agent_of(state, conversation)));
    let (unclear, effect, next) = {
        let mut pill = super::pill();
        let mine = |known: &Unclear| known.screen.question.conversation == conversation || known.screen.question.conversation == thread;
        let Some(at) = pill.unclear.iter().rposition(mine) else {
            return Err(AppError::new("Aucune phrase de l’utilisateur n’attend un geste dans cette conversation."));
        };
        let unclear = pill.unclear[at].clone();
        let (effect, next) = pill.gestured(&unclear, gesture, target.as_deref())?;
        // Dite une fois : la même phrase n’actionne pas deux boutons.
        pill.unclear.remove(at);
        (unclear, effect, next)
    };
    let learned = unclear.screen.question.own.is_none() && learn(state, &Lesson { text: unclear.text, gesture, source: Source::Alfred });
    match effect {
        Effect::None => publish(state, false),
        effect => run(state, effect).await,
    }
    Ok(json!({ "learned": learned, "next": next }))
}

#[cfg(test)]
mod tests {
    use super::super::{now_ms, Heard};
    use super::*;
    use crate::clients::testing::test_state;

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
        let kept = crate::learned::store(&state, gestes::ID).unwrap().examples().unwrap();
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
            async move { crate::agent_tools::run_tool(&state, "gestes-outil", "pill_gesture", &args).await }
        };
        assert!(call(gesture("autre")).await.unwrap_err().message.contains("n’attend un geste"));
        let question = mails("gestes-outil-q", "gestes-outil");
        let screen = Screen { question, front: Some("b".into()) };
        super::super::pill().unclear(&screen, "bof, refais-la plus courte");
        assert!(call(gesture("danser")).await.is_err());
        let told = call(gesture("modifier")).await.unwrap();
        assert!(told["learned"] == true && told["next"].as_str().unwrap().contains("nouvelle version"), "{told}");
        assert!(call(gesture("modifier")).await.is_err());
    }
}
