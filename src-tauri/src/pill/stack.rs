//! La pile des notifications (AP-130) : tout ce qui attend l’utilisateur, une carte à la fois, à côté de la barre. Leur
//! nombre est sur l’icône.
//!
//! - Toute question ouvre la pile tout de suite, sans clic ni clavier : c’est sa pop-up, qui reste jusqu’à un geste
//!   (AP-150). Une panne se dit quelques secondes, puis attend ici.
//! - Répondre ou fermer passe à la suivante. Une information n’y entre pas (AP-145, `triage.rs`).
//! - × ou Échap sur une question la range : comptée, retrouvée dans l’icône, elle ne ressort jamais seule, et l’agent
//!   n’apprend rien. L’écarter pour de bon, × sur sa ligne de la liste : il l’apprend ([`questions::closed_text`]). Une
//!   carte d’accord du harnais attend toujours : elle passe seulement derrière.
//! - « Tout fermer » range les questions et s’annule pendant [`super::UNDO_MS`].

use std::sync::atomic::{AtomicU64, Ordering};

use serde::Serialize;
use serde_json::Value;

use crate::kernel::error::{arg, opt_arg, AppError, AppResult};

use super::exchange::Exchange;
use super::kept::Seen;
use super::questions::Question;
use super::{consent, contents, now_ms, questions, tell, triage, viewer, Agents, Effect, Phase, Pill, Report, Undo};

/// L’identifiant du délai de « Tout fermer ».
const CLOSING: &str = "stack:closing";

/// Le numéro d’une nouvelle, et son heure. Deux nouvelles qui disent la même chose sont égales : seul leur texte compte.
#[derive(Debug, Clone, Serialize)]
pub struct Stamp {
    pub id: String,
    pub at: i64,
    /// Départage deux nouvelles du même instant.
    #[serde(skip)]
    rank: u64,
}

impl Stamp {
    pub fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let rank = NEXT.fetch_add(1, Ordering::Relaxed);
        Self { id: format!("news:{rank}"), at: now_ms(), rank }
    }
}

impl PartialEq for Stamp {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// Une carte de la pile.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", tag = "card")]
pub enum Card {
    /// Une question d’un agent, ou une carte d’accord.
    Question { question: Box<Question> },
    /// Une réponse, un compte rendu, une nouvelle ou une panne. `lines` : ce que porte son contenu (« Mail de Paul »),
    /// avec son image s’il en est une.
    News {
        #[serde(flatten)]
        report: Box<Report>,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        lines: Vec<Line>,
        /// « À retrouver » (AP-167) : elle n’attend rien.
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        seen: bool,
        /// Son contenu a déjà été montré.
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        opened: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Line {
    pub id: String,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<viewer::ShownFile>,
}

impl Card {
    pub(super) fn id(&self) -> &str {
        match self {
            Card::Question { question } => &question.id,
            Card::News { report, .. } => &report.stamp.id,
        }
    }

    /// Son heure, et son rang dans le même instant.
    fn at(&self) -> (i64, u64) {
        match self {
            Card::Question { question } => (question.asked_at, 0),
            Card::News { report, .. } => (report.stamp.at, report.stamp.rank),
        }
    }
}

/// Ce qui est ouvert.
#[derive(Debug, Default)]
pub struct Stack {
    pub open: bool,
    front: Option<String>,
    list: bool,
    /// Ouverte au clavier, ou un champ y est ouvert : ses touches agissent. Un simple clic ne prend pas le clavier.
    keys: bool,
    /// L’agent dont la carte prend la place de la pile.
    agent: Option<String>,
    /// Ouverte pour cet agent seulement : sa carte refermée, elle se replie.
    alone: bool,
    /// Sortie d’elle-même pour une question (AP-150), et non d’un geste.
    popped: bool,
    /// Les cartes, dans l’ordre du dernier regard : la suivante de celle qui part se lit ici.
    known: Vec<String>,
    /// Celles d’entre elles qui étaient « à retrouver ».
    known_later: Vec<String>,
    /// La carte dont l’utilisateur parle : celle de devant, ou celle d’un agent.
    talks_of: (Option<String>, Option<String>),
    /// Ce qui vient d’être copié d’une carte, un instant : sa coche.
    copied: Option<String>,
    copies: u64,
    /// « Tout fermer », tant qu’il s’annule.
    closing: Option<Closing>,
    /// Nouvelles lues ici : leurs lignes dans la cloche le deviennent (`contents::save_later`).
    pub(super) gone: Vec<String>,
    /// Réunions dont la carte « suite » vient d’être fermée : leurs propositions sont écartées (AP-147).
    pub(super) dismissed: Vec<String>,
}

#[derive(Debug)]
struct Closing {
    /// Questions que « Tout fermer » vient de ranger.
    shelved: Vec<String>,
    news: Vec<Report>,
    later: Vec<Seen>,
    until: i64,
}

/// [`Stack`], pour la fenêtre.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StackView {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub front: Option<String>,
    pub list: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// Elle a le clavier.
    pub keys: bool,
    /// Ce qui vient d’être copié (« carte », ou « carte\nfichier »).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub copied: Option<String>,
}

/// Ce que des mots demandent à la pile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Word {
    Next,
    Previous,
    Close,
    CloseAll,
}

/// Les phrases entières, sans accents, dans les cinq langues.
const WORDS: &[(Word, &[&str])] = &[
    (Word::CloseAll, &["ferme tout", "fermez tout", "tout fermer", "range tout", "ferme toutes les notifications", "ferme mes notifications", "close all", "close everything", "schliess alles", "schliesse alles", "alles schliessen", "alle schliessen", "cierra todo", "cerrar todo", "chiudi tutto"]),
    (Word::Next, &["la suivante", "le suivant", "suivante", "suivant", "la prochaine", "next", "next one", "the next one", "nachste", "die nachste", "weiter", "siguiente", "la siguiente", "successiva", "la prossima", "prossima"]),
    (Word::Previous, &["la precedente", "le precedent", "precedente", "precedent", "previous", "the previous one", "vorherige", "die vorherige", "zuruck", "anterior", "la anterior"]),
    (Word::Close, &["ferme", "fermez", "ferme la", "ferme le", "ferme ca", "range la", "close", "close it", "schliess", "schliessen", "schliess sie", "cierra", "cierrala", "cierralo", "chiudi", "chiudila", "chiudilo"]),
];

/// « Mes notifications », dans les cinq langues.
const NOTIFICATIONS: &[&str] = &["notification", "notifications", "notif", "notifs", "mitteilung", "mitteilungen", "benachrichtigungen", "notificacion", "notificaciones", "notifica", "notifiche"];
const MINE: &[&str] = &["moi", "me", "les", "the", "die", "mir", "las", "le", "mes", "my", "meine", "mis", "mie", "toutes", "all", "alle", "todas", "tutte", "quelles", "sont", "ai", "ont"];
/// « Réponds oui » : ce qui suit est la réponse.
const REPLY: &[&str] = &["reponds", "repondez", "reponds lui", "answer", "reply", "antworte", "responde", "rispondi"];

impl Pill {
    /// Les nouvelles qui attendent, dites ou non, chacune à part. La plus récente d’abord.
    pub(super) fn news(&self) -> Vec<&Report> {
        let said = match &self.phase {
            Phase::Report { report } => Some(report),
            _ => None,
        };
        let mut news: Vec<&Report> = said
            .into_iter()
            .chain(&self.reports)
            .chain(&self.unread)
            .flat_map(|report| if report.members.is_empty() { std::slice::from_ref(report) } else { &report.members })
            .collect();
        // Une panne passe devant : elle a peut-être arrêté un travail.
        news.sort_by_key(|report| (!report.failed, std::cmp::Reverse((report.stamp.at, report.stamp.rank))));
        news
    }

    /// Les nouvelles que « Tout fermer » peut encore rendre.
    pub(super) fn closing_reports(&self) -> impl Iterator<Item = &Report> {
        self.stack.closing.iter().flat_map(|closing| closing.news.iter().chain(closing.later.iter().map(|seen| &seen.report)))
    }

