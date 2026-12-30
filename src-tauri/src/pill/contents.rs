//! Les contenus annoncés (AP-113) : un mail, un document, un long compte rendu, dit en une ligne par une notification ou
//! par la pastille. « Ouvrir » les montre en grand, comme `ask_user` avec `show`, au lieu d’ouvrir le fil de l’agent.
//!
//! Un contenu annoncé est une [`Question`] qui ne demande rien. Il entre dans la file seulement quand il s’ouvre, et la
//! quitte quand il se ferme. La base en garde les derniers : la cloche les ouvre encore après un redémarrage.
//!
//! « Montre », « ouvre-le », « lis-moi ce mail » se lisent ici, mot à mot, sans modèle : Laya n’en apprend rien. Tout
//! autre mot part à Alfred ; un accord ne vaut jamais pour une annonce.

use rusqlite::{params, OptionalExtension};
use serde_json::{json, Value};

use super::consent;
use super::gestures::{self, Screen};
use super::questions::{self, Item, Question, Show};
use super::Pill;
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::state::AppState;

/// Début de l’identifiant d’un contenu annoncé : il ne se confond avec aucune question.
pub const PREFIX: &str = "content:";
/// Contenus gardés dans la base.
const KEPT: usize = 200;
/// Contenus gardés en mémoire, pour les ouvrir sans attendre la base et les nommer à la voix.
const AT_HAND: usize = 30;
/// La cloche reprend au démarrage ce qui n’a pas été ouvert depuis ce temps.
const BACK_FOR_MS: i64 = 7 * 24 * 60 * 60 * 1000;
const BACK_AT_MOST: usize = 20;

/// Événement : des contenus annoncés viennent d’être lus ou fermés dans la pastille.
const READ_EVENT: &str = "pill:contentsRead";

/// Un contenu annoncé, en mémoire.
#[derive(Debug, Clone, PartialEq)]
pub struct Announced {
    pub question: Question,
    /// La cloche en a une ligne : elle la reprendra au démarrage.
    pub bell: bool,
    /// Une carte le tient (AP-167) : il ne sort ni de la mémoire ni de la base.
    card: bool,
    /// Déjà dans la base.
    saved: bool,
    /// Ouvert, ou lu dans son fil.
    read: bool,
    /// Le travail qui l’a montré : son contenu suivant s’y ajoute tant que l’utilisateur n’a pas ouvert celui-ci.
    pub(super) run: Option<String>,
    /// Les contenus qu’il réunit (« 3 nouvelles », `news.rs`) : ouvert, ils sont lus.
    held: Vec<String>,
}

impl Announced {
    fn new(question: Question, bell: bool) -> Self {
        Self { question, bell, card: false, saved: false, read: false, run: None, held: Vec::new() }
    }

    /// Un contenu s’y ajoute : il est de nouveau à lire. La base l’apprendra.
    pub(super) fn changed(&mut self) {
        (self.saved, self.read) = (false, false);
    }

    #[cfg(test)]
    pub(super) fn is_read(&self) -> bool {
        self.read
    }

    /// `true` : il ne l’était pas encore. La base l’apprendra.
    pub(super) fn mark_read(&mut self) -> bool {
        let new = !std::mem::replace(&mut self.read, true);
        self.saved &= !new;
        new
    }
}

pub fn migrate(db: &rusqlite::Connection) -> AppResult<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS pill_contents (
           id TEXT PRIMARY KEY, at INTEGER NOT NULL, bell INTEGER NOT NULL, read INTEGER NOT NULL DEFAULT 0, data TEXT NOT NULL);",
    )?;
    // Ajoutée par AP-145 : une ancienne annonce n’a pas de carte à rendre.
    if db.prepare("SELECT card FROM pill_contents LIMIT 0").is_err() {
        db.execute_batch("ALTER TABLE pill_contents ADD COLUMN card INTEGER NOT NULL DEFAULT 0;")?;
    }
    Ok(())
}

/// Le texte ne se lit pas d’un coup d’œil : c’est un contenu.
pub fn is_long(text: &str) -> bool {
    let text = text.trim();
    text.contains('\n') || text.chars().count() > super::SHORT_REPLY
}

fn announced(conversation: &str, agent: &str, title: &str, items: Vec<Item>, together: bool) -> Question {
    Question {
        id: format!("{PREFIX}{}", uuid::Uuid::new_v4().simple()),
        conversation: conversation.to_string(),
        agent: agent.to_string(),
        context: None,
        question: title.to_string(),
        subject: None,
        request: None,
        room: None,
        note: None,
        problem: None,
        items,
        together,
        choices: Vec::new(),
        actions: Vec::new(),
        sheet: None,
        done: None,
        approval: None,
        automation: None,
        passage: None,
        plan: None,
        own: None,
        from_reply: false,
        full: None,
        asked_at: super::now_ms(),
        turn: None,
    }
}

/// Une vidéo ou un son suivi depuis un lien (AP-179) : un contenu à lui, que son retour retire. `conversation` : où
/// partent les mots dits devant lui.
pub(super) fn of_clip(conversation: &str, agent: &str, path: &std::path::Path, start: Option<u32>) -> Question {
    let path = path.to_string_lossy().into_owned();
    let title = super::viewer::name_of(&path).to_string();
    let show = Show {
        label: title.clone(),
        caption: None,
        fields: Vec::new(),
        body: String::new(),
        say: Vec::new(),
        voice: None,
        base: None,
        image: None,
        file: Some(super::viewer::ShownFile { kind: super::viewer::shown_as(&path), path, size: None }),
        start,
        end: None,
        mockup: None,
        marks: Vec::new(),
        sources: Vec::new(),
        action: None,
    };
    let item = Item { id: "1".into(), title: title.clone(), detail: None, status: None, show: Some(show) };
    announced(conversation, agent, &title, vec![item], false)
}

/// Des contenus réunis, à parcourir l’un après l’autre.
pub(super) fn of_items(conversation: &str, agent: &str, title: &str, mut items: Vec<Item>) -> Question {
    renumber(&mut items);
    announced(conversation, agent, title, items, false)
}

/// Chaque élément garde un identifiant à lui.
pub(super) fn renumber(items: &mut [Item]) {
    for (rank, item) in items.iter_mut().enumerate() {
        item.id = (rank + 1).to_string();
    }
}

/// Une question qui montre seulement : ce que la notification annonce.
pub(super) fn of_question(question: Question) -> Question {
    announced(&question.conversation, &question.agent, &question.question, question.items, question.together)
}

