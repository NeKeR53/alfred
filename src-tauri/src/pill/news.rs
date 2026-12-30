//! Les nouvelles de la pastille (AP-116) : ce qu’un travail de fond annonce, sans que l’utilisateur l’ait demandé à
//! l’instant. Elles sortent seules, sans clic, et sans jamais prendre le clavier.
//!
//! - Une nouvelle se dit [`NEWS_MS`], comptés pendant que l’utilisateur est devant l’écran, et arrêtés sous le pointeur.
//!   Puis elle s’en va ; celle qui demande un geste, ou qu’il a demandé à voir, attend dans la pile (AP-130, `stack.rs`).
//! - Vue ou non, absent compris, une information part au plus tard [`LONGEST`] après son apparition (AP-157). Seule la
//!   voix qui la lit la garde jusqu’à sa fin. Réunies, chaque nouvelle a ses propres [`LONGEST`].
//! - Plusieurs nouvelles qui attendent leur tour se disent ensemble : « 3 nouvelles ». Celles d’un même travail ont un seul contenu :
//!   « 3 mails ».
//! - Elles attendent pendant une dictée, une saisie, une réflexion, une lecture en grand, un appel, un plein écran ou une
//!   réunion écoutée, puis sortent d’elles-mêmes. La pop-up d’une question ne les retient pas : elles se disent dans la
//!   barre, sans la chasser ni la couvrir (AP-150). Un message resté ouvert les retient [`BEHIND_NEWS`].

use std::sync::Mutex;
use std::time::{Duration, Instant};

use super::exchange::Exchange;
use super::questions::{Item, Question};
use super::subject::{self, Reminder};
use super::{activities, contents, news, pill, publish, stage, tell, Passing, Phase, Pill, Report, BRIEF_MS, HEARING_MS, REPLY_MS};
use crate::kernel::state::AppState;

/// La phrase d’une nouvelle reste ce temps sous les yeux de l’utilisateur ; puis sa carte attend.
pub(super) const NEWS_MS: u64 = 5_000;
/// Ni souris ni clavier depuis ce temps : il n’est pas devant l’écran. Lire sans bouger ne compte pas comme une absence.
pub(super) const AWAY: Duration = Duration::from_secs(12);
/// Une nouvelle restée à l’écran en laisse passer une autre après ce temps.
const BEHIND_NEWS: Duration = Duration::from_secs(20);
const BEHIND_READING: Duration = Duration::from_secs(120);
/// Un travail qui montre plus de contenus que cela commence une autre nouvelle.
const MAX_JOINED: usize = super::questions::MAX_SHOWS;
const TICK: Duration = Duration::from_secs(1);

/// Ce qui retient les nouvelles, et depuis quand.
pub(super) type Behind = Option<(String, Instant)>;

/// Vue ou non, une information ne reste pas affichée plus longtemps après son apparition (AP-157).
pub(super) const LONGEST: Duration = Duration::from_secs(30);

/// Le temps qu’une information a passé sous ses yeux, `step` plus tard. `held` : le pointeur est dessus, ou la voix la
/// dit. `away` : il n’est pas là.
pub(super) fn counted(seen: u64, step: u64, held: bool, away: bool) -> u64 {
    if held || away { seen } else { seen + step }
}

/// L’information affichée s’en va-t-elle ? Vue `seen` sur les `wait` qu’il lui faut, là depuis `age`. La voix qui la lit
/// (`voiced`) la garde jusqu’à sa fin.
pub(super) fn leaves(seen: u64, wait: u64, age: Duration, voiced: bool) -> bool {
    !voiced && (seen >= wait || age >= LONGEST)
}

impl Pill {
    /// L’information à l’écran est apparue, à `now` si elle est nouvelle. Rend quand la plus ancienne de celles qu’elle
    /// réunit est apparue.
    pub(super) fn appeared(&mut self, now: Instant) -> Instant {
        let ids: Vec<String> = match &self.phase {
            Phase::Report { report } if report.members.is_empty() => vec![report.stamp.id.clone()],
            Phase::Report { report } => report.members.iter().map(|one| one.stamp.id.clone()).collect(),
            _ => Vec::new(),
        };
        let known: Vec<String> = self.news().into_iter().map(|report| report.stamp.id.clone()).collect();
        self.appeared.retain(|id, _| known.contains(id));
        ids.into_iter().map(|id| *self.appeared.entry(id).or_insert(now)).min().unwrap_or(now)
    }

    /// Son temps est passé. Réunie à de plus récentes, seule la nouvelle arrivée au bout s’en va ; les autres gardent le
    /// reste du leur.
    pub(super) fn expire(&mut self, what: Passing, now: Instant) {
        let group = matches!(&self.phase, Phase::Report { report } if !report.members.is_empty());
        let old = |id: &str| self.appeared.get(id).is_some_and(|at| now.duration_since(*at) >= LONGEST);
        if !group || !matches!(&self.phase, Phase::Report { report } if report.members.iter().any(|one| old(&one.stamp.id))) {
            return self.pass(what);
        }
        let Phase::Report { report } = std::mem::take(&mut self.phase) else { return };
        let (gone, left): (Vec<_>, Vec<_>) = report.members.into_iter().partition(|one| self.appeared.get(&one.stamp.id).is_some_and(|at| now.duration_since(*at) >= LONGEST));
        self.contents.retain(|known| Some(&known.question.id) != report.content.as_ref());
        for one in gone {
            self.keep(Phase::Report { report: one });
        }
        if let Some(report) = self.together(left) {
            self.phase = Phase::Report { report: Report { said: true, ..report } };
        }
    }

    /// Ce qu’un travail de fond a à dire (AP-51) : aucune nouvelle n’en efface une autre.
    /// Dans la pile ouverte, sa carte suffit.
    pub(super) fn told(&mut self, mut report: Report) {
        report.turn = report.turn.take().or_else(|| self.turns.announcing.clone());
        report.settled |= self.closing_loop;
        if self.stack.open && report.keeps() {
            self.keep(Phase::Report { report });
        } else {
            self.reports.push_back(report);
        }
    }

