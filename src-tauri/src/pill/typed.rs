//! L’utilisateur répond dans un fil, au lieu de la pastille (AP-130) : la question que ses mots traitent quitte la pile,
//! la pastille et le compteur tout de suite, et ne revient pas. Le cœur seul décide, au-dessus des harnais : pareil pour
//! Claude Code, Codex et OpenCode.
//!
//! - Une question nommée par ses mots (« 14 h »), ou posée dans le dernier tour du fil : ces mots y répondent.
//! - Une question plus vieille : seulement un oui ou un non clair. Sinon elle reste, et l’agent dit s’ils y répondaient
//!   (AP-117). Rien ne se perd dans le silence.
//! - Dans le fil d’Alfred, la question d’un autre agent suit la même règle : Alfred transmet la réponse.
//!
//! Un envoi refusé rend la question. Les cartes d’accord du harnais gardent la leur (`forget_approval`).

use serde::Deserialize;
use serde_json::{json, Value};

use super::gestures::{self, Screen};
use super::questions::{self, Answer, Question};
use super::{consent, orders, tell, Pill};

/// Notes gardées pour le prochain message de leur fil, au plus.
const MAX_NOTES: usize = 20;

/// Ce que la fenêtre dit d’un message tapé par l’utilisateur.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Typed {
    pub conversation: String,
    /// L’agent de cette conversation.
    pub agent: String,
    /// C’est le fil de cet agent.
    #[serde(default)]
    pub thread: bool,
    /// Début du dernier tour, avant ce message.
    #[serde(default)]
    pub since: i64,
    pub text: String,
}

/// Ce que l’agent doit lire avec le prochain message de ce fil.
#[derive(Debug, Clone)]
pub(super) struct Note {
    conversation: String,
    context: Value,
}

impl Pill {
    /// Ces mots partent dans un fil. Rend la question à laquelle ils répondent : cachée, elle part à la fin de l’envoi.
    pub(super) fn typed(&mut self, typed: &Typed) -> Option<String> {
        let address = format!("{}{}", tell::AGENT_TARGET, typed.agent);
        let mine = |question: &Question| question.is_from(&typed.conversation) || question.is_from(&address);
        let alfred = typed.thread && typed.agent == crate::agent_roster::ALFRED;
        let (answered, contexts) = self.answered_by(&typed.text, &typed.agent, mine, typed.since, alfred);
        for context in contexts {
            self.note(&typed.conversation, context);
        }
        answered
    }

    /// Un ordre d’affichage écrit dans le fil d’Alfred (AP-171) : il se fait, et Alfred apprend qu’il est fait.
    pub(super) fn typed_order(&mut self, typed: &Typed, speaking: bool) -> Option<orders::Order> {
        if typed.agent != crate::agent_roster::ALFRED {
            return None;
        }
        let read = orders::read(&typed.text, &self.voices)?;
        let shown = self.preview.is_some() || self.meeting.is_some() || self.stack_seen();
        if !(shown || read.named) || !self.applies(&read.order, speaking) {
            return None;
        }
        self.done_in_thread(&typed.conversation);
        Some(read.order)
    }

    /// Alfred lit avec le message que son geste est déjà fait.
    pub(super) fn done_in_thread(&mut self, conversation: &str) {
        let done = "Alfred a déjà fait à l’écran le geste que demande ce message. Ne le refais pas : une phrase courte au plus.";
        self.note(conversation, json!({ "title": "Geste déjà fait", "text": done }));
    }

    /// Ce que ces mots, écrits à `agent`, font des questions qui attendent. `mine` : celles qu’il a posées. `since` : une
    /// question posée après est sous les yeux de l’utilisateur. `others` : à défaut, la dernière d’un autre agent.
    /// Rend la question traitée, et ce que l’agent doit lire avec ces mots.
    pub(super) fn answered_by(&mut self, text: &str, agent: &str, mine: impl Fn(&Question) -> bool, since: i64, others: bool) -> (Option<String>, Vec<Value>) {
        let screen = |question: &Question| Screen { question: question.clone(), front: None, pages: 1 };
        let mut waiting: Vec<&Question> = self.answerable().collect();
        // La dernière posée d’abord : un message ne répond qu’à une question.
        waiting.sort_by_key(|question| std::cmp::Reverse(question.asked_at));
        let clear = consent::allows(text) || consent::denies(text);
        let own = || waiting.iter().copied().filter(|question| mine(question));
        let answered = own()
            .find(|question| gestures::names_something(text, &screen(question)))
            .or_else(|| own().next().filter(|question| question.asked_at >= since || clear))
            .cloned();
        if let Some(question) = answered {
            self.settle_question(&question);
            self.answering.insert(question.id.clone());
            self.drop_twin(&question);
            self.unclear.retain(|known| !known.is_for(&question.id));
            self.preview.take_if(|(shown, _)| *shown == question.id);
            let contexts = answered_contexts(&question, text);
            return (Some(question.id), contexts);
        }
        let behind = own().next().or_else(|| waiting.first().copied().filter(|_| others)).map(screen);
        let contexts = behind.map(|screen| {
            let context = self.left_behind(&screen, text);
            self.carried(text, agent);
            context
        });
        (None, contexts.into_iter().collect())
    }