/// Un long texte, entier. `conversation` : où partent les mots dits devant lui.
pub fn of_text(conversation: &str, agent: &str, title: &str, text: &str) -> Question {
    let show = Show {
        label: title.to_string(),
        caption: None,
        fields: Vec::new(),
        body: text.trim().to_string(),
        say: Vec::new(),
        voice: None,
        base: None,
        image: None,
        file: None,
        start: None,
        end: None,
        mockup: None,
        marks: Vec::new(),
        sources: Vec::new(),
        action: None,
    };
    let item = Item { id: "1".into(), title: title.to_string(), detail: None, status: None, show: Some(show) };
    announced(conversation, agent, title, vec![item], false)
}

/// Les contenus que l’agent joint à son annonce (`show` de `alfred notify`), lus comme ceux de `ask_user`.
pub fn of_shows(state: &AppState, conversation: &str, agent: &str, title: &str, args: &Value) -> AppResult<Question> {
    let given = json!({ "question": title, "show": args["show"], "together": args["together"] });
    let cwd = state.port::<dyn crate::agents::api::Sessions>().cwd_of(state, conversation).map(std::path::PathBuf::from);
    let given = crate::kernel::blocking::run(|| super::files::opened(&given, cwd.as_deref()));
    let mut question = questions::parse(&questions::spread(&given), conversation, agent, super::now_ms())?;
    crate::kernel::blocking::run(|| super::check_files(state, &mut question))?;
    // Une annonce ne demande rien : pas de « Valider » sous une maquette, ni de « Envoyer ».
    for show in question.items.iter_mut().filter_map(|item| item.show.as_mut()) {
        (show.action, show.mockup) = (None, None);
    }
    Ok(announced(conversation, agent, title, question.items, question.together))
}

/// Écrit dans la base ce que la pastille vient d’annoncer ou d’ouvrir, en arrière-plan : une base occupée n’arrête ni la
/// pastille ni le fil principal.
pub(super) fn save_later() {
    let Some(state) = super::shared() else { return };
    let (changed, gone): (Vec<Announced>, Vec<String>) = {
        let mut pill = super::pill();
        pill.mark_carded();
        let changed = pill.contents.iter_mut().filter_map(|known| (!std::mem::replace(&mut known.saved, true)).then(|| known.clone())).collect();
        (changed, std::mem::take(&mut pill.stack.gone))
    };
    // La cloche marque la même ligne lue : un seul compte.
    let read: Vec<&str> = changed.iter().filter(|known| known.bell && known.read).map(|known| known.question.id.as_str()).chain(gone.iter().map(String::as_str)).collect();
    if !read.is_empty() {
        state.emit(READ_EVENT, json!({ "contents": read }));
    }
    if changed.is_empty() {
        return;
    }
    drop(tauri::async_runtime::spawn_blocking(move || {
        let Ok(db) = state.app_db.lock() else { return };
        for known in &changed {
            if let Err(error) = write(&db, known) {
                log::warn!("Contenu annoncé non gardé : {}", error.message);
            }
        }
    }));
}

pub(super) fn write(db: &rusqlite::Connection, known: &Announced) -> AppResult<()> {
    let Announced { question, bell, card, read, .. } = known;
    db.execute(
        "INSERT INTO pill_contents (id, at, bell, read, data, card) VALUES (?1, ?2, ?3, ?4, ?5, ?6) ON CONFLICT (id) DO UPDATE SET read = excluded.read, data = excluded.data, card = excluded.card",
        params![question.id, question.asked_at, bell, read, serde_json::to_string(question)?, card],
    )?;
    db.execute(
        "DELETE FROM pill_contents WHERE card = 0 AND id NOT IN (SELECT id FROM pill_contents ORDER BY at DESC, rowid DESC LIMIT ?1)",
        params![KEPT as i64],
    )?;
    Ok(())
}

fn stored(state: &AppState, id: &str) -> AppResult<Option<Question>> {
    let db = state.app_db.lock().map_err(|_| AppError::new("La base d’Alfred est indisponible."))?;
    let data: Option<String> = db.query_row("SELECT data FROM pill_contents WHERE id = ?1", params![id], |row| row.get(0)).optional()?;
    data.map(|data| serde_json::from_str(&data).map_err(AppError::from)).transpose()
}

/// Le contenu `id` de la base, et s’il est lu.
pub(super) fn stored_in(db: &rusqlite::Connection, id: &str) -> AppResult<Option<(Question, bool)>> {
    let found: Option<(String, bool)> = db.query_row("SELECT data, read FROM pill_contents WHERE id = ?1", params![id], |row| Ok((row.get(0)?, row.get(1)?))).optional()?;
    Ok(found.and_then(|(data, read)| serde_json::from_str(&data).ok().map(|question| (question, read))))
}

pub(super) fn read_in_base(state: &AppState, id: &str) -> AppResult<()> {
    let db = state.app_db.lock().map_err(|_| AppError::new("La base d’Alfred est indisponible."))?;
    db.execute("UPDATE pill_contents SET read = 1 WHERE id = ?1", params![id])?;
    Ok(())
}

/// « Ouvrir » : le contenu `id` se montre en grand. `false` : il n’est plus gardé, le fil le remplace.
pub(super) fn open(state: &AppState, id: &str) -> AppResult<bool> {
    let known = super::pill().contents.iter().find(|known| known.question.id == id).map(|known| known.question.clone());
    let question = match known {
        Some(question) => question,
        None => match crate::kernel::blocking::run(|| stored(state, id))? {
            Some(question) => question,
            None => return Ok(false),
        },
    };
    super::pill().open_content(question);
    Ok(true)
}

/// Ce qu’il a demandé à voir et n’a pas ouvert revient dans la pile au lancement. Le reste a été dit : la cloche seule
/// le garde (AP-145).
pub(super) fn restore(db: &rusqlite::Connection, pill: &mut Pill) -> AppResult<()> {
    for question in waiting(db, true)?.into_iter().rev() {
        pill.unread.push_back(super::opening::report_of(&question));
        pill.remember(Announced { saved: true, card: true, ..Announced::new(question, true) });
    }
    Ok(())
}

/// Annoncés et jamais ouverts, du plus récent au plus ancien.
fn waiting(db: &rusqlite::Connection, cards: bool) -> AppResult<Vec<Question>> {
    let mut rows = db.prepare("SELECT data FROM pill_contents WHERE bell = 1 AND read = 0 AND at > ?1 AND card >= ?3 ORDER BY at DESC, rowid DESC LIMIT ?2")?;
    let data: Vec<String> = rows.query_map(params![super::now_ms() - BACK_FOR_MS, BACK_AT_MOST as i64, cards], |row| row.get(0))?.collect::<Result<_, _>>()?;
    Ok(data.iter().filter_map(|data| serde_json::from_str(data).ok()).collect())
}