    /// Toutes les cartes : ce qui retient un agent, les pannes, puis le reste, puis ce qui se retrouve (AP-167). Une
    /// pop-up sortie d’elle-même ne montre que ce qui attend.
    pub(super) fn cards(&self) -> Vec<Card> {
        let asked = self
            .queue
            .iter()
            .filter(|question| self.calls(question) && !question.is_announced())
            .map(|question| Card::Question { question: Box::new(Question { plan: None, ..question.clone() }) });
        let told = self.news().into_iter().filter(|report| report.keeps()).map(|report| {
            let lines = self.lines_of(report);
            Card::News { report: Box::new(report.clone()), lines, seen: false, opened: false }
        });
        let popup = self.stack.open && self.stack.popped;
        let later = self.later_cards().into_iter().filter(|_| !popup).map(|kept| {
            let lines = self.lines_of(&kept.report);
            Card::News { report: Box::new(kept.report.clone()), lines, seen: true, opened: kept.opened }
        });
        let mut cards: Vec<Card> = asked.chain(told).chain(later).collect();
        // La liste se lit de la plus récente à la plus ancienne (AP-176) ; la pile, une carte à la fois, garde son ordre.
        if self.stack.open && self.stack.list {
            cards.sort_by_key(|card| std::cmp::Reverse(card.at()));
        }
        cards
    }

    /// La carte ouverte devant lui, hors de la liste.
    pub(super) fn card_read(&self) -> Option<String> {
        self.stack.front.clone().filter(|_| self.stack.open && !self.stack.list)
    }

    /// Leur nombre, sur l’icône et dans la cloche.
    pub(super) fn count(&self) -> usize {
        let asked = self.queue.iter().filter(|question| self.calls(question) && !question.is_announced()).count();
        asked + self.news().into_iter().filter(|report| report.keeps()).count()
    }

    /// Ce que porte le contenu d’une nouvelle. Le texte même de la nouvelle : la carte le dit déjà, et l’icône l’agrandit. Un
    /// autre texte, un mail par exemple, a son lien (AP-163).
    fn lines_of(&self, report: &Report) -> Vec<Line> {
        let Some(known) = report.content.as_ref().and_then(|id| self.contents.iter().find(|known| known.question.id == *id)) else { return Vec::new() };
        let items = &known.question.items;
        let image = |item: &questions::Item| item.show.as_ref().and_then(|show| show.image.clone());
        let file = |item: &questions::Item| item.show.as_ref().and_then(|show| show.file.clone());
        let own = |item: &questions::Item| item.show.as_ref().is_none_or(|show| show.image.is_none() && show.file.is_none() && show.body.trim() == report.text.trim());
        if items.len() < 2 && items.iter().all(own) {
            return Vec::new();
        }
        items
            .iter()
            .map(|item| Line {
                id: item.id.clone(),
                title: item.title.clone(),
                detail: item.detail.clone().or_else(|| item.show.as_ref().and_then(|show| show.caption.clone())),
                image: image(item),
                file: file(item),
            })
            .collect()
    }

    /// La pile se voit-elle ? Ouverte derrière la vue du centre ou la réunion en grand, elle est cachée, pas repliée :
    /// elle revient à la fermeture (AP-162). Une question d’Alfred sur une voix de la réunion passe devant elle (AP-114).
    pub(super) fn stack_seen(&self) -> bool {
        self.stack.open
            && self.preview.is_none()
            && self.meeting.as_ref().is_none_or(|big| self.stacked_question().and_then(|question| question.own.as_ref()).is_some_and(|own| own.meeting() == big.id))
    }

    /// Un geste qui demande la pile ferme ce qui la cache.
    pub(super) fn uncover_stack(&mut self) {
        if self.stack.open {
            self.close_preview();
        }
        if self.stack.open && !self.stack_seen() {
            self.reduce(None);
        }
    }

    pub(super) fn stack_view(&self) -> Option<StackView> {
        self.stack_seen().then(|| StackView { front: self.front(), list: self.stack.list, agent: self.stack.agent.clone(), keys: self.stack.keys, copied: self.stack.copied.clone() })
    }

    /// Un geste de la pile, demandé par une fenêtre (`pill.stack`). `threads` : les fils de l’agent à qui l’utilisateur écrit.
    pub(super) fn stack_command(&mut self, args: &Value, threads: &[String]) -> AppResult<Effect> {
        let id = opt_arg::<String>(args, "id")?;
        let wanted = || id.clone().ok_or_else(|| AppError::new("Carte sans identifiant."));
        match arg::<String>(args, "action")?.as_str() {
            "open" => {
                self.open_stack(id);
                self.uncover_stack();
            }
            "fold" => {
                self.fold_stack();
            }
            "front" => self.bring_front(&wanted()?),
            "list" => self.list_stack(arg(args, "open")?),
            "agent" => {
                self.choose_agent(&wanted()?);
                self.uncover_stack();
            }
            "close" => return Ok(self.close_card(&wanted()?)),
            // Retirée de la cloche d’Alfred : écartée, comme sur sa ligne de la liste.
            "discard" => return Ok(self.discard_card(&wanted()?)),
            "closeAll" => return Ok(self.close_all()),
            // Ces nouvelles sont lues dans la cloche d’Alfred.
            "read" => {
                for id in arg::<Vec<String>>(args, "ids")? {
                    self.read_elsewhere(&id);
                }
            }
            // Des mots pour l’agent dont la carte est ouverte.
            "tell" => return Ok(self.tell_agent(&wanted()?, &arg::<String>(args, "text")?, threads)),
            other => return Err(AppError::new(format!("Action inconnue : « {other} »."))),
        }
        Ok(Effect::None)
    }

    /// « Copié », sur l’icône de `what`. Rend le numéro de cette copie.
    pub(super) fn mark_copied(&mut self, what: String) -> u64 {
        self.stack.copied = self.stack.open.then_some(what);
        self.stack.copies += 1;
        self.stack.copies
    }

    /// L’instant est passé. `false` : une autre copie a pris sa place.
    pub(super) fn unmark_copied(&mut self, copy: u64) -> bool {
        self.stack.copies == copy && self.stack.copied.take().is_some()
    }

    /// Le clavier va à la pile ouverte.
    pub(super) fn give_keys(&mut self) -> bool {
        self.stack.keys = self.stack_seen();
        self.stack.keys
    }

    /// La carte devant.
    pub(super) fn front(&self) -> Option<String> {
        let cards = self.cards();
        let front = self.stack.front.as_deref().filter(|front| cards.iter().any(|card| card.id() == *front));
        front.or_else(|| cards.first().map(Card::id)).map(str::to_string)
    }

    fn front_card(&self) -> Option<Card> {
        let front = self.front()?;
        self.cards().into_iter().find(|card| card.id() == front)
    }

    /// La question devant l’utilisateur, dans la pile ouverte.
    pub(super) fn stacked_question(&self) -> Option<&Question> {
        if self.stack.agent.is_some() {
            return None;
        }
        let front = self.front()?;
        self.queue.iter().find(|question| question.id == front)
    }

    /// La pile s’ouvre, sur cette carte ou sur la première.
    pub(super) fn open_stack(&mut self, front: Option<String>) {
        self.make_room();
        (self.stack.agent, self.stack.list, self.stack.alone, self.stack.popped) = (None, false, false, false);
        self.stack.front = front;
        self.settle_stack();
    }

    /// La pop-up d’une question (AP-150). La barre garde ce qu’elle dit : une phrase n’est ni coupée ni perdue. Déjà
    /// ouverte sur une question, ou un champ ouvert, la pile ne change pas sous ses yeux.
    pub(super) fn open_popup(&mut self, id: String) {
        if self.stack.open {
            let cards = self.cards();
            let front = cards.iter().find(|card| Some(card.id()) == self.stack.front.as_deref());
            // Cachée derrière la réunion, rien n’y est sous ses yeux : la question de la réunion passe devant.
            let free = !self.stack_seen() || match front {
                None => true,
                Some(Card::News { .. }) => !self.stack.list && !self.stack.keys,
                Some(Card::Question { .. }) => false,
            };
            if free {
                self.bring_front(&id);
            } else {
                self.settle_stack();
            }
            return;
        }
        if matches!(self.phase, Phase::Failed { .. }) {
            let failed = std::mem::take(&mut self.phase);
            self.keep(failed);
        }
        self.shelve();
        self.heard();
        (self.opened, self.hover) = (false, false);
        self.agents = Agents::Closed;
        (self.stack.open, self.stack.popped) = (true, true);
        (self.stack.agent, self.stack.list, self.stack.alone) = (None, false, false);
        self.stack.front = Some(id);
        self.settle_stack();
    }

    pub(super) fn stack_popped(&self) -> bool {
        self.stack.popped
    }

    pub(super) fn stack_shows_agent(&self) -> bool {
        self.stack_seen() && self.stack.agent.is_some()
    }