    /// Les questions d’agents auxquelles des mots peuvent répondre.
    fn answerable(&self) -> impl Iterator<Item = &Question> {
        self.queue
            .iter()
            .filter(|question| question.own.is_none() && question.approval.is_none() && question.automation.is_none())
            .filter(|question| question.awaits() && !self.answering.contains(&question.id))
    }

    /// Les fils où ces questions attendent.
    pub(super) fn asking(&self) -> Vec<String> {
        self.answerable().map(|question| question.conversation.clone()).collect()
    }

    fn note(&mut self, conversation: &str, context: Value) {
        if self.notes.len() >= MAX_NOTES {
            self.notes.remove(0);
        }
        self.notes.push(Note { conversation: conversation.to_string(), context });
    }

    /// Les notes de ce fil, prises une fois.
    fn notes_for(&mut self, conversation: &str) -> Vec<Value> {
        self.notes.extract_if(.., |note| note.conversation == conversation).map(|note| note.context).collect()
    }
}

/// Ce que lit l’agent : à quoi ces mots répondent, et ce qu’Alfred ne fera pas à sa place.
fn answered_contexts(question: &Question, text: &str) -> Vec<Value> {
    let prepared = if question.plan.is_some() { " L’action que tu avais préparée n’est pas partie : s’il est d’accord, fais-la toi-même." } else { "" };
    let told = format!(
        "L’utilisateur répond dans ce fil à ta question de la pastille (« {} »). Elle n’y attend plus.{prepared} Si ses mots parlent d’autre chose, réponds-y, et repose ta question seulement si tu en as encore besoin.",
        question.question
    );
    let mut contexts = vec![json!({ "title": "Réponse à ta question", "text": told })];
    contexts.extend(questions::shown_context(question, &Answer::Words(text.to_string())));
    contexts
}

#[cfg(test)]
pub(super) fn with_notes_of(pill: &mut Pill, conversation: &str) -> String {
    joined(String::new(), &pill.notes_for(conversation))
}

/// Le message qui part au harnais, avec ce que l’agent doit savoir de ses questions.
pub(crate) fn with_notes(conversation: &str, text: String) -> String {
    // Une commande du harnais (« /compact ») part telle quelle ; la note attend le message suivant.
    if text.starts_with('/') {
        return text;
    }
    joined(text, &super::pill().notes_for(conversation))
}

fn joined(text: String, contexts: &[Value]) -> String {
    contexts.iter().fold(text, |text, context| {
        format!("{text}\n\n<contexte titre=\"{}\">\n{}\n</contexte>", context["title"].as_str().unwrap_or_default(), context["text"].as_str().unwrap_or_default())
    })
}

#[cfg(test)]
mod tests {
    use super::super::now_ms;
    use super::*;

    fn asked(pill: &mut Pill, conversation: &str, question: &str, at: i64) -> String {
        let args = json!({ "question": question, "choices": ["Mardi à 14 h", "Jeudi à 9 h"] });
        let question = questions::parse(&args, conversation, "Mails", at).unwrap();
        let id = question.id.clone();
        pill.enqueue(question).unwrap();
        id
    }

    fn typed(conversation: &str, agent: &str, since: i64, text: &str) -> Typed {
        Typed { conversation: conversation.into(), agent: agent.into(), thread: true, since, text: text.into() }
    }

    fn cards(pill: &Pill) -> Vec<String> {
        pill.cards().iter().map(|card| card.id().to_string()).collect()
    }

    #[test]
    fn an_answer_typed_in_the_thread_closes_the_question_at_once() {
        let mut pill = Pill::default();
        let id = asked(&mut pill, "c1", "Quel créneau ?", 2_000);
        pill.open_stack(None);
        assert_eq!(pill.typed(&typed("c1", "mails", 1_000, "plutôt en fin de semaine")), Some(id.clone()));
        pill.settle_stack();
        assert!(cards(&pill).is_empty() && pill.count() == 0 && pill.shown().is_none() && pill.stack_view().is_none());
        pill.delivered(&id, false);
        assert!(pill.queue.is_empty() && pill.persisted().is_empty(), "elle ne revient pas, même après un redémarrage");
    }