    /// Un contenu est annoncé : la nouvelle suivante s’y ajoute.
    fn keeps_news(&self) -> bool {
        matches!(&self.phase, Phase::Report { report } if report.content.is_some() && !report.asks)
    }

    /// La pastille peut-elle dire une nouvelle, tout de suite ?
    fn lets_news(&self) -> bool {
        // La pile ouverte, la barre porte son compte : une information attend qu’elle se replie.
        // Une pop-up sortie d’elle-même laisse la barre à ses nouvelles ; une pile qu’il parcourt les garde.
        if self.preview.is_some() || self.done.is_some() || (self.stack.open && !self.stack_popped()) {
            return false;
        }
        match self.phase {
            Phase::Closed => !self.reports.is_empty(),
            _ => self.keeps_news() && self.reports.iter().any(|report| !report.asks),
        }
    }

    /// Pastille libre : ce qui attend paraît. `true` : quelque chose a paru.
    pub(super) fn next_report(&mut self) -> bool {
        let free = self.lets_news();
        if free {
            self.show_news();
        }
        free
    }

    /// Ce que l’utilisateur attendait lui-même paraît, même pendant un appel ou un plein écran.
    fn next_wanted(&mut self) -> bool {
        let Some(rank) = self.reports.iter().position(|report| report.wanted).filter(|_| self.lets_news()) else { return false };
        if let Some(report) = self.reports.remove(rank) {
            self.set_news_aside();
            self.show_report(report);
        }
        true
    }

    /// Un compte rendu qui finit par une question paraît seul ; les autres, ensemble.
    fn show_news(&mut self) {
        // Celle à l’écran n’a pas fini son temps : elle se dit avec les suivantes, aucune n’est coupée (AP-116).
        match std::mem::take(&mut self.phase) {
            Phase::Report { report } => self.reports.push_front(report),
            other => self.phase = other,
        }
        // La suite d’une réunion ne se dit pas dans la barre : sa carte s’ouvre (AP-147).
        if self.reports.front().is_some_and(|report| report.suite.is_some()) {
            if let Some(report) = self.reports.pop_front() {
                let id = report.stamp.id.clone();
                self.keep(Phase::Report { report: Report { said: true, ..report } });
                if !self.stack_popped() {
                    self.open_stack(Some(id));
                }
            }
            return;
        }
        let alone = |report: &Report| report.asks || report.suite.is_some();
        let report = if self.reports.front().is_some_and(alone) {
            self.reports.pop_front()
        } else {
            let (asks, told): (Vec<_>, Vec<_>) = std::mem::take(&mut self.reports).into_iter().partition(alone);
            self.reports = asks.into();
            self.together(told)
        };
        if let Some(report) = report {
            self.show_report(report);
        }
    }

    fn show_report(&mut self, report: Report) {
        self.generation += 1;
        self.dismissed = None;
        self.asked = None;
        self.exchange = Some(Exchange::of_report(&report));
        self.phase = Phase::Report { report: Report { said: true, ..report } };
        self.remember_content();
    }

    /// Plusieurs nouvelles n’en font qu’une : un titre, une ligne par nouvelle, et leurs contenus à la suite.
    fn together(&mut self, told: Vec<Report>) -> Option<Report> {
        let mut members = Vec::new();
        for report in told {
            if report.members.is_empty() {
                members.push(report);
            } else {
                // Leur contenu commun se refait avec la suivante.
                self.contents.retain(|known| Some(&known.question.id) != report.content.as_ref());
                members.extend(report.members);
            }
        }
        if members.len() < 2 {
            return members.pop();
        }
        let same = |of: fn(&Report) -> Option<&str>| {
            let first = of(&members[0]);
            first.filter(|_| members.iter().all(|report| of(report) == first)).map(str::to_string)
        };
        let conversation = same(|report| Some(&report.conversation)).unwrap_or_else(|| format!("{}{}", tell::AGENT_TARGET, crate::agents::api::ALFRED));
        let agent = same(|report| report.agent.as_ref().map(|agent| agent.id.as_str())).and_then(|_| members[0].agent.clone());
        let count = members.len();
        let title = crate::kernel::i18n::tr(&crate::kernel::i18n::fr(format!("{count} nouvelles")));
        // Le même sujet partout se lit sur la carte ; sinon chaque ligne dit le sien, à la place du nom de l’agent (AP-143).
        let subject = same(|report| report.reminder.as_ref().map(|reminder| reminder.subject.as_str()));
        let text = lines(members.iter().map(|report| match (&report.reminder, &agent, &report.agent) {
            (Some(Reminder { subject: about, .. }), _, _) if subject.is_none() && !subject::opens_with(report.headline(), about) => format!("{about} : {}", report.headline()),
            (None, None, Some(from)) => tell::named(Some(&from.name), report.headline()),
            _ => report.headline().to_string(),
        }));
        let content = members.iter().any(|report| report.content.is_some()).then(|| {
            let mut items = Vec::new();
            for report in &members {
                let known = report.content.as_ref().and_then(|id| self.contents.iter().find(|known| known.question.id == *id));
                match known {
                    Some(known) => items.extend(known.question.items.iter().cloned()),
                    // Une nouvelle simple se lit à sa place, avec les autres.
                    None => items.extend(contents::of_text(&report.conversation, "Alfred", report.headline(), &report.text).items),
                }
            }
            let name = agent.as_ref().map_or("Alfred", |agent: &activities::Worker| agent.name.as_str());
            let held = members.iter().filter_map(|report| report.content.clone()).collect();
            self.hold(contents::of_items(&conversation, name, &title, items), held)
        });
        let failed = members.iter().all(|report| report.failed);
        let wanted = members.iter().any(|report| report.wanted);
        let asked_to_see = members.iter().any(|report| report.asked_to_see);
        Some(Report { title: Some(title), reminder: subject.map(Reminder::of), agent, failed, content, wanted, asked_to_see, members, ..Report::of(&conversation, &text) })
    }

