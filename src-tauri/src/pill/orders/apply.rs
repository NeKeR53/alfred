//! Ce qu’un ordre fait à la pastille.

use serde_json::Value;
use serde_json::json;
#[cfg(test)]
use super::OFF;
use super::{Browse, Effect, Front, Kind, Order, Phase, Pill, Question, SpokenPreview, Surface, bare, consent, contents, gestures, library, media_words, questions, read};

/// Ce qui vient d’être fermé.
#[derive(Debug, Clone, PartialEq)]
pub(in crate::pill) enum Closed {
    Content(String),
    Meeting(String),
}

impl Pill {
    /// Les règles existantes lisent déjà ces mots : accord, choix, bouton, « suivant », nom d’une voix.
    pub(in crate::pill) fn read_by_rules(&self, text: &str) -> bool {
        let approving = self.in_words_reach().is_some_and(|question| question.approval.is_some()) && (consent::allows(text) || consent::denies(text));
        approving
            || self.screen().is_some_and(|screen| gestures::ruled(text, &screen) != gestures::Act::Words || contents::asked_on(text, &screen).is_some())
    }

    /// L’ordre de vidéo que disent ces mots devant une vidéo, un son, ou une page qui en lie une (AP-179).
    pub(super) fn media_read(&self, text: &str) -> Option<Order> {
        let order = media_words::read(text)?;
        match order {
            _ if self.media_front().is_some() => Some(order),
            // « Lance la vidéo » sur une page : les mots la nomment.
            Order::Play if media_words::names_video(text) && self.page_front() => Some(Order::LinkedVideo),
            _ => None,
        }
    }

    /// Une page web ou un texte mis en forme devant : il peut lier une vidéo.
    pub(super) fn page_front(&self) -> bool {
        let show = self.preview.as_ref().and_then(|(question, item)| self.question(question).ok()?.item(item)?.1.show.as_ref());
        show.is_some_and(|show| match &show.file {
            Some(file) => matches!(file.kind, Some(Kind::Html | Kind::Markdown)),
            None => show.image.is_none() && show.body.contains("]("),
        })
    }

    /// Cet ordre fait-il quelque chose maintenant ? `speaking` : Alfred parle.
    pub(in crate::pill) fn applies(&self, order: &Order, speaking: bool) -> bool {
        let preview = self.preview.is_some();
        let several = self.screen().is_some_and(|screen| screen.front.is_some() && (screen.pages > 1 || screen.question.contents().count() > 1))
            || self.tale_steps() > 1;
        let stack = self.stack_seen();
        let meeting = self.meeting.is_some();
        let message = matches!(self.phase, Phase::Reply { .. } | Phase::Report { .. } | Phase::Failed { .. });
        let tale = self.tale_done();
        let recording = self.recording_meeting().is_some();
        let waiting = !preview && self.latest_content().is_some();
        let media = self.media_front().is_some();
        match order {
            Order::Play | Order::Rewatch | Order::SeekTo(_) | Order::Skip(_) | Order::SeekEnd => media && !self.media_failed(),
            Order::BackToShow => self.detour.is_some() || self.tale_film(),
            Order::LinkedVideo => self.page_front(),
            Order::Notice(_) => true,
            Order::Pause | Order::Resume if media => !self.media_failed(),
            Order::Next | Order::Previous => several || !preview && stack && self.cards().len() > 1,
            Order::First | Order::Last | Order::Page(_) => several,
            Order::Show(name) => self.named_item(name).is_some() || self.named_content(name).is_some(),
            Order::Pause => tale == Some(false),
            Order::Resume => tale.is_some(),
            Order::Restart => tale.is_some() || several || !preview && self.told_content().is_some(),
            Order::Replay => tale.is_some() || self.last_said.is_some(),
            Order::Start => tale.is_some() || waiting || media,
            // Pendant un récit, « stop » le met en pause ; hors récit, il coupe la voix.
            Order::Stop => tale == Some(false) || speaking || self.media_playing(),
            Order::StopTale => preview,
            Order::Open => waiting,
            Order::Reopen => match &self.closed {
                Some(Closed::Content(id)) => self.preview.as_ref().is_none_or(|(shown, _)| shown != id) && self.kept_content(id).is_some(),
                Some(Closed::Meeting(_)) => !meeting,
                None => false,
            },
            Order::Close(front) => match front {
                Front::Any => preview || meeting || stack || message,
                Front::View => preview || meeting || stack,
                Front::Card => stack,
                Front::Message => message,
                Front::Meeting => meeting,
            },
            Order::CloseAll => preview || meeting || stack || message || !self.holds_nothing(),
            Order::ListenStop => recording || self.live_since.is_some(),
            Order::ShowMeeting => recording,
            Order::StopConversation => self.live_since.is_some(),
            Order::StartConversation => self.live_since.is_none(),
            Order::Retell(voice) => {
                let known = if voice.is_empty() { !self.voices.is_empty() } else { voice == library::USUAL || library::named(&self.voices, voice).is_some() };
                known && self.told_content().is_some()
            }
            Order::Undo => self.undo.is_some(),
            Order::ShowStack | Order::Hush | Order::ListenStart | Order::OpenApp { .. } => true,
            Order::Desk(_) | Order::Running | Order::StopWork | Order::Settings => true,
        }
    }

