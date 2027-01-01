//! Les mots de l’utilisateur : à quoi ils répondent, ou la demande qui part.

use super::asks;
use super::question;
use super::gesture;
use super::answer;
use super::{Act, Answer, Effect, FRESH, Heard, MAX_TEXT, Phase, Pill, Question, Sent, consent, contents, gestures, pill_context, questions};

impl Pill {
    /// Des mots dits ou tapés : pour le contenu montré, la question affichée, ou la conversation « Pastille ».
    #[cfg(test)]
    pub fn route(&mut self, text: &str) -> Effect {
        self.route_heard(text, None)
    }

    /// `heard` : le geste que Laya a lu dans ces mots ([`gestures::understand`]). Les phrases exactes passent d’abord.
    pub(super) fn route_heard(&mut self, text: &str, heard: Option<&Heard>) -> Effect {
        let effect = self.route_words(text, heard);
        // Une question à un agent : la vidéo l’attend, en pause (AP-179).
        if matches!(effect, Effect::Send { .. } | Effect::Run { .. }) {
            self.media_asked();
        }
        effect
    }

    fn route_words(&mut self, text: &str, heard: Option<&Heard>) -> Effect {
        let text = text.trim();
        if text.is_empty() {
            self.phase = Phase::Reply { text: crate::kernel::i18n::tr("Je n’ai rien entendu."), reminder: None };
            return Effect::None;
        }
        let text: String = text.chars().take(MAX_TEXT).collect();
        self.plan = None;
        self.asked = None;
        self.sent = None;
        self.took = false;
        // Demandée en toutes lettres, l’application s’ouvre ; « montre » reste dans la grande vue (AP-149).
        if let Some(asked) = asks::asks_app(&text) {
            self.phase = Phase::Closed;
            return match asked {
                asks::AppAsk::Window => Effect::Reveal,
                asks::AppAsk::Conversation => Effect::Open { conversation: self.current_conversation() },
            };
        }
        if let Some(effect) = self.corrects_name(&text) {
            return effect;
        }
        self.hold_back(&text);
        if let Phase::Typing { change: Some((question, item)) } = &self.phase {
            let (question, item) = (question.clone(), item.clone());
            return self.answer(&question, Answer::Change { item, text });
        }
        // La pile d’abord : « montre mes notifications » vaut aussi pendant un récit ; le reste lui revient.
        let text = match self.said_to_stack(&text) {
            Ok(effect) => return effect,
            Err(text) => text,
        };
        // Un ordre d’affichage se fait tout de suite, sans modèle (AP-171).
        if let Some(effect) = self.ordered(&text, super::ties::speaking()) {
            return effect;
        }
        if let Some(effect) = self.heard_in_tale(&text, heard) {
            return effect;
        }
        // La vieille question que ces mots laissent en attente : l’agent qui les reçoit saura qu’ils peuvent y répondre.
        let mut behind = None;
        if let Some(screen) = self.screen() {
            let old = self.is_old(&screen);
            let heard = heard.filter(|heard| heard.holds_for(&screen));
            let ruled = match gestures::ruled(&text, &screen) {
                // « Montre », devant la carte d’un contenu.
                Act::Words if !old => contents::asked_on(&text, &screen).map_or(Act::Words, Act::Show),
                ruled => ruled,
            };
            let (act, read) = match (ruled, heard) {
                (Act::Words, Some(heard)) => (heard.act.clone(), Some(heard.gesture)),
                (ruled, _) => (ruled, None),
            };
            if old && act == Act::Words {
                // Une demande ne se perd jamais dans une vieille question (AP-117) : elle part, la question reste.
                behind = Some(screen).filter(|_| read.is_none());
            } else {
                // Devant une question d’Alfred, « non » répond à elle, pas à un geste d’avant.
                if screen.question.own.is_none() {
                    self.corrected(&text, gestures::gesture_of(&act));
                }
                // Une annonce ne demande rien : Laya n’en apprend rien.
                if let Some(gesture) = read.filter(|_| !screen.question.is_announced()) {
                    self.made(&screen, &text, gesture);
                }
                return self.act(&screen.question.id, act, text);
            }
        }
        if let Some((question, approval)) = self.in_words_reach().and_then(|question| Some((question.clone(), question.approval.clone()?))) {
            if self.is_fresh(&question.id) || consent::allows(&text) || consent::denies(&text) {
                return self.spoken_approval(&question, &approval, &text);
            }
        }
        // « Montre » : la nouvelle dite à l’instant, ou celle qui attend dans l’icône, s’ouvre en grand (AP-113).
        if let Some(question) = self.asked_content(&text) {
            self.open_content(question);
            self.phase = Phase::Closed;
            return Effect::None;
        }
        if let Some(conversation) = self.asked_meeting(&text) {
            self.open_elsewhere(&conversation);
            self.phase = Phase::Closed;
            return Effect::Open { conversation };
        }
        // « Non, pas ça », juste après un geste de Laya : l’agent qui avait demandé répare.
        if let Some(made) = self.corrected(&text, None) {
            self.phase = Phase::Thinking;
            let said = answer::Said { words: Some(text.clone()), mockup: None };
            return Effect::Send { conversation: Some(made.conversation()), text: made.complaint(&text), question: None, contexts: vec![pill_context()], said };
        }
        self.phase = Phase::Thinking;
        self.asked = Some(text.clone()).filter(|text| text.chars().count() <= questions::MAX_QUESTION && !text.contains('\n'));
        self.sent = Some(Sent { generation: self.generation, text: text.clone(), to: Vec::new(), given_back: false, told: false });
        let said = answer::Said { words: Some(text.clone()), mockup: None };
        let contexts = [pill_context()].into_iter().chain(behind.map(|screen| self.left_behind(&screen, &text))).chain(self.front_context()).collect();
        Effect::Send { conversation: None, text, question: None, contexts, said }
    }

