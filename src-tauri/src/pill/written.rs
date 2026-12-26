//! Une question écrite dans une réponse, sans `ask_user` (AP-150) : sa dernière phrase finit par « ? ». Elle entre dans la
//! file comme les autres, avec un champ de réponse vers sa conversation.

use super::{activities, now_ms, shown_text, subject, windows, Pill, APP};

/// La dernière phrase de `text`, si c’est une question. Jamais coupée.
pub(super) fn final_question(text: &str) -> Option<String> {
    let closed = text.trim_end().trim_end_matches(['*', '_', '"', '»', '”', ')', ' ', '\u{a0}', '\u{202f}']);
    if !closed.ends_with(['?', '？']) {
        return None;
    }
    let line = closed.rsplit('\n').next()?;
    let body = line.strip_suffix(['?', '？'])?;
    let start = [". ", "! ", "? ", "… ", "。", "！", "？"].iter().filter_map(|end| body.rfind(end).map(|at| at + end.len())).max().unwrap_or(0);
    let sentence = line[start..].trim().trim_start_matches(['-', '*', '_', '#', '>', ' ']).replace("**", "").replace('`', "");
    (sentence.trim_end_matches(['?', '？']).chars().any(char::is_alphanumeric)).then_some(sentence)
}

impl Pill {
    /// Une réponse qui finit par une question la pose pour de bon. `asked` : la question est déjà isolée (bloc
    /// `alfred-question`). `false` : rien à demander, ou il lit ce fil dans l’application.
    pub(super) fn ask_written(&mut self, conversation: &str, text: &str, asked: bool, agent: Option<&activities::Worker>, reminder: Option<&subject::Reminder>) -> bool {
        let text = text.trim();
        let title = if asked { Some(text.to_string()) } else { final_question(text) };
        let Some(title) = title.filter(|title| !title.is_empty()) else { return false };
        if self.viewed.as_deref() == Some(conversation) && APP.get().is_none_or(windows::alfred_focused) {
            return false;
        }
        let whole = shown_text(text);
        let full = (whole != title).then_some(whole);
        // La même fin de tour, annoncée une seconde fois : rien ne ressort.
        if self.queue.iter().any(|known| known.from_reply && known.is_from(conversation) && known.question == title && known.full == full) {
            return true;
        }
        self.supersede_written(conversation);
        let question = super::questions::Question {
            id: uuid::Uuid::new_v4().simple().to_string(),
            conversation: conversation.to_string(),
            agent: agent.map_or_else(|| "Alfred".to_string(), |agent| agent.name.clone()),
            context: None,
            question: title,
            subject: reminder.map(|reminder| reminder.subject.clone()),
            request: reminder.and_then(|reminder| reminder.request.clone()),
            room: None,
            note: None,
            problem: None,
            items: Vec::new(),
            together: false,
            choices: Vec::new(),
            actions: Vec::new(),
            sheet: None,
            done: None,
            approval: None,
            automation: None,
            plan: None,
            own: None,
            from_reply: true,
            full,
            asked_at: now_ms(),
        };
        self.enqueue(question).is_ok()
    }

    /// Une réponse plus récente de la même conversation remplace la question qu’une précédente avait écrite.
    pub(super) fn supersede_written(&mut self, conversation: &str) {
        let gone: Vec<String> = self
            .queue
            .iter()
            .filter(|known| known.from_reply && known.is_from(conversation) && !self.answering.contains(&known.id))
            .map(|known| known.id.clone())
            .collect();
        for id in gone {
            self.forget(&id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Effect, Phase};
    use super::*;
    use crate::pill::questions::Answer;

    #[test]
    fn only_a_final_question_counts() {
        assert_eq!(final_question("J’ai trié. Trois restent.\n\nJe les archive ?").as_deref(), Some("Je les archive ?"));
        assert_eq!(final_question("C’est prêt. **Je publie maintenant ?**").as_deref(), Some("Je publie maintenant ?"));
        let long = format!("Voilà. Je fais {} ?", "très ".repeat(200));
        assert!(final_question(&long).unwrap().len() > 900, "jamais coupée");
        for none in ["C’est fait.", "Tu veux ? Non, c’est déjà fait.", "```\na ?\n```", "?", ""] {
            assert_eq!(final_question(none), None, "{none}");
        }
    }

    /// Fin d’un travail : la question s’ouvre seule, sa réponse part dans la bonne conversation, le texte reste entier.
    #[test]
    fn a_question_written_in_a_reply_is_asked_for_real() {
        let mut pill = Pill::default();
        assert!(pill.report_by("fil-mails", "J’ai rangé 40 mails. Je supprime les pubs ?", false, false, None, None));
        let asked = pill.shown().cloned().expect("ouverte sans clic");
        assert_eq!((asked.question.as_str(), asked.full.as_deref()), ("Je supprime les pubs ?", Some("J’ai rangé 40 mails. Je supprime les pubs ?")));
        assert!(pill.news().is_empty(), "pas de nouvelle en double");
        // Annoncée deux fois, elle reste une ; une réponse plus récente la remplace.
        pill.report_by("fil-mails", "J’ai rangé 40 mails. Je supprime les pubs ?", false, false, None, None);
        pill.report_by("fil-mails", "Finalement, je les archive ?", false, false, None, None);
        assert_eq!((pill.count(), pill.queue[0].question.as_str()), (1, "Finalement, je les archive ?"));
        let id = pill.queue[0].id.clone();
        let effect = pill.answer(&id, Answer::Words("oui".into()));
        assert!(matches!(&effect, Effect::Send { conversation: Some(to), .. } if to == "fil-mails"), "{effect:?}");
    }

    /// Rien sous ses yeux, ni pour une panne, ni sans « ? » ; `ask_user` a déjà posé la sienne.
    #[test]
    fn nothing_is_asked_for_a_viewed_thread_a_failure_or_a_statement() {
        let mut pill = Pill::default();
        pill.viewed = Some("c1".into());
        pill.report_by("c1", "Je publie ?", false, false, None, None);
        pill.report_by("c2", "Le service répond-il ?", false, true, None, None);
        pill.report_by("c3", "C’est publié.", false, false, None, None);
        assert!(pill.queue.is_empty());
    }

    /// La demande de la pastille : sa réponse finit par une question, la carte remplace la phrase de la barre.
    #[test]
    fn a_reply_to_the_pill_that_ends_with_a_question_opens_the_card() {
        let mut pill = Pill::default();
        pill.start_listening();
        pill.route("Trie mes mails");
        let generation = pill.generation;
        pill.replied(generation, "pastille-1", "C’est trié. J’archive le reste ?", now_ms(), None);
        assert_eq!((pill.phase.clone(), pill.shown().map(|shown| shown.question.as_str())), (Phase::Closed, Some("J’archive le reste ?")));
    }
}