    /// Les questions des cartes, hors de celles qui attendent leur pop-up : rangées (AP-150).
    fn shelve_questions(&mut self) {
        let asked: Vec<String> = self.queue.iter().filter(|question| !question.is_announced() && !self.due.contains(&question.id)).map(|question| question.id.clone()).collect();
        self.shelved.extend(asked);
    }

    /// La carte qui suit `gone` : la première encore non rangée. Ouverte d’un geste, la pile se parcourt aussi parmi les
    /// rangées.
    fn after(&self, gone: &str, ids: &[String]) -> Option<String> {
        let known = &self.stack.known;
        let at = known.iter().position(|id| id == gone).unwrap_or(0);
        // Celle qui suivait, sinon celle d’avant, sinon une arrivée depuis.
        let around = || known.iter().skip(at).chain(known.iter().take(at).rev()).filter(|id| *id != gone && ids.contains(id)).chain(ids.iter().filter(|id| !known.contains(id)));
        // Une pop-up sortie d’elle-même ne reste pas sur une information : rien n’y attend son geste (AP-157).
        let told: Vec<&str> = self.news().into_iter().filter(|report| !triage::needs_user(report.kind())).map(|report| report.stamp.id.as_str()).collect();
        around().find(|id| !self.shelved.contains(*id) && !(self.stack.popped && told.contains(&id.as_str()))).or_else(|| around().next().filter(|_| !self.stack.popped)).cloned()
    }

    /// Ce que disait Alfred se range : la pile prend sa place. Une dictée, une saisie ou une conversation continue.
    fn make_room(&mut self) {
        match std::mem::take(&mut self.phase) {
            news @ (Phase::Report { .. } | Phase::Failed { .. }) => self.keep(news),
            Phase::Reply { .. } | Phase::Confirmed { undo: None, .. } => {}
            busy => self.phase = busy,
        }
        self.shelve();
        self.heard();
        (self.opened, self.hover) = (false, false);
        self.agents = Agents::Closed;
        self.stack.open = true;
    }

    /// Une carte pas encore dite n’a plus à l’être : elle est dans la pile ouverte. Une information, elle, attend d’être
    /// dite.
    pub(super) fn shelve(&mut self) {
        for report in std::mem::take(&mut self.reports) {
            if report.keeps() {
                self.keep(Phase::Report { report });
            } else {
                self.reports.push_back(report);
            }
        }
    }

    /// La pile se replie. Ce qui attend un geste reste dans l’icône, les questions rangées.
    pub(super) fn fold_stack(&mut self) -> bool {
        if !std::mem::take(&mut self.stack.open) {
            return false;
        }
        self.shelve_questions();
        self.stack.popped = false;
        (self.stack.front, self.stack.agent, self.stack.copied, self.stack.talks_of) = (None, None, None, (None, None));
        (self.stack.list, self.stack.alone, self.stack.keys) = (false, false, false);
        true
    }

    /// Un double clic ouvre l’application : la pile, ouverte par le premier clic, se replie.
    pub(super) fn leave_stack(&mut self) {
        self.fold_stack();
    }

    /// Après chaque changement : la suivante passe devant, une nouvelle devant est lue, une pile vide se replie.
    pub(super) fn settle_stack(&mut self) {
        if !self.stack.open {
            return;
        }
        let cards = self.cards();
        let ids: Vec<String> = cards.iter().map(|card| card.id().to_string()).collect();
        let later: Vec<String> = cards.iter().filter(|card| matches!(card, Card::News { seen: true, .. })).map(|card| card.id().to_string()).collect();
        let mut left = false;
        if let Some(gone) = self.stack.front.clone().filter(|front| !ids.contains(front)) {
            // Répondre à la dernière qui attend ne fait pas surgir une vieille carte (AP-167).
            let among_waiting = !self.stack.list && !self.stack.known_later.contains(&gone);
            let next: Vec<String> = ids.iter().filter(|id| !among_waiting || !later.contains(id)).cloned().collect();
            self.stack.front = self.after(&gone, &next);
            // Il ne reste que des questions rangées : la pop-up se replie.
            left = self.stack.front.is_none() && (self.stack.popped || (among_waiting && !ids.is_empty()));
        }
        self.stack.front = self.stack.front.take().or_else(|| ids.first().cloned().filter(|_| !left));
        (self.stack.known, self.stack.known_later) = (ids, later);
        if (self.stack.known.is_empty() || left) && self.stack.agent.is_none() {
            self.fold_stack();
            return;
        }
        if (&self.stack.front, &self.stack.agent) != (&self.stack.talks_of.0, &self.stack.talks_of.1) {
            self.talk_of_card();
        }
    }

    /// Devant une carte, « réponds-lui que oui » parle d’elle : la suite va à son agent (AP-127).
    pub(super) fn talk_of_card(&mut self) {
        if !self.stack_seen() {
            return;
        }
        self.stack.talks_of = (self.stack.front.clone(), self.stack.agent.clone());
        self.exchange = match (&self.stack.agent, self.front_card()) {
            // Un travail d’Alfred n’a pas de fiche : la suite est pour lui.
            (Some(agent), _) => (!agent.contains(':')).then(|| Exchange::of_agent(agent)),
            (None, Some(Card::Question { question })) => Exchange::of_question(&question),
            (None, Some(Card::News { report, .. })) => Some(Exchange::of_report(&report)),
            (None, None) => None,
        };
    }

    /// Une autre carte devant.
    pub(super) fn bring_front(&mut self, id: &str) {
        (self.stack.agent, self.stack.list, self.stack.alone) = (None, false, false);
        self.stack.front = Some(id.to_string());
        self.settle_stack();
    }

    fn step(&mut self, forward: bool) {
        let cards = self.cards();
        let Some(at) = self.front().and_then(|front| cards.iter().position(|card| card.id() == front)) else { return };
        let to = (at + if forward { 1 } else { cards.len() - 1 }) % cards.len();
        self.bring_front(cards[to].id());
    }

    pub(super) fn list_stack(&mut self, list: bool) {
        (self.stack.agent, self.stack.alone) = (None, false);
        self.stack.list = list && !self.cards().is_empty();
        self.settle_stack();
    }

    /// Un clic sur un agent : sa carte. Un second la referme.
    pub(super) fn choose_agent(&mut self, id: &str) {
        if self.stack_seen() && self.stack.agent.as_deref() == Some(id) {
            return self.leave_agent();
        }
        if !self.stack.open {
            self.make_room();
            self.stack.alone = true;
        }
        self.stack.agent = Some(id.to_string());
        self.stack.list = false;
        self.settle_stack();
    }

    /// La carte d’un agent se referme : la pile revient, ou la ligne des agents si elle n’était pas ouverte.
    fn leave_agent(&mut self) {
        self.stack.agent = None;
        if self.stack.alone {
            self.fold_stack();
        }
        self.settle_stack();
        if !self.stack.open {
            self.agents = Agents::Pointed;
        }
    }

    /// Des mots écrits dans la carte d’un agent : ils partent à lui, sans passer par Alfred.
    /// `threads` : les fils où il attend une réponse ; ces mots peuvent la donner (`typed.rs`).
    pub(super) fn tell_agent(&mut self, target: &str, text: &str, threads: &[String]) -> Effect {
        let text: String = text.trim().chars().take(super::MAX_TEXT).collect();
        if text.is_empty() {
            return Effect::None;
        }
        self.generation += 1;
        self.dismissed = None;
        self.took = false;
        (self.plan, self.asked, self.sent) = (None, None, None);
        self.phase = Phase::Thinking;
        let agent = target.strip_prefix(tell::AGENT_TARGET).unwrap_or_default();
        let mine = |question: &Question| question.is_from(target) || threads.contains(&question.conversation);
        // Sa carte montre son plan, pas sa question : elle part seulement si ces mots y répondent clairement.
        let (question, contexts) = self.answered_by(&text, agent, mine, i64::MAX, false);
        Effect::Send {
            conversation: (agent != crate::agents::api::ALFRED).then(|| target.to_string()),
            text: text.clone(),
            question,
            contexts: [super::pill_context()].into_iter().chain(contexts).collect(),
            said: questions::Said { words: Some(text), mockup: None },
        }
    }

    /// × sur une carte. La question se range (AP-150) ; dans la liste, elle est écartée. La nouvelle est lue.
    pub(super) fn close_card(&mut self, id: &str) -> Effect {
        if let Some(question) = self.queue.iter().find(|question| question.id == id).cloned() {
            if question.approval.is_some() {
                // L’agent attend toujours : l’accord reste sur son icône et dans sa conversation (AP-145).
                self.put_away.insert(question.id);
                self.settle_stack();
                return Effect::None;
            }
            // Une question d’Alfred (AP-114) se range comme les autres : elle ne ressort pas seule (AP-167).
            if self.stack.list {
                return self.discard_card(id);
            }
            self.shelve_question(&question.id);
            return Effect::None;
        }
        self.dismiss_news(id);
        self.settle_stack();
        Effect::None
    }

