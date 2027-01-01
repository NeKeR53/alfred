//! Ce que la pastille montre : la question de devant, la vue envoyée aux fenêtres et l’anneau de l’icône.

use super::story;
use super::playing;
use super::listening;
use super::cards;
use serde::Serialize;
use super::{Agents, Done, Phase, Pill, Question, SentView, icon, shortcut};

/// Ce que les fenêtres reçoivent.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    pub phase: Phase,
    pub question: Option<Question>,
    /// Questions qui attendent derrière celle affichée.
    pub pending: usize,
    pub preview: Option<Preview>,
    /// La demande à laquelle Alfred répond, si elle tient dans une carte.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub asked: Option<String>,
    /// Les mots de la demande en cours et l’agent qui l’a reçue, tant qu’elle attend sa réponse (AP-91).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sent: Option<SentView>,
    /// Alfred a pris la demande et y réfléchit (AP-120).
    pub thinks: bool,
    /// Étape en cours du plan de l’agent, pendant qu’il réfléchit.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plan: Option<String>,
    /// « J’ouvre le micro », « J’écoute la réunion » ou « L’écoute n’a pas démarré », à dire maintenant.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hearing: Option<String>,
    /// La réunion qui s’enregistre. Son signe est toujours à l’écran, avec « Arrêter ».
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recording: Option<listening::Recording>,
    /// La réunion montrée en grand, au centre de l’écran.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meeting: Option<listening::Big>,
    pub shortcut: String,
    /// Dictée mains libres (AP-34) : le micro reste ouvert sans tenir la touche.
    pub hands_free: bool,
    /// La ligne des agents est ouverte.
    pub agents: bool,
    /// Le pointeur attend sur l’icône : la pastille dit ce que fait Alfred.
    pub hover: bool,
    /// Le message se lit en entier, dans une bulle.
    pub opened: bool,
    /// Le geste à jouer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub done: Option<Done>,
    /// Les cartes de la pile (AP-130) : ce qui attend, puis ce qui se retrouve (AP-167).
    pub cards: Vec<cards::Card>,
    /// Combien attendent : le nombre sur l’icône.
    pub awaiting: usize,
    /// La pile est ouverte.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stack: Option<cards::StackView>,
    /// Les accords fermés d’une croix, que la carte de leur agent montre encore (AP-145).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub put_away: Vec<Question>,
    /// Chaque question `ask_user` qui attend une réponse (pas les doubles des cartes d’accord, qui dépendent du
    /// focus) : le menu de gauche en tire le nombre de questions de chaque agent (AP-6), le panneau de l’agent son texte.
    pub waiting: Vec<Waiting>,
    /// Toutes les questions qui attendent encore, même celles qu’aucune carte ne montre à cet instant (réponse en route,
    /// accord rangé) : la cloche garde leur ligne (AP-182).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub asking: Vec<String>,
}

/// Question en attente, telle que le menu et le panneau de l’agent la nomment.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Waiting {
    pub id: String,
    pub conversation: String,
    pub question: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    pub question: String,
    pub item: String,
    /// La page de devant d’un document seul, à partir de 1.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page: Option<usize>,
    /// Ce qu’Alfred en raconte (AP-129).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tale: Option<story::Telling>,
    /// Un son ou une vidéo devant : ce que la vue doit en faire (AP-179).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub media: Option<playing::MediaView>,
}

impl Pill {
    /// La question affichée : la première qui n’est pas en train de partir.
    pub fn shown(&self) -> Option<&Question> {
        // Un contenu ouvert en grand passe devant tout, même ouvert depuis la pile : la page le dessine avec cette question.
        if let Some(question) = self.preview.as_ref().and_then(|(id, _)| self.question(id).ok()) {
            return Some(question);
        }
        // Fermée, la pile ne montre aucune question : une question ne se dit jamais en phrase à côté de l’icône (AP-150).
        self.stack_seen().then(|| self.stacked_question()).flatten()
    }

    /// La question à laquelle des mots peuvent répondre : celle affichée, sinon, la pile fermée, la première rangée. Celle-ci
    /// ne retient jamais une demande : elle n’est pas sous ses yeux (`is_old`).
    pub(super) fn in_words_reach(&self) -> Option<&Question> {
        match self.shown() {
            Some(question) => Some(question),
            None if !self.stack.open && self.preview.is_none() => {
                // Fraîche et rangée, il vient de la fermer : un « oui » dit après n’est pas pour elle.
                self.queue.iter().find(|question| self.calls(question) && !self.due.contains(&question.id) && !self.is_fresh(&question.id))
            }
            None => None,
        }
    }

    /// Cette question se montre-t-elle encore d’elle-même ?
    pub(super) fn calls(&self, question: &Question) -> bool {
        !self.answering.contains(&question.id) && !self.put_away.contains(&question.id)
    }

