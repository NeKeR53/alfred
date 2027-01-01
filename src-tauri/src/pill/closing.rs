//! AP-158 : une question répondue ailleurs, remplacée ou périmée quitte le Mac.

use super::targets;
use std::sync::Arc;

use serde_json::{json, Value};

use super::answer::{Answer};
use super::question::{Question};
use super::questions::{self};
use super::{pill, Pill};
use crate::kernel::error::AppResult;
use crate::kernel::state::AppState;

/// Questions qu’un message venu d’ailleurs rappelle, au plus, les plus récentes.
const RECALLED: usize = 5;

/// Outil `close_question`.
pub fn tool() -> Value {
    json!({
        "name": "close_question",
        "group": "pastille",
        // `alfred close_question <id>` : l’identifiant se donne sans nom.
        "positional": ["id"],
        "description": "Retire une question qui n’a plus à attendre, ou annule un contenu programmé par `openAt` : l’utilisateur y a répondu ailleurs (Telegram, mail, message), elle est remplacée ou dépassée. Elle quitte aussitôt la pastille. Sans `id` : la seule en attente, sinon la liste, sans rien fermer. Pour la question d’un autre agent ou d’une automatisation, donne la réponse de l’utilisateur par `answer` : elle part à celui qui attend. L’action préparée (`run`) de la question n’est jamais lancée : fais-la toi-même s’il l’a accordée.",
        "inputSchema": { "type": "object", "additionalProperties": false, "properties": {
            "id": { "type": "string", "description": "La question à retirer." },
            "answer": { "type": "string", "description": "Ce que l’utilisateur a répondu, avec ses mots." },
            "reason": { "enum": ["answered", "replaced", "expired"] } } },
    })
}

impl Pill {
    /// Les questions d’agents et d’automatisations qui attendent encore l’utilisateur.
    pub(super) fn open_questions(&self) -> Vec<Question> {
        self.queue
            .iter()
            .filter(|question| question.approval.is_none() && question.own.is_none() && !question.is_announced() && !self.answering.contains(&question.id))
            .cloned()
            .collect()
    }

    /// La même question posée par `ask_user` et aussi dans le texte de la réponse : répondue une fois, les deux
    /// partent.
    pub(super) fn drop_twin(&mut self, answered: &Question) {
        let twin = |known: &Question| {
            known.id != answered.id && known.from_reply != answered.from_reply && known.is_from(&answered.conversation) && known.question.trim() == answered.question.trim()
        };
        let twins: Vec<String> = self.queue.iter().filter(|known| twin(known)).map(|known| known.id.clone()).collect();
        for id in twins {
            self.forget(&id);
        }
    }

    /// La réponse part à celui qui attend, sans toucher à ce que fait l’utilisateur : la question quitte l’écran, et
    /// revient si l’envoi échoue (`release`).
    fn hands_over(&mut self, id: &str) {
        self.answering.insert(id.to_string());
        self.put_away.remove(id);
        self.shelved.remove(id);
        if self.preview.as_ref().is_some_and(|(question, _)| question == id) {
            self.preview = None;
        }
    }
}

/// L’agent qui attend la réponse : celui de la conversation, ou du fil visé (question d’un passage).
fn asker(state: &AppState, question: &Question) -> String {
    match question.conversation.strip_prefix(targets::AGENT_TARGET) {
        Some(agent) => agent.to_string(),
        None => state.port::<dyn crate::agents::api::Roster>().agent_of(state, &question.conversation),
    }
}

/// La question de cet agent ou de cette conversation. Celle d’une automatisation appartient à son passage.
fn is_mine(state: &AppState, question: &Question, conversation: &str, agent: &str) -> bool {
    question.automation.is_none() && (question.conversation == conversation || asker(state, question) == agent)
}

/// Celles que `conversation` peut reconnaître comme répondues : les siennes ; toutes pour Alfred.
fn within_reach(state: &AppState, conversation: &str) -> Vec<Question> {
    let open = pill().open_questions();
    crate::kernel::blocking::run(|| {
        let agent = state.port::<dyn crate::agents::api::Roster>().agent_of(state, conversation);
        let all = agent == crate::agents::api::ALFRED;
        open.into_iter().filter(|question| all || is_mine(state, question, conversation, &agent)).collect()
    })
}