    /// Écartée pour de bon : l’agent apprend que sa question est fermée.
    pub(super) fn discard_card(&mut self, id: &str) -> Effect {
        // Retirée de la cloche : la ligne d’un contenu porte son identifiant.
        if id.starts_with(contents::PREFIX) {
            self.content_read(id);
            self.take_later_content(id);
            self.settle_stack();
            return Effect::None;
        }
        if let Some(question) = self.queue.iter().find(|question| question.id == id).cloned().filter(|question| question.approval.is_none()) {
            self.forget(id);
            self.settle_stack();
            return closed(question);
        }
        self.close_card(id)
    }

    /// La question devant se range : la suivante non rangée passe devant, sinon la pile se replie.
    fn shelve_question(&mut self, id: &str) {
        self.shelved.insert(id.to_string());
        self.due.retain(|due| due != id);
        if !self.stack.open || self.front().as_deref() != Some(id) {
            return self.settle_stack();
        }
        let ids: Vec<String> = self.cards().iter().map(|card| card.id().to_string()).collect();
        let next = ids.iter().position(|known| known == id).and_then(|at| {
            ids.iter().skip(at + 1).chain(ids.iter().take(at)).find(|next| !self.shelved.contains(*next)).cloned()
        });
        match next {
            Some(next) => self.bring_front(&next),
            None => {
                self.fold_stack();
            }
        }
    }

    /// La nouvelle `id` s’en va, lue. Sa ligne dans la cloche aussi.
    pub(super) fn read_news(&mut self, id: &str) {
        let Some(report) = self.take_news(id) else { return };
        self.told_read(report);
    }

    pub(super) fn told_read(&mut self, report: Report) {
        if let Some(suite) = report.suite {
            self.stack.dismissed.push(suite.meeting);
            return;
        }
        match &report.content {
            Some(content) => self.content_read(content),
            None => self.stack.gone.push(report.stamp.id),
        }
    }

    /// Lue dans la cloche : par son numéro, ou par le contenu qu’elle annonce.
    pub(super) fn read_elsewhere(&mut self, id: &str) {
        if id.starts_with(contents::PREFIX) {
            self.content_read(id);
        } else {
            self.read_news(id);
        }
        self.settle_stack();
    }

    /// Sortie de ce qui attend. « À retrouver » ne se lit pas : elle ne part que s’il l’écarte.
    pub(super) fn take_news(&mut self, id: &str) -> Option<Report> {
        // Dites ensemble (« 3 nouvelles »), elles se séparent.
        if matches!(&self.phase, Phase::Report { report } if report.stamp.id == id || report.members.iter().any(|one| one.stamp.id == id)) {
            let news = std::mem::take(&mut self.phase);
            self.keep(news);
        }
        if self.reports.iter().any(|report| report.members.iter().any(|one| one.stamp.id == id)) {
            self.shelve();
        }
        for waiting in [&mut self.unread, &mut self.reports] {
            if let Some(at) = waiting.iter().position(|report| report.stamp.id == id) {
                return waiting.remove(at);
            }
        }
        None
    }

    /// « Tout fermer ». Les accords se rangent sur leur agent, les questions dans l’icône ; le reste s’annule encore
    /// quelques secondes.
    pub(super) fn close_all(&mut self) -> Effect {
        match std::mem::take(&mut self.phase) {
            news @ (Phase::Report { .. } | Phase::Failed { .. }) => self.keep(news),
            other => self.phase = other,
        }
        self.shelve();
        let asked: Vec<String> = self
            .queue
            .iter()
            .filter(|question| question.approval.is_none() && !question.is_announced() && !self.answering.contains(&question.id) && !self.shelved.contains(&question.id))
            .map(|question| question.id.clone())
            .collect();
        let approvals: Vec<String> = self.queue.iter().filter(|question| question.approval.is_some()).map(|question| question.id.clone()).collect();
        self.put_away.extend(approvals);
        let news: Vec<Report> = std::mem::take(&mut self.unread).into();
        // Une pop-up ne montre que ce qui attend : ce qu’elle cache reste.
        let later: Vec<Seen> = if self.stack.open && self.stack.popped { Vec::new() } else { std::mem::take(&mut self.later).into() };
        self.due.clear();
        self.shelved.extend(asked.iter().cloned());
        self.fold_stack();
        if asked.is_empty() && news.is_empty() && later.is_empty() {
            return Effect::None;
        }
        let until = now_ms() + super::UNDO_MS;
        let closing = self.stack.closing.get_or_insert_with(|| Closing { shelved: Vec::new(), news: Vec::new(), later: Vec::new(), until });
        closing.shelved.extend(asked);
        closing.news.extend(news);
        closing.later.extend(later);
        closing.until = until;
        if !self.is_taken() {
            self.phase = Phase::Confirmed {
                message: Some(crate::kernel::i18n::tr("Tout est rangé")),
                undo: Some(Undo { id: CLOSING.into(), expires_at: until, waits: true }),
            };
        }
        Effect::Delay { id: CLOSING.into() }
    }

    /// « Annuler » : tout revient, la pile est ouverte.
    pub(super) fn undo_closing(&mut self, id: &str) -> bool {
        if id != CLOSING {
            return false;
        }
        if let Some(closing) = self.stack.closing.take() {
            for id in &closing.shelved {
                self.shelved.remove(id);
            }
            self.unread.extend(closing.news);
            self.later.extend(closing.later);
            self.leave_closing();
            self.open_stack(None);
        }
        true
    }

    /// Le délai de « Tout fermer » est passé : la cloche l’apprend. Les questions restent rangées.
    pub(super) fn closing_expired(&mut self, id: &str) -> Option<Effect> {
        if id != CLOSING {
            return None;
        }
        // L’utilisateur parle : il dit peut-être « annule ».
        if self.stack.closing.is_some() && (self.transcribing || self.phase == Phase::Listening) {
            return Some(Effect::Delay { id: CLOSING.into() });
        }
        // Refermée depuis : le second délai s’en charge.
        let Some(closing) = self.stack.closing.take_if(|closing| closing.until <= now_ms() + 100) else { return Some(Effect::None) };
        self.leave_closing();
        for report in closing.news.into_iter().chain(closing.later.into_iter().map(|seen| seen.report)) {
            self.told_read(report);
        }
        Some(Effect::None)
    }

    fn leave_closing(&mut self) {
        if matches!(&self.phase, Phase::Confirmed { undo: Some(undo), .. } if undo.id == CLOSING) {
            self.phase = Phase::Closed;
        }
    }

    /// Les mots parlent de la pile : « la suivante », « ferme », « montre mes notifications ». `Err` : ils parlent d’autre
    /// chose, ou répondent à la question devant (le texte rendu).
    pub(super) fn said_to_stack(&mut self, text: &str) -> Result<Effect, String> {
        let words = consent::plain(text);
        let said = words.join(" ");
        if self.stack.closing.is_some() && consent::holds_back(text) {
            self.phase = Phase::Closed;
            self.undo_closing(CLOSING);
            return Ok(Effect::None);
        }
        if asks_for_all(&words) {
            self.phase = Phase::Closed;
            self.show_all();
            return Ok(Effect::None);
        }
        let word = WORDS.iter().find(|(_, phrases)| phrases.contains(&said.as_str())).map(|(word, _)| *word);
        // « Suivant » devant un contenu ouvert en grand parle de lui.
        if self.preview.is_some() || self.meeting.is_some() || (!self.stack.open && word != Some(Word::CloseAll)) || (word == Some(Word::CloseAll) && self.holds_nothing()) {
            return Err(text.to_string());
        }
        if let Some(word) = word {
            self.phase = Phase::Closed;
            return Ok(match word {
                Word::Next => self.stepped(true),
                Word::Previous => self.stepped(false),
                Word::Close => self.close_front_card(),
                Word::CloseAll => self.close_all(),
            });
        }
        // « Montre-le » : le contenu de la carte devant.
        if let Some(Card::News { report, .. }) = self.front_card().filter(|_| self.stack.agent.is_none()) {
            let known = report.content.as_ref().and_then(|id| self.contents.iter().find(|known| known.question.id == *id));
            if let Some(question) = known.map(|known| known.question.clone()).filter(|question| contents::asked_for(text, question)) {
                self.phase = Phase::Closed;
                self.open_content(question);
                return Ok(Effect::None);
            }
        }
        if self.stacked_question().is_some() {
            if let Some(start) = REPLY.iter().filter(|start| said.starts_with(&format!("{start} "))).map(|start| start.split(' ').count()).max() {
                // Les mots eux-mêmes, pas leur forme sans accents.
                return Err(text.split_whitespace().skip(start).collect::<Vec<_>>().join(" "));
            }
        }
        Err(text.to_string())
    }