    /// Fait cet ordre. La seule exécution : ce qui touche autre chose que la pastille repart en [`Effect::Order`].
    pub(in crate::pill) fn apply(&mut self, order: &Order) -> Effect {
        match order {
            Order::Next => self.step_to(Browse::Next),
            Order::Previous => self.step_to(Browse::Previous),
            Order::First => self.step_to(Browse::First),
            Order::Last => self.step_to(Browse::Last),
            Order::Page(page) => self.step_to(Browse::Page(*page)),
            Order::Replay => {
                // Hors récit, « répète » redit la dernière phrase dite.
                let told = self.tale_done().is_some();
                self.tale_replay();
                self.done_order();
                if told { Effect::None } else { Effect::Order(Order::Replay) }
            }
            Order::Show(name) => {
                if let Some(item) = self.named_item(name) {
                    self.browse(&Browse::Item(item));
                } else if let Some(question) = self.named_content(name) {
                    self.open_content(question);
                }
                self.done_order()
            }
            // Devant une vidéo, la pause est la sienne : le récit attend sa fin.
            Order::Pause if self.media_front().is_some() => {
                self.media_pause();
                self.done_order()
            }
            Order::Pause => {
                self.tale_pause();
                self.done_order()
            }
            Order::Resume => {
                if self.media_front().is_some() {
                    self.media_play();
                }
                self.tale_resume();
                self.done_order()
            }
            Order::Play => {
                self.media_play();
                self.done_order()
            }
            Order::Rewatch => {
                self.media_skip(-media_words::STEP);
                self.media_play();
                self.done_order()
            }
            Order::SeekTo(at) => {
                let note = self.media_seek(f64::from(*at));
                self.done_order();
                note.map_or(Effect::None, |note| Effect::Order(Order::Notice(note)))
            }
            Order::Skip(seconds) => {
                let note = self.media_skip(*seconds);
                self.done_order();
                note.map_or(Effect::None, |note| Effect::Order(Order::Notice(note)))
            }
            Order::SeekEnd => {
                self.media_seek_end();
                self.done_order()
            }
            Order::BackToShow => {
                if !self.leave_clip() {
                    self.media_pause();
                    self.tale_leave_film();
                }
                self.done_order()
            }
            Order::LinkedVideo => {
                self.done_order();
                Effect::Order(Order::LinkedVideo)
            }
            Order::Notice(said) => Effect::Order(Order::Notice(said.clone())),
            Order::Restart => {
                if !self.tale_restart() {
                    match self.told_content().filter(|_| self.preview.is_none()) {
                        Some(question) => self.open_content(question),
                        None => {
                            self.browse(&Browse::First);
                        }
                    }
                }
                self.done_order()
            }
            Order::Start => {
                if self.media_front().is_some() {
                    self.media_play();
                } else if self.tale_done().is_some() {
                    self.tale_resume();
                } else if let Some(question) = self.latest_content() {
                    self.open_content(question);
                }
                self.done_order()
            }
            Order::Stop if self.media_playing() => {
                self.media_pause();
                self.done_order()
            }
            Order::Stop => {
                // La voix d’un récit suit sa pause ; toute autre se coupe.
                let told = self.tale_done() == Some(false);
                self.tale_pause();
                self.done_order();
                if told { Effect::None } else { Effect::Order(Order::Hush) }
            }
            Order::StopTale => {
                self.close_preview();
                self.done_order();
                Effect::Order(Order::Hush)
            }
            Order::Open => {
                if let Some(question) = self.latest_content() {
                    self.open_content(question);
                }
                self.done_order()
            }
            Order::Reopen => {
                match self.closed.clone() {
                    Some(Closed::Content(id)) => {
                        if let Some(question) = self.kept_content(&id) {
                            self.open_content(question);
                        }
                    }
                    Some(Closed::Meeting(id)) => {
                        self.enlarge(&id, None);
                        self.done_order();
                        return Effect::Order(Order::ShowMeeting);
                    }
                    None => {}
                }
                self.done_order()
            }
            Order::Close(front) => {
                let front = *front;
                // Fermer la vidéo d’un lien rend sa diapo.
                if matches!(front, Front::Any | Front::View) && self.leave_clip() {
                    return self.done_order();
                }
                if front != Front::Meeting && front != Front::Card && front != Front::Message && self.preview.is_some() {
                    self.close_preview();
                } else if matches!(front, Front::Any | Front::View | Front::Meeting) && self.meeting.is_some() {
                    self.reduce(None);
                } else if front != Front::Message && self.stack_seen() {
                    let effect = self.close_front_card();
                    self.done_order();
                    return effect;
                } else {
                    self.close(Surface::Message);
                    return Effect::None;
                }
                self.done_order()
            }
            Order::CloseAll => {
                if self.preview.is_some() || self.meeting.is_some() {
                    self.close_preview();
                    self.reduce(None);
                    self.fold_stack();
                } else if !self.holds_nothing() {
                    self.done_order();
                    return self.close_all();
                }
                self.close(Surface::Message);
                self.done_order()
            }
            Order::ShowStack => {
                self.done_order();
                self.show_all();
                Effect::None
            }
            Order::Hush => {
                self.tale_pause();
                self.done_order();
                Effect::Order(Order::Hush)
            }
            Order::ShowMeeting => {
                if let Some(meeting) = self.recording_meeting() {
                    self.enlarge(&meeting, None);
                }
                self.done_order();
                Effect::Order(Order::ShowMeeting)
            }
            Order::ListenStart
            | Order::ListenStop
            | Order::StartConversation
            | Order::StopConversation
            | Order::Retell(_)
            | Order::Desk(_)
            | Order::Undo
            | Order::Running
            | Order::StopWork
            | Order::Settings => {
                self.done_order();
                Effect::Order(order.clone())
            }
            Order::OpenApp { conversation } => {
                self.done_order();
                if *conversation { Effect::Open { conversation: self.current_conversation() } } else { Effect::Reveal }
            }
        }
    }