    /// Un travail montre un contenu de plus, et le précédent n’est pas encore ouvert : une seule nouvelle les porte.
    /// Rend l’identifiant du contenu commun.
    pub(super) fn joined(&mut self, run: &str, question: &Question) -> Option<String> {
        let known = self.contents.iter_mut().rev().find(|known| known.run.as_deref() == Some(run))?;
        let id = known.question.id.clone();
        let holds = |report: &Report| report.content.as_ref() == Some(&id);
        let on_screen = matches!(&self.phase, Phase::Report { report } if holds(report));
        let kept = self.unread.iter().position(holds);
        if known.question.items.len() + question.items.len() > MAX_JOINED || !(on_screen || kept.is_some() || self.reports.iter().any(holds)) {
            return None;
        }
        if known.question.question != question.question {
            known.question.question = counted_title(&[&known.question, question]);
        }
        known.question.items.extend(question.items.iter().cloned());
        contents::renumber(&mut known.question.items);
        // Des contenus de plusieurs gestes se parcourent, l’un après l’autre.
        known.question.together = false;
        known.changed();
        let (title, text) = (known.question.question.clone(), lines(known.question.items.iter().map(|item| item.title.clone())));
        // Déjà rangée : elle se redit, avec ce qui s’ajoute. Dans la pile ouverte, sa carte change seulement.
        if let Some(mut report) = kept.filter(|_| !self.stack.open).and_then(|at| self.unread.remove(at)) {
            (report.said, report.stamp.at) = (false, super::now_ms());
            self.appeared.remove(&report.stamp.id);
            self.reports.push_back(report);
        }
        let shown = match &mut self.phase {
            Phase::Report { report } if on_screen => Some(report),
            _ => self.reports.iter_mut().chain(&mut self.unread).find(|report| report.content.as_ref() == Some(&id)),
        };
        if let Some(report) = shown {
            (report.title, report.text) = (Some(title), text);
        }
        Some(id)
    }

    /// Ce travail est fini : plus rien ne s’ajoute à ses nouvelles.
    pub(super) fn work_ended(&mut self, run: &str) {
        for known in self.contents.iter_mut().filter(|known| known.run.as_deref() == Some(run)) {
            known.run = None;
        }
    }

    /// Une dictée, une question ou la ligne des agents prend la place d’une nouvelle. Elle a été dite : elle ne revient
    /// pas (AP-145). Celle qui demande un geste attend dans la pile.
    pub(super) fn set_news_aside(&mut self) {
        match std::mem::take(&mut self.phase) {
            Phase::Report { report } => {
                // Elle était encore sous ses yeux : c’est d’elle qu’il va parler.
                self.exchange = Some(Exchange::of_report(&report));
                self.keep(Phase::Report { report });
            }
            other => self.phase = other,
        }
    }

    /// Ce qui est à l’écran sans fin, et combien de temps cela retient une nouvelle pas encore dite.
    fn stays(&self) -> Option<(String, Duration)> {
        if self.preview.is_some() || self.done.is_some() || !self.reports.iter().any(|report| !report.said) {
            return None;
        }
        match &self.phase {
            Phase::Report { report } if !report.asks => Some((format!("{report:?}"), BEHIND_NEWS)),
            reading @ Phase::Report { .. } => Some((format!("{reading:?}"), BEHIND_READING)),
            reading @ Phase::Reply { .. } if self.opened => Some((format!("{reading:?}"), BEHIND_READING)),
            _ => None,
        }
    }

    /// Une seconde passe : ce qui attend paraît dès que possible. `free` : ni appel, ni plein écran, ni réunion écoutée.
    /// `pointed` : la souris est sur la pastille, ce qu’elle montre ne change pas sous elle. `true` : l’écran change.
    pub(super) fn let_news(&mut self, free: bool, pointed: bool, now: Instant, behind: &mut Behind) -> bool {
        if pointed {
            *behind = None;
            return self.phase == Phase::Closed && self.shown().is_none() && if free { self.next_report() } else { self.next_wanted() };
        }
        if !free {
            *behind = None;
            return self.next_wanted();
        }
        if self.next_report() {
            *behind = None;
            return true;
        }
        let Some((what, wait)) = self.stays() else {
            *behind = None;
            return false;
        };
        match behind {
            Some((known, since)) if *known == what => {
                if now.duration_since(*since) < wait {
                    return false;
                }
            }
            _ => {
                *behind = Some((what, now));
                return false;
            }
        }
        *behind = None;
        // Ce qui était là revient après, ou se retrouve d’un clic ; une question garde sa carte.
        match std::mem::take(&mut self.phase) {
            Phase::Closed => {}
            Phase::Report { report } => self.reports.push_back(report),
            Phase::Reply { text, reminder } => self.recent = Some((text, reminder, now)),
            other => self.keep(other),
        }
        self.opened = false;
        // Les nouvelles pas encore dites d’abord.
        let (said, fresh): (Vec<_>, Vec<_>) = std::mem::take(&mut self.reports).into_iter().partition(|report| report.said);
        self.reports = fresh.into_iter().chain(said).collect();
        self.show_news();
        true
    }

    /// Une nouvelle attend de paraître, ou devrait être à l’écran.
    fn has_news(&self) -> bool {
        !self.reports.is_empty() || matches!(self.phase, Phase::Report { .. })
    }
}

impl Report {
    /// Ce qu’elle dit en une ligne.
    fn headline(&self) -> &str {
        self.title.as_deref().unwrap_or_else(|| self.text.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or_default())
    }
}

fn lines(of: impl Iterator<Item = String>) -> String {
    of.map(|line| format!("- {line}")).collect::<Vec<_>>().join("\n")
}