fn listed(questions: &[Question]) -> Vec<Value> {
    questions.iter().map(|question| json!({ "id": question.id, "question": question.question, "agent": question.agent, "askedAt": question.asked_at })).collect()
}

/// Ce qu’un message venu d’un autre agent ou d’une automatisation dit des questions qui attendent. Lu au moment où il
/// part au harnais : pareil pour les trois.
pub(crate) fn with_open(state: &AppState, conversation: &str, client_id: Option<&str>, text: String) -> String {
    let from_elsewhere = client_id.is_some_and(|client| {
        client.starts_with("automation-")
            || client.strip_prefix("lateral:").is_some_and(|message| crate::kernel::blocking::run(|| state.port::<dyn crate::agents::api::Delegations>().lateral_informs(state, message)))
    });
    if !from_elsewhere || text.starts_with('/') {
        return text;
    }
    let mut waiting = within_reach(state, conversation);
    waiting.sort_by_key(|question| std::cmp::Reverse(question.asked_at));
    if waiting.is_empty() {
        return text;
    }
    let lines: String = waiting.iter().take(RECALLED).map(|question| format!("- {} ({}) : « {} »\n", question.id, question.agent, question.question)).collect();
    format!(
        "{text}\n\n<contexte titre=\"Questions en attente\">\nCes questions attendent encore l’utilisateur :\n{lines}Si ce message y répond, retire-la : `alfred close_question <id>`. Pour la question d’un autre agent ou d’une automatisation, ajoute sa réponse : `--answer \"…\"`.\n</contexte>"
    )
}

/// Outil `close_question`. Une question déjà partie n’est pas une erreur.
pub async fn agent_tool(state: &Arc<AppState>, conversation: &str, args: &Value) -> AppResult<Value> {
    let said = |key: &str| args[key].as_str().map(str::trim).filter(|word| !word.is_empty()).map(str::to_string);
    let kept = |why: &str| Ok(json!({ "closed": false, "why": why }));
    let id = match said("id") {
        Some(id) => id,
        None => {
            let waiting = within_reach(state, conversation);
            match waiting.as_slice() {
                [] => {
                    let planned = super::launch::listed(state);
                    if planned.is_empty() {
                        return kept("Aucune question n’attend.");
                    }
                    return Ok(json!({ "closed": false, "why": "Aucune question n’attend. Ces contenus partiront à leur heure : donne l’`id` pour en annuler un.", "planned": planned }));
                }
                [only] => only.id.clone(),
                _ => return Ok(json!({ "closed": false, "why": "Plusieurs questions attendent : dis laquelle.", "questions": listed(&waiting) })),
            }
        }
    };
    if id.starts_with(super::launch::PREFIX) {
        return match super::launch::cancel(state, &id)? {
            Some(title) => Ok(json!({ "closed": true, "id": id, "question": title, "next": "Annulé : il ne partira pas." })),
            None => kept("Ce contenu n’est plus programmé : il est déjà parti, ou annulé."),
        };
    }
    let (question, leaving) = {
        let pill = pill();
        (pill.question(&id).ok().cloned(), pill.answering.contains(&id))
    };
    let Some(question) = question else { return kept("Cette question n’attend plus : elle est déjà partie.") };
    if question.approval.is_some() {
        return kept("C’est un accord du harnais, pas une question d’agent : il se répond sur sa carte.");
    }
    if leaving {
        return kept("Sa réponse est déjà en route.");
    }
    let mut told = json!({ "closed": true, "id": id, "question": question.question });
    // Répondue (ailleurs, ou dans ce fil) : la suite n’est pas à garder (AP-182). Remplacée ou dépassée, rien ne change.
    if said("answer").is_some() || said("reason").as_deref() == Some("answered") {
        let turn = state.port::<dyn crate::agents::api::Sessions>().turn_of(state, conversation);
        let mut pill = pill();
        pill.settle_question(&question);
        if let Some(turn) = turn {
            pill.settle_turn(&turn);
        }
    }
    if question.plan.is_some() {
        told["next"] = json!("L’action préparée n’est pas partie : fais-la toi-même.");
    }
    if retire(state, conversation, question, said("answer")).await {
        told["sent"] = json!(true);
    }
    Ok(told)
}