/// Ce que la cloche avait et que personne n’a ouvert, du plus ancien au plus récent : elle le reprend au démarrage.
pub(crate) fn unread(state: &AppState) -> AppResult<Vec<Value>> {
    let db = state.app_db.lock().map_err(|_| AppError::new("La base d’Alfred est indisponible."))?;
    let lines = waiting(&db, false)?
        .into_iter()
        .rev()
        .map(|question| {
            let mut line = super::open_target(&question.conversation);
            line["content"] = json!(question.id);
            line["title"] = json!(question.question);
            line["body"] = json!(question.items.first().and_then(|item| item.show.as_ref()).map(|show| super::shown_text(&show.body)));
            line["failed"] = json!(false);
            line["source"] = json!(question.agent);
            line["at"] = json!(question.asked_at);
            line
        })
        .collect();
    Ok(lines)
}

impl Question {
    /// Un contenu annoncé : rien à répondre, il s’en va quand il se ferme.
    pub fn is_announced(&self) -> bool {
        self.id.starts_with(PREFIX)
    }
}

impl Pill {
    /// Garde un contenu annoncé, et rend son identifiant.
    pub(super) fn announce(&mut self, question: Question, bell: bool) -> String {
        self.remember(Announced::new(question, bell))
    }

    /// Le contenu que montre un travail : un autre s’y ajoutera ([`Pill::joined`]).
    pub(super) fn announce_from(&mut self, run: &str, question: Question) -> String {
        self.remember(Announced { run: Some(run.to_string()), ..Announced::new(question, true) })
    }

    /// La cloche n’en garde pas de ligne, même au prochain démarrage (AP-182).
    pub(super) fn not_in_bell(&mut self, id: &str) {
        for known in self.contents.iter_mut().filter(|known| known.question.id == id) {
            (known.bell, known.saved) = (false, false);
        }
    }

    /// Ce que les cartes tiennent, pour la base.
    pub(super) fn mark_carded(&mut self) {
        let carded = self.carded();
        for known in &mut self.contents {
            let card = carded.contains(&known.question.id);
            if known.card != card {
                (known.card, known.saved) = (card, false);
            }
        }
    }

    pub(super) fn holds_content(&self, id: &str) -> bool {
        self.contents.iter().any(|known| known.question.id == id)
    }

    /// Un contenu relu de la base, qu’une carte tient ou qu’il ouvre.
    pub(super) fn hold_stored(&mut self, question: Question, read: bool) {
        self.remember(Announced { saved: true, card: true, read, ..Announced::new(question, true) });
    }

    /// Un contenu qui en réunit d’autres. Chacun garde sa ligne dans la cloche.
    pub(super) fn hold(&mut self, question: Question, held: Vec<String>) -> String {
        self.remember(Announced { held, ..Announced::new(question, false) })
    }

    fn remember(&mut self, announced: Announced) -> String {
        let id = announced.question.id.clone();
        self.contents.push_back(announced);
        while self.contents.len() > AT_HAND {
            let carded = self.carded();
            let Some(at) = self.contents.iter().position(|known| known.saved && !carded.contains(&known.question.id)) else { break };
            self.contents.remove(at);
        }
        id
    }

    /// Le contenu d’un texte trop long pour se lire d’un coup d’œil.
    pub(super) fn announce_text(&mut self, conversation: &str, agent: Option<&str>, title: &str, text: &str) -> Option<String> {
        is_long(text).then(|| self.announce(of_text(conversation, agent.unwrap_or("Alfred"), title, text), false))
    }

    /// Le contenu est lu : ses annonces s’en vont.
    pub(super) fn content_read(&mut self, id: &str) {
        let news = self.take_announcements(id);
        self.announcements_read(id, news);
    }

    /// Les contenus que celui-ci réunit.
    pub(super) fn held(&self, id: &str) -> Vec<String> {
        self.contents.iter().filter(|known| known.question.id == id).flat_map(|known| known.held.clone()).collect()
    }

    /// Les annonces de ce contenu quittent la pile, sans être lues.
    pub(super) fn take_announcements(&mut self, id: &str) -> Vec<super::Report> {
        let held = self.held(id);
        // Annoncé avec d’autres (« 3 nouvelles »), il part seul.
        let among = |report: &super::Report| report.members.iter().any(|one| one.content.as_deref() == Some(id));
        if matches!(&self.phase, super::Phase::Report { report } if among(report) && report.content.as_deref() != Some(id)) {
            let news = std::mem::take(&mut self.phase);
            self.keep(news);
        }
        if self.reports.iter().any(among) {
            self.shelve();
        }
        let its = |report: &super::Report| report.content.as_deref().is_some_and(|known| known == id || held.iter().any(|one| one == known));
        let mut taken = Vec::new();
        for waiting in [&mut self.unread, &mut self.reports] {
            let (gone, kept): (Vec<_>, Vec<_>) = std::mem::take(waiting).into_iter().partition(&its);
            taken.extend(gone);
            waiting.extend(kept);
        }
        if self.phase.content() == Some(id) {
            if let super::Phase::Report { report } = std::mem::take(&mut self.phase) {
                taken.push(report);
            }
        }
        taken
    }

    /// Ces annonces, déjà sorties de la pile, sont lues : la base et la cloche l’apprendront.
    pub(super) fn announcements_read(&mut self, id: &str, news: Vec<super::Report>) {
        let held = self.held(id);
        for known in self.contents.iter_mut().filter(|known| known.question.id == id || held.contains(&known.question.id)) {
            known.mark_read();
        }
        let plain = news.into_iter().flat_map(|report| report.members).filter(|one| one.content.is_none());
        self.stack.gone.extend(plain.map(|one| one.stamp.id));
    }

    /// Le contenu s’ouvre au centre de l’écran, devant ce qui attend. Une dictée, une saisie ou une conversation vocale
    /// continue dessous.
    pub(super) fn open_content(&mut self, question: Question) {
        let Some(first) = question.front() else { return };
        let id = question.id.clone();
        // Rouvert depuis la cloche après un redémarrage, il n’est que dans la base : sa carte le gardera.
        if !self.holds_content(&id) {
            self.hold_stored(question.clone(), true);
        }
        // Lu une fois dessiné (`opening.rs`).
        self.begins(&question);
        self.close_preview();
        self.set_news_aside();
        if matches!(self.phase, super::Phase::Reply { .. } | super::Phase::Report { .. } | super::Phase::Failed { .. }) {
            self.phase = super::Phase::Closed;
        }
        self.queue.retain(|known| known.id != id);
        self.queue.insert(0, question);
        (self.opened, self.hover) = (false, false);
        self.agents = super::Agents::Closed;
        self.last_content = None;
        self.pages = None;
        self.quiet_preview = false;
        self.preview = Some((id, first));
    }

    /// Le contenu `id`, qu’il vient de demander, s’ouvre de lui-même, sans prendre le clavier (AP-150). `false` : il dicte,
    /// écrit, écoute une réunion ou lit déjà au centre ; le contenu reste annoncé.
    pub(super) fn open_asked(&mut self, id: &str) -> bool {
        if self.transcribing || self.is_taken() || self.meeting.is_some() || self.preview.is_some() {
            return false;
        }
        let Some(question) = self.contents.iter().find(|known| known.question.id == id).map(|known| known.question.clone()) else { return false };
        self.open_content(question);
        self.quiet_preview = self.preview.is_some();
        self.quiet_preview
    }

