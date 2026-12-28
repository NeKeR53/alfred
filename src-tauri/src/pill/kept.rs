//! « À retrouver » (AP-167) : tout ce qui a attendu l’utilisateur, ou lui a été dit, reste à un seul endroit, la pile
//! près de l’icône, jusqu’à sa décision.
//!
//! - **Ce qui attend** (`unread`, questions) : comme avant, compté sur l’icône.
//! - **À retrouver** ([`Pill::later`]) : derrière, jamais compté, jamais surgi, sans voix. Un contenu dessiné puis fermé
//!   y va (`opened`), une information passée aussi : les [`INFOS`] dernières.
//! - **Durée** (AP-176) : une notification qui n’attend rien de lui quitte la liste après [`keep_ms`] (une heure, ou son
//!   réglage), ouverte ou non. Son contenu reste dans sa conversation. Une question, un accord, une panne ou la suite
//!   d’une réunion restent jusqu’à son geste (×, Suppr, « ferme », « Tout fermer », retrait dans la cloche).
//! - **Redémarrage** : le réglage [`CARDS_SETTING`] garde les cartes, et un tour direct coupé par l’arrêt donne une panne.

use std::collections::HashSet;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::Instant;

use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::opening::{self, Opening};
use super::{activities, contents, now_ms, subject, triage, Phase, Pill, Report, NOT_ASKED};
use crate::error::AppResult;

/// Les cartes gardées d’un lancement à l’autre.
pub(super) const CARDS_SETTING: &str = "pill.cards";
/// Les tours coupés dont la panne a déjà été dite : une seule fois.
const CUT_SETTING: &str = "pill.cut";
const CUT_KEPT: usize = 200;
/// Informations jamais ouvertes gardées « à retrouver ».
const INFOS: usize = 5;
/// Minutes qu’une notification passe dans la liste (AP-176).
pub(crate) const KEEP_SETTING: &str = "notifications.keepMinutes";
const MINUTE_MS: i64 = 60 * 1000;
const KEEP_MINUTES: i64 = 60;
static KEEP_MS: AtomicI64 = AtomicI64::new(KEEP_MINUTES * MINUTE_MS);

fn keep_ms() -> i64 {
    KEEP_MS.load(Ordering::Relaxed)
}

/// La durée réglée ; illisible ou absente, une heure.
pub(super) fn set_keep(value: Option<&Value>) {
    let minutes = value.and_then(Value::as_i64).filter(|minutes| (1..=7 * 24 * 60).contains(minutes)).unwrap_or(KEEP_MINUTES);
    KEEP_MS.store(minutes * MINUTE_MS, Ordering::Relaxed);
}

/// N’attend-elle rien de lui ? Dites ensemble, toutes.
fn is_plain(report: &Report) -> bool {
    if report.members.is_empty() {
        !triage::needs_user(report.kind())
    } else {
        report.members.iter().all(is_plain)
    }
}

/// Une carte « à retrouver ».
#[derive(Debug, Clone, PartialEq)]
pub struct Seen {
    pub report: Report,
    /// Son contenu a été montré : la carte le dit, et elle part seulement quand il l’écarte.
    pub opened: bool,
}

/// Comment la grande vue se ferme.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Exit {
    /// ×, Échap, clic sur l’icône, un autre contenu.
    Closed,
    /// Un lien suivi, ou une page qui n’a rien montré : la carte attend de nouveau, comptée.
    Waits,
}

/// Une carte, telle que la base la garde.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Saved {
    conversation: String,
    text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    subject: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    request: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    agent: Option<activities::Worker>,
    #[serde(default)]
    failed: bool,
    #[serde(default)]
    asks: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    content: Option<String>,
    #[serde(default)]
    asked_to_see: bool,
    at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    turn: Option<String>,
    /// Absent : elle attend. Sinon « à retrouver », et si son contenu a été montré.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    opened: Option<bool>,
}

impl Saved {
    fn of(report: &Report, opened: Option<bool>) -> Self {
        Self {
            conversation: report.conversation.clone(),
            text: report.text.clone(),
            subject: report.reminder.as_ref().map(|reminder| reminder.subject.clone()),
            request: report.reminder.as_ref().and_then(|reminder| reminder.request.clone()),
            title: report.title.clone(),
            agent: report.agent.clone(),
            failed: report.failed,
            asks: report.asks,
            content: report.content.clone(),
            asked_to_see: report.asked_to_see,
            at: report.stamp.at,
            turn: report.turn.clone(),
            opened,
        }
    }

