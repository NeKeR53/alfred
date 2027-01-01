//! Une question écrite dans une réponse, sans `ask_user` (AP-150) : sa dernière phrase finit par « ? », ou un bloc
//! `alfred-question` la termine. Elle entre dans la file comme les autres, avec ses choix et un champ de réponse vers sa
//! conversation.

use super::adapters::window;
use super::activities::Worker;
use super::question;
use serde_json::Value;

use super::question::{Choice, Item};
use super::questions::{MAX_CHOICES, MAX_LABEL};
use super::{now_ms, shown_text, subject, Pill, APP};

/// Le bloc `alfred-question` qui termine une réponse (`QUESTION_INSTRUCTIONS`, `src/features/agent/model.ts`).
struct Block {
    /// La réponse, sans le bloc.
    before: String,
    question: String,
    /// Le libellé d’un choix, et sa raison s’il en donne une.
    options: Vec<(String, Option<String>)>,
}

fn block(text: &str) -> Option<Block> {
    let (before, written) = text.trim_end().strip_suffix("```")?.rsplit_once("```alfred-question")?;
    let written: Value = serde_json::from_str(written).ok()?;
    let line = |value: &Value| value.as_str().map(str::trim).filter(|line| !line.is_empty()).map(str::to_string);
    let options = written["options"].as_array().into_iter().flatten().take(MAX_CHOICES);
    Some(Block {
        before: before.trim().to_string(),
        question: line(&written["question"])?,
        options: options.filter_map(|option| Some((line(option).or_else(|| line(&option["label"]))?, line(&option["why"])))).collect(),
    })
}

/// Cette réponse finit-elle par une question ?
pub(super) fn asks(text: &str) -> bool {
    block(text).is_some() || final_question(text).is_some()
}