    /// Le contenu `id`, qu’il a demandé de lancer (AP-170), s’ouvre devant ce qu’il lisait. `false` : il parle ou écrit.
    pub(super) fn open_launched(&mut self, id: &str) -> bool {
        if self.is_speaking_or_writing() {
            return false;
        }
        let Some(question) = self.contents.iter().find(|known| known.question.id == id).map(|known| known.question.clone()) else { return false };
        self.open_content(question);
        self.quiet_preview = self.preview.is_some();
        self.quiet_preview
    }

    /// Une dictée, une saisie, ou des mots en route.
    pub(super) fn is_speaking_or_writing(&self) -> bool {
        self.transcribing || matches!(self.phase, super::Phase::Listening | super::Phase::Typing { .. })
    }

    /// L’annonce dont ces mots demandent le contenu (« montre », « ouvre le mail de Paul ») : la plus récente qu’ils
    /// peuvent désigner.
    pub(super) fn asked_content(&self, text: &str) -> Option<Question> {
        self.waiting_contents().into_iter().find(|question| asked_for(text, question)).cloned()
    }

    /// Les annonces qui attendent, ou dites à l’instant : la plus récente d’abord.
    pub(super) fn waiting_contents(&self) -> Vec<&Question> {
        let shown = self.last_content.as_ref().filter(|(_, at)| at.elapsed() < super::RECENT).map(|(id, _)| id.as_str());
        let waiting = self.reports.iter().rev().filter_map(|report| report.content.as_deref());
        let unread = self.unread.iter().rev().filter_map(|report| report.content.as_deref());
        let mut found: Vec<&Question> = Vec::new();
        for id in self.phase.content().into_iter().chain(waiting).chain(unread).chain(shown) {
            if let Some(known) = self.contents.iter().find(|known| known.question.id == id) {
                if found.iter().all(|other| other.id != known.question.id) {
                    found.push(&known.question);
                }
            }
        }
        found
    }

    /// Celle qu’« ouvre ça » désigne (AP-171).
    pub(super) fn latest_content(&self) -> Option<Question> {
        self.waiting_contents().first().map(|question| (*question).clone())
    }

    /// Le contenu gardé de ce nom ou de cet identifiant, s’il n’y en a qu’un (outil `screen`).
    pub(super) fn named_content(&self, name: &str) -> Option<Question> {
        only_named(name, self.contents.iter().map(|known| (known.question.id.as_str(), format!("{} {}", known.question.question, known.question.agent), &known.question))).cloned()
    }

    /// L’élément de ce nom ou de cet identifiant dans ce qui est montré.
    pub(super) fn named_item(&self, name: &str) -> Option<String> {
        let (question, _) = self.preview.as_ref()?;
        let question = self.question(question).ok()?;
        only_named(name, question.contents().map(|item| (item.id.as_str(), gestures::described(item), item))).map(|item| item.id.clone())
    }

    /// Un contenu fermé qui se rouvre : annoncé et gardé, ou question qui attend encore.
    pub(super) fn kept_content(&self, id: &str) -> Option<Question> {
        let kept = self.contents.iter().find(|known| known.question.id == id).map(|known| known.question.clone());
        kept.or_else(|| self.question(id).ok().cloned())
    }

    /// La réunion annoncée que ces mots demandent (« montre la réunion ») : la plus récente.
    pub(super) fn asked_meeting(&self, text: &str) -> Option<String> {
        let told = |phase: &super::Phase| match phase {
            super::Phase::Report { report } => Some(report.clone()),
            _ => None,
        };
        told(&self.phase)
            .into_iter()
            .chain(self.reports.iter().rev().cloned())
            .chain(self.unread.iter().rev().cloned())
            .filter(|report| super::hearing::offered(&report.conversation).is_some())
            .find(|report| asks_for(text, &format!("réunion meeting besprechung reunión riunione {}", report.title.as_deref().unwrap_or_default())))
            .map(|report| report.conversation)
    }
}

/// La seule chose dont l’identifiant est `name`, ou dont le nom porte tous ses mots.
fn only_named<'a, T>(name: &str, among: impl Iterator<Item = (&'a str, String, &'a T)>) -> Option<&'a T> {
    let wanted = consent::plain(name);
    if wanted.is_empty() {
        return None;
    }
    let mut found = among.filter(|(id, described, _)| {
        *id == name || {
            let known = consent::plain(described);
            wanted.iter().all(|word| known.iter().any(|known| consent::close(known, word)))
        }
    });
    match (found.next(), found.next()) {
        (Some((_, _, found)), None) => Some(found),
        _ => None,
    }
}

/// L’élément que « montre » ou « ouvre le mail de Paul » désigne sur la carte affichée ; `None` : autre chose est dit.
pub(super) fn asked_on(text: &str, screen: &Screen) -> Option<String> {
    if screen.front.is_some() {
        return None;
    }
    screen.question.items.iter().find(|item| item.show.is_some() && wants(text, item)).map(|item| item.id.clone())
}

/// Verbes qui demandent à voir, dans les cinq langues, sans accents.
const SEE: &[&str] = &[
    "montre", "montrez", "montrer", "affiche", "affichez", "afficher", "ouvre", "ouvrez", "ouvrir", "voir", "lis", "lisez", "lire",
    "show", "open", "display", "see", "read",
    "zeig", "zeige", "zeigen", "offne", "offnen", "lies", "lesen", "anzeigen", "sehen",
    "muestra", "muestre", "muestrame", "muestralo", "muestramelo", "mostrar", "abre", "abra", "abrelo", "abrir", "lee", "leeme", "leer", "ver",
    "mostra", "mostri", "mostrami", "mostralo", "mostramelo", "mostrare", "apri", "apra", "aprilo", "aprire", "leggi", "leggimi", "leggere", "vedere",
];

/// Ce qui accompagne « montre » sans désigner autre chose : pronoms, politesses, genre du contenu.
const WITH: &[&str] = &[
    "le", "la", "les", "l", "un", "une", "ce", "cet", "cette", "ces", "ca", "cela", "moi", "me", "m", "nous", "vous", "te", "t", "tu", "je", "j",
    "veux", "voudrais", "aimerais", "peux", "pouvez", "fais", "faites", "donc", "alors", "oui", "ok", "vas", "y", "allez", "en", "grand", "au", "du",
    "de", "des", "d", "s", "il", "plait", "stp", "svp", "merci", "alfred", "bien", "maintenant", "tout", "entier", "ecran", "sur", "l",
    "mail", "message", "ticket", "document", "image", "photo", "contenu", "texte", "compte", "rendu", "rapport", "reponse", "resultat", "nouvelle", "notification",
    "it", "that", "this", "the", "to", "please", "yes", "can", "you", "i", "want", "let", "us", "email", "report", "now",
    "es", "das", "den", "die", "der", "mir", "bitte", "ja", "ich", "will", "kannst", "du", "sie", "nachricht", "bericht",
    "lo", "el", "por", "favor", "si", "quiero", "puedes", "correo", "mensaje", "informe",
    "per", "favore", "voglio", "puoi", "messaggio", "rapporto", "documento",
];