    /// Un nouveau numéro, l’heure d’origine. Elle a été dite : rien ne surgit.
    fn report(self) -> Report {
        let reminder = self.subject.map(|subject| subject::Reminder { subject, request: self.request });
        let mut report = Report {
            reminder,
            title: self.title,
            agent: self.agent,
            failed: self.failed,
            asks: self.asks,
            content: self.content,
            asked_to_see: self.asked_to_see,
            turn: self.turn,
            said: true,
            ..Report::of(&self.conversation, &self.text)
        };
        report.stamp.at = self.at;
        report
    }
}

/// Deux cartes d’un même contenu, ou la même carte.
fn same(a: &Report, b: &Report) -> bool {
    (a.content.is_some() && a.content == b.content) || a.stamp.id == b.stamp.id
}

/// Dites ensemble (« 3 nouvelles »), elles se séparent.
fn split(report: Report) -> Vec<Report> {
    if report.members.is_empty() {
        vec![report]
    } else {
        report.members
    }
}

/// Ce que devient ce qu’une grande vue ouverte retient : ce qui attend, et ce qui est « à retrouver ».
fn outcome(opening: &Opening, exit: Exit) -> (Vec<Report>, Vec<Seen>) {
    let news = opening.news.iter().cloned().flat_map(split);
    // Pas dessinée : tout revient d’où il vient.
    if exit == Exit::Closed && !opening.drawn {
        return (news.collect(), opening.kept.clone());
    }
    let mut all: Vec<Report> = news.chain(opening.kept.iter().map(|seen| seen.report.clone())).collect();
    if all.is_empty() {
        all.push(opening::report_of(&opening.question));
    }
    for report in &mut all {
        report.said = true;
    }
    if exit == Exit::Waits {
        for report in &mut all {
            report.asked_to_see = true;
        }
        return (all, Vec::new());
    }
    let (wait, seen): (Vec<_>, Vec<_>) = all.into_iter().partition(|report| triage::needs_user(report.kind()));
    (wait, seen.into_iter().map(|report| Seen { report, opened: true }).collect())
}

impl Pill {
    /// La grande vue se ferme : ce qu’elle retenait retrouve sa place.
    pub(super) fn leave_view(&mut self, exit: Exit) {
        let Some(opening) = self.opening.take() else { return };
        let (wait, seen) = outcome(&opening, exit);
        for report in wait {
            self.file(report);
        }
        for Seen { report, opened } in seen {
            if opened {
                self.returned = Some(Instant::now());
            }
            self.put_later(report, opened);
        }
    }

    /// Une nouvelle quitte l’écran : elle attend si elle demande un geste ou s’il l’a demandée, sinon elle se retrouve.
    pub(super) fn file(&mut self, report: Report) {
        // La suite d’une question répondue ne se garde pas (AP-182) : la conversation l’a.
        if report.is_over() {
            return;
        }
        if !report.keeps() {
            return self.put_later(report, false);
        }
        self.later.retain(|seen| !same(&seen.report, &report));
        if report.content.is_some() {
            self.unread.retain(|known| known.content != report.content);
        }
        self.unread.push_back(report);
    }

    pub(super) fn put_later(&mut self, report: Report, opened: bool) {
        if report.is_over() {
            return;
        }
        // Elle attend encore : une seule carte par contenu.
        if report.content.is_some() && self.news().into_iter().any(|known| known.content == report.content) {
            return;
        }
        self.later.retain(|seen| !same(&seen.report, &report));
        self.later.push_back(Seen { report, opened });
        self.prune_later();
    }

    /// Ce qui n’attend rien quitte la liste après [`keep_ms`] ; une information jamais ouverte, aussi au-delà de
    /// [`INFOS`]. La carte qu’il a sous les yeux attend qu’il la quitte.
    pub(super) fn prune_later(&mut self) {
        let oldest = now_ms() - keep_ms();
        let read = self.card_read();
        let stays = |report: &Report| !is_plain(report) || report.stamp.at > oldest || read.as_ref() == Some(&report.stamp.id);
        self.unread.retain(|report| stays(report));
        self.later.retain(|seen| stays(&seen.report));
        while self.later.iter().filter(|seen| !seen.opened).count() > INFOS {
            let first = self.later.iter().enumerate().filter(|(_, seen)| !seen.opened).min_by_key(|(_, seen)| seen.report.stamp.at).map(|(at, _)| at);
            let Some(at) = first else { break };
            self.later.remove(at);
        }
    }

