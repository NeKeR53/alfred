//! La réponse à une question : choix, accord, délai d’« Annuler ».

use crate::kernel::error::AppError;
use crate::kernel::error::AppResult;
use super::{Act, Answer, Done, Effect, Phase, Pill, Question, UNDO_MS, Undo, leaves, now_ms, prepared, questions};

impl Pill {
    /// La réponse part : le contenu ouvert se ferme.
    pub(super) fn answer_shown(&mut self, question: &str, answer: Answer) -> Effect {
        self.preview = None;
        self.answer(question, answer)
    }

    /// Une réponse à la question `id`.
    pub fn answer(&mut self, id: &str, answer: Answer) -> Effect {
        let Ok(question) = self.question(id).cloned() else {
            self.phase = Phase::Reply { text: crate::kernel::i18n::tr("Cette question n’attend plus de réponse."), reminder: None };
            return Effect::None;
        };
        // Répondu depuis la grande vue : elle se ferme.
        if self.preview.as_ref().is_some_and(|(shown, _)| shown == id) {
            self.answered_at_center = self.preview.take();
        }
        if question.own.is_some() && !matches!(answer, Answer::Words(_)) {
            return self.act_own(question, Act::Answer(answer), None);
        }
        // Un accord donné pendant que l’agent travaille à la demande de la pastille : elle attend toujours sa réponse.
        let still_thinking = question.approval.is_some() && self.awaits_reply();
        if !still_thinking {
            self.generation += 1;
            self.dismissed = None;
        }
        // Le geste part au oui, sans attendre le service. Une action irréversible l’attend (`delivered`).
        let agrees = question.agrees(&answer);
        let waits = matches!(&answer, Answer::Approve(item) if question.item(item).is_some_and(|(_, item)| {
            item.show.as_ref().and_then(|show| show.action.as_ref()).is_some_and(|action| action.irreversible)
        }));
        // Une action préparée aussi : « Envoyé » ne se dit que si c’est vrai.
        if agrees && !waits && prepared::of(&question, &answer).is_none() {
            self.done = Some(Done { id: question.id.clone(), text: question.done.clone() });
        }
        // A-30 : la réponse revient au passage de l’automatisation qui attend (même registre que les cartes d’accord).
        if question.automation.is_some() {
            let reply = match answer {
                Answer::Choice(id) => question.choices.iter().find(|choice| choice.id == id).map(|choice| choice.label.clone()),
                Answer::Action { id, .. } => question.actions.iter().find(|action| action.id == id).map(|action| action.label.clone()),
                Answer::Item(id) => question.item(&id).map(|(_, item)| item.title.clone()),
                Answer::Words(text) | Answer::Change { text, .. } => Some(text),
                Answer::Approve(_) | Answer::Decline(_) => None,
            };
            let Some(reply) = reply else { return Effect::None };
            self.settle_question(&question);
            self.queue.retain(|asked| asked.id != question.id);
            self.phase = Phase::Closed;
            return Effect::Approval { id: question.id.clone(), option: reply };
        }
        if let Some(approval) = &question.approval {
            let Answer::Action { id: option, .. } = answer else { return Effect::None };
            if !approval.options.iter().any(|known| known.id == option) {
                return Effect::None;
            }
            self.settle_question(&question);
            self.queue.retain(|asked| asked.id != question.id);
            if !still_thinking {
                self.phase = Phase::Closed;
            }
            return Effect::Approval { id: approval.id.clone(), option };
        }
        self.settle_question(&question);
        self.answering.insert(question.id.clone());
        self.drop_twin(&question);
        self.took = false;
        self.phase = Phase::Thinking;
        leaves(question, answer)
    }

    /// L’action préparée est faite : la question part, et Alfred le dit.
    pub(super) fn ran(&mut self, question: &Question, answer: &Answer) {
        self.answering.remove(&question.id);
        self.queue.retain(|asked| asked.id != question.id);
        self.awaited.take_if(|(id, _)| *id == question.id);
        self.done = Some(Done { id: question.id.clone(), text: questions::done_text(question, answer) });
        if self.phase == Phase::Thinking {
            self.phase = Phase::Closed;
        }
    }

