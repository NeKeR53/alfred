//! Les réponses et les comptes rendus des agents : ce que la pastille en montre et en garde.

use super::announcing;
use super::{Phase, Pill, Report, about, activities, shown_text, subject, written};

impl Pill {
    /// La réponse de l’agent est arrivée. `started` : quand la demande est partie ; une question posée depuis par la
    /// même conversation parle pour elle.
    /// `reminder` : ce qui la relie à sa demande (AP-143). Elle se dit ou se montre une fois dans la barre (AP-145).
    /// `false` : rien n’a été annoncé.
    pub fn replied(&mut self, generation: u64, conversation: &str, text: &str, started: i64, reminder: Option<subject::Reminder>) -> bool {
        let say = subject::said(text);
        let (text, found) = subject::strip(text);
        let (text, reminder) = (text.as_str(), about(reminder, found));
        if !self.waits_for(generation) {
            // Fermée ou occupée depuis : la réponse n’est pas perdue, elle paraît dès que la pastille est libre. Le contenu
            // que ce travail a montré, s’il attend encore, parle déjà pour elle.
            return (written::asks(text) || !self.already_told(conversation, started, text)) && self.report_by(conversation, text, false, false, None, reminder);
        }
        let asked = self.queue.iter().any(|question| question.is_from(conversation) && question.asked_at >= started);
        self.recall(conversation, reminder.as_ref());
        let text = text.trim();
        if !asked && !text.is_empty() {
            // Alfred vient de parler : la suite est pour lui.
            self.exchange = None;
        }
        // Finie par une question, sa carte la pose : la barre ne la répète pas (AP-150).
        if asked || text.is_empty() || self.ask_written(conversation, text, false, None, reminder.as_ref()) {
            if self.phase == Phase::Thinking {
                self.phase = Phase::Closed;
            }
            return asked || !text.is_empty();
        }
        let text = written::readable(text);
        let text = text.as_str();
        if !announcing::is_long(text) && say.as_deref().is_none_or(|say| say == text) {
            self.opened = false;
            self.phase = Phase::Reply { text: text.to_string(), reminder };
        } else {
            // Trop longue pour la barre : sa phrase, et un clic ouvre le texte.
            let title = self.asked.clone().unwrap_or_else(|| crate::kernel::i18n::tr("Réponse"));
            let content = self.announce_text(conversation, None, reminder.as_ref().map_or(&title, |reminder| &reminder.subject), text);
            let say = say.or_else(|| crate::voice::api::spoken::fallback(text));
            let title = Some(title).filter(|_| reminder.is_none() && say.is_none());
            self.opened = false;
            let turn = self.turns.announcing.clone();
            self.phase = Phase::Report { report: Report { title, reminder, content, say, turn, wanted: true, said: true, settled: self.closing_loop, ..Report::of(conversation, &shown_text(text)) } };
            self.remember_content();
        }
        true
    }

    /// Un autre agent a répondu à ce que l’utilisateur lui a dit : sa réponse paraît à son nom (AP-64). Une question posée
    /// depuis parle pour elle.
    pub(super) fn reported(&mut self, conversation: &str, agent: &str, name: &str, text: &str, started: i64, reminder: Option<subject::Reminder>) -> bool {
        let say = subject::said(text);
        let (text, found) = subject::strip(text);
        let (text, reminder) = (text.as_str(), about(reminder, found));
        self.recall(conversation, reminder.as_ref());
        // Le nouvel état de la pastille n’a plus à attendre : la barre peut encore dire « réfléchit ».
        self.hand_over();
        let (whole, text) = (text, shown_text(text));
        if text.is_empty() || self.queue.iter().any(|question| question.is_from(conversation) && question.asked_at >= started) {
            return !text.is_empty();
        }
        let agent = activities::Worker { id: agent.to_string(), name: name.to_string(), icon: None };
        if self.ask_written(conversation, whole, false, Some(&agent), reminder.as_ref()) {
            return true;
        }
        let (whole, text) = (&written::readable(whole), shown_text(&written::readable(whole)));
        let title = reminder.as_ref().map_or_else(|| crate::kernel::i18n::tr("Compte rendu"), |reminder| reminder.subject.clone());
        let content = self.announce_text(conversation, Some(name), &title, whole);
        let say = say.or_else(|| content.as_ref().and_then(|_| crate::voice::api::spoken::fallback(whole)));
        self.told(Report { agent: Some(agent), reminder, content, say, wanted: true, ..Report::of(conversation, &text) });
        true
    }

    /// Une réponse qui finit après la question qu’elle pose dit de quoi elle parle : la carte le reprend (AP-145).
    pub(super) fn recall(&mut self, conversation: &str, reminder: Option<&subject::Reminder>) {
        let Some(reminder) = reminder else { return };
        for question in self.queue.iter_mut().filter(|question| question.is_from(conversation)) {
            question.subject.get_or_insert_with(|| reminder.subject.clone());
            if question.request.is_none() {
                question.request = reminder.request.clone();
            }
        }
    }