/// « 3 mails », si chacun en est un, d’après son titre ou celui de la carte qui le montrait ; sinon « 3 contenus ».
fn counted_title(questions: &[&Question]) -> String {
    const KINDS: &[(&str, &[&str])] = &[
        ("mail", &["mail", "mails", "e-mail", "email", "courriel", "correo"]),
        ("ticket", &["ticket", "tickets"]),
        ("message", &["message", "messages", "nachricht", "mensaje", "messaggio"]),
        ("document", &["document", "documents", "dokument", "documento"]),
        ("image", &["image", "images", "photo", "bild", "foto", "imagen", "immagine"]),
    ];
    let named = |word: &str| {
        let word = word.trim_matches(|sign: char| !sign.is_alphanumeric()).to_lowercase();
        KINDS.iter().find(|(_, words)| words.contains(&word.as_str())).map(|(kind, _)| *kind)
    };
    let kinds: Vec<Option<&str>> = questions
        .iter()
        .flat_map(|question| {
            let shown = question.question.split_whitespace().find_map(named);
            question.items.iter().map(move |item: &Item| item.title.split_whitespace().next().and_then(named).or(shown))
        })
        .collect();
    let count = kinds.len();
    let same = kinds[0].filter(|_| kinds.iter().all(|kind| *kind == kinds[0]));
    let title = match same {
        Some("mail") => crate::kernel::i18n::fr(format!("{count} mails")),
        Some("ticket") => crate::kernel::i18n::fr(format!("{count} tickets")),
        Some("message") => crate::kernel::i18n::fr(format!("{count} messages")),
        Some("document") => crate::kernel::i18n::fr(format!("{count} documents")),
        Some("image") => crate::kernel::i18n::fr(format!("{count} images")),
        _ => crate::kernel::i18n::fr(format!("{count} contenus")),
    };
    crate::kernel::i18n::tr(&title)
}

/// Un appel, une réunion écoutée ou un plein écran : une nouvelle attend la fin, sans se perdre.
pub(super) async fn may_come() -> bool {
    !super::ties::in_call().await
        && !crate::kernel::state::AppState::running().is_some_and(|state| state.port::<dyn crate::meetings::api::Recording>().recording())
        && !tokio::task::spawn_blocking(stage::full_screen).await.unwrap_or(false)
}

/// Fait sortir ce qui attend, sans clic : une seule tâche, tant qu’il reste une nouvelle à montrer.
pub(super) fn release(state: &AppState) {
    static RUNNING: Mutex<bool> = Mutex::new(false);
    let running = || RUNNING.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if !pill().has_news() {
        return;
    }
    // Sans fenêtre (tests), rien n’occupe l’écran.
    if super::APP.get().is_none() {
        if pill().next_report() {
            publish(state, false);
        }
        return;
    }
    if std::mem::replace(&mut *running(), true) {
        return;
    }
    super::background(async move {
        let mut behind = None;
        let mut unseen = 0;
        loop {
            let Some(state) = super::shared() else { break };
            let free = may_come().await;
            let changed = pill().let_news(free, stage::pointed_at(), Instant::now(), &mut behind);
            // La fenêtre n’a pas pu se poser (barre illisible) : elle se redemande.
            unseen = if !stage::shown() && matches!(pill().phase, Phase::Report { .. }) { unseen + 1 } else { 0 };
            if changed || unseen > 0 && unseen % 5 == 0 {
                publish(&state, false);
            }
            {
                // Sous le verrou : une nouvelle arrivée ici est vue, ou relance la tâche.
                let mut running = running();
                let pill = pill();
                if pill.reports.is_empty() && (stage::shown() || !pill.has_news()) {
                    *running = false;
                    return;
                }
            }
            tokio::time::sleep(TICK).await;
        }
        *running() = false;
    });
}

impl Pill {
    /// Ce qui passe tout seul, et combien de temps. Ouvert d’un clic, ou en attente d’une réponse : il reste. Une
    /// question ne passe jamais : elle reste dans sa pop-up jusqu’à un geste (AP-150).
    pub(super) fn passing(&self) -> Option<(Passing, u64)> {
        if self.done.is_some() {
            return Some((Passing::Done, BRIEF_MS));
        }
        if self.hearing().is_some() {
            return self.hearing_passes().then_some((Passing::Hearing, HEARING_MS));
        }
        match &self.phase {
            _ if self.opened => None,
            Phase::Reply { .. } => Some((Passing::Message, REPLY_MS)),
            Phase::Report { .. } | Phase::Failed { .. } => Some((Passing::News, news::NEWS_MS)),
            Phase::Confirmed { undo: None, .. } => Some((Passing::Message, BRIEF_MS)),
            Phase::Closed => self.sent().filter(|sent| !sent.told && !sent.to.is_empty()).map(|_| (Passing::Sent, BRIEF_MS)),
            _ => None,
        }
    }

    /// Le temps de lecture est passé : une question, une nouvelle ou une panne attend dans la pile, une réponse se retrouve
    /// d’un clic.
    pub(super) fn pass(&mut self, what: Passing) {
        match what {
            Passing::Done => self.done = None,
            Passing::Hearing => self.heard(),
            Passing::Sent => {
                if let Some(sent) = self.sent.as_mut() {
                    sent.told = true;
                }
            }
            Passing::Message | Passing::News => match std::mem::take(&mut self.phase) {
                Phase::Reply { text, reminder } => self.recent = Some((text, reminder, std::time::Instant::now())),
                news @ (Phase::Report { .. } | Phase::Failed { .. }) => self.keep(news),
                _ => {}
            },
        }
    }

    /// Ce qui demande un geste attend dans la pile, sans limite. Le reste a été dit : il s’en va de l’écran (AP-145) et se
    /// retrouve dans la pile (AP-167). Celles dites ensemble se séparent : une carte chacune.
    pub(super) fn keep(&mut self, news: Phase) {
        match news {
            Phase::Report { report } if report.members.is_empty() => self.file(report),
            Phase::Report { report } => {
                self.contents.retain(|known| Some(&known.question.id) != report.content.as_ref());
                for one in report.members {
                    self.file(one);
                }
            }
            Phase::Failed { message, conversation } => {
                self.unread.push_back(Report { failed: true, ..Report::of(&conversation.unwrap_or_default(), &message) });
            }
            _ => {}
        }
    }