    /// Quand la prochaine notification quittera la liste.
    pub(super) fn next_leaving(&self) -> Option<i64> {
        let waiting = self.unread.iter().chain(self.later.iter().map(|seen| &seen.report));
        waiting.filter(|report| is_plain(report)).map(|report| report.stamp.at + keep_ms()).min()
    }

    /// « À retrouver », la plus récente d’abord.
    pub(super) fn later_cards(&self) -> Vec<&Seen> {
        let mut later: Vec<&Seen> = self.later.iter().rev().collect();
        later.sort_by_key(|seen| std::cmp::Reverse(seen.report.stamp.at));
        later
    }

    /// Les nouvelles qui attendent, puis celles à retrouver.
    pub(super) fn all_news(&self) -> impl Iterator<Item = &Report> {
        self.news().into_iter().chain(self.later.iter().map(|seen| &seen.report))
    }

    /// Les cartes « à retrouver » que porte ce contenu, sorties de la liste.
    pub(super) fn take_later_content(&mut self, id: &str) -> Vec<Seen> {
        let held = self.held(id);
        let (taken, left): (Vec<_>, Vec<_>) = std::mem::take(&mut self.later)
            .into_iter()
            .partition(|seen| seen.report.content.as_deref().is_some_and(|known| known == id || held.iter().any(|one| one == known)));
        self.later = left.into();
        taken
    }

    /// Il l’écarte : où qu’elle soit, elle s’en va, lue.
    pub(super) fn dismiss_news(&mut self, id: &str) {
        if let Some(report) = self.take_news(id) {
            if let Some(content) = report.content.clone() {
                self.take_later_content(&content);
            }
            return self.told_read(report);
        }
        let Some(at) = self.later.iter().position(|seen| seen.report.stamp.id == id) else { return };
        if let Some(seen) = self.later.remove(at) {
            self.told_read(seen.report);
        }
    }

    /// Ce qu’il a ouvert d’un mot (une réunion) quitte ce qui attend, sans se perdre.
    pub(super) fn open_elsewhere(&mut self, conversation: &str) {
        let mut opened = Vec::new();
        for waiting in [&mut self.unread, &mut self.reports] {
            let (gone, left): (Vec<_>, Vec<_>) = std::mem::take(waiting).into_iter().partition(|report| report.conversation == conversation);
            opened.extend(gone);
            waiting.extend(left);
        }
        for report in opened {
            self.put_later(report, true);
        }
    }

    /// La pile s’ouvre sur ce qu’il y a : sans rien qui attende, plusieurs cartes se montrent en liste.
    pub(super) fn open_kept(&mut self) {
        self.open_stack(None);
        if self.count() == 0 && self.cards().len() > 1 {
            self.list_stack(true);
        }
    }

    /// Rien à montrer dans la pile, ni à attendre.
    pub(super) fn holds_nothing(&self) -> bool {
        self.count() == 0 && self.later.is_empty()
    }

    /// Les contenus qu’une carte, ou la grande vue, tient encore : ils restent en mémoire et dans la base.
    pub(super) fn carded(&self) -> HashSet<String> {
        let opening = self.opening.iter().flat_map(|opening| opening.news.iter().chain(opening.kept.iter().map(|seen| &seen.report)));
        let shown = self.opening.iter().filter(|opening| opening.drawn).map(|opening| opening.question.id.clone());
        self.all_news()
            .chain(opening)
            .chain(self.closing_reports())
            .flat_map(|report| std::iter::once(report).chain(&report.members))
            .filter_map(|report| report.content.clone())
            .chain(shown)
            .collect()
    }

    /// Les cartes à garder. La suite d’une réunion revient d’elle-même (`followup.rs`).
    pub(super) fn saved_cards(&self) -> Value {
        let mut saved: Vec<Saved> = Vec::new();
        let said = match &self.phase {
            Phase::Report { report } => Some(report),
            _ => None,
        };
        let waiting = self.unread.iter().chain(&self.reports).chain(said).cloned().flat_map(split);
        let (opening, shown) = self.opening.as_ref().map(|opening| outcome(opening, Exit::Closed)).unwrap_or_default();
        for report in waiting.chain(opening).filter(|report| report.suite.is_none() && !report.is_over()) {
            saved.push(Saved::of(&report, (!report.keeps()).then_some(false)));
        }
        saved.extend(self.later.iter().chain(&shown).filter(|seen| !seen.report.is_over()).map(|seen| Saved::of(&seen.report, Some(seen.opened))));
        json!(saved)
    }