    /// Le contenu raconté dont « relance » parle : celui qui est montré, sinon l’annonce qui attend, sinon le dernier
    /// fermé.
    pub(super) fn told_content(&self) -> Option<Question> {
        if let Some((shown, _)) = &self.preview {
            return self.question(shown).ok().filter(|question| question.is_told()).cloned();
        }
        let closed = match &self.closed {
            Some(Closed::Content(id)) => self.kept_content(id),
            _ => None,
        };
        self.waiting_contents().into_iter().find(|question| question.is_told()).cloned().or_else(|| closed.filter(Question::is_told))
    }

    pub(super) fn next_voice(&self) -> String {
        let current = self.telling().and_then(|telling| telling.voice);
        let at = current.and_then(|name| self.voices.iter().position(|voice| voice.name == name)).map_or(0, |at| at + 1);
        self.voices.get(at).map_or_else(|| library::USUAL.to_string(), |voice| voice.name.clone())
    }

    /// Redit le récit avec cette voix, sur place.
    pub(super) fn retell(&mut self, wanted: &library::Wanted) {
        let Some(mut question) = self.told_content() else { return };
        question.told_by(wanted);
        for known in self.queue.iter_mut().filter(|known| known.id == question.id) {
            known.clone_from(&question);
        }
        for known in self.contents.iter_mut().filter(|known| known.question.id == question.id) {
            known.question.clone_from(&question);
        }
        if self.preview.as_ref().is_none_or(|(shown, _)| *shown != question.id) {
            self.open_content(question);
        }
        self.forget_tale();
        self.follow_tale();
        self.tale_restart();
    }

    /// Le geste est fait : la barre se repose. Une dictée, une saisie ou un accord en délai restent.
    pub(super) fn done_order(&mut self) -> Effect {
        if !self.is_taken() && !matches!(self.phase, Phase::Confirmed { undo: Some(_), .. }) {
            self.phase = Phase::Closed;
        }
        Effect::None
    }