    #[test]
    fn a_refused_message_gives_the_question_back() {
        let mut pill = Pill::default();
        let id = asked(&mut pill, "c1", "Quel créneau ?", 2_000);
        pill.typed(&typed("c1", "mails", 1_000, "jeudi")).unwrap();
        assert_eq!(pill.persisted().len(), 1, "Alfred fermé pendant l’envoi : elle attend encore");
        pill.release(&id);
        assert_eq!((cards(&pill), pill.count()), (vec![id], 1));
    }

    #[test]
    fn the_question_of_a_run_is_answered_in_the_thread_of_its_agent() {
        let mut pill = Pill::default();
        let id = asked(&mut pill, "agent:mails", "Quel créneau ?", 2_000);
        asked(&mut pill, "c2", "Et celle d’un autre ?", 3_000);
        assert_eq!(pill.typed(&typed("c1", "mails", 1_000, "le premier")), Some(id));
        assert_eq!(pill.count(), 1);
    }

    #[test]
    fn one_message_answers_one_question_the_one_it_names_or_the_last() {
        let mut pill = Pill::default();
        let first = asked(&mut pill, "c1", "Quel créneau ?", 2_000);
        let args = json!({ "question": "Quelle salle ?", "choices": ["Saône", "Rhône"] });
        let second = questions::parse(&args, "c1", "Mails", 3_000).unwrap();
        let last = second.id.clone();
        pill.enqueue(second).unwrap();
        assert_eq!(pill.typed(&typed("c1", "mails", 1_000, "Jeudi à 9 h")), Some(first));
        assert_eq!(cards(&pill), [last.clone()]);
        assert_eq!(pill.typed(&typed("c1", "mails", 1_000, "celle du fond")), Some(last));
    }

    #[test]
    fn an_old_question_leaves_on_a_clear_answer_and_the_agent_sorts_the_rest() {
        let mut pill = Pill::default();
        let id = asked(&mut pill, "c1", "Quel créneau ?", 2_000);
        assert_eq!(pill.typed(&typed("c1", "mails", 9_000, "relève mes mails")), None);
        assert_eq!(cards(&pill), [id.clone()], "une demande ne se perd jamais dans une vieille question");
        let notes = pill.notes_for("c1");
        assert!(notes.len() == 1 && notes[0]["text"].as_str().unwrap().contains("alfred pill_gesture"), "{notes:?}");
        assert_eq!(pill.typed(&typed("c1", "mails", 9_000, "oui")), Some(id));
    }

    #[test]
    fn in_the_thread_of_alfred_another_question_waits_for_his_word() {
        let mut pill = Pill::default();
        let id = asked(&mut pill, "c1", "Quel créneau ?", now_ms());
        assert_eq!(pill.typed(&typed("alfred", "alfred", 0, "dis à Mails que c’est bon pour la semaine prochaine")), None);
        assert_eq!(cards(&pill), [id]);
        assert_eq!(pill.notes_for("alfred").len(), 1);
        // Un autre agent n’en sait rien.
        pill.typed(&typed("c3", "builder", 0, "publie la page"));
        assert!(pill.notes_for("c3").is_empty());
    }

    #[test]
    fn approvals_and_contents_keep_their_own_rule() {
        let mut pill = Pill::default();
        let id = asked(&mut pill, "c1", "Publier ?", 2_000);
        pill.queue[0].approval = Some(questions::Approval { id: "accord-1".into(), detail: String::new(), options: Vec::new() });
        assert_eq!(pill.typed(&typed("c1", "mails", 1_000, "oui")), None);
        assert_eq!(cards(&pill), [id]);
    }

    #[test]
    fn the_agent_reads_which_question_is_answered_and_what_alfred_did_not_do() {
        let mut pill = Pill::default();
        asked(&mut pill, "c1", "J’envoie ?", 2_000);
        pill.queue[0].plan = Some(super::super::prepared::Plan { conversation: "c1".into(), agent: "mails".into(), runs: Default::default() });
        pill.typed(&typed("c1", "mails", 1_000, "oui"));
        let text = joined("oui".into(), &pill.notes_for("c1"));
        assert!(text.starts_with("oui\n\n<contexte titre=\"Réponse à ta question\">") && text.contains("« J’envoie ? »") && text.contains("fais-la toi-même"), "{text}");
        assert_eq!(joined("suite".into(), &pill.notes_for("c1")), "suite", "dite une seule fois");
    }
}