/// Ce que « ouvre Alfred » ou « ouvre la conversation » demande à voir : l’application, pas la grande vue.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum AppAsk {
    Window,
    Conversation,
}

/// « Ouvre », dans les cinq langues, sans accents.
const OPEN_APP: &[&str] = &["ouvre", "ouvrez", "ouvrir", "open", "offne", "offnen", "abre", "abra", "abrir", "apri", "apra", "aprire"];
const APP_WORDS: &[&str] = &["application", "appli", "app", "aplicacion", "applicazione", "anwendung"];
const CONVERSATION_WORDS: &[&str] = &["conversation", "unterhaltung", "conversacion", "conversazione"];
/// Articles et politesses, sans aucun mot qui désigne un contenu.
const AROUND: &[&str] = &[
    "le", "la", "les", "l", "moi", "me", "nous", "stp", "svp", "merci", "s", "il", "te", "plait", "donc", "alors",
    "the", "please", "bitte", "die", "das", "mir", "el", "por", "favor", "lo", "per", "favore",
];

/// L’application ou sa conversation, demandée en toutes lettres et rien d’autre (AP-149).
pub(super) fn asks_app(text: &str) -> Option<AppAsk> {
    let said = consent::plain(text);
    let any = |words: &[&str]| said.iter().any(|word| words.contains(&word.as_str()));
    let known = [OPEN_APP, APP_WORDS, CONVERSATION_WORDS, AROUND, &["alfred"]];
    if !any(OPEN_APP) || !said.iter().all(|word| known.iter().any(|words| words.contains(&word.as_str()))) {
        return None;
    }
    if any(CONVERSATION_WORDS) {
        Some(AppAsk::Conversation)
    } else {
        (any(APP_WORDS) || any(&["alfred"])).then_some(AppAsk::Window)
    }
}

/// Ces mots demandent-ils à voir `item`, et rien d’autre ? Un mot qui ne le désigne pas (« montre mes tickets »), un refus
/// (« ne l’ouvre pas ») : non.
fn wants(text: &str, item: &Item) -> bool {
    asks_for(text, &gestures::described(item))
}

/// Ce mot demande à voir (« montre »).
pub(super) fn is_asking(word: &str) -> bool {
    SEE.contains(&word)
}

/// Ces mots demandent-ils à voir un des éléments de `question` ?
pub(super) fn asked_for(text: &str, question: &Question) -> bool {
    // « Relance la présentation » : un contenu raconté se lance (AP-170).
    let tells = question.is_told() && asks_to_start(text);
    question.items.iter().any(|item| wants(text, item) || tells && asks_with(text, &format!("{} {} {TALE}", question.question, gestures::described(item)), START))
}

fn asks_for(text: &str, described: &str) -> bool {
    asks_with(text, described, &[])
}

/// `verbs` : ceux qui valent en plus de [`SEE`].
fn asks_with(text: &str, described: &str, verbs: &[&str]) -> bool {
    let said = consent::plain(text);
    let named: Vec<String> = consent::plain(described);
    let asks = |word: &str| SEE.contains(&word) || verbs.contains(&word);
    said.iter().any(|word| asks(word))
        && said.iter().all(|word| {
            asks(word) || WITH.contains(&word.as_str()) || named.iter().any(|known| consent::close(known, word))
        })
}

/// Débuts de demande à voir, sans accents.
const ASKS_TO_SEE: &[&str] = &["montre", "montrez", "affiche", "affichez", "ouvre", "ouvrez", "lis", "lisez", "show", "display", "zeig", "zeige", "muestra", "muestrame", "mostra", "mostrami"];

/// Verbes qui lancent un récit, dans les cinq langues, sans accents. Seuls, ils valent pour un contenu raconté : « relance le
/// build » n’ouvre rien.
const START: &[&str] = &[
    "lance", "lancer", "lancez", "relance", "relancer", "relancez", "demarre", "demarrer", "demarrez", "redemarre", "redemarrer",
    "commence", "commencer", "commencez", "recommence", "recommencer", "joue", "jouer", "rejoue", "rejouer", "presente", "presenter", "raconte", "raconter",
    "start", "restart", "launch", "relaunch", "play", "replay", "begin", "present",
    "starte", "starten", "start", "spiel", "spiele", "abspielen", "beginne", "prasentiere",
    "lanza", "lanzala", "lanzar", "inicia", "iniciar", "empieza", "reproduce", "reproducir", "presenta", "cuenta",
    "avvia", "avviala", "avviare", "lancia", "lanciala", "riproduci", "comincia", "racconta",
];
/// Le nom du contenu raconté.
const TALE: &str = "présentation diaporama diapositives diapos récit presentation slideshow slides deck Präsentation Folien presentación diapositivas presentazione diapositive again nochmal otra vez";

/// Des mots qui demandent à voir. « Ne l’ouvre pas » demande le contraire.
pub(super) fn asks_to_see(said: &str) -> bool {
    asks_by(said, ASKS_TO_SEE)
}

/// Des mots qui demandent de lancer.
pub(super) fn asks_to_start(said: &str) -> bool {
    asks_by(said, START)
}

fn asks_by(said: &str, verbs: &[&str]) -> bool {
    let words = consent::plain(said);
    let is = |at: usize, known: &[&str]| words.get(at).is_some_and(|word| known.contains(&word.as_str()));
    (0..words.len()).any(|at| {
        let refused = (1..=2).any(|back| at >= back && is(at - back, &["ne", "n", "not", "don"])) || is(at + 1, &["pas", "nicht"]) || is(at + 2, &["nicht"]);
        is(at, verbs) && !refused
    })
}

/// « Montre-moi ce mail », écrit ou confié à un agent : le message dit comment le lui montrer (AP-113). Il part du cœur,
/// donc pareil pour Claude Code, Codex et OpenCode, même dans un fil commencé avant cette règle.
pub fn with_hint(text: String) -> String {
    let said = text.split("\n\n<contexte ").next().unwrap_or_default();
    // La pastille donne déjà la sienne.
    if text.starts_with('/') || said.chars().count() > 1_000 || text.contains("<contexte titre=\"Pastille\">") {
        return text;
    }
    if !asks_to_see(said) {
        return text;
    }
    format!("{text}\n\n<contexte titre=\"Montrer\">\n{HINT}\n</contexte>")
}