    /// Posée il y a peu, ou en jeu dans la conversation vocale en cours : ses mots y répondent (AP-117).
    pub(super) fn is_fresh(&self, question: &str) -> bool {
        let Some(posed) = self.posed.get(question) else { return false };
        posed.elapsed() < FRESH || self.live_since.is_some_and(|since| *posed + FRESH > since)
    }

    /// Une question rangée, ou une pop-up restée là depuis longtemps : ses mots ne s’y perdent pas (AP-117). Un contenu
    /// ouvert en grand, ou une carte de la pile qu’il a ouverte, est sous ses yeux.
    pub(super) fn is_old(&self, screen: &gesture::Screen) -> bool {
        screen.front.is_none() && (!self.stack_seen() || (self.stack_popped() && !self.is_fresh(&screen.question.id)))
    }

    /// « Non », « attends », « annule… » pendant le délai d’« Annuler » : l’accord est retenu et la question revient. Les
    /// mots se lisent ensuite pour elle : un refus, une modification.
    fn hold_back(&mut self, text: &str) {
        if !consent::holds_back(text) {
            return;
        }
        if let Some((id, ..)) = self.pending_undo.take() {
            self.release(&id);
            self.phase = Phase::Closed;
        }
    }

    /// Fait ce que les mots `text` veulent pour ce qui est affiché.
    pub(super) fn act(&mut self, question: &str, act: Act, text: String) -> Effect {
        if let Some(own) = self.own(question).filter(|_| act != Act::Words) {
            return self.act_own(own, act, Some(&text));
        }
        match act {
            Act::Browse(to) => {
                let moved = self.browse(&to);
                // Au bout, Alfred le dit ; rien ne boucle.
                self.phase = match to {
                    answer::Browse::Next if !moved => Phase::Reply { text: crate::kernel::i18n::tr("C’était le dernier."), reminder: None },
                    answer::Browse::Previous if !moved => Phase::Reply { text: crate::kernel::i18n::tr("C’était le premier."), reminder: None },
                    _ => Phase::Closed,
                };
                Effect::None
            }
            Act::Close => {
                // Devant la vidéo d’un lien, c’est elle qui se ferme : la diapo revient.
                if !self.leave_clip() {
                    self.close_preview();
                }
                self.phase = Phase::Closed;
                Effect::None
            }
            Act::Show(item) => self.show(question, &item).unwrap_or(Effect::None),
            Act::Approve(item) => self.approve(question, &item),
            Act::AskChange(item) => {
                self.preview = None;
                self.phase = Phase::Typing { change: Some((question.to_string(), item)) };
                Effect::None
            }
            Act::Decline(item) => self.answer_shown(question, Answer::Decline(item)),
            Act::Change { item, text } => self.answer_shown(question, Answer::Change { item, text }),
            Act::Answer(answer) => self.answer_shown(question, answer),
            // Les mots portent un nom que la question attendait : elle n’est plus là, l’agent lit.
            Act::Named { .. } | Act::Words => {
                // Devant un contenu qui n’attend rien, la vue reste et les mots partent à l’agent (AP-171).
                // Des mots qui demandent à voir autre chose libèrent l’écran, comme avant.
                let stays = !asks::asks_to_see(&text);
                if let Some(screen) = self.screen().filter(|screen| stays && screen.question.id == question && screen.front.is_some() && !screen.question.awaits()) {
                    return self.asked_in_tale(&screen, &text);
                }
                let screen = self.screen().filter(|screen| screen.question.automation.is_none() && !screen.question.is_announced() && gestures::is_short(&text));
                let asks = screen.map(|screen| self.unclear(&screen, &text));
                let mut effect = self.answer_shown(question, Answer::Words(text));
                if let Effect::Send { contexts, .. } = &mut effect {
                    contexts.extend(asks);
                }
                effect
            }
        }
    }

    /// Les mots d’une dictée finie. Une autre dictée ou une saisie a pu commencer pendant leur transcription (`true`) :
    /// ils partent quand même, et la pastille garde ce que l’utilisateur fait maintenant.
    pub(super) fn route_said(&mut self, text: &str, heard: Option<&Heard>, generation: u64) -> (Effect, bool) {
        self.transcribing = false;
        if self.generation == generation {
            return (self.route_aloud(text, heard), false);
        }
        let (phase, current) = (self.phase.clone(), self.generation);
        if text.trim().is_empty() {
            return (Effect::None, true);
        }
        let effect = self.route_aloud(text, heard);
        self.phase = phase;
        self.generation = current;
        self.sent = None;
        (effect, true)
    }

    /// « Autorise » ou « refuse », dit à la voix, pour une carte d’accord doublée. La phrase entière (`consent.rs`) : sur
    /// « oui mais attends », la carte reste et Alfred demande lequel des deux.
    fn spoken_approval(&mut self, question: &Question, approval: &question::Approval, text: &str) -> Effect {
        let kind = if consent::allows(text) {
            "allow"
        } else if consent::denies(text) {
            "deny"
        } else {
            self.phase = Phase::Reply { text: crate::kernel::i18n::tr("Dites « Autoriser » ou « Refuser »."), reminder: None };
            return Effect::None;
        };
        match approval.options.iter().find(|option| option.kind == kind) {
            Some(option) => self.answer(&question.id, Answer::Action { id: option.id.clone(), item: None }),
            None => Effect::None,
        }
    }
}