    /// La carte suivante ou précédente de la pile (AP-171).
    pub(super) fn step_stack(&mut self, forward: bool) -> Effect {
        self.stepped(forward)
    }

    /// Ferme la carte devant, ou quitte l’agent montré (AP-171).
    pub(super) fn close_front_card(&mut self) -> Effect {
        match self.stack.agent.is_none().then(|| self.front()).flatten() {
            Some(front) => self.close_card(&front),
            None => {
                self.leave_agent();
                Effect::None
            }
        }
    }

    /// « Montre mes notifications » : tout ce qui attend, ou qu’il n’y en a aucune.
    pub(super) fn show_all(&mut self) {
        if self.holds_nothing() {
            self.phase = Phase::Reply { text: crate::kernel::i18n::tr("Aucune notification."), reminder: None };
        } else {
            self.open_kept();
            self.uncover_stack();
        }
    }

    fn stepped(&mut self, forward: bool) -> Effect {
        if self.stack.agent.is_some() {
            self.leave_agent();
        } else {
            self.step(forward);
        }
        Effect::None
    }

    /// Ce que l’utilisateur a devant lui quand ses mots partent à Alfred : il n’a pas à le redire.
    pub(super) fn front_context(&self) -> Option<serde_json::Value> {
        let Some(Card::News { report, .. }) = self.front_card().filter(|_| self.stack_seen() && self.stack.agent.is_none()) else { return None };
        let from = report.agent.as_ref().map_or("Alfred", |agent| agent.name.as_str());
        let title = report.title.clone().unwrap_or_default();
        let text: String = report.text.chars().take(600).collect();
        Some(serde_json::json!({
            "title": "Notification",
            "text": format!("L’utilisateur a cette notification devant lui, dans la pastille. Ses mots peuvent parler d’elle. De : {from}. Conversation : {}. {title}\n{text}", report.conversation),
        }))
    }
}

/// « Montre mes notifications », « mes notifs ».
fn asks_for_all(words: &[String]) -> bool {
    words.iter().any(|word| NOTIFICATIONS.contains(&word.as_str()))
        && words.iter().all(|word| NOTIFICATIONS.contains(&word.as_str()) || MINE.contains(&word.as_str()) || contents::is_asking(word))
}

/// La question fermée, dite à qui l’a posée.
fn closed(question: Question) -> Effect {
    // Une question d’Alfred n’attend personne ; une annonce non plus.
    if question.own.is_some() || question.is_announced() {
        return Effect::None;
    }
    if question.automation.is_some() {
        return Effect::Approval { id: question.id, option: crate::kernel::i18n::tr("Fermée sans réponse") };
    }
    Effect::Closed { conversation: question.conversation.clone(), text: questions::closed_text(&question) }
}

#[cfg(test)]
mod tests {
    use serde_json::{json, Value};

    use super::super::{pill_context, questions, Answer};
    use super::*;

    fn asked(pill: &mut Pill, title: &str, conversation: &str) -> String {
        let args: Value = json!({ "question": title, "choices": ["Oui", "Plus tard"] });
        let question = questions::parse(&args, conversation, "Alfred", now_ms()).unwrap();
        let id = question.id.clone();
        pill.enqueue(question).unwrap();
        id
    }

    fn approval(pill: &mut Pill) -> String {
        let id = asked(pill, "Écrire à Paul ?", "c9");
        let question = pill.queue.iter_mut().find(|question| question.id == id).unwrap();
        question.approval = Some(questions::Approval { id: "accord-1".into(), detail: String::new(), options: Vec::new() });
        id
    }

    /// Une nouvelle qui attend une réponse : seule elle fait une carte (AP-145).
    fn news(pill: &mut Pill, text: &str) -> String {
        let mut report = Report::of("c1", text);
        report.asks = true;
        let id = report.stamp.id.clone();
        pill.keep(Phase::Report { report });
        id
    }

    fn front(pill: &Pill) -> Option<String> {
        pill.stack_view().and_then(|stack| stack.front)
    }

    #[test]
    fn copied_shows_until_its_own_moment_is_over() {
        let mut pill = Pill::default();
        let id = news(&mut pill, "Le contrat est prêt.");
        pill.open_stack(None);
        let copied = |pill: &Pill| pill.stack_view().and_then(|stack| stack.copied);
        let first = pill.mark_copied(id.clone());
        assert_eq!(copied(&pill), Some(id.clone()));
        let second = pill.mark_copied(id.clone());
        assert!(!pill.unmark_copied(first), "la deuxième copie garde son temps");
        assert_eq!(copied(&pill), Some(id));
        assert!(pill.unmark_copied(second));
        assert_eq!(copied(&pill), None);
    }

    fn ids(pill: &Pill) -> Vec<String> {
        pill.cards().iter().map(|card| card.id().to_string()).collect()
    }

    /// AP-157 : sortie d’elle-même, la pop-up se replie quand il ne reste que des informations ; une panne la garde.
    #[test]
    fn a_popup_never_stays_on_an_information() {
        for broken in [false, true] {
            let mut pill = Pill::default();
            // Demandé à voir : gardé dans la pile, sans rien à faire.
            pill.keep(Phase::Report { report: Report { asked_to_see: true, ..Report::of("c1", "Relevé demandé") } });
            if broken {
                pill.keep(Phase::Failed { message: "Service injoignable".into(), conversation: None });
            }
            let question = asked(&mut pill, "Je publie ?", "c2");
            pill.open_popup(question.clone());
            pill.forget(&question);
            pill.settle_stack();
            assert_eq!(pill.stack.open, broken);
        }
    }

    /// D’abord ce qui retient un agent, puis les pannes, puis le plus récent.
    #[test]
    fn the_cards_come_in_order_and_are_counted_once() {
        let mut pill = Pill::default();
        let (old, new) = (news(&mut pill, "Relevé fait"), news(&mut pill, "Sauvegarde faite"));
        pill.keep(Phase::Failed { message: "Service injoignable".into(), conversation: None });
        let broken = pill.unread.back().unwrap().stamp.id.clone();
        let question = asked(&mut pill, "Je publie ?", "c2");
        for (at, report) in pill.unread.iter_mut().enumerate() {
            report.stamp.at = at as i64;
        }
        assert_eq!(ids(&pill), [question, broken, new, old]);
        assert_eq!((pill.count(), pill.view("").cards.len()), (4, 4));
        let view = serde_json::to_value(pill.view("")).unwrap();
        assert_eq!((view["cards"][0]["card"].as_str(), view["cards"][1]["card"].as_str()), (Some("question"), Some("news")));
        assert_eq!((view["cards"][2]["text"].as_str(), view["cards"][2]["at"].as_i64()), (Some("Sauvegarde faite"), Some(1)));
    }

    /// Répondre ou ranger passe à la suivante ; écartée de la liste, l’agent l’apprend ; la dernière replie la pile.
    #[test]
    fn answering_or_closing_brings_the_next_one() {
        let mut pill = Pill::default();
        let (first, second) = (asked(&mut pill, "Un ?", "c1"), asked(&mut pill, "Deux ?", "c2"));
        let told = news(&mut pill, "Relevé fait");
        assert_eq!(front(&pill), Some(first.clone()), "la première reste sous ses yeux, le compte monte");
        pill.answer(&first, Answer::Choice("1".into()));
        pill.delivered(&first, true);
        pill.phase = Phase::Closed;
        pill.settle_stack();
        assert_eq!(front(&pill), Some(second.clone()));
        assert_eq!(pill.close_card(&second), Effect::None, "× la range : l’agent n’apprend rien");
        assert_eq!((pill.persisted().len(), pill.count(), front(&pill)), (1, 2, Some(told.clone())));
        pill.list_stack(true);
        let effect = pill.close_card(&second);
        assert!(matches!(&effect, Effect::Closed { conversation, text } if conversation == "c2" && text.starts_with("Question fermée sans réponse.")));
        assert!(pill.queue.is_empty() && pill.persisted().is_empty(), "écartée, elle ne revient pas, même après un redémarrage");
        assert_eq!(front(&pill), Some(told.clone()));
        assert_eq!(pill.close_card(&told), Effect::None);
        assert_eq!((pill.stack.open, pill.count(), pill.windows().0), (false, 0, false));
    }