/// La réponse à lire : un bloc de question y devient sa phrase.
pub(super) fn readable(text: &str) -> String {
    block(text).map_or_else(|| text.to_string(), |block| format!("{}\n\n{}", block.before, block.question).trim().to_string())
}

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
    /// Une réponse qui finit par une question la pose pour de bon. `asked` : `text` est déjà la question seule. `false` : rien à demander, ou il lit ce fil dans l’application.
    pub(super) fn ask_written(&mut self, conversation: &str, text: &str, asked: bool, agent: Option<&Worker>, reminder: Option<&subject::Reminder>) -> bool {
        let text = text.trim();
        let (title, whole, options) = match block(text) {
            Some(block) => (Some(block.question), block.before, block.options),
            None => (if asked { Some(text.to_string()) } else { final_question(text) }, text.to_string(), Vec::new()),
        };
        let Some(title) = title.filter(|title| !title.is_empty()) else { return false };
        if self.viewed.as_deref() == Some(conversation) && APP.get().is_none_or(window::alfred_focused) {
            return false;
        }
        let whole = shown_text(&whole);
        let full = (whole != title && !whole.is_empty()).then_some(whole);
        // Un choix court est un bouton ; un long, ou un choix expliqué, prend une ligne.
        let short = options.iter().all(|(label, why)| why.is_none() && label.chars().count() <= MAX_LABEL);
        let (mut choices, mut items) = (Vec::new(), Vec::new());
        for (rank, (label, why)) in options.into_iter().enumerate() {
            let id = (rank + 1).to_string();
            if short {
                choices.push(Choice { id, label, description: None });
            } else {
                items.push(Item { id, title: label, detail: why, status: None, show: None });
            }
        }
        // La même question, annoncée ou écrite une seconde fois : une seule carte, la plus récente.
        let same = |known: &question::Question| known.from_reply && known.is_from(conversation) && known.question == title && !self.answering.contains(&known.id);
        if let Some(known) = self.queue.iter().find(|known| same(known)) {
            if known.full == full {
                return true;
            }
            let id = known.id.clone();
            self.forget(&id);
        }
        let question = question::Question {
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
            turn: None,
            items,
            together: false,
            choices,
            actions: Vec::new(),
            sheet: None,
            done: None,
            approval: None,
            automation: None,
            passage: None,
            plan: None,
            own: None,
            from_reply: true,
            full,
            asked_at: now_ms(),
        };
        self.enqueue(question).is_ok()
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
        // Annoncée deux fois, elle reste une. Une autre question du même fil ne l’efface pas : il les retrouve toutes.
        pill.report_by("fil-mails", "J’ai rangé 40 mails. Je supprime les pubs ?", false, false, None, None);
        assert_eq!(pill.count(), 1);
        pill.report_by("fil-mails", "Et les factures, je les range ?", false, false, None, None);
        pill.report_by("fil-mails", "Les factures sont lues.", false, false, None, None);
        assert_eq!((pill.queue.len(), pill.queue[0].question.as_str()), (2, "Je supprime les pubs ?"));
        let id = pill.queue[0].id.clone();
        let effect = pill.answer(&id, Answer::Words("oui".into()));
        assert!(matches!(&effect, Effect::Send { conversation: Some(to), .. } if to == "fil-mails"), "{effect:?}");
    }

    /// Le bloc `alfred-question`, que toute conversation apprend : ses choix restent des choix, et il ne se lit jamais tel quel.
    #[test]
    fn a_question_block_keeps_its_choices() {
        let reply = |options: &str| format!("Deux versions sont prêtes.\n\n```alfred-question\n{{\"question\":\"Laquelle garder\",\"options\":{options}}}\n```");
        let mut pill = Pill::default();
        assert!(pill.report_by("fil", &reply("[\"La bleue\",\"La verte\"]"), false, false, None, None));
        let asked = pill.shown().cloned().expect("ouverte sans clic");
        assert_eq!((asked.question.as_str(), asked.full.as_deref()), ("Laquelle garder", Some("Deux versions sont prêtes.")));
        assert_eq!(asked.choices.iter().map(|choice| choice.label.as_str()).collect::<Vec<_>>(), ["La bleue", "La verte"]);
        let effect = pill.answer(&asked.id, Answer::Choice("2".into()));
        assert!(matches!(&effect, Effect::Send { conversation: Some(to), text, .. } if to == "fil" && text.contains("La verte")), "{effect:?}");

        // Long, ou avec sa raison : une ligne à choisir.
        let mut pill = Pill::default();
        pill.report_by("fil", &reply("[{\"label\":\"La bleue\",\"why\":\"Plus lisible\"},\"La verte\"]"), false, false, None, None);
        let asked = pill.shown().cloned().unwrap();
        assert_eq!((asked.items.len(), asked.items[0].detail.as_deref(), asked.choices.len()), (2, Some("Plus lisible"), 0));

        // Sous ses yeux dans l’application, il n’est pas posé deux fois ; abîmé, ce n’est pas une question.
        assert_eq!(readable(&reply("[]")), "Deux versions sont prêtes.\n\nLaquelle garder");
        assert!(asks(&reply("[]")) && !asks("```alfred-question\n{abîmé}\n```") && !asks("C’est fait."));
    }

    /// Une question rangée ne fait pas taire son fil : la question et le compte rendu d’après arrivent quand même.
    #[test]
    fn a_shelved_question_does_not_silence_its_thread() {
        let mut pill = Pill::default();
        let first = crate::pill::questions::parse(&serde_json::json!({ "question": "Quel jour ?", "choices": ["Lundi", "Mardi"] }), "fil", "Mails", 0).unwrap();
        pill.enqueue(first).unwrap();
        pill.dismiss();
        assert!(pill.report_by("fil", "Trois mails triés.", false, false, None, None));
        assert_eq!(pill.reports.len(), 1, "le compte rendu se dit");
        assert!(pill.report_by("fil", "Je supprime les pubs ?", false, false, None, None));
        assert_eq!((pill.queue.len(), pill.shown().map(|shown| shown.question.as_str())), (2, Some("Je supprime les pubs ?")));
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

    /// Vu dans la version de production (0.1.16) : des réponses longues sont des lignes, et l’icône d’ouverture disait
    /// « Cet élément n’a rien à montrer » au lieu de montrer le texte plié.
    #[test]
    fn a_question_with_long_answers_opens_at_the_center() {
        for options in [r#"["Publier la nouvelle grille et prévenir tous les magasins","Garder l’ancienne grille jusqu’à la fin du mois"]"#, r#"[{"label":"Le premier","why":"Moins cher"},{"label":"Le second","why":"Plus rapide"}]"#, r#"["Oui","Non"]"#] {
            let mut pill = Pill::default();
            let reply = format!("La grille est prête. Trois magasins manquent.\n\n```alfred-question\n{{\"question\":\"Comment avancer ?\",\"options\":{options}}}\n```");
            assert!(pill.ask_written("c1", &reply, false, None, None));
            let id = pill.queue[0].id.clone();
            let item = pill.queue[0].front().unwrap_or_default();
            pill.show(&id, &item).unwrap();
            assert_eq!(pill.preview, Some((id, String::new())), "{options}");
        }
    }
}