    /// L’action préparée n’a pas marché : c’est dit, et l’agent reprend la main. La question reste prise jusque-là.
    pub(super) fn stumbled(&mut self, generation: u64, question: &Question, message: String) {
        self.awaited.take_if(|(id, _)| *id == question.id);
        if self.waits_for(generation) && !self.is_taken() {
            self.opened = false;
            self.phase = Phase::Failed { message, conversation: Some(question.conversation.clone()) };
        }
    }

    /// « Montre-moi » : le calque s’ouvre sur le contenu de l’élément.
    pub fn show(&mut self, question: &str, item: &str) -> AppResult<Effect> {
        let found = self.question(question)?;
        // Sans élément : « Voir en grand » montre le texte de la question (AP-150), même quand elle a des contenus (AP-162).
        let has = item.is_empty() || found.item(item).is_some_and(|(_, item)| item.show.is_some());
        if !has {
            return Err(AppError::new("Cet élément n’a rien à montrer."));
        }
        self.pages = None;
        self.quiet_preview = false;
        self.preview = Some((question.to_string(), item.to_string()));
        if matches!(self.phase, Phase::Reply { .. } | Phase::Failed { .. }) {
            self.phase = Phase::Closed;
        }
        Ok(Effect::None)
    }

    /// L’accord pour l’action du contenu montré : annulable, il attend 5 s ; irréversible, il part tout de suite.
    pub fn approve(&mut self, question_id: &str, item_id: &str) -> Effect {
        let Ok(question) = self.question(question_id).cloned() else { return Effect::None };
        let Some(action) = question.item(item_id).and_then(|(_, item)| item.show.as_ref()).and_then(|show| show.action.clone())
        else {
            return Effect::None;
        };
        if let Some(view) = self.preview.take().filter(|(shown, _)| shown == question_id) {
            self.answered_at_center = Some(view);
        }
        if action.irreversible {
            self.awaited = Some((question.id.clone(), action.done.clone()));
            return self.answer(question_id, Answer::Approve(item_id.to_string()));
        }
        self.generation += 1;
        self.dismissed = None;
        self.answering.insert(question.id.clone());
        let answer = Answer::Approve(item_id.to_string());
        // Rien n’est parti : « Envoyé à Paul » et son geste attendent que ce soit vrai (AP-111).
        let waits = prepared::of(&question, &answer).is_some();
        self.phase = Phase::Confirmed {
            message: if waits { Some(format!("{}…", action.label)) } else { action.done.clone() },
            undo: Some(Undo { id: question.id.clone(), expires_at: now_ms() + UNDO_MS, waits }),
        };
        self.pending_undo = Some((question.id.clone(), question, answer));
        Effect::Delay { id: question_id.to_string() }
    }

    /// « Annuler » pendant le délai : l’action ne part pas ; l’agent apprend le refus.
    pub fn undo(&mut self, id: &str) -> Effect {
        if let Some(effect) = self.undo_name(id) {
            return effect;
        }
        if self.undo_closing(id) {
            return Effect::None;
        }
        match self.pending_undo.take() {
            Some((pending, question, Answer::Approve(item))) if pending == id => {
                self.undone(&question.id);
                self.answering.remove(&question.id);
                self.answer(&question.id, Answer::Decline(item))
            }
            other => {
                self.pending_undo = other;
                Effect::None
            }
        }
    }

    /// Le délai d’« Annuler » est passé : l’accord part vers l’agent.
    pub fn undo_expired(&mut self, id: &str) -> Effect {
        if let Some(effect) = self.closing_expired(id) {
            return effect;
        }
        // L’utilisateur parle : il dit peut-être « attends ». Rien ne part avant ses mots.
        let speaks = self.transcribing || self.phase == Phase::Listening;
        if speaks && self.pending_undo.as_ref().is_some_and(|(pending, ..)| pending == id) {
            return Effect::Delay { id: id.to_string() };
        }
        match self.pending_undo.take() {
            Some((pending, question, answer)) if pending == id => {
                if matches!(&self.phase, Phase::Confirmed { undo: Some(undo), .. } if undo.id == id) {
                    self.took = false;
                    self.phase = if prepared::of(&question, &answer).is_some() { Phase::Thinking } else { Phase::Closed };
                }
                leaves(question, answer)
            }
            other => {
                self.pending_undo = other;
                Effect::None
            }
        }
    }
}