    /// Une carte d’accord retient l’agent : × la ferme, la demande reste sur l’agent (AP-145).
    #[test]
    fn an_approval_is_never_closed() {
        let mut pill = Pill::default();
        let id = approval(&mut pill);
        let told = news(&mut pill, "Relevé fait");
        assert_eq!((pill.close_card(&id), front(&pill), pill.count()), (Effect::None, Some(told), 1));
        assert_eq!(pill.close_all(), Effect::Delay { id: CLOSING.into() });
        assert_eq!(pill.count(), 0, "fermée, elle ne se compte plus (AP-145)");
        assert!(pill.queue.iter().any(|question| question.id == id), "l’agent attend toujours sa réponse");
    }

    /// Une question d’automatisation écartée rend sa réponse au passage qui l’attend ; rangée, il attend encore.
    #[test]
    fn an_automation_hears_that_its_question_is_closed() {
        let mut pill = Pill::default();
        let id = asked(&mut pill, "Je continue ?", "auto-1");
        pill.queue[0].automation = Some("matin".into());
        assert_eq!((pill.close_card(&id), pill.count()), (Effect::None, 1));
        pill.open_stack(None);
        pill.list_stack(true);
        assert_eq!(pill.close_card(&id), Effect::Approval { id, option: "Fermée sans réponse".into() });
    }

    /// « Tout fermer » range les questions et s’annule ; les nouvelles, elles, sont lues passé le délai.
    #[test]
    fn closing_everything_can_be_undone() {
        let filled = || {
            let mut pill = Pill::default();
            asked(&mut pill, "Un ?", "c1");
            asked(&mut pill, "Deux ?", "c2");
            news(&mut pill, "Relevé fait");
            assert_eq!(pill.close_all(), Effect::Delay { id: CLOSING.into() });
            assert_eq!((pill.count(), pill.stack.open), (2, false), "les questions restent comptées");
            assert_eq!(pill.persisted().len(), 2);
            pill
        };
        let mut pill = filled();
        assert_eq!(pill.undo(CLOSING), Effect::None);
        assert_eq!((pill.count(), pill.stack.open, pill.phase.clone()), (3, true, Phase::Closed));
        assert_eq!(pill.undo_expired(CLOSING), Effect::None, "annulé : rien ne part");

        let mut pill = filled();
        pill.start_listening();
        assert_eq!(pill.undo_expired(CLOSING), Effect::Delay { id: CLOSING.into() }, "il dit peut-être « annule »");
        assert_eq!(pill.route("Annule"), Effect::None);
        assert_eq!(pill.count(), 3);

        let mut pill = filled();
        pill.stack.closing.as_mut().unwrap().until = now_ms();
        assert_eq!(pill.undo_expired(CLOSING), Effect::None, "aucun agent à prévenir");
        assert_eq!((pill.phase.clone(), pill.stack.gone.len(), pill.persisted().len(), pill.count()), (Phase::Closed, 1, 2, 2));
    }

    /// AP-145 : une information passe dans la barre, avec son sujet, sans carte ni compte.
    #[test]
    fn an_information_makes_no_card() {
        for phrase in ["Trois images sont prêtes. Rien n’est installé.", "C’est dans le panier, à 45 €.", "Oui, la relève lance bien un script."] {
            let mut pill = Pill::default();
            assert!(pill.report("c1", &format!("<!-- sujet : Panier -->\n{phrase}"), false));
            pill.next_report();
            let Phase::Report { report } = &pill.phase else { panic!("{:?}", pill.phase) };
            assert_eq!((report.text.as_str(), report.reminder.as_ref().map(|known| known.subject.as_str())), (phrase, Some("Panier")));
            assert_eq!((pill.count(), pill.cards().len()), (0, 0), "{phrase}");
            pill.press();
            // AP-167 : partie de l’écran, elle se retrouve, sans compter.
            assert_eq!(pill.count(), 0, "{phrase}");
            assert!(matches!(&pill.cards()[..], [Card::News { seen: true, opened: false, .. }]), "{phrase}");
        }
    }

    /// AP-145 : dix demandes à la fois, trois questions : trois cartes, chacune avec sa demande. La croix, une dictée puis
    /// une autre nouvelle ne ramènent rien ; une réponse part une seule fois.
    #[test]
    fn ten_requests_three_questions_make_three_cards_and_nothing_comes_back() {
        let mut pill = Pill::default();
        for rank in 0..7 {
            pill.report(&format!("i{rank}"), &format!("Nouvelle {rank}."), false);
        }
        let ids: Vec<String> = (0..3).map(|rank| asked(&mut pill, "Je continue ?", &format!("q{rank}"))).collect();
        for (rank, question) in pill.queue.iter_mut().enumerate() {
            question.request = Some(format!("Vous avez demandé {rank}."));
        }
        pill.next_report();
        assert_eq!((pill.count(), pill.cards().len()), (3, 3));
        assert!(pill.cards().iter().all(|card| matches!(card, Card::Question { question } if question.request.is_some())));
        let answer = |pill: &mut Pill| pill.answer(&ids[1], questions::Answer::Choice(pill.queue.iter().find(|known| known.id == ids[1]).map_or_else(String::new, |known| known.choices[0].id.clone())));
        assert!(matches!(answer(&mut pill), Effect::Send { .. }));
        assert_eq!(answer(&mut pill), Effect::None, "une seule fois");
        pill.delivered(&ids[1], true);
        pill.open_stack(None);
        pill.close_card(&ids[0]);
        pill.close_card(&ids[2]);
        pill.phase = Phase::Closed;
        pill.start_listening();
        pill.dismiss();
        pill.report("i9", "Encore une nouvelle.", false);
        pill.next_report();
        pill.pop_due();
        // Les deux rangées restent comptées, et ne ressortent pas.
        assert_eq!((pill.count(), pill.cards().len(), pill.persisted().len(), pill.stack.open), (2, 2, 2, false));
        pill.open_stack(None);
        pill.list_stack(true);
        pill.close_card(&ids[0]);
        pill.close_card(&ids[2]);
        // AP-167 : seule l’information dite se retrouve ; aucune question écartée ne revient.
        assert_eq!((pill.count(), pill.persisted().len()), (0, 0));
        assert!(pill.cards().iter().all(|card| matches!(card, Card::News { seen: true, .. })));
    }

    /// Un clic sur un agent montre sa carte ; un second la referme, et rend ce qui était là.
    #[test]
    fn the_card_of_an_agent_takes_the_place_of_the_stack() {
        let mut pill = Pill::default();
        pill.press();
        pill.choose_agent("mails");
        assert_eq!(pill.stack_view().unwrap().agent.as_deref(), Some("mails"));
        assert!(pill.view("").agents && pill.windows().0);
        pill.choose_agent("agenda");
        assert_eq!(pill.stack_view().unwrap().agent.as_deref(), Some("agenda"));
        pill.choose_agent("agenda");
        assert!(!pill.stack.open && pill.shows_agents());
        // Pile ouverte : elle revient.
        pill.dismiss();
        let told = news(&mut pill, "Relevé fait");
        pill.press();
        pill.choose_agent("mails");
        pill.choose_agent("mails");
        assert_eq!(front(&pill), Some(told));
        // Ses mots vont à lui, sans passer par Alfred.
        let effect = pill.tell_agent("agent:mails", " Range aussi les pubs ", &[]);
        assert!(matches!(&effect, Effect::Send { conversation: Some(to), text, contexts, .. } if to == "agent:mails" && text == "Range aussi les pubs" && contexts[0] == pill_context()));
        assert!(matches!(pill.tell_agent("agent:alfred", "Bonjour", &[]), Effect::Send { conversation: None, .. }));
    }

    /// Une réponse claire, écrite dans la carte de l’agent, ferme la question qu’il a posée dans son fil.
    #[test]
    fn an_answer_written_to_the_agent_closes_its_question() {
        let mut pill = Pill::default();
        let id = asked(&mut pill, "Je range les pubs ?", "c1");
        let threads = ["c1".to_string()];
        let other = pill.tell_agent("agent:mails", "Relève mes mails", &threads);
        assert!(matches!(&other, Effect::Send { question: None, contexts, .. } if contexts.len() == 2) && pill.count() == 1, "{other:?}");
        let answer = pill.tell_agent("agent:mails", "Oui", &threads);
        assert!(matches!(&answer, Effect::Send { question: Some(asked), .. } if *asked == id) && pill.count() == 0, "{answer:?}");
        pill.release(&id);
        assert_eq!(pill.count(), 1, "l’envoi a échoué : elle attend de nouveau");
    }

