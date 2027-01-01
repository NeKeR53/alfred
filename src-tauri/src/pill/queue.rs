//! La file des questions : leur entrée, leur pop-up, leur départ et leur retour.

use crate::kernel::error::AppError;
use crate::kernel::error::AppResult;
use super::{Done, Pill, Question, exchange};

impl Pill {
    /// « Voir » une question en attente : la pile s’ouvre dessus.
    pub fn reveal(&mut self, id: &str) -> AppResult<()> {
        self.question(id)?;
        self.close_preview();
        self.open_stack(Some(id.to_string()));
        self.uncover_stack();
        Ok(())
    }

    /// L’utilisateur a arrêté la réponse commencée à `since` : les questions qu’elle a posées n’ont plus d’objet.
    pub fn withdraw(&mut self, conversation: &str, since: i64) -> bool {
        let gone: Vec<String> = self
            .persisted()
            .into_iter()
            .filter(|question| question.conversation == conversation && question.asked_at >= since && !self.answering.contains(&question.id))
            .map(|question| question.id)
            .collect();
        gone.iter().fold(false, |changed, id| self.forget(id) || changed)
    }

    pub(super) fn question(&self, id: &str) -> AppResult<&Question> {
        self.queue
            .iter()
            .find(|question| question.id == id && !self.answering.contains(id))
            .ok_or_else(|| AppError::new("Cette question n’attend plus de réponse."))
    }

    /// Une question de plus. Aucun plafond (AP-101) : elles attendent leur tour.
    pub fn enqueue(&mut self, question: Question) -> AppResult<usize> {
        self.posed.retain(|id, _| self.queue.iter().any(|asked| asked.id == *id));
        let id = question.id.clone();
        self.posed.insert(id.clone(), std::time::Instant::now());
        self.exchange = exchange::Exchange::of_question(&question);
        self.queue.push(question);
        // Toute question sort tout de suite en pop-up (AP-150), sauf s’il dicte, écrit ou lit au centre.
        self.due.push(id);
        self.pop_due();
        Ok(self.waiting())
    }

    /// La pop-up d’une question attend la fin de ce que fait l’utilisateur. Une question d’Alfred sur une voix de la
    /// réunion (AP-114) parle de celle qu’il regarde en grand : elle sort par-dessus.
    fn popup_waits(&self, own: bool) -> bool {
        self.transcribing || self.is_taken() || self.preview.is_some() || (self.meeting.is_some() && !own)
    }

    /// Les questions pas encore sorties ouvrent leur pop-up. Ouverte, la pile ne change pas la question qu’il lit : le
    /// compte monte. Devant la carte d’un agent, elle attend qu’il la referme.
    pub(super) fn pop_due(&mut self) {
        let waiting: Vec<String> = self.queue.iter().filter(|question| self.calls(question) && !question.is_announced()).map(|question| question.id.clone()).collect();
        self.due.retain(|id| waiting.contains(id));
        let Some(first) = self.due.first().cloned() else { return };
        let own = self.queue.iter().any(|question| question.id == first && question.own.is_some());
        if self.popup_waits(own) || self.stack_shows_agent() {
            return;
        }
        self.due.clear();
        self.open_popup(first);
    }

    /// L’envoi de la réponse a échoué : la question attend de nouveau, sans changer ce que montre la pastille.
    pub fn release(&mut self, question: &str) {
        self.answering.remove(question);
        self.unsent(question);
        self.back_to_center(question);
    }

    /// La réponse donnée au centre n’est pas partie : la vue revient, avec la note et l’erreur (AP-156), sans prendre le
    /// clavier. Occupé ailleurs (dictée, réunion, autre contenu), sa carte seule le dit.
    fn back_to_center(&mut self, question: &str) {
        let Some(view) = self.answered_at_center.take_if(|(known, _)| known == question) else { return };
        if !self.transcribing && !self.is_taken() && self.preview.is_none() && self.meeting.is_none() && self.question(question).is_ok() {
            (self.preview, self.quiet_preview, self.pages) = (Some(view), true, None);
        }
    }

    /// La réponse n’est pas partie : la carte revient, le dit, et garde la note écrite.
    pub(super) fn unsent(&mut self, question: &str) {
        self.shelved.remove(question);
        self.due.push(question.to_string());
        if let Some(asked) = self.queue.iter_mut().find(|asked| asked.id == question) {
            asked.problem = Some(crate::kernel::i18n::tr("Votre réponse n’est pas partie. Réessayez."));
        }
    }

    /// La réponse est arrivée chez l’agent : la question part. `finished` : il a fini ; le geste d’une action irréversible,
    /// accordée et faite, se joue maintenant.
    pub fn delivered(&mut self, question: &str, finished: bool) {
        self.answered_at_center.take_if(|(known, _)| known == question);
        if self.taken_back.remove(question) {
            return;
        }
        self.unclear.retain(|known| !known.is_for(question));
        self.asks_again(question);
        self.answering.remove(question);
        if let Some(text) = self.awaited.take_if(|(id, _)| id == question).filter(|_| finished).map(|(_, text)| text) {
            self.done = Some(Done { id: question.to_string(), text });
        }
        self.queue.retain(|asked| asked.id != question);
    }

    /// La carte d’accord `approval` va-t-elle dans la pastille ? Pas quand Alfred est devant l’utilisateur (`focused`),
    /// sauf si la pastille travaille à sa demande : c’est elle qu’il regarde.
    pub(super) fn mirrors(&self, approval: &str, focused: bool) -> bool {
        (!focused || self.awaits_reply()) && !self.queue.iter().any(|asked| asked.approval.as_ref().is_some_and(|known| known.id == approval))
    }

    /// Une carte d’accord fermée ailleurs (réponse dans la conversation, délai) : son double part.
    pub fn forget_approval(&mut self, approval: &str) -> bool {
        let before = self.queue.len();
        self.queue.retain(|question| question.approval.as_ref().is_none_or(|known| known.id != approval));
        before != self.queue.len()
    }

    /// Questions à garder dans la base : celles des agents (les doubles de cartes d’accord meurent avec Alfred).
    pub(super) fn persisted(&self) -> Vec<Question> {
        // Une question d’automatisation meurt avec le passage qui l’attend, celle d’Alfred avec la réunion ; un contenu annoncé
        // ne demande rien.
        self.queue
            .iter()
            .filter(|question| question.approval.is_none() && question.automation.is_none() && question.own.is_none() && !question.is_announced())
            .cloned()
            .collect()
    }

    /// La question `id` ne doit plus attendre (délai passé) : elle quitte la file.
    pub fn forget(&mut self, id: &str) -> bool {
        let before = self.queue.len();
        self.queue.retain(|question| question.id != id);
        self.answering.remove(id);
        self.put_away.remove(id);
        self.shelved.remove(id);
        if self.preview.as_ref().is_some_and(|(question, _)| question == id) {
            self.preview = None;
        }
        before != self.queue.len()
    }

    /// Les questions gardées d’avant l’arrêt reviennent rangées : rien ne surgit, l’icône les compte (AP-150).
    pub(super) fn restore_questions(&mut self, kept: Vec<Question>) {
        self.shelved = kept.iter().map(|question| question.id.clone()).collect();
        self.queue = kept;
    }
}