    pub(super) fn says_news(&self) -> bool {
        matches!(self.phase, Phase::Report { .. } | Phase::Failed { .. })
    }

    /// Clic sur la phrase : la pile s’ouvre sur sa carte. Sans carte, le texte entier s’ouvre en grand ; une phrase
    /// qui dit déjà tout s’efface.
    pub(super) fn open_said(&mut self) {
        match std::mem::take(&mut self.phase) {
            Phase::Report { report } if !report.keeps() => self.open_said_text(report),
            news => {
                self.keep(news);
                let front = self.unread.back().map(|report| report.stamp.id.clone());
                self.open_stack(front);
                self.uncover_stack();
            }
        }
    }

    /// Le texte d’une information en grand : sa carte suit la vue, et se retrouve à la fermeture.
    fn open_said_text(&mut self, report: Report) {
        self.open_text(report.clone());
        let opened = self.preview.as_ref().map(|(question, _)| question.clone());
        match self.opening.as_mut().filter(|opening| Some(&opening.question.id) == opened.as_ref()) {
            Some(opening) => {
                if opening.news.is_empty() && opening.kept.is_empty() {
                    opening.news.push(Report { content: opened, ..report });
                }
            }
            // La phrase disait déjà tout.
            None => self.keep(Phase::Report { report }),
        }
    }

    /// La conversation dont il est question : la nouvelle dite, sinon la question montrée ; vide : celle de la pastille.
    pub(super) fn current_conversation(&self) -> String {
        let told = self.news().first().map(|report| report.conversation.clone());
        told.or_else(|| self.shown().map(|question| question.conversation.clone())).unwrap_or_default()
    }

    /// Le contenu de cette carte n’est plus gardé : son texte, entier, s’il dépasse la carte.
    pub(super) fn open_gone(&mut self, content: &str) {
        let report = self.all_news().find(|report| report.content.as_deref() == Some(content)).cloned();
        if let Some(report) = report {
            self.open_text(Report { content: None, ..report });
        }
    }

    /// Le texte entier d’une nouvelle, au centre, même court : sa carte n’en montre que trois lignes (AP-155).
    pub(super) fn open_news(&mut self, id: &str) {
        let Some(report) = self.all_news().find(|report| report.stamp.id == id).cloned() else { return };
        if report.content.is_some() || contents::is_long(&report.text) {
            return self.open_text(report);
        }
        let agent = report.agent.as_ref().map_or("Alfred", |agent| agent.name.as_str());
        let title = report.reminder.as_ref().map(|reminder| reminder.subject.clone()).or_else(|| report.title.clone()).unwrap_or_else(|| crate::kernel::i18n::tr("Réponse"));
        let content = Some(self.announce(contents::of_text(&report.conversation, agent, &title, &report.text), false));
        self.open_text(Report { content, ..report });
    }

    fn open_text(&mut self, report: Report) {
        let title = report.reminder.as_ref().map(|reminder| reminder.subject.clone()).or_else(|| report.title.clone()).unwrap_or_else(|| crate::kernel::i18n::tr("Réponse"));
        let agent = report.agent.as_ref().map(|agent| agent.name.as_str());
        let id = report.content.clone().or_else(|| self.announce_text(&report.conversation, agent, &title, &report.text));
        let Some(question) = id.and_then(|id| self.contents.iter().find(|known| known.question.id == id)).map(|known| known.question.clone()) else { return };
        self.link(&report.stamp.id, &question.id);
        self.open_content(question);
    }

    /// Cette nouvelle se lit dans ce contenu : lue au centre, sa carte quitte la pile (AP-162).
    pub(super) fn link(&mut self, news: &str, content: &str) {
        let shown = match &mut self.phase {
            Phase::Report { report } => Some(report),
            _ => None,
        };
        let later = self.later.iter_mut().map(|seen| &mut seen.report);
        let opening = self.opening.iter_mut().flat_map(|opening| &mut opening.news);
        for report in shown.into_iter().chain(&mut self.unread).chain(&mut self.reports).chain(later).chain(opening) {
            if report.stamp.id == news {
                report.content = Some(content.to_string());
            }
            for one in report.members.iter_mut().filter(|one| one.stamp.id == news) {
                one.content = Some(content.to_string());
            }
        }
    }