const HINT: &str = "S’il demande à voir un contenu (mail, ticket, document, image, rapport), montre-le lui : `alfred ask_user \"<titre>\" --show \"<le texte entier en Markdown, ou le chemin d’un fichier : .md, image, PDF, Word, Excel, PowerPoint, son, vidéo>\"` ; un texte long ou à guillemets va dans un fichier : `--show bilan.md`, ou `--show @mail.txt` pour un mail tel quel. Plusieurs contenus : `--json @contenus.json`, avec `{\"question\": \"…\", \"show\": [{\"label\": \"…\", \"body\": \"…\"}]}`. Demandé à l’instant, il s’ouvre en grand (`opened: true`) ; sinon il est annoncé. Une vidéo ou un son dans une suite : `start` et `end` (« 2:00 ») si seul un extrait compte ; dans une page, un lien vers le fichier (`demo.mp4#t=120`) l’ouvre en grand. Elle se pilote par `alfred screen video_play|video_pause|video_seek --at 2:00|video_skip --by -30`. Il demande de lancer ou relancer une présentation : ajoute `--openNow`. À une heure précise : `--openAt 14:00`. Ne dis qu’il est ouvert que si `opened` est vrai. Ensuite, une phrase courte dans ta réponse. Ni `alfred notify`, ni un résumé à la place du contenu.";

#[cfg(test)]
mod tests {
    use super::super::{Effect, Phase, Report};
    use super::*;
    use crate::accounts::clients::testing::test_state;

    const MAIL: &str = "Bonjour,\n\nLe devis du portail est prêt : 12 400 €. Pouvez-vous le valider avant vendredi ?\n\nPaul";

    /// AP-149 : « montre » reste dans la grande vue ; seule une demande en toutes lettres ouvre l’application.
    #[test]
    fn only_the_words_for_the_app_open_it() {
        use super::{asks_app, AppAsk};
        for said in ["ouvre Alfred", "Ouvre l’application.", "Alfred, ouvre l’appli s’il te plaît", "open the app", "öffne Alfred", "abre la aplicación"] {
            assert_eq!(asks_app(said), Some(AppAsk::Window), "{said}");
        }
        for said in ["ouvre la conversation", "Alfred ouvre la conversation", "open the conversation", "öffne die Unterhaltung", "apri la conversazione"] {
            assert_eq!(asks_app(said), Some(AppAsk::Conversation), "{said}");
        }
        for said in ["montre", "ouvre", "montre Alfred", "ouvre le mail", "ouvre la conversation avec Paul", "ouvre l’application Photos", "n’ouvre pas Alfred", "Alfred"] {
            assert_eq!(asks_app(said), None, "{said}");
        }
        let mut pill = Pill::default();
        news(&mut pill, "Mail de Paul");
        assert!(matches!(pill.route("ouvre Alfred"), Effect::Reveal));
        assert!(matches!(pill.route("ouvre la conversation"), Effect::Open { conversation } if conversation == "agent:mails"));
        assert!(pill.preview.is_none(), "rien ne s’ouvre en grand à la place");
    }

    /// AP-149 : « Voir » d’une carte dont le contenu n’est plus gardé montre son texte, sans ouvrir l’application.
    #[test]
    fn a_card_whose_content_is_gone_shows_its_own_text() {
        let mut pill = Pill::default();
        pill.told(Report { content: Some("content:parti".into()), asked_to_see: true, ..Report::of("agent:mails", MAIL) });
        pill.open_gone("content:parti");
        assert!(pill.preview.is_some());
        assert!(pill.shown().and_then(|question| question.items[0].show.as_ref()).is_some_and(|show| show.body == MAIL.trim()));
    }

    fn news(pill: &mut Pill, title: &str) -> String {
        let id = pill.announce_text("agent:mails", Some("Mails"), title, MAIL).unwrap();
        pill.told(Report { title: Some(title.into()), content: Some(id.clone()), asked_to_see: true, ..Report::of("agent:mails", MAIL) });
        id
    }

    fn sent(effect: Effect) -> Option<Option<String>> {
        match effect {
            Effect::Send { conversation, .. } => Some(conversation),
            _ => None,
        }
    }

    #[test]
    fn opening_the_news_shows_what_it_announces_whole() {
        let mut pill = Pill::default();
        let id = news(&mut pill, "Mail de Paul");
        pill.next_report();
        assert_eq!(pill.phase.content(), Some(id.as_str()));
        let question = pill.contents[0].question.clone();
        pill.open_content(question);
        let view = pill.view("");
        assert_eq!(view.preview.unwrap().question, id);
        assert_eq!(view.question.unwrap().items[0].show.as_ref().unwrap().body, MAIL, "rien n’est coupé");
        assert_eq!((view.phase, pill.windows()), (Phase::Closed, (true, true)));
        // Fermé, il n’attend rien : ni carte, ni nouvelle.
        pill.close_preview();
        assert!(pill.queue.is_empty() && pill.unread.is_empty() && pill.view("").question.is_none());
    }

    /// « Voir ici » dans la pile : la page reçoit le contenu montré, pas la carte qui reste dessous ni rien du tout. Sans
    /// lui, elle ne dessine rien et le fond flou monte seul.
    #[test]
    fn a_content_opened_from_the_stack_reaches_the_page() {
        for others in 0..3 {
            let mut pill = Pill::default();
            for other in 0..others {
                news(&mut pill, &format!("Mail {other}"));
            }
            let id = news(&mut pill, "Mail de Paul");
            pill.press();
            let question = pill.contents.iter().find(|known| known.question.id == id).unwrap().question.clone();
            pill.open_content(question);
            // Ce que fait chaque publication.
            pill.settle_stack();
            let view = pill.view("");
            assert_eq!(view.preview.map(|preview| preview.question), Some(id.clone()));
            assert_eq!(view.question.map(|question| question.id), Some(id), "{others} autres cartes");
        }
    }

    /// Fermé d’un ×, un contenu est lu : la cloche ne le reprend pas au démarrage. Échap, un clic sur l’icône ou une dictée
    /// ne le ferme pas.
    #[test]
    fn a_closed_news_is_read_for_the_bell_too() {
        let closes: [fn(&mut Pill); 2] = [
            |pill| {
                pill.press();
                let id = pill.news()[0].stamp.id.clone();
                pill.close_card(&id);
            },
            |pill| {
                pill.dismiss();
                pill.press();
                pill.press();
                assert!(!pill.contents[0].read && pill.count() == 1, "ni Échap ni l’icône");
                let id = pill.contents[0].question.id.clone();
                pill.read_elsewhere(&id);
            },
        ];
        for close in closes {
            let mut pill = Pill::default();
            let id = news(&mut pill, "Mail de Paul");
            pill.next_report();
            pill.start_listening();
            assert!(!pill.contents[0].read, "la dictée la met de côté");
            pill.phase = Phase::Closed;
            pill.next_report();
            pill.contents[0].saved = true;
            close(&mut pill);
            assert_eq!((pill.phase.clone(), pill.contents[0].read, pill.contents[0].saved), (Phase::Closed, true, false));
            assert!(pill.reports.is_empty() && pill.unread.is_empty());
            assert!(pill.asked_content("montre").is_some_and(|known| known.id == id), "« montre » l’ouvre encore");
        }
    }