    fn restore_cards(&mut self, db: &rusqlite::Connection, saved: Vec<Saved>) -> AppResult<()> {
        db.execute("UPDATE pill_contents SET card = 0 WHERE card = 1", [])?;
        for one in saved {
            let opened = one.opened;
            let report = one.report();
            let content = report.content.clone().filter(|id| !self.holds_content(id));
            let stored = match &content {
                Some(id) => {
                    db.execute("UPDATE pill_contents SET card = 1 WHERE id = ?1", params![id])?;
                    contents::stored_in(db, id)?
                }
                None => None,
            };
            if content.is_some() && stored.is_none() && report.text.is_empty() {
                continue;
            }
            match opened {
                None if report.keeps() => self.unread.push_back(report),
                opened => self.put_later(report, opened.unwrap_or(false)),
            }
            if let Some((question, read)) = stored {
                self.hold_stored(question, read);
            }
        }
        Ok(())
    }
}

/// Au lancement : les cartes reviennent, sans rien faire surgir. Sans réglage (première ouverture après la mise à jour),
/// ou illisible, la reprise d’avant : les contenus demandés et jamais ouverts.
pub(super) fn restore(db: &rusqlite::Connection, pill: &mut Pill) -> AppResult<()> {
    // Une suite peut arriver après le redémarrage (AP-182).
    let marks = crate::app_db::get_setting(db, super::settled::SETTING)?.and_then(|value| serde_json::from_value(value).ok());
    pill.restore_settled(marks.unwrap_or_default());
    let text: Option<String> = db.query_row("SELECT value FROM settings WHERE key = ?1", params![CARDS_SETTING], |row| row.get(0)).optional()?;
    match text.map(|text| serde_json::from_str::<Vec<Saved>>(&text)) {
        Some(Ok(saved)) => pill.restore_cards(db, saved),
        Some(Err(error)) => {
            log::warn!("Cartes de la pastille illisibles : {error}");
            contents::restore(db, pill)
        }
        None => contents::restore(db, pill),
    }
}

/// Une panne pour chaque tour direct que l’arrêt a coupé : il était « en cours » dans la base. Ni un passage
/// d’automatisation, ni un délégué, que sa coordinatrice reprend. Une seule fois.
pub(super) fn cut_turns(db: &rusqlite::Connection) -> AppResult<Vec<Report>> {
    let space = crate::app_db::get_setting(db, "space.last")?.and_then(|value| value.as_str().map(str::to_string)).unwrap_or_default();
    let mut statement = db.prepare(
        "SELECT id, header, data FROM conversations WHERE space = ?1 AND header IS NOT NULL AND json_extract(header, '$.lastStatus') = 'running' ORDER BY updated_at",
    )?;
    let rows: Vec<(String, String, String)> = statement.query_map(params![space], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?.collect::<Result<_, _>>()?;
    let mut told: Vec<String> = crate::app_db::get_setting(db, CUT_SETTING)?.and_then(|value| serde_json::from_value(value).ok()).unwrap_or_default();
    let before = told.len();
    let mut cards = Vec::new();
    for (id, header, data) in rows {
        let (Ok(header), Ok(data)) = (serde_json::from_str::<Value>(&header), serde_json::from_str::<Value>(&data)) else { continue };
        if id.starts_with("auto-") || header["archived"] == json!(true) || !header["parent"].is_null() {
            continue;
        }
        let Some(turn) = data["turns"].as_array().and_then(|turns| turns.last()).filter(|turn| turn["status"] == "running") else { continue };
        let Some(turn_id) = turn["id"].as_str().filter(|id| !NOT_ASKED.iter().any(|start| id.starts_with(start))) else { continue };
        let key = format!("{id} {turn_id}");
        if told.contains(&key) {
            continue;
        }
        told.push(key);
        let asked = turn["user"]["text"].as_str().unwrap_or_default();
        let reminder = subject::clean(asked).map(|subject| subject::Reminder { subject, request: subject::clean_request(asked) });
        cards.push(Report {
            failed: true,
            said: true,
            title: Some(crate::i18n::tr("Travail arrêté par le redémarrage")),
            reminder,
            turn: Some(turn_id.to_string()),
            ..Report::of(&id, &crate::i18n::tr("Alfred s’est arrêté pendant ce travail."))
        });
    }
    if told.len() != before {
        told.drain(..told.len().saturating_sub(CUT_KEPT));
        crate::app_db::set_setting(db, CUT_SETTING, &json!(told))?;
    }
    Ok(cards)
}

#[cfg(test)]
mod tests;