    /// Tout se fait à la voix, dans la pile ouverte. Fermée, seuls « mes notifications » et « ferme tout » parlent d’elle.
    #[test]
    fn the_stack_obeys_the_voice() {
        let say = |pill: &mut Pill, words: &str| {
            pill.start_listening();
            pill.phase = Phase::Thinking;
            pill.route(words)
        };
        let mut pill = Pill::default();
        say(&mut pill, "Montre mes notifications");
        assert!(matches!(pill.phase, Phase::Reply { .. }) && !pill.stack.open);
        let (first, second) = (asked(&mut pill, "Un ?", "c1"), asked(&mut pill, "Deux ?", "c2"));
        let told = news(&mut pill, "Relevé fait");
        say(&mut pill, "Montre-moi mes notifs");
        assert_eq!((front(&pill), pill.phase.clone()), (Some(first.clone()), Phase::Closed));
        say(&mut pill, "La suivante.");
        assert_eq!(front(&pill), Some(second.clone()));
        say(&mut pill, "la précédente");
        assert_eq!(front(&pill), Some(first.clone()));
        assert!(matches!(say(&mut pill, "Réponds demain matin plutôt"), Effect::Send { question: Some(id), said, .. } if id == first && said.words.as_deref() == Some("demain matin plutôt")));
        pill.delivered(&first, true);
        assert_eq!(say(&mut pill, "Ferme"), Effect::None, "« ferme » la range");
        assert_eq!(pill.count(), 2);
        // Devant une nouvelle, ses mots vont à Alfred, qui sait de quoi ils parlent.
        assert_eq!(front(&pill), Some(told));
        assert!(matches!(say(&mut pill, "Refais-le demain"), Effect::Send { conversation: None, contexts, .. } if contexts.iter().any(|context| context["text"].as_str().unwrap().contains("Relevé fait"))));
        assert_eq!(say(&mut pill, "Ferme tout"), Effect::Delay { id: CLOSING.into() });
        assert_eq!(pill.count(), 1, "la question rangée reste comptée");
        for words in ["la suivante", "ferme"] {
            pill.stack.closing = None;
            assert!(matches!(say(&mut pill, words), Effect::Send { conversation: None, .. }), "{words} : rien n’est ouvert");
        }
        pill.stack.closing = None;
        assert_eq!((say(&mut pill, "Ferme tout"), pill.count()), (Effect::None, 1), "rangée, elle l’est déjà : rien ne part");
    }

    /// Trois questions à la suite : la première reste devant lui, le compte monte. Aucune carte ne prend le clavier.
    #[test]
    fn three_questions_in_a_row_keep_the_first_in_front() {
        let mut pill = Pill::default();
        let first = asked(&mut pill, "Un ?", "c1");
        let second = asked(&mut pill, "Deux ?", "c2");
        asked(&mut pill, "Trois ?", "c3");
        let view = pill.stack_view().unwrap();
        assert_eq!((front(&pill), pill.count(), view.keys), (Some(first), 3, false));
        // × : la suivante vient devant, l’autre reste comptée.
        pill.phase = Phase::Closed;
        let shown = front(&pill).unwrap();
        assert_eq!((pill.close_card(&shown), front(&pill), pill.count()), (Effect::None, Some(second), 3));
    }

    /// Trois questions rangées puis un redémarrage : rien ne surgit, et chaque réponse part vers sa conversation.
    #[test]
    fn shelved_questions_survive_a_restart_and_each_answer_finds_its_conversation() {
        let mut before = Pill::default();
        for (question, conversation) in [("Un ?", "c1"), ("Deux ?", "c2"), ("Trois ?", "c3")] {
            asked(&mut before, question, conversation);
        }
        before.dismiss();
        let kept = serde_json::to_value(before.persisted()).unwrap();
        let mut pill = Pill::default();
        pill.restore_questions(serde_json::from_value(kept).unwrap());
        pill.pop_due();
        pill.settle_stack();
        assert_eq!((pill.stack.open, pill.count(), pill.windows().0), (false, 3, false));
        pill.open_stack(None);
        for conversation in ["c1", "c2", "c3"] {
            let id = front(&pill).unwrap();
            let effect = pill.answer(&id, Answer::Words("oui".into()));
            assert!(matches!(&effect, Effect::Send { conversation: Some(to), question: Some(asked), .. } if to == conversation && *asked == id), "{effect:?}");
            pill.delivered(&id, true);
            pill.phase = Phase::Closed;
            pill.settle_stack();
        }
        assert_eq!((pill.count(), pill.stack.open), (0, false));
    }

    /// Ce qu’il dicte, tape ou lit en grand ne se couvre pas : la question s’ouvre aussitôt après.
    #[test]
    fn a_question_waits_for_the_end_of_what_he_does() {
        for busy in [Phase::Listening, Phase::Typing { change: None }] {
            let mut pill = Pill::default();
            pill.phase = busy.clone();
            let id = asked(&mut pill, "Je publie ?", "c1");
            assert_eq!((front(&pill), pill.count()), (None, 1), "{busy:?}");
            pill.pop_due();
            assert_eq!(front(&pill), None, "{busy:?}");
            pill.phase = Phase::Closed;
            pill.pop_due();
            assert_eq!(front(&pill), Some(id), "{busy:?}");
        }
    }

    /// Rangée, elle ne ressort jamais seule : ni à la publication, ni avec la suivante répondue. L’icône la garde.
    #[test]
    fn a_shelved_question_never_comes_back_alone() {
        let mut pill = Pill::default();
        let id = asked(&mut pill, "Je publie ?", "c1");
        pill.dismiss();
        pill.pop_due();
        pill.settle_stack();
        assert_eq!((pill.stack.open, pill.count(), pill.persisted().len(), pill.windows().0), (false, 1, 1, false));
        let next = asked(&mut pill, "Et ça ?", "c2");
        assert_eq!(front(&pill), Some(next.clone()), "une nouvelle question, elle, s’ouvre");
        pill.answer(&next, Answer::Words("oui".into()));
        pill.delivered(&next, true);
        pill.phase = Phase::Closed;
        pill.settle_stack();
        assert_eq!((pill.stack.open, pill.count()), (false, 1), "la rangée ne prend pas la place");
        pill.open_stack(None);
        assert_eq!(front(&pill), Some(id), "le chiffre la retrouve");
    }

    /// Toute question s’ouvre devant lui, attendue ou non, et reste (AP-150).
    #[test]
    fn every_question_opens_alone_and_stays() {
        let mut pill = Pill::default();
        let id = asked(&mut pill, "Je publie ?", "c1");
        assert_eq!((front(&pill), pill.passing(), pill.stack_view().map(|stack| stack.keys)), (Some(id), None, Some(false)));
        let mut pill = Pill::default();
        pill.start_listening();
        pill.route("Trie mes tickets");
        let id = asked(&mut pill, "Lesquels ?", "pastille-1");
        assert_eq!((front(&pill), pill.phase.clone()), (Some(id), Phase::Thinking));
    }

    /// Un clic dans la liste, une carte devant : la liste se referme.
    #[test]
    fn the_list_opens_and_gives_back_the_chosen_card() {
        let mut pill = Pill::default();
        let first = news(&mut pill, "Un");
        news(&mut pill, "Deux");
        pill.press();
        pill.list_stack(true);
        assert!(pill.stack_view().unwrap().list);
        pill.bring_front(&first);
        assert_eq!(pill.stack_view(), Some(StackView { front: Some(first), list: false, agent: None, keys: false, copied: None }));
    }

    /// AP-162 : « agrandir », depuis la carte d’une question.
    fn enlarged(titles: &[&str]) -> (Pill, Vec<String>) {
        let mut pill = Pill::default();
        let ids: Vec<String> = titles.iter().map(|title| asked(&mut pill, title, "c1")).collect();
        pill.settle_stack();
        pill.show(&ids[0], "").unwrap();
        pill.settle_stack();
        (pill, ids)
    }

    /// Ce que fait `publish` après un geste.
    fn settled(pill: &mut Pill) {
        pill.follow_tale();
        pill.follow_opening();
        pill.pop_due();
        pill.settle_stack();
    }

    #[test]
    fn enlarging_a_question_hides_its_popup() {
        let (pill, ids) = enlarged(&["Quel créneau ?"]);
        let view = pill.view("");
        assert_eq!((view.stack, view.preview.map(|preview| preview.question)), (None, Some(ids[0].clone())));
        assert_eq!((pill.windows(), view.agents), ((false, true), false), "la pop-up n’est plus par-dessus le calque");
    }