    /// L’utilisateur regarde cette conversation dans Alfred : ses nouvelles sont lues.
    pub(super) fn seen(&mut self, conversation: &str, agent: Option<&str>) -> bool {
        let read = |known: &str| known == conversation || (agent.is_some() && known.strip_prefix(tell::AGENT_TARGET) == agent);
        // Un contenu à ouvrir n’est pas dans le fil : il attend un geste, ici et dans la cloche.
        let read: Vec<String> = self.news().into_iter().filter(|report| report.content.is_none() && read(&report.conversation)).map(|report| report.stamp.id.clone()).collect();
        for id in &read {
            self.read_news(id);
        }
        // Lue dans son fil, une carte sans contenu ne se retrouve plus.
        let before = self.later.len();
        self.later.retain(|kept| kept.report.content.is_some() || !(kept.report.conversation == conversation || (agent.is_some() && kept.report.conversation.strip_prefix(tell::AGENT_TARGET) == agent)));
        !read.is_empty() || before != self.later.len()
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{json, Value};

    use super::super::questions;
    use super::*;

    /// Un mail qu’il a demandé à voir : seul un contenu de ce genre fait une carte (AP-145).
    fn mail(pill: &mut Pill, run: &str, title: &str) -> String {
        let question = contents::of_text("agent:mails", "Mails", title, "Bonjour,\n\nLe devis est prêt.");
        pill.joined(run, &question).unwrap_or_else(|| {
            let id = pill.announce_from(run, question);
            pill.told(Report { title: Some(title.into()), content: Some(id.clone()), asked_to_see: true, ..Report::of("agent:mails", "") });
            id
        })
    }

    fn fact(pill: &mut Pill, title: &str) {
        pill.told(Report { title: Some(title.into()), asked_to_see: true, ..Report::of("agent:veille", "Rien d’urgent.") });
    }

    fn asked(args: Value) -> Question {
        questions::parse(&args, "c1", "Alfred", 0).unwrap()
    }

    fn title(pill: &Pill) -> Option<&str> {
        match &pill.phase {
            Phase::Report { report } => report.title.as_deref(),
            _ => None,
        }
    }

    /// Le temps passe, seconde par seconde, jusqu’à ce que l’écran change ; `None` : rien n’a changé.
    fn after(pill: &mut Pill, seconds: u64, free: bool, pointed: bool) -> Option<u64> {
        let start = Instant::now();
        let mut behind = None;
        (0..=seconds).find(|second| pill.let_news(free, pointed, start + Duration::from_secs(*second), &mut behind))
    }

    /// Un contenu se dit comme une nouvelle simple, et ne s’ouvre jamais seul : sa carte l’attend.
    #[test]
    fn a_content_waits_until_it_is_opened_or_closed() {
        let mut pill = Pill::default();
        let id = mail(&mut pill, "p1", "Mail de Paul");
        assert!(pill.next_report());
        assert_eq!((title(&pill), pill.passing(), pill.windows().0), (Some("Mail de Paul"), Some((Passing::News, NEWS_MS)), true));
        assert_eq!(pill.preview, None, "jamais ouvert seul");
        // Dire « montre », ou « Ouvrir », la prend ; « Fermer » aussi.
        let question = pill.contents[0].question.clone();
        pill.open_content(question);
        assert!(pill.preview.as_ref().is_some_and(|(shown, _)| *shown == id) && pill.phase == Phase::Closed && !pill.has_news());
        assert_eq!(pill.count(), 0);
        let mut pill = Pill::default();
        mail(&mut pill, "p1", "Mail de Paul");
        pill.next_report();
        pill.pass(Passing::News);
        // Un second mail du même travail : la carte rangée se redit, avec les deux.
        mail(&mut pill, "p1", "Mail de Claire");
        assert!(pill.unread.is_empty() && pill.next_report());
        assert_eq!((title(&pill), pill.count()), (Some("2 mails"), 1));
        // Dans la pile ouverte, elle change sur place.
        pill.press();
        mail(&mut pill, "p1", "Mail de Léa");
        assert_eq!((pill.reports.len(), pill.news()[0].title.as_deref()), (0, Some("3 mails")));
    }

    /// Cinq secondes sous ses yeux : le pointeur et une absence arrêtent le compte, sans le remettre à zéro.
    #[test]
    fn a_simple_news_counts_only_the_time_it_is_seen() {
        assert_eq!(counted(3_000, 250, false, false), 3_250);
        assert_eq!(counted(3_000, 250, true, false), 3_000);
        // AP-157 : l’absence ne remet plus rien à zéro, sinon une information restait sans fin.
        assert_eq!(counted(3_000, 250, false, true), 3_000);
        assert_eq!(counted(3_000, 250, true, true), 3_000);
    }

    /// AP-157 : vue cinq secondes, elle part ; sous le pointeur ou en son absence, au plus tard à trente.
    #[test]
    fn an_information_never_outstays_thirty_seconds() {
        // Une seconde après l’autre : quand part-elle ?
        let goes = |held: bool, away: bool, voiced: u64| {
            let mut seen = 0;
            (1..=600).find(|second| {
                let speaking = *second <= voiced;
                seen = counted(seen, 1_000, held || speaking, away);
                leaves(seen, NEWS_MS, Duration::from_secs(*second), speaking)
            })
        };
        assert_eq!(goes(false, false, 0), Some(5), "vue");
        assert_eq!(goes(true, false, 0), Some(30), "sous le pointeur");
        assert_eq!(goes(false, true, 0), Some(30), "absent");
        assert_eq!(goes(false, false, 45), Some(46), "la voix la lit : elle part à sa fin");
    }

    /// Des nouvelles toutes les quatre secondes : chacune a ses trente secondes, une arrivée n’en prolonge aucune.
    #[test]
    fn each_news_of_a_group_has_its_own_thirty_seconds() {
        let (mut pill, start) = (Pill::default(), Instant::now());
        let mut came = std::collections::HashMap::new();
        for second in 0..=120 {
            let now = start + Duration::from_secs(second);
            if second % 4 == 0 {
                mail(&mut pill, &format!("p{second}"), &format!("Nouvelle {second}"));
                came.insert(format!("Nouvelle {second}"), second);
                pill.next_report();
            }
            // Il n’est pas là : rien ne se voit, seul l’âge compte.
            if now.duration_since(pill.appeared(now)) >= LONGEST {
                pill.expire(Passing::News, now);
            }
            if let Phase::Report { report } = &pill.phase {
                for one in if report.members.is_empty() { std::slice::from_ref(report) } else { &report.members } {
                    assert!(second - came[one.headline()] < LONGEST.as_secs(), "{} encore dite à {second} s", one.headline());
                }
            }
        }
        // Ce qu’il a demandé à voir attend dans la pile ; rien de tout cela n’est resté à l’écran.
        assert_eq!(pill.count(), 31);
    }

    /// Une question reste, sans limite : rien ne la fait passer.
    #[test]
    fn a_question_stays_ten_minutes_later() {
        let mut pill = Pill::default();
        pill.enqueue(asked(json!({ "question": "Je réponds à Paul ?", "choices": ["Oui", "Non"] }))).unwrap();
        assert_eq!((after(&mut pill, 600, true, false), pill.passing()), (None, None));
        assert_eq!(pill.view("").question.map(|question| question.question), Some("Je réponds à Paul ?".into()));
    }

    /// Un même passage montre trois mails : une nouvelle, et « Ouvrir » les montre à la suite.
    #[test]
    fn one_work_makes_one_news() {
        let mut pill = Pill::default();
        let id = mail(&mut pill, "p1", "Mail de Paul");
        pill.next_report();
        assert_eq!([mail(&mut pill, "p1", "Mail de Claire"), mail(&mut pill, "p1", "Mail de Léa")], [id.clone(), id.clone()]);
        assert_eq!((title(&pill), pill.reports.len()), (Some("3 mails"), 0));
        assert!(matches!(&pill.phase, Phase::Report { report } if report.text == "- Mail de Paul\n- Mail de Claire\n- Mail de Léa"));
        let question = pill.contents[0].question.clone();
        assert_eq!(question.items.iter().map(|item| item.id.as_str()).collect::<Vec<_>>(), ["1", "2", "3"]);
        pill.open_content(question);
        // Ouverts, le suivant est une autre nouvelle.
        assert_ne!(mail(&mut pill, "p1", "Mail d’Éric"), id);
        pill.close_preview();
        pill.next_report();
        assert_eq!(title(&pill), Some("Mail d’Éric"));
        let counted = |cards: [Value; 2]| counted_title(&cards.map(asked).iter().collect::<Vec<_>>());
        let item = |title: &str| json!({ "title": title, "show": { "label": title, "body": "Bonjour" } });
        assert_eq!(counted([json!({ "question": "Note", "items": [item("Devis")] }), json!({ "question": "Mail de Paul", "items": [item("Planning")] })]), "2 contenus");
        // Le mot est dans la carte, pas dans le titre du contenu ; un premier regroupement le garde.
        assert_eq!(counted([json!({ "question": "2 mails", "items": [item("Devis"), item("Portail")] }), json!({ "question": "Mail de Claire", "items": [item("Planning")] })]), "3 mails");
    }

    /// Deux passages d’une automatisation portent le même nom. Le second fait sa nouvelle : elle se dit et sonne, même si
    /// la première attend encore, et ne remontre pas les anciens mails comme les siens.
    #[test]
    fn the_next_passage_makes_its_own_news() {
        for on_screen in [false, true] {
            let mut pill = Pill::default();
            let first = mail(&mut pill, "matin", "Mail de Paul");
            if on_screen {
                pill.next_report();
            }
            pill.work_ended("soir");
            assert_eq!(mail(&mut pill, "matin", "Mail de Claire"), first, "une autre automatisation a fini");
            pill.work_ended("matin");
            let second = mail(&mut pill, "matin", "Mail de Léa");
            assert_ne!(second, first, "à l’écran : {on_screen}");
            let of = |id: &str| pill.contents.iter().find(|known| known.question.id == id).unwrap().question.items.iter().map(|item| item.title.clone()).collect::<Vec<_>>();
            assert_eq!((of(&first).join(", "), of(&second).join(", ")), ("Mail de Paul, Mail de Claire".into(), "Mail de Léa".into()));
            pill.next_report();
            assert_eq!(title(&pill), Some("2 nouvelles"), "groupées à l’écran, rien ne manque");
        }
    }

    /// Plusieurs travaux : « 3 nouvelles ». Rien ne manque dans la carte ni en grand ; la suivante s’y ajoute.
    #[test]
    fn several_news_wait_as_one() {
        let mut pill = Pill::default();
        mail(&mut pill, "p1", "Mail de Paul");
        fact(&mut pill, "Relevé fait");
        mail(&mut pill, "p2", "Mail de Claire");
        pill.next_report();
        assert_eq!(title(&pill), Some("3 nouvelles"));
        fact(&mut pill, "Sauvegarde faite");
        assert!(pill.next_report() && !pill.next_report());
        assert_eq!((title(&pill), pill.passing()), (Some("4 nouvelles"), Some((Passing::News, NEWS_MS))));
        let Phase::Report { report } = pill.phase.clone() else { panic!() };
        assert_eq!(report.text, "- Mail de Paul\n- Relevé fait\n- Mail de Claire\n- Sauvegarde faite");
        let all = pill.contents.iter().find(|known| Some(&known.question.id) == report.content.as_ref()).unwrap().question.clone();
        assert_eq!(all.items.iter().map(|item| item.title.as_str()).collect::<Vec<_>>(), ["Mail de Paul", "Relevé fait", "Mail de Claire", "Sauvegarde faite"]);
        pill.open_content(all);
        pill.close_preview();
        assert!(!pill.next_report(), "ouvertes, elles ne reviennent pas");
        // Des faits seuls : une carte à lire, qui passe.
        let mut pill = Pill::default();
        fact(&mut pill, "Relevé fait");
        fact(&mut pill, "Sauvegarde faite");
        pill.next_report();
        assert_eq!((title(&pill), pill.passing()), (Some("2 nouvelles"), Some((Passing::News, NEWS_MS))));
    }

    /// Un appel, un plein écran, une réunion écoutée : rien ne sort, puis tout sort ensemble, sans clic.
    #[test]
    fn news_comes_out_alone_after_a_call() {
        let mut pill = Pill::default();
        for name in ["Paul", "Claire", "Léa"] {
            mail(&mut pill, name, &format!("Mail de {name}"));
        }
        assert_eq!(after(&mut pill, 600, false, false), None);
        assert_eq!((after(&mut pill, 1, true, false), title(&pill)), (Some(0), Some("3 nouvelles")));
        // La réponse d’un agent à sa demande n’attend pas la fin de l’appel.
        let mut pill = Pill::default();
        fact(&mut pill, "Relevé fait");
        pill.told(Report { title: Some("Il est 18 h".into()), wanted: true, ..Report::of("c1", "") });
        assert_eq!((after(&mut pill, 1, false, false), title(&pill)), (Some(0), Some("Il est 18 h")));
    }

    /// Une question du 22 décembre, gardée par la base. Après un redémarrage elle est rangée : elle ne ressort jamais
    /// seule, et une pop-up ouverte laisse passer les nouvelles dans la barre.
    #[test]
    fn an_old_question_never_holds_the_news() {
        let old = asked(json!({ "question": "Je publie la page ?", "choices": ["Oui", "Non"] }));
        let kept = || Pill { queue: vec![old.clone()], shelved: std::iter::once(old.id.clone()).collect(), ..Pill::default() };
        let mut pill = kept();
        mail(&mut pill, "p1", "Mail de Paul");
        assert_eq!((after(&mut pill, 0, true, false), title(&pill), pill.view("").question), (Some(0), Some("Mail de Paul"), None));
        pill.close(super::super::Surface::Message);
        assert!(pill.shown().is_none() && pill.view("").stack.is_none() && pill.count() == 1, "rien ne ressort, elle se compte");

        // Une nouvelle question sort, elle : sa pop-up reste, l’information se dit à côté sans la chasser.
        let mut pill = kept();
        pill.enqueue(asked(json!({ "question": "Je réponds à Paul ?", "choices": ["Oui", "Non"] }))).unwrap();
        pill.told(Report { title: Some("Relevé fait".into()), ..Report::of("agent:veille", "Rien d’urgent.") });
        assert_eq!((after(&mut pill, 0, true, false), title(&pill)), (Some(0), Some("Relevé fait")));
        assert_eq!(pill.shown().map(|question| question.question.as_str()), Some("Je réponds à Paul ?"));
        assert_eq!(pill.passing(), Some((Passing::News, NEWS_MS)), "seule la nouvelle passe");
        pill.pass(Passing::News);
        assert_eq!(pill.view("").question.map(|question| question.question), Some("Je réponds à Paul ?".into()));
    }

    /// Un « oui » dit après une nouvelle n’atteint pas une question qu’il vient de ranger.
    #[test]
    fn a_yes_said_to_a_news_does_not_answer_the_question_behind() {
        let mut pill = Pill::default();
        pill.enqueue(asked(json!({ "question": "Je l’envoie ?", "actions": [{ "id": "go", "label": "Envoie", "primary": true }] }))).unwrap();
        pill.fold_stack();
        mail(&mut pill, "p1", "Mail de Paul");
        after(&mut pill, 60, true, false);
        assert_eq!(title(&pill), Some("Mail de Paul"));
        pill.start_listening();
        assert!(matches!(pill.route("oui"), super::super::Effect::Send { conversation: None, .. }));
        assert_eq!(pill.waiting(), 1);
    }

    /// Une réponse rappelée et laissée ouverte retient les nouvelles deux minutes au plus, et se retrouve encore.
    #[test]
    fn an_answer_left_open_gives_way_and_is_kept() {
        let mut pill = Pill { phase: Phase::Reply { text: "Il est 18 h.".into(), reminder: None }, opened: true, ..Pill::default() };
        fact(&mut pill, "Relevé fait");
        assert_eq!((after(&mut pill, 600, true, false), title(&pill)), (Some(BEHIND_READING.as_secs()), Some("Relevé fait")));
        assert!(pill.recent.is_some());
    }

    /// La pile est ouverte : rien ne se dit à côté, la carte s’y ajoute derrière celle qu’il lit.
    #[test]
    fn news_joins_the_open_stack_in_silence() {
        let mut pill = Pill::default();
        fact(&mut pill, "Relevé fait");
        pill.next_report();
        pill.press();
        fact(&mut pill, "Sauvegarde faite");
        assert_eq!((after(&mut pill, 60, true, false), pill.phase.clone(), pill.count()), (None, Phase::Closed, 2));
        let first = pill.news()[1].stamp.id.clone();
        assert_eq!(pill.stack_view().unwrap().front, Some(first));
    }

    /// Une dictée, une saisie, une réflexion ou une lecture en grand : la nouvelle attend, sans limite, puis sort.
    #[test]
    fn news_never_covers_what_the_user_does() {
        let doing: [fn(&mut Pill); 4] = [
            |pill| pill.start_listening(),
            |pill| pill.start_typing(),
            |pill| pill.phase = Phase::Thinking,
            |pill| pill.preview = Some(("q1".into(), "1".into())),
        ];
        for begin in doing {
            let mut pill = Pill::default();
            begin(&mut pill);
            let before = (pill.phase.clone(), pill.preview.clone());
            mail(&mut pill, "p1", "Mail de Paul");
            assert_eq!(after(&mut pill, 600, true, false), None);
            assert_eq!((pill.phase.clone(), pill.preview.clone()), before);
            (pill.phase, pill.preview) = (Phase::Closed, None);
            assert_eq!(after(&mut pill, 1, true, false), Some(0), "elle sort ensuite, sans clic");
        }
    }

    /// Il regarde le fil : une nouvelle simple y est lue ; un contenu à ouvrir l’attend.
    #[test]
    fn looking_at_the_thread_reads_a_simple_news_only() {
        let mut pill = Pill::default();
        fact(&mut pill, "Relevé fait");
        pill.next_report();
        assert!(pill.seen("fil-veille", Some("veille")) && pill.phase == Phase::Closed);
        mail(&mut pill, "p1", "Mail de Paul");
        pill.next_report();
        pill.seen("fil-mails", Some("mails"));
        assert_eq!(title(&pill), Some("Mail de Paul"));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_call_a_full_screen_or_a_meeting_makes_the_news_wait() {
        use crate::voice::elsewhere::tests::{pretend, pretend_call, pretend_quiet, ONE};
        let _one = ONE.lock().await;
        // La réunion qu’un autre essai enregistre occupe aussi l’utilisateur.
        let _recording = crate::meetings::ONE_RECORDING.lock().await;
        pretend_call();
        assert!(!may_come().await);
        pretend(false, false);
        stage::pretend_full_screen(true);
        assert!(!may_come().await);
        stage::pretend_full_screen(false);
        assert!(may_come().await);
        // « Ne pas déranger » peut durer des jours, et un son n’est pas un appel : la carte sort, sans voix.
        pretend_quiet();
        assert!(may_come().await);
        pretend(false, false);
    }
}