    /// Un travail montre un mail, puis finit par « Voilà le mail » : une seule nouvelle. Un long compte rendu, un travail
    /// d’une autre conversation ou d’après se disent.
    #[test]
    fn a_work_that_showed_its_content_does_not_say_it_again() {
        let mut pill = Pill::default();
        news(&mut pill, "Mail de Paul");
        let at = pill.contents[0].question.asked_at;
        let told = |pill: &Pill, since: i64| pill.already_told("agent:mails", since, "Voilà le mail de Paul.");
        assert!(told(&pill, at) && !told(&pill, at + 1), "un travail d’après a sa propre nouvelle");
        assert!(!pill.already_told("c1", at, "Voilà.") && !pill.already_told("agent:mails", at, MAIL));
        pill.next_report();
        assert!(told(&pill, at), "à l’écran");
        pill.told(Report { title: Some("Autre".into()), ..Report::of("c1", "Fini.") });
        pill.next_report();
        assert!(told(&pill, at), "réunie avec une autre");
        pill.close(super::super::Surface::Message);
        assert!(!told(&pill, at), "fermée, elle ne parle plus pour lui");
    }

    /// L’utilisateur demande autre chose avant la phrase de fin : elle ne fait pas une carte de plus. Une question, si.
    #[test]
    fn a_last_sentence_that_comes_late_adds_no_card() {
        for (text, cards) in [("C’est fait.", 1), ("Je l’envoie ?", 2)] {
            let mut pill = Pill { phase: Phase::Thinking, ..Pill::default() };
            let generation = pill.generation;
            news(&mut pill, "Mail de Paul");
            let at = pill.contents[0].question.asked_at;
            pill.start_listening();
            pill.replied(generation, "agent:mails", text, at, None);
            pill.phase = Phase::Closed;
            assert_eq!(pill.news().len() + pill.queue.len(), cards, "{text}");
        }
    }

    #[test]
    fn a_refusal_does_not_ask_to_see() {
        for said in ["Montre-moi le mail", "Non, montre-moi l’autre", "Tu peux les ouvrir ? Affiche-les", "show me the file"] {
            assert!(super::asks_to_see(said), "{said}");
        }
        for said in ["Ne l’ouvre pas", "n’affiche rien", "ouvre pas", "Don’t show it", "zeig es nicht", "Range mes mails"] {
            assert!(!super::asks_to_see(said), "{said}");
        }
    }

    /// Demandé à l’instant, il s’ouvre seul et sans clavier ; occupé, il reste annoncé (AP-150).
    #[test]
    fn a_requested_content_opens_alone_without_the_keyboard() {
        let mut pill = Pill::default();
        let id = news(&mut pill, "Mail de Paul");
        pill.start_listening();
        assert!(!pill.open_asked(&id), "il dicte : annoncé seulement");
        pill.step_back();
        assert!(pill.open_asked(&id));
        assert!(pill.preview.is_some() && pill.quiet_preview && pill.windows().1);
        // Un geste, lui, prend le clavier.
        pill.close_preview();
        pill.open_content(pill.contents[0].question.clone());
        assert!(!pill.quiet_preview);
        assert!(!pill.open_asked(&id), "il lit déjà au centre");
    }

    #[test]
    fn saying_show_opens_the_last_news_and_nothing_else() {
        for said in ["Montre", "Montre-moi", "ouvre-le", "Vas-y, montre-moi ça", "lis-moi ce mail", "affiche le mail de Paul", "Show me", "zeig es mir", "ábrelo", "mostramelo"] {
            let mut pill = Pill::default();
            let id = news(&mut pill, "Mail de Paul");
            pill.next_report();
            pill.start_listening();
            assert_eq!(pill.route(said), Effect::None, "{said}");
            assert_eq!(pill.preview.as_ref().map(|(question, _)| question.clone()), Some(id), "{said}");
            assert!(pill.lessons.is_empty() && pill.made.is_none(), "Laya n’apprend rien d’une annonce");
        }
        for said in ["montre-moi mes tickets", "affiche le mail de Claire", "ne l’ouvre pas", "oui", "vas-y", "envoie", "réponds-lui que c’est d’accord", "ouvre-le demain"] {
            let mut pill = Pill::default();
            news(&mut pill, "Mail de Paul");
            pill.next_report();
            pill.start_listening();
            assert_eq!(sent(pill.route(said)), Some(None), "{said} : des mots pour Alfred");
            assert!(pill.preview.is_none(), "{said}");
        }
    }

    /// AP-170 : devant la présentation annoncée, « lance-la » suffit, sans modèle.
    #[test]
    fn saying_start_opens_a_told_content_only() {
        let content = |say: &str| {
            let args = json!({ "question": "Présentation du badminton", "show": { "label": "Le volant", "body": "Texte", "say": say } });
            of_question(questions::parse(&questions::spread(&args), "c", "Alfred", 1).unwrap())
        };
        for said in ["Lance-la", "Relance la présentation", "démarre la présentation du badminton", "start the presentation", "starte die Präsentation", "avvia la presentazione"] {
            assert!(asked_for(said, &content("Voici le volant.")), "{said}");
            assert!(!asked_for(said, &content("")), "{said} : rien à raconter");
        }
        for said in ["Lance les tests", "relance la présentation avec ma voix", "ne la lance pas", "lance-la à 14 h"] {
            assert!(!asked_for(said, &content("Voici le volant.")), "{said} : pour Alfred");
        }
    }

    #[test]
    fn a_named_news_opens_even_when_another_came_after() {
        let mut pill = Pill::default();
        let paul = news(&mut pill, "Mail de Paul");
        news(&mut pill, "Mail de Claire");
        assert_eq!(pill.asked_content("montre le mail de Paul").unwrap().id, paul);
        assert_eq!(pill.asked_content("montre").unwrap().question, "Mail de Claire");
    }