    #[test]
    fn a_reply_from_the_center_closes_it_and_the_next_card_comes_back() {
        let (mut pill, ids) = enlarged(&["Quel créneau ?", "Et la salle ?"]);
        let _ = pill.answer(&ids[0], Answer::Words("Jeudi".into()));
        settled(&mut pill);
        assert!(pill.preview.is_none());
        assert_eq!(front(&pill), Some(ids[1].clone()));

        let (mut pill, ids) = enlarged(&["Quel créneau ?"]);
        let _ = pill.answer(&ids[0], Answer::Words("Jeudi".into()));
        settled(&mut pill);
        assert!(pill.preview.is_none() && !pill.stack.open && pill.stack_view().is_none(), "rien ne reste ouvert");
        // L’envoi raté : la vue revient au centre, avec le problème.
        pill.release(&ids[0]);
        settled(&mut pill);
        assert!(pill.preview.is_some() && pill.stack_view().is_none());
        assert!(pill.question(&ids[0]).unwrap().problem.is_some());
    }

    #[test]
    fn closing_the_center_brings_the_card_back_and_escape_then_folds() {
        let (mut pill, ids) = enlarged(&["Quel créneau ?"]);
        pill.close_preview();
        settled(&mut pill);
        assert_eq!((front(&pill), pill.windows()), (Some(ids[0].clone()), (true, false)));

        pill.show(&ids[0], "").unwrap();
        pill.step_back();
        settled(&mut pill);
        assert_eq!((pill.preview.clone(), front(&pill)), (None, Some(ids[0].clone())), "un premier Échap ferme le centre");
        pill.step_back();
        settled(&mut pill);
        assert!(pill.stack_view().is_none() && !pill.stack.open && pill.count() == 1, "un second replie la pile");
    }

    #[test]
    fn a_link_followed_at_the_center_closes_it_and_the_question_still_waits() {
        // AP-166 : la question n’a pas de réponse, sa carte revient.
        let (mut pill, ids) = enlarged(&["Quel film ?"]);
        let from = pill.showing().unwrap();
        pill.leave_for_link(&from);
        settled(&mut pill);
        assert_eq!((pill.preview.clone(), front(&pill), pill.count()), (None, Some(ids[0].clone()), 1));
        // Ouverte sans pop-up, elle attend dans l’icône.
        let (mut pill, _) = enlarged(&["Quel film ?"]);
        pill.fold_stack();
        let from = pill.showing().unwrap();
        pill.leave_for_link(&from);
        settled(&mut pill);
        assert_eq!((pill.windows(), pill.count()), ((false, false), 1));
    }

    #[test]
    fn a_link_followed_in_a_popup_puts_it_away_without_an_answer() {
        let mut pill = Pill::default();
        let id = asked(&mut pill, "Quel film ?", "c1");
        settled(&mut pill);
        let from = pill.showing().unwrap();
        assert_eq!(from, crate::pill::Showing::Card(id.clone()));
        pill.leave_for_link(&from);
        settled(&mut pill);
        assert_eq!((pill.stack_view(), pill.windows(), pill.count()), (None, (false, false), 1));
        assert!(pill.question(&id).unwrap().awaits());
        pill.press();
        settled(&mut pill);
        assert_eq!(front(&pill), Some(id), "un clic sur l’icône la reprend");
    }

    #[test]
    fn a_link_that_opens_late_closes_nothing_else() {
        let (mut pill, ids) = enlarged(&["Quel film ?", "Et la salle ?"]);
        let from = pill.showing().unwrap();
        // Un autre contenu a pris la place pendant l’ouverture.
        pill.show(&ids[1], "").unwrap();
        pill.leave_for_link(&from);
        assert_eq!(pill.preview.as_ref().map(|(question, _)| question.clone()), Some(ids[1].clone()));
        // Il écrit : ses mots restent.
        let from = pill.showing().unwrap();
        pill.start_typing();
        pill.leave_for_link(&from);
        assert!(pill.preview.is_some() && pill.is_taken());
    }

    #[test]
    fn a_message_whose_link_opened_leaves_the_bar() {
        let mut pill = Pill { phase: Phase::Reply { text: "Voici : https://exemple.fr".into(), reminder: None }, opened: true, ..Pill::default() };
        let from = pill.showing().unwrap();
        pill.leave_for_link(&from);
        assert_eq!((pill.phase.clone(), pill.windows()), (Phase::Closed, (false, false)));
        pill.press();
        assert!(matches!(pill.phase, Phase::Reply { .. }), "un clic sur l’icône la relit");
    }

    #[test]
    fn a_click_on_the_icon_over_the_center_closes_everything() {
        let (mut pill, _) = enlarged(&["Quel créneau ?"]);
        pill.press();
        settled(&mut pill);
        assert!(pill.preview.is_none() && !pill.stack.open && pill.count() == 1);
        assert_eq!(pill.windows(), (false, false));
    }

    #[test]
    fn a_question_arriving_while_reading_waits_for_the_center_to_close() {
        // Contenu ouvert, pile fermée : la nouvelle question ne sort pas par-dessus.
        let (mut pill, ids) = enlarged(&["Quel créneau ?"]);
        pill.fold_stack();
        let next = asked(&mut pill, "Et la salle ?", "c2");
        settled(&mut pill);
        assert_eq!((pill.stack.open, pill.view("").preview.map(|preview| preview.question)), (false, Some(ids[0].clone())));
        pill.close_preview();
        settled(&mut pill);
        assert_eq!(front(&pill), Some(next));
    }

    #[test]
    fn gestures_that_ask_for_the_pile_close_what_hides_it() {
        let (mut pill, ids) = enlarged(&["Quel créneau ?"]);
        pill.stack_command(&json!({ "action": "open" }), &[]).unwrap();
        assert_eq!((pill.preview.clone(), front(&pill)), (None, Some(ids[0].clone())));
    }

    #[test]
    fn words_at_the_center_answer_its_question() {
        let (mut pill, ids) = enlarged(&["Quel créneau ?", "Et la salle ?"]);
        assert_eq!(pill.shown().map(|question| question.id.clone()), Some(ids[0].clone()));
        assert!(matches!(pill.route("le premier"), crate::pill::Effect::Send { question: Some(question), .. } if question == ids[0]));
    }

    /// Une nouvelle lue au centre quitte la pile ; les autres cartes reviennent, sinon la pile se replie.
    #[test]
    fn a_news_opened_from_its_card_leaves_the_pile_once_read() {
        for others in [true, false] {
            let mut pill = Pill::default();
            let kept = others.then(|| asked(&mut pill, "Quel créneau ?", "c1"));
            let long = "Le contrat est prêt. ".repeat(40);
            let id = news(&mut pill, &long);
            pill.open_stack(Some(id.clone()));
            pill.open_news(&id);
            settled(&mut pill);
            let content = pill.view("").preview.expect("au centre").question;
            assert!(pill.stack_view().is_none());
            assert!(pill.drawn(&content));
            pill.close_preview();
            settled(&mut pill);
            assert_eq!((front(&pill), pill.stack.open), (kept, others));
        }
    }

    #[test]
    fn an_empty_item_shows_the_text_of_a_question_that_has_contents() {
        let mut pill = Pill::default();
        let args = json!({ "question": "Envoyer ?", "items": [{ "title": "Mail", "show": { "label": "Mail", "body": "Bonjour." } }, { "title": "Note", "show": { "label": "Note", "body": "Merci." } }] });
        let question = questions::parse(&args, "c1", "Alfred", now_ms()).unwrap();
        let id = question.id.clone();
        pill.enqueue(question).unwrap();
        pill.show(&id, "").unwrap();
        settled(&mut pill);
        let preview = pill.view("").preview.unwrap();
        assert_eq!((preview.item.as_str(), preview.tale, preview.page), ("", None, None));
        assert!(pill.browse(&questions::Browse::Next));
        assert_eq!(pill.preview, Some((id, "1".into())), "« suivant » va au premier contenu");
    }

    #[test]
    fn the_big_meeting_hides_the_pile_too() {
        let mut pill = Pill::default();
        let id = asked(&mut pill, "Quel créneau ?", "c1");
        pill.enlarge("m1", None);
        settled(&mut pill);
        assert_eq!((pill.stack_view(), pill.shown().is_none(), pill.windows()), (None, true, (false, true)));
        pill.step_back();
        settled(&mut pill);
        assert_eq!((pill.meeting.is_none(), front(&pill)), (true, Some(id)));
    }
}