    pub(super) fn waiting(&self) -> usize {
        self.queue.iter().filter(|question| self.calls(question)).count()
    }

    pub fn view(&self, shortcut: &str) -> View {
        let mut shown = self.shown().cloned();
        if let Some(shown) = &mut shown {
            shown.plan = None;
        }
        let pending = self.waiting().saturating_sub(usize::from(shown.is_some()));
        View {
            phase: self.phase.clone(),
            question: shown,
            pending,
            preview: self.preview.as_ref().map(|(question, item)| Preview {
                question: question.clone(),
                item: item.clone(),
                page: self.pages().map(|pages| pages.at),
                // Pendant la vidéo d’une étape, ses mots sont dits : rien ne la couvre.
                tale: self.telling().filter(|_| !self.tale_watching()),
                media: self.media_view(),
            }),
            asked: self.asked.clone(),
            sent: self.sent().map(|sent| SentView {
                told: sent.told || sent.to.is_empty(),
                text: sent.text.clone(),
                agent: match sent.to.as_slice() {
                    [only] => Some(only.name.clone()),
                    _ => None,
                },
            }),
            thinks: self.reflects(),
            plan: self.plan.clone().filter(|_| self.reflects()),
            hearing: self.hearing_text(),
            recording: self.recording.clone(),
            // Le contenu préparé par un agent passe devant ; la réunion revient quand il se ferme.
            meeting: self.meeting.clone().filter(|_| self.preview.is_none()),
            shortcut: shortcut.to_string(),
            hands_free: self.is_hands_free(),
            // Sous la pile, la ligne des agents ; une phrase prend sa place.
            agents: self.shows_agents() || (self.stack_seen() && !self.speaks()),
            hover: self.hover,
            opened: self.opened,
            done: self.done.clone(),
            cards: self.cards(),
            awaiting: self.count(),
            stack: self.stack_view(),
            asking: self.queue.iter().filter(|question| !question.is_announced()).map(|question| question.id.clone()).collect(),
            put_away: self.queue.iter().filter(|question| self.put_away.contains(&question.id)).map(|question| Question { plan: None, ..question.clone() }).collect(),
            waiting: self
                .queue
                .iter()
                .filter(|question| !self.answering.contains(&question.id) && question.approval.is_none() && question.automation.is_none() && question.own.is_none() && !question.is_announced())
                .map(|question| Waiting { id: question.id.clone(), conversation: question.conversation.clone(), question: question.question.clone() })
                .collect(),
        }
    }

    /// Une demande est en cours : Laya la lit, ou un agent y travaille.
    pub(super) fn thinks(&self) -> bool {
        self.phase == Phase::Thinking
    }

    /// Alfred y réfléchit lui-même : son anneau tourne.
    pub(super) fn reflects(&self) -> bool {
        self.took && self.thinks()
    }

    /// La ligne des agents se montre quand rien d’autre ne parle.
    pub(super) fn shows_agents(&self) -> bool {
        self.agents != Agents::Closed && !self.speaks()
    }

    /// Alfred montre un message, une question, une écoute ou une saisie. Quand il réfléchit, seule l’icône tourne.
    pub(super) fn speaks(&self) -> bool {
        !matches!(self.phase, Phase::Closed | Phase::Thinking)
            || (!self.stack.open && self.shown().is_some())
            || self.done.is_some()
            || self.hearing().is_some()
            || self.sent().is_some_and(|sent| !sent.told && !sent.to.is_empty())
    }

    /// Fenêtres voulues : (pastille, calque). La pastille reste, nette, par-dessus le calque (AP-90). Rien à montrer :
    /// il ne reste que l’icône.
    pub fn windows(&self) -> (bool, bool) {
        (self.speaks() || self.stack_seen() || self.agents != Agents::Closed || self.hover || self.recording.is_some(), self.preview.is_some() || self.meeting.is_some())
    }

    /// Ce que l’icône montre. Pendant que Laya lit, rien ne tourne (AP-120). `works` : Alfred travaille lui-même ; `listens` : seulement une écoute de réunion. Une demande
    /// confiée à un agent ne la fait pas tourner (AP-115).
    pub(super) fn look(&self, works: bool, listens: bool, muted: bool) -> icon::Look {
        if self.reflects() || works {
            icon::Look::Working
        } else if listens {
            icon::Look::Listening
        } else if muted {
            icon::Look::Muted
        } else {
            icon::Look::Rest
        }
    }
}

/// Le raccourci que la pastille rappelle : celui qui a ouvert la dictée.
pub(super) fn shortcut_text(pill: &Pill) -> String {
    shortcut::wanted(pill.dictated_by)
}