    /// Un accord dit devant une annonce n’atteint jamais une question qui attend derrière.
    #[test]
    fn an_agreement_said_to_a_news_never_reaches_a_waiting_question() {
        let mut pill = Pill::default();
        let show = json!({ "label": "Réponse", "body": "D’accord.", "action": { "label": "Envoyer", "irreversible": true } });
        let asked = questions::parse(&json!({ "question": "Je l’envoie ?", "items": [{ "title": "Réponse", "show": show }] }), "c1", "Mails", 0).unwrap();
        pill.enqueue(asked.clone()).unwrap();
        news(&mut pill, "Mail de Paul");
        let question = pill.contents[0].question.clone();
        pill.open_content(question);
        for said in ["envoie", "oui", "vas-y"] {
            let mut pill = Pill { queue: pill.queue.clone(), preview: pill.preview.clone(), contents: pill.contents.clone(), ..Pill::default() };
            match pill.route(said) {
                Effect::Send { conversation, question, text, .. } => {
                    assert_eq!(conversation.as_deref(), Some("agent:mails"), "{said}");
                    assert_ne!(question, Some(asked.id.clone()));
                    assert!(!text.contains("Accord :"), "{text}");
                }
                other => panic!("{said} : {other:?}"),
            }
            assert!(pill.question(&asked.id).is_ok(), "la question attend toujours");
        }
    }

    /// Une réunion montrée par un agent attend dans une nouvelle ; « montre la réunion » l’ouvre, à la bonne partie (AP-125).
    #[test]
    fn a_told_meeting_opens_only_when_asked() {
        let mut pill = Pill::default();
        pill.told(Report { title: Some("Chantier de la médiathèque".into()), ..Report::of("meeting:m1#summary", "") });
        pill.next_report();
        assert_eq!((pill.windows().1, pill.meeting.is_some()), (false, false), "rien ne couvre l’écran");
        assert!(matches!(pill.route("envoie le devis"), Effect::Send { .. }));
        pill.told(Report { title: Some("Chantier de la médiathèque".into()), ..Report::of("meeting:m1#summary", "") });
        for said in ["montre", "ouvre la réunion", "affiche le chantier de la médiathèque"] {
            assert_eq!(pill.asked_meeting(said).as_deref(), Some("meeting:m1#summary"), "{said}");
        }
        assert_eq!(pill.asked_meeting("montre mes tickets"), None);
        assert!(matches!(pill.route("montre la réunion"), Effect::Open { conversation } if super::super::hearing::offered(&conversation) == Some(("m1", super::super::hearing::Part::Summary))));
        assert_eq!(pill.asked_meeting("montre la réunion"), None, "ouverte, elle n’attend plus");
    }

    /// AP-145 : après un redémarrage, seul ce qu’il a demandé à voir revient ; une information, non.
    #[test]
    fn after_a_restart_only_what_he_asked_to_see_comes_back() {
        let db = rusqlite::Connection::open_in_memory().unwrap();
        migrate(&db).unwrap();
        let mut pill = Pill::default();
        let asked = pill.announce_from("run", of_text("agent:mails", "Mails", "Mail de Paul", MAIL));
        // AP-167 : c’est sa carte qui fait garder le contenu, plus la seule demande.
        pill.told(Report { content: Some(asked.clone()), asked_to_see: true, ..Report::of("agent:mails", MAIL) });
        pill.announce_from("veille", of_text("agent:mails", "Mails", "Relevé fait", MAIL));
        pill.mark_carded();
        for known in &pill.contents {
            write(&db, known).unwrap();
        }
        let mut again = Pill::default();
        restore(&db, &mut again).unwrap();
        assert_eq!((again.count(), again.news()[0].content.clone()), (1, Some(asked)));
    }

    #[test]
    fn a_long_answer_or_report_opens_whole_and_a_short_one_leads_to_its_thread() {
        let long = "ligne\n".repeat(4_000);
        let mut pill = Pill::default();
        assert!(pill.report("c1", &long, false));
        pill.next_report();
        let id = pill.phase.content().expect("un contenu").to_string();
        let kept = pill.contents.iter().find(|known| known.question.id == id).unwrap();
        assert_eq!(kept.question.items[0].show.as_ref().unwrap().body, long.trim());
        assert_eq!(kept.question.conversation, "c1");
        let mut pill = Pill::default();
        assert!(pill.report("c1", "La page est prête", false));
        pill.next_report();
        assert_eq!(pill.phase.content(), None);
        // Une réponse longue d’Alfred aussi.
        let mut pill = Pill::default();
        pill.start_typing();
        let generation = pill.generation;
        pill.replied(generation, "pastille", &long, 0, None);
        assert!(matches!(&pill.phase, Phase::Report { report } if report.content.is_some()));
    }

    #[test]
    fn a_message_that_asks_to_see_says_how_to_show() {
        for said in ["Montre-moi le dernier mail de Paul", "affiche le ticket PRJ-412", "Lis-moi ce mail", "Show me the report"] {
            let sent = with_hint(said.to_string());
            assert!(sent.starts_with(said) && sent.contains("ask_user") && sent.ends_with("</contexte>"), "{sent}");
        }
        for said in ["Trie mes mails", "/compact montre", "Bonjour\n\n<contexte titre=\"Note\">\nmontre\n</contexte>", "Montre\n\n<contexte titre=\"Pastille\">\n…\n</contexte>"] {
            assert_eq!(with_hint(said.to_string()), said);
        }
    }

    /// Après un redémarrage, la mémoire est vide : la base rend le contenu, et la cloche ses lignes non lues.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_content_still_opens_after_a_restart() {
        let (state, _dir) = test_state();
        let question = of_text("agent:mails", "Mails", "Mail de Paul", MAIL);
        let quiet = of_text("agent:mails", "Mails", "Réponse longue", MAIL);
        {
            let db = state.app_db.lock().unwrap();
            for (question, bell) in [(&question, true), (&quiet, false)] {
                write(&db, &Announced::new(question.clone(), bell)).unwrap();
            }
        }
        let lines = unread(&state).unwrap();
        assert_eq!((lines[0]["title"].as_str(), lines[0]["agent"].as_str(), lines[0]["content"].as_str()), (Some("Mail de Paul"), Some("mails"), Some(question.id.as_str())));
        assert_eq!(lines.len(), 1, "une réponse n’a pas de ligne dans la cloche");
        assert_eq!(stored(&state, &question.id).unwrap().unwrap().items[0].show.as_ref().unwrap().body, MAIL);
        assert_eq!(unread(&state).unwrap().len(), 1, "ouvert, il n’est pas encore vu (AP-133)");
        read_in_base(&state, &question.id).unwrap();
        assert!(unread(&state).unwrap().is_empty(), "dessiné, il ne revient pas");
        assert_eq!(stored(&state, "content:inconnu").unwrap(), None);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn only_the_last_contents_are_kept() {
        let (state, _dir) = test_state();
        let db = state.app_db.lock().unwrap();
        for rank in 0..KEPT + 5 {
            let mut question = of_text("c1", "Mails", &format!("Mail {rank}"), MAIL);
            question.asked_at = rank as i64;
            write(&db, &Announced::new(question, true)).unwrap();
        }
        let count: i64 = db.query_row("SELECT COUNT(*) FROM pill_contents WHERE at >= 5", [], |row| row.get(0)).unwrap();
        assert_eq!(count, KEPT as i64);
    }
}