    /// Garde un compte rendu à montrer. Une question en attente de la même conversation parle déjà pour elle.
    /// `asks` : il finit par une question. Rend `false` si la pastille n’a rien à montrer : l’app prévient autrement.
    #[cfg(test)]
    pub fn report(&mut self, conversation: &str, text: &str, asks: bool) -> bool {
        self.report_by(conversation, text, asks, false, None, None)
    }

    /// Comme [`Pill::report`], au nom de l’agent qui a travaillé (AP-121) ; `None` : Alfred.
    /// `failed` : `text` est une panne, jamais une question.
    pub fn report_by(&mut self, conversation: &str, text: &str, asks: bool, failed: bool, agent: Option<activities::Worker>, reminder: Option<subject::Reminder>) -> bool {
        let say = subject::said(text);
        let (text, found) = subject::strip(text);
        let (text, reminder) = (text.as_str(), about(reminder, found));
        // Rangée, une question n’est plus sous ses yeux : elle ne fait pas taire son fil (AP-150).
        if self.queue.iter().any(|question| question.is_from(conversation) && !question.from_reply && !self.shelved.contains(&question.id)) {
            self.recall(conversation, reminder.as_ref());
            return true;
        }
        let shown = shown_text(text);
        if shown.is_empty() {
            return false;
        }
        if !failed && self.ask_written(conversation, text, asks, agent.as_ref(), reminder.as_ref()) {
            return true;
        }
        let (text, shown) = (&written::readable(text), shown_text(&written::readable(text)));
        // Le dernier compte rendu d’un sujet remplace celui qui n’a pas encore été montré : le fil d’Alfred est unique, la
        // réponse à une autre demande reste (AP-143).
        self.reports.retain(|known| known.conversation != conversation || known.title.is_some() || known.reminder != reminder);
        let title = reminder.as_ref().map_or_else(|| crate::kernel::i18n::tr("Compte rendu"), |reminder| reminder.subject.clone());
        let content = self.announce_text(conversation, agent.as_ref().map(|agent| agent.name.as_str()), &title, text);
        let say = say.or_else(|| content.as_ref().and_then(|_| crate::voice::api::spoken::fallback(text)));
        self.told(Report { asks, failed, content, agent, reminder, say, ..Report::of(conversation, &shown) });
        true
    }

    /// Ce que le travail commencé à `since` a montré attend encore l’utilisateur : sa phrase de fin (« Voilà le mail »)
    /// ne ferait que le redire. Un long compte rendu se dit toujours.
    pub(super) fn already_told(&self, conversation: &str, since: i64, text: &str) -> bool {
        let since_then = |id: &String| self.contents.iter().any(|known| known.question.id == *id && known.question.asked_at >= since);
        !announcing::is_long(text) && self.news().into_iter().any(|report| report.conversation == conversation && report.content.as_ref().is_some_and(since_then))
    }

    /// Cette conversation, ou cette réunion, est effacée : ce qu’elle demandait et ses nouvelles simples ne mènent plus à
    /// rien. Un contenu annoncé se lit encore.
    pub(super) fn forget_source(&mut self, target: &str) -> bool {
        let gone = |report: &Report| report.conversation == target && report.content.is_none() && report.members.is_empty();
        let said = match &self.phase {
            Phase::Report { report } => gone(report),
            Phase::Failed { conversation, .. } => conversation.as_deref() == Some(target),
            _ => false,
        };
        let asked: Vec<String> = self.queue.iter().filter(|question| question.is_from(target)).map(|question| question.id.clone()).collect();
        let before = self.unread.len() + self.reports.len();
        self.unread.retain(|report| !gone(report));
        self.reports.retain(|report| !gone(report));
        let kept = self.later.len();
        self.later.retain(|seen| !gone(&seen.report));
        let mut changed = before != self.unread.len() + self.reports.len() || kept != self.later.len();
        if said {
            (self.phase, self.opened) = (Phase::Closed, false);
            changed = true;
        }
        for id in asked {
            changed |= self.forget(&id);
        }
        changed
    }

    /// « Montre », dit bientôt, parlera de ce contenu.
    pub(super) fn remember_content(&mut self) {
        if let Some(id) = self.phase.content() {
            self.last_content = Some((id.to_string(), std::time::Instant::now()));
        }
    }

    /// L’envoi a échoué : la question revient, la panne est dite.
    pub fn failed(&mut self, generation: u64, question: Option<&str>, message: &str, conversation: Option<String>) {
        if let Some(question) = question.filter(|question| !self.taken_back.remove(*question)) {
            self.answering.remove(question);
            self.unsent(question);
            // La feuille revient, et Alfred dit pourquoi.
            (self.done, self.awaited) = (None, None);
        }
        self.opened = false;
        if generation == self.generation {
            self.phase = Phase::Failed { message: message.to_string(), conversation };
        }
    }
}