/// La question s’en va. La sienne : rien ne part, son agent n’est pas relancé. Celle d’un autre : sa réponse part à
/// celui qui attend (`true`), sinon il apprend qu’elle est fermée, comme si elle était écartée.
async fn retire(state: &Arc<AppState>, conversation: &str, question: Question, answer: Option<String>) -> bool {
    let mine = crate::kernel::blocking::run(|| is_mine(state, &question, conversation, &state.port::<dyn crate::agents::api::Roster>().agent_of(state, conversation)));
    let nobody = mine || question.own.is_some() || question.is_announced();
    pill().drop_twin(&question);
    if let Some(words) = answer.clone().filter(|_| !nobody && question.automation.is_none()) {
        pill().hands_over(&question.id);
        super::publish(state, false);
        hand_over(state, question, Answer::Words(words));
        return true;
    }
    pill().forget(&question.id);
    if question.automation.is_some() {
        let sent = answer.is_some();
        state.port::<dyn crate::agents::api::Approvals>().answer(&question.id, &answer.unwrap_or_else(|| crate::kernel::i18n::tr("Fermée sans réponse")));
        super::publish(state, false);
        return sent;
    }
    if nobody {
        super::publish(state, false);
    } else {
        super::run(state, super::Effect::Closed { conversation: question.conversation.clone(), text: questions::closed_text(&question) }).await;
    }
    false
}

/// `ask_user` avec `replaces` : l’ancienne part maintenant que la nouvelle est entrée.
pub(super) async fn replace(state: &Arc<AppState>, conversation: &str, old: &str) {
    if old.starts_with(super::launch::PREFIX) {
        if let Err(error) = super::launch::cancel(state, old) {
            log::warn!("Départ programmé non remplacé : {}", error.message);
        }
        return;
    }
    let question = pill().open_questions().into_iter().find(|question| question.id == old);
    if let Some(question) = question {
        retire(state, conversation, question, None).await;
    }
}

/// Les autres questions qui attendent encore dans `target`, pour que l’agent ferme celles qui ne tiennent plus.
pub(super) fn others(target: &str, asked: &str) -> Vec<Value> {
    let waiting: Vec<Question> = pill().open_questions().into_iter().filter(|question| question.conversation == target && question.id != asked).collect();
    listed(&waiting)
}

/// Les questions que l’agent `id` attend encore de l’utilisateur (AP-165).
pub(crate) fn of_agent(state: &AppState, id: &str) -> Vec<Value> {
    let open = pill().open_questions();
    crate::kernel::blocking::run(|| listed(&open.into_iter().filter(|question| question.automation.is_none() && asker(state, question) == id).collect::<Vec<_>>()))
}

/// Ce qui les attendait n’existe plus (conversation archivée, agent ou automatisation supprimés, passage arrêté) : ces
/// questions partent, sans message à personne.
pub(crate) fn drop_questions(state: &AppState, gone: impl Fn(&Question) -> bool) {
    let asked: Vec<Question> = pill().queue.iter().filter(|question| question.approval.is_none() && question.own.is_none() && !question.is_announced()).cloned().collect();
    let ids: Vec<String> = crate::kernel::blocking::run(|| asked.iter().filter(|question| gone(question)).map(|question| question.id.clone()).collect());
    if ids.is_empty() {
        return;
    }
    for id in &ids {
        pill().forget(id);
    }
    super::publish(state, false);
}

/// L’agent `id` est supprimé : plus personne ne lira la réponse à ses questions.
pub(crate) fn agent_removed(state: &AppState, id: &str) {
    drop_questions(state, |question| question.automation.is_none() && asker(state, question) == id);
}

/// L’automatisation `id` est supprimée, ou son passage arrêté.
pub(crate) fn automation_gone(state: &AppState, id: &str) {
    drop_questions(state, |question| question.automation.as_deref() == Some(id) || question.passage.as_deref() == Some(id));
}