    /// Une autre diapo, une autre page, un autre contenu, ou la carte suivante de la pile.
    pub(super) fn step_to(&mut self, to: Browse) -> Effect {
        // Devant un récit, aller à une diapo la redit depuis son premier mot, même déjà devant, en pause ou finie.
        match to {
            Browse::First if self.tale_jump(0) => return self.done_order(),
            Browse::Page(page) if self.tale_jump(page.saturating_sub(1)) => return self.done_order(),
            _ => {}
        }
        if self.tale_turn(&to) {
            return self.done_order();
        }
        match self.screen().filter(|screen| screen.front.is_some()) {
            Some(screen) => {
                // Sans pages à tourner, « la 4 » est le quatrième contenu.
                let to = match to {
                    Browse::Page(page) if self.pages().is_none() => {
                        let nth = screen.question.contents().nth(page.saturating_sub(1));
                        nth.map_or(to.clone(), |item| Browse::Item(item.id.clone()))
                    }
                    other => other,
                };
                self.act(&screen.question.id, gestures::Act::Browse(to), String::new())
            }
            None => {
                self.done_order();
                self.step_stack(to != Browse::Previous)
            }
        }
    }

    /// Les mots `text` sont-ils un ordre à faire maintenant ?
    pub(in crate::pill) fn takes_order(&self, text: &str, speaking: bool) -> bool {
        if self.media_read(text).is_some_and(|order| self.applies(&order, speaking)) {
            return true;
        }
        let redits = |order: &Order| self.tale_done().is_some() && matches!(order, Order::First | Order::Page(_) | Order::Replay | Order::Restart);
        read(text, &self.voices).is_some_and(|read| (redits(&read.order) || !self.read_by_rules(text)) && self.applies(&read.order, speaking))
    }

    /// Fait l’ordre que disent ces mots. `None` : ils se lisent comme avant.
    pub(in crate::pill) fn ordered(&mut self, text: &str, speaking: bool) -> Option<Effect> {
        #[cfg(test)]
        if OFF.with(std::cell::Cell::get) {
            return None;
        }
        // Devant une vidéo, ses ordres passent devant : « avance » et « recule » s’y comptent en secondes.
        if let Some(order) = self.media_read(text).filter(|order| self.applies(order, speaking)) {
            if matches!(self.phase, Phase::Listening | Phase::Typing { .. }) {
                self.phase = Phase::Closed;
            }
            self.decided = None;
            self.acted = true;
            return Some(self.apply(&order));
        }
        // Devant un récit, « reviens au début » et « la 1 » le redisent : avant les règles, qui ne tournent que la vue.
        let redits = self.tale_done().is_some()
            && read(text, &self.voices).is_some_and(|read| matches!(read.order, Order::First | Order::Page(_) | Order::Replay | Order::Restart));
        if self.read_by_rules(text) && !redits {
            return None;
        }
        // Ce que Laya a lu dans ces mêmes mots ([`decide`]).
        if let Some((_, order)) = self.decided.take().filter(|(said, order)| said == text && self.applies(order, speaking)) {
            if matches!(self.phase, Phase::Listening | Phase::Typing { .. }) {
                self.phase = Phase::Closed;
            }
            self.acted = true;
            return Some(self.apply(&order));
        }
        if let Some(read) = read(text, &self.voices) {
            return self.applies(&read.order, speaking).then(|| {
                // Ces mots sont la dictée ou la saisie en cours : elle est finie.
                if matches!(self.phase, Phase::Listening | Phase::Typing { .. }) {
                    self.phase = Phase::Closed;
                }
                self.acted = true;
                self.apply(&read.order)
            });
        }
        // « Tu peux me montrer celui de Claire » : le nom se relit sans les politesses.
        let screen = self.screen().filter(|screen| screen.front.is_some())?;
        match questions::interpret_browse(&bare(text), &screen.question, screen.pages) {
            Some(SpokenPreview::Browse(to @ Browse::Item(_))) => Some(self.act(&screen.question.id, gestures::Act::Browse(to), String::new())),
            _ => None,
        }
    }

    /// Ce qui est à l’écran, pour l’agent.
    pub(in crate::pill) fn screen_state(&self, speaking: bool) -> Value {
        let preview = self.preview.as_ref().and_then(|(id, item)| {
            let question = self.question(id).ok()?;
            let front = question.item(item).map(|(_, item)| gestures::described(item).trim().to_string());
            let pages = self.pages().map(|pages| json!({ "at": pages.at, "count": pages.count }));
            Some(json!({ "content": id, "title": question.question, "item": front, "items": question.contents().count(), "page": pages }))
        });
        let waiting: Vec<Value> = self.waiting_contents().into_iter().map(|question| json!({ "content": question.id, "title": question.question, "from": question.agent })).collect();
        json!({
            "shown": preview,
            "meeting": self.meeting.as_ref().map(|big| big.id.clone()),
            "stack": self.stack_seen(),
            "tale": self.telling().map(|telling| telling.state),
            "speaking": speaking,
            "waiting": waiting,
            "listening": self.recording_meeting(),
            "conversation": self.live_since.is_some(),
            "video": self.media_state(),
        })
    }
}