/// Le chemin de `pill.answer`, en tâche de fond : l’agent qui ferme n’attend pas le tour de celui qui reçoit.
fn hand_over(state: &Arc<AppState>, question: Question, answer: Answer) {
    let state = state.clone();
    let text = questions::answer_text(&question, &answer);
    let contexts = questions::shown_context(&question, &answer).into_iter().collect();
    let said = questions::said(&question, &answer);
    let turn = uuid::Uuid::new_v4().to_string();
    pill().settle_turn(&format!("pill-{turn}"));
    super::background(async move {
        let sent = super::ask_agent(&state, turn, &question.conversation, false, text, contexts, said, None).await;
        match sent {
            Ok(_) => pill().delivered(&question.id, true),
            Err(error) => {
                log::warn!("Réponse non partie, la question revient : {}", error.message);
                pill().release(&question.id);
            }
        }
        super::publish(&state, false);
    });
}

#[cfg(test)]
mod tests {
    use serde_json::{json, Value};

    use super::super::Effect;
    use super::*;
    use crate::accounts::clients::testing::test_state;

    /// Où la question `id` se voit encore : la file, la pile, le compteur, le panneau de l’agent, la vue centrale.
    /// La cloche suit la pile (`view.cards`, `features/pill/bell.ts`).
    fn seen(id: &str) -> Vec<&'static str> {
        seen_in(&pill(), id)
    }

    fn seen_in(pill: &Pill, id: &str) -> Vec<&'static str> {
        let view = serde_json::to_value(pill.view("")).unwrap();
        let holds = |value: &Value| value.to_string().contains(id);
        let mut seen = Vec::new();
        if pill.queue.iter().any(|question| question.id == id) && !pill.answering.contains(id) {
            seen.push("file");
        }
        for (name, key) in [("pile et cloche", "cards"), ("pile ouverte", "stack"), ("rangées", "putAway"), ("panneau", "waiting"), ("devant", "question"), ("centre", "preview")] {
            if holds(&view[key]) {
                seen.push(name);
            }
        }
        seen
    }

    /// La question ne revient pas après un redémarrage.
    fn kept(id: &str) -> bool {
        kept_in(&pill(), id)
    }

    fn kept_in(pill: &Pill, id: &str) -> bool {
        let stored: Vec<Question> = serde_json::from_value(serde_json::to_value(pill.persisted()).unwrap()).unwrap();
        let mut later = Pill::default();
        later.restore_questions(stored);
        later.queue.iter().any(|question| question.id == id)
    }

    fn asked_by(conversation: &str) -> Vec<String> {
        pill().queue.iter().filter(|question| question.conversation == conversation).map(|question| question.id.clone()).collect()
    }

    /// Le cas réel : question écrite par un bloc `alfred-question`, réponse donnée sur Telegram, portée à Alfred par
    /// l’agent Messages comme une information.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_question_answered_through_another_agent_leaves_the_mac() {
        let (state, _dir) = test_state();
        crate::agents::agent_roster::save_by_user(&state, &json!({ "id": "a158-messages", "name": "Messages", "mission": "Lis les messages.", "skills": [] })).unwrap();
        crate::agents::agent_roster::bind(&state, "a158-messages-fil", "a158-messages").unwrap();
        let reply = "Deux budgets sont prêts.\n\n```alfred-question\n{\"question\":\"Lequel garder ?\",\"options\":[\"Le premier\",\"Le second\"]}\n```";
        assert!(pill().ask_written("a158-alfred", reply, false, None, None));
        let id = asked_by("a158-alfred").remove(0);
        assert!(!seen(&id).is_empty() && kept(&id));

        let told = json!({ "agent": "alfred", "text": "Réponse reçue sur Telegram : le second." });
        crate::entry::agent_tools::run_tool(&state, "a158-messages-fil", "tell_agent", &told).await.unwrap();
        let claimed = crate::agents::agent_roster::claim_lateral(&state, &[]).unwrap();
        let message = &claimed[0];
        let client = format!("lateral:{}", message["id"].as_str().unwrap());
        let text = with_open(&state, "a158-alfred", Some(&client), message["text"].as_str().unwrap().to_string());
        assert!(text.contains(&id) && text.contains("Lequel garder ?") && text.contains("alfred close_question"), "{text}");

        let closed = crate::entry::agent_tools::run_tool(&state, "a158-alfred", "close_question", &json!({ "id": id })).await.unwrap();
        assert_eq!(closed["closed"], json!(true), "{closed}");
        assert_eq!(seen(&id), Vec::<&str>::new());
        assert!(!kept(&id));
    }

    fn put(pill: &mut Pill, conversation: &str, args: Value) -> String {
        let question = questions::parse(&args, conversation, "Alfred", super::super::now_ms()).unwrap();
        let id = question.id.clone();
        pill.enqueue(question).unwrap();
        id
    }

    fn budget() -> Value {
        json!({ "question": "Lequel garder ?", "choices": ["Le premier", "Le second"] })
    }

    /// Devant, ou rangée par × : les deux états d’où part une réponse.
    fn shelved_or_front(state: &str) -> (Pill, String) {
        let mut pill = Pill::default();
        let id = put(&mut pill, "c1", budget());
        match state {
            "rangée" => drop(pill.close_card(&id)),
            _ => pill.open_stack(Some(id.clone())),
        }
        (pill, id)
    }

    /// La réponse donnée : plus rien nulle part ; arrivée, rien ne revient ; refusée, la question revient.
    fn leaves_everywhere(mut pill: Pill, id: &str, path: &str) {
        pill.settle_stack();
        assert_eq!(seen_in(&pill, id), Vec::<&str>::new(), "{path}");
        assert_eq!(pill.count(), 0, "{path}");
        let answered = pill.answering.contains(id);
        if answered {
            pill.release(id);
            assert!(!seen_in(&pill, id).is_empty(), "{path} : envoi raté");
            // Il répond de nouveau, et cette fois ça part.
            pill.answer(id, Answer::Words("le second".into()));
            pill.delivered(id, true);
        }
        assert!(!kept_in(&pill, id) && seen_in(&pill, id).is_empty(), "{path}");
    }

    #[test]
    fn an_answer_given_in_the_pill_leaves_every_surface() {
        for state in ["devant", "rangée"] {
            for answer in [Answer::Choice("2".into()), Answer::Words("plutôt le second".into())] {
                let (mut pill, id) = shelved_or_front(state);
                pill.answer(&id, answer.clone());
                leaves_everywhere(pill, &id, &format!("{state}, {answer:?}"));
            }
        }
        // Un bouton, une note sur un élément, et l’accord d’un contenu, donnés depuis le centre.
        let shown = json!({ "question": "Envoyer ?", "items": [{ "id": "m", "title": "Mail", "show": { "label": "Mail", "body": "Bonjour", "action": { "label": "Envoyer" } } }], "actions": [{ "id": "tard", "label": "Plus tard" }] });
        for answer in [Answer::Action { id: "tard".into(), item: None }, Answer::Change { item: "m".into(), text: "plus court".into() }, Answer::Approve("m".into())] {
            let mut pill = Pill::default();
            let id = put(&mut pill, "c1", shown.clone());
            pill.show(&id, "m").unwrap();
            assert!(seen_in(&pill, &id).contains(&"centre"));
            match answer {
                Answer::Approve(ref item) => drop(pill.approve(&id, item)),
                ref other => {
                    let effect = pill.answer(&id, other.clone());
                    assert!(matches!(effect, Effect::Send { .. }), "{other:?} : {effect:?}");
                }
            }
            // « Envoyer » annulable attend 5 s avant de partir.
            if matches!(answer, Answer::Approve(_)) {
                drop(pill.undo_expired(&id));
            }
            leaves_everywhere(pill, &id, &format!("centre, {answer:?}"));
        }
    }

    #[test]
    fn a_prepared_approval_leaves_every_surface_once_run() {
        let (mut pill, id) = shelved_or_front("devant");
        let run = super::super::prepared::Prepared { command: vec!["true".into()], ..Default::default() };
        let plan = super::super::prepared::Plan { conversation: "c1".into(), agent: "alfred".into(), runs: [("choice:2".to_string(), run)].into() };
        pill.queue[0].plan = Some(plan);
        let question = pill.queue[0].clone();
        let answer = Answer::Choice("2".into());
        assert!(matches!(pill.answer(&id, answer.clone()), Effect::Run { .. }));
        assert_eq!(seen_in(&pill, &id), Vec::<&str>::new());
        pill.ran(&question, &answer);
        assert!(!kept_in(&pill, &id) && seen_in(&pill, &id).is_empty());
    }

    #[test]
    fn an_answer_given_in_the_thread_leaves_every_surface() {
        // Juste après la question ; plus tard en la nommant, par un « oui », et par le libellé du choix cliqué dans le fil.
        for (since, words) in [(0, "plutôt la semaine prochaine"), (i64::MAX, "garde le second"), (i64::MAX, "oui"), (i64::MAX, "Le second")] {
            for state in ["devant", "rangée"] {
                let (mut pill, id) = shelved_or_front(state);
                let typed = super::super::typed::Typed { conversation: "c1".into(), agent: "alfred".into(), thread: true, since, text: words.into() };
                assert_eq!(pill.typed(&typed), Some(id.clone()), "{state}, {words}");
                leaves_everywhere(pill, &id, &format!("fil, {state}, {words}"));
            }
        }
    }

    #[test]
    fn an_answer_said_aloud_leaves_every_surface() {
        let (mut pill, id) = shelved_or_front("devant");
        pill.start_listening();
        let effect = pill.route_aloud("le second", None);
        assert!(matches!(&effect, Effect::Send { question: Some(asked), .. } if *asked == id), "{effect:?}");
        leaves_everywhere(pill, &id, "voix, devant");

        // Rangée, elle n’est plus sous ses yeux (AP-117) : les mots vont à Alfred avec elle, et son geste la retire.
        let (mut pill, id) = shelved_or_front("rangée");
        // Rangée depuis un moment : fraîche, un « oui » dit après l’avoir fermée ne serait pas pour elle.
        pill.posed.clear();
        pill.start_listening();
        let effect = pill.route_aloud("oui", None);
        assert!(matches!(&effect, Effect::Send { question: None, .. }), "{effect:?}");
        assert!(kept_in(&pill, &id));
        let unclear = pill.unclear.last().unwrap().clone();
        pill.answered_behind(&unclear, None, None, true).unwrap();
        assert!(!kept_in(&pill, &id) && seen_in(&pill, &id).is_empty(), "voix, rangée");
    }

    #[test]
    fn a_question_asked_twice_leaves_twice() {
        for path in ["pastille", "fil"] {
            let mut pill = Pill::default();
            let asked = put(&mut pill, "c1", budget());
            let reply = "```alfred-question\n{\"question\":\"Lequel garder ?\"}\n```";
            assert!(pill.ask_written("c1", reply, false, None, None));
            let written = pill.queue.iter().find(|question| question.id != asked).unwrap().id.clone();
            if path == "fil" {
                let typed = super::super::typed::Typed { conversation: "c1".into(), agent: "alfred".into(), thread: true, since: 0, text: "le second".into() };
                pill.typed(&typed).unwrap();
            } else {
                pill.answer(&written, Answer::Words("le second".into()));
            }
            pill.settle_stack();
            for id in [&asked, &written] {
                assert_eq!(seen_in(&pill, id), Vec::<&str>::new(), "{path}");
            }
            assert_eq!(pill.count(), 0, "{path}");
        }
    }

    async fn call(state: &Arc<AppState>, conversation: &str, name: &str, args: Value) -> Value {
        crate::entry::agent_tools::run_tool(state, conversation, name, &args).await.unwrap()
    }

    fn id_of(told: &Value) -> String {
        told["asked"].as_str().unwrap().to_string()
    }

    /// `replaces`, le refus de deviner sans identifiant, et la question d’un autre.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_agent_closes_what_no_longer_waits() {
        let (state, _dir) = test_state();
        crate::agents::agent_roster::save_by_user(&state, &json!({ "id": "a158-tri", "name": "Tri", "mission": "Trie.", "skills": [] })).unwrap();
        crate::agents::agent_roster::bind(&state, "a158-tri-fil", "a158-tri").unwrap();
        let old = id_of(&call(&state, "a158-tri-fil", "ask_user", json!({ "question": "Je classe par date ?", "choices": ["Oui", "Non"] })).await);
        let other = id_of(&call(&state, "a158-tri-fil", "ask_user", json!({ "question": "Je garde les pièces jointes ?", "choices": ["Oui", "Non"] })).await);
        let told = call(&state, "a158-tri-fil", "ask_user", json!({ "question": "Je classe par client ?", "choices": ["Oui", "Non"], "replaces": old })).await;
        let new = id_of(&told);
        assert!(seen(&old).is_empty() && !kept(&old) && kept(&new));
        assert!(told["stillWaiting"].to_string().contains(&other) && !told["stillWaiting"].to_string().contains(&new), "{told}");
        // Deux attendent : la liste, sans rien fermer.
        let listed = call(&state, "a158-tri-fil", "close_question", json!({})).await;
        assert_eq!((listed["closed"].clone(), listed["questions"].as_array().unwrap().len()), (json!(false), 2), "{listed}");
        assert!(kept(&new) && kept(&other));
        assert_eq!(call(&state, "a158-tri-fil", "close_question", json!({ "id": new })).await["closed"], json!(true));
        // Une seule reste : sans identifiant, c’est elle.
        assert_eq!(call(&state, "a158-tri-fil", "close_question", json!({})).await["id"], json!(other));
        let gone = call(&state, "a158-tri-fil", "close_question", json!({ "id": other })).await;
        assert!(gone["closed"] == json!(false) && gone["why"].is_string(), "{gone}");

        // Alfred ferme la question d’un autre agent avec la réponse : elle part à celui qui attend.
        let theirs = id_of(&call(&state, "a158-tri-fil", "ask_user", json!({ "question": "Je supprime les doublons ?", "choices": ["Oui", "Non"] })).await);
        let closed = call(&state, "a158-autre-alfred", "close_question", json!({ "id": theirs, "answer": "oui" })).await;
        assert_eq!(closed["sent"], json!(true), "{closed}");
        assert!(seen(&theirs).is_empty());
    }

    /// Archivée, supprimée, agent ou automatisation supprimés : la question n’a plus d’objet.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_question_nobody_waits_for_leaves() {
        let (state, _dir) = test_state();
        for (conversation, command) in [("a158-archivee", "conversations.save"), ("a158-effacee", "conversations.delete")] {
            let id = id_of(&call(&state, conversation, "ask_user", json!({ "question": "Je continue ?", "choices": ["Oui", "Non"] })).await);
            let args = if command == "conversations.save" { json!({ "conversation": { "id": conversation, "archived": true, "turns": [] } }) } else { json!({ "id": conversation }) };
            crate::agents::conversations::handle(&state, command, &args).await.unwrap().unwrap();
            assert!(seen(&id).is_empty() && !kept(&id), "{command}");
        }
        crate::agents::agent_roster::save_by_user(&state, &json!({ "id": "a158-parti", "name": "Parti", "mission": "Trie.", "skills": [] })).unwrap();
        crate::agents::agent_roster::bind(&state, "a158-parti-fil", "a158-parti").unwrap();
        let id = id_of(&call(&state, "a158-parti-fil", "ask_user", json!({ "question": "Je continue ?", "choices": ["Oui", "Non"] })).await);
        crate::agents::agent_roster::remove(&state, "a158-parti").unwrap();
        assert!(seen(&id).is_empty() && !kept(&id), "agent supprimé");

        let scope = crate::kernel::app_db::AgentScope { module: "automatisation:a158-veille".into(), ..Default::default() };
        crate::kernel::app_db::set_agent_scope(&state.app_db.lock().unwrap(), "a158-passage", &scope).unwrap();
        let id = id_of(&call(&state, "a158-passage", "ask_user", json!({ "question": "Je continue ?", "choices": ["Oui", "Non"] })).await);
        assert!(kept(&id), "le passage fini, elle attend toujours");
        crate::automations::handle(&state, "automations.remove", &json!({ "id": "a158-veille" })).await.unwrap().unwrap();
        assert!(seen(&id).is_empty() && !kept(&id), "automatisation supprimée");
    }
}
