//! Le son ou la vidéo de la grande vue (AP-179) : Alfred le lance, le met en pause, s’y place, et se tait avec lui.
//!
//! La fenêtre lit ; le cœur décide. Il donne à la vue ce qu’il veut ([`MediaView`] : en lecture ou non, l’instant
//! demandé) et elle rend où elle en est (`pill.media`, quatre fois par seconde au plus). Chaque demande porte un numéro
//! (`serial`) : un relevé parti avant elle ne la défait pas.
//!
//! - **Vidéo en lecture, Alfred se tait** ([`playing`]) : ni récit, ni voix, ni annonce parlée.
//! - **Il parle ou écrit** : elle se met en pause, et repart seule si rien n’en sort ou si c’était un ordre de lecture.
//!   Une question à l’agent la laisse en pause.
//! - **Un lien suivi** ([`Pill::open_clip`]) ouvre la vidéo à la place de la diapo, et la rend ensuite, au même mot.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use super::questions::Question;
use super::viewer::{self, Kind};
use super::{media_words, tale, Phase, Pill};

/// Après la vidéo, sa transcription peut encore arriver.
const LINGERS: Duration = Duration::from_secs(8);

static PLAYING: AtomicBool = AtomicBool::new(false);
static STOPPED: Mutex<Option<Instant>> = Mutex::new(None);

/// Une vidéo ou un son passe en ce moment.
pub fn playing() -> bool {
    PLAYING.load(Ordering::Relaxed)
}

/// Il passe, ou vient de passer : ce que le micro rend peut venir de lui.
pub(super) fn sounding() -> bool {
    playing() || STOPPED.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).is_some_and(|at| at.elapsed() < LINGERS)
}

fn next() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// Le lecteur du contenu de devant.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Player {
    of: (String, String),
    playing: bool,
    /// Mis en pause parce qu’il parle : il repart de lui-même.
    held: bool,
    position: f64,
    duration: f64,
    /// Numéro de la dernière demande du cœur.
    serial: u64,
    seek: Option<Seek>,
    start: Option<u32>,
    /// Fin voulue de l’extrait.
    end: Option<u32>,
    ended: bool,
    failed: bool,
}

/// Un instant demandé à la vue : un autre jeton le rejoue.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Seek {
    pub at: f64,
    pub token: u64,
}

/// Ce que la vue fait de son lecteur.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MediaView {
    pub playing: bool,
    pub serial: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seek: Option<Seek>,
}

/// Ce que la vue rend.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct Heard {
    pub question: String,
    pub item: String,
    pub serial: u64,
    pub playing: Option<bool>,
    /// Absente : la vue ne dit que la lecture ou la pause.
    pub position: Option<f64>,
    pub duration: f64,
    pub ended: bool,
    pub failed: bool,
}

/// Une vidéo ouverte par un lien, et ce qu’elle a pris la place de.
#[derive(Debug)]
pub(super) struct Detour {
    clip: String,
    back: (String, String),
    tale: Option<tale::Tale>,
    /// Le récit parlait : il reprend au retour.
    resumes: bool,
}

/// « 1:42 », « 1:02:08 ».
pub(super) fn clock(seconds: f64) -> String {
    let total = seconds.max(0.0).round() as u64;
    let (hours, minutes, seconds) = (total / 3600, total / 60 % 60, total % 60);
    if hours > 0 { format!("{hours}:{minutes:02}:{seconds:02}") } else { format!("{minutes}:{seconds:02}") }
}

/// Le chemin d’une vidéo ou d’un son du disque que désigne ce lien, et l’instant de son `#t=`. `folder` : celui de la
/// page qui porte le lien. `None` : ce lien n’est pas pour la grande vue.
pub(super) fn linked(href: &str, folder: Option<&Path>) -> Option<(PathBuf, Option<u32>)> {
    let href = href.trim();
    let (path, fragment) = href.split_once('#').map_or((href, None), |(path, fragment)| (path, Some(fragment)));
    let at = fragment.and_then(|fragment| fragment.strip_prefix("t=")).and_then(|time| media_words::instant(time.split(',').next().unwrap_or(time)));
    let scheme = path.split_once(':').map(|(scheme, _)| scheme);
    // Une lettre seule est un lecteur de Windows.
    let written = scheme.is_some_and(|scheme| scheme.len() > 1 && scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c)));
    let found = if written {
        url::Url::parse(path).ok().filter(|url| url.scheme() == "file").and_then(|url| url.to_file_path().ok())?
    } else {
        if path.starts_with("//") {
            return None;
        }
        let mut path = path;
        while let Some(rest) = path.strip_prefix("./") {
            path = rest;
        }
        let decoded = PathBuf::from(decode(path));
        let windows = path.as_bytes().get(1) == Some(&b':');
        if decoded.is_absolute() || windows { decoded } else { folder?.join(decoded) }
    };
    matches!(viewer::shown_as(&found.to_string_lossy()), Some(Kind::Video | Kind::Audio)).then_some((found, at))
}

/// Les `%20` d’un lien écrit dans une page.
fn decode(path: &str) -> String {
    let bytes = path.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let code = (bytes[at] == b'%').then(|| path.get(at + 1..at + 3).and_then(|hex| u8::from_str_radix(hex, 16).ok())).flatten();
        out.push(code.unwrap_or(bytes[at]));
        at += if code.is_some() { 3 } else { 1 };
    }
    String::from_utf8(out).unwrap_or_else(|_| path.to_string())
}

/// Le premier lien vers une vidéo ou un son d’une page HTML ou d’un Markdown.
pub(super) fn first_link(text: &str, folder: Option<&Path>) -> Option<(PathBuf, Option<u32>)> {
    let quoted = text.split("href=").skip(1).filter_map(|rest| {
        let quote = rest.chars().next().filter(|c| *c == '"' || *c == '\'')?;
        rest[1..].split(quote).next()
    });
    let markdown = text.split("](").skip(1).filter_map(|rest| rest.split(')').next()).map(|link| link.trim().trim_start_matches('<').trim_end_matches('>'));
    quoted.chain(markdown).find_map(|href| linked(&href.replace("&amp;", "&"), folder))
}

impl Pill {
    /// Le son ou la vidéo de devant.
    pub(super) fn media_front(&self) -> Option<Kind> {
        let (question, item) = self.preview.as_ref()?;
        let file = self.question(question).ok()?.item(item)?.1.show.as_ref()?.file.as_ref()?;
        file.kind.filter(|kind| matches!(kind, Kind::Video | Kind::Audio))
    }

    pub(super) fn player(&self) -> Option<&Player> {
        self.player.as_ref().filter(|player| self.preview.as_ref() == Some(&player.of))
    }

    /// Le lecteur de devant, créé au besoin depuis son contenu.
    fn front_player(&mut self) -> Option<&mut Player> {
        self.media_front()?;
        let of = self.preview.clone()?;
        if self.player.as_ref().is_none_or(|player| player.of != of) {
            let show = self.question(&of.0).ok().and_then(|question| question.item(&of.1)).and_then(|(_, item)| item.show.as_ref());
            let (start, end) = show.map_or((None, None), |show| (show.start, show.end));
            let serial = next();
            let seek = start.map(|at| Seek { at: f64::from(at), token: serial });
            let position = start.map_or(0.0, f64::from);
            self.player = Some(Player { of, playing: false, held: false, position, duration: 0.0, serial, seek, start, end, ended: false, failed: false });
        }
        self.player.as_mut()
    }

    pub(super) fn media_view(&self) -> Option<MediaView> {
        self.media_front()?;
        let player = self.player();
        Some(player.map_or(MediaView { playing: false, serial: 0, seek: None }, |player| MediaView { playing: player.playing, serial: player.serial, seek: player.seek }))
    }

    /// Met le lecteur d’accord avec l’écran : devant une dictée ou une saisie, la vidéo se met en pause.
    pub(super) fn follow_media(&mut self) {
        // Un autre contenu est passé devant la vidéo d’un lien : la diapo ne revient pas.
        let lost = self.detour.as_ref().is_some_and(|detour| self.preview.as_ref().is_none_or(|(question, _)| *question != detour.clip));
        if lost {
            if let Some(detour) = self.detour.take() {
                self.queue.retain(|known| known.id != detour.clip);
            }
        }
        if self.front_player().is_none() {
            self.player = None;
            return;
        }
        let talks = matches!(self.phase, Phase::Listening | Phase::Typing { .. });
        let sent = self.transcribing || self.phase == Phase::Thinking;
        let Some(player) = &mut self.player else { return };
        if talks && player.playing {
            (player.playing, player.held, player.serial) = (false, true, next());
        } else if player.held && !talks && !sent {
            (player.playing, player.held, player.serial) = (true, false, next());
        }
        if player.playing {
            self.tale_film_taken();
        }
    }

    /// Ses mots sont partis à un agent : la vidéo reste en pause jusqu’à « reprends ».
    pub(super) fn media_asked(&mut self) {
        if let Some(player) = &mut self.player {
            player.held = false;
        }
    }

    pub(super) fn media_playing(&self) -> bool {
        self.player().is_some_and(|player| player.playing)
    }

    /// Lit, ou reprend : un lecteur fini repart de son début.
    pub(super) fn media_play(&mut self) {
        let Some(player) = self.front_player() else { return };
        if player.ended {
            let at = player.start.map_or(0.0, f64::from);
            (player.ended, player.position) = (false, at);
            player.seek = Some(Seek { at, token: next() });
        }
        (player.playing, player.held, player.serial) = (true, false, next());
    }

    pub(super) fn media_pause(&mut self) {
        let Some(player) = self.front_player() else { return };
        (player.playing, player.held, player.serial) = (false, false, next());
    }

    /// Va à cet instant. Après la fin, une seconde avant elle, et il le dit.
    pub(super) fn media_seek(&mut self, at: f64) -> Option<String> {
        let kind = self.media_front()?;
        let player = self.front_player()?;
        let mut at = at.max(0.0);
        let mut note = None;
        if player.duration > 0.0 && at > (player.duration - 1.0).max(0.0) {
            note = (at > player.duration).then(|| {
                let said = if kind == Kind::Video { crate::kernel::i18n::fr("La vidéo dure {duration} : je suis à la fin.") } else { crate::kernel::i18n::fr("Le son dure {duration} : je suis à la fin.") };
                crate::kernel::i18n::tr(said).replace("{duration}", &clock(player.duration))
            });
            at = (player.duration - 1.0).max(0.0);
        }
        player.serial = next();
        (player.position, player.ended) = (at, false);
        player.seek = Some(Seek { at, token: player.serial });
        // L’extrait est dépassé : la suite se lit.
        if player.end.is_some_and(|end| at >= f64::from(end)) {
            player.end = None;
        }
        note
    }

    pub(super) fn media_skip(&mut self, seconds: i32) -> Option<String> {
        let at = self.front_player()?.position;
        self.media_seek(at + f64::from(seconds))
    }

    pub(super) fn media_seek_end(&mut self) {
        let Some(end) = self.front_player().map(|player| if player.duration > 0.0 { player.duration - 1.0 } else { f64::from(u32::MAX) }) else { return };
        self.media_seek(end);
    }

    /// Le lecteur, pour l’agent : où il en est.
    pub(super) fn media_state(&self) -> Option<serde_json::Value> {
        self.media_front()?;
        let (playing, position, duration) = self.player().map_or((false, 0.0, 0.0), |player| (player.playing, player.position, player.duration));
        Some(serde_json::json!({ "playing": playing, "position": clock(position), "duration": (duration > 0.0).then(|| clock(duration)) }))
    }

    /// `true` : le film est fini, ou ne se lira pas.
    pub(super) fn media_over(&self) -> bool {
        self.player().is_some_and(|player| player.ended || player.failed)
    }

    pub(super) fn media_failed(&self) -> bool {
        self.player().is_some_and(|player| player.failed)
    }

    /// La vue a-t-elle déjà ouvert le fichier ?
    pub(super) fn media_opened(&self) -> bool {
        self.player().is_some_and(|player| player.duration > 0.0 || player.failed)
    }

    /// La vue dit où elle en est. `true` : ce qu’elle montre change.
    pub(super) fn media_heard(&mut self, heard: &Heard) -> bool {
        if self.preview.as_ref().is_none_or(|(question, item)| *question != heard.question || *item != heard.item) {
            return false;
        }
        let Some(player) = self.front_player() else { return false };
        if heard.failed {
            let first = !player.failed;
            (player.failed, player.playing, player.held) = (true, false, false);
            return first;
        }
        if heard.duration > 0.0 {
            player.duration = heard.duration;
        }
        if heard.serial != player.serial {
            return false;
        }
        if let Some(position) = heard.position {
            player.position = position;
        }
        let mut changed = false;
        if let Some(playing) = heard.playing.filter(|playing| *playing != player.playing) {
            (player.playing, player.held) = (playing, false);
            player.ended &= !playing;
            changed = true;
        }
        let cut = player.playing && player.end.is_some_and(|end| player.position >= f64::from(end));
        if cut {
            player.serial = next();
        }
        if cut || heard.ended {
            changed |= !player.ended;
            (player.playing, player.held, player.ended) = (false, false, true);
        }
        if changed && player.ended {
            self.leave_clip();
        }
        changed
    }

    /// Une vidéo liée prend la place de ce qui est devant. Le récit attend, à son mot.
    pub(super) fn open_clip(&mut self, clip: Question) {
        if let Some(detour) = self.detour.take() {
            // Un lien d’une vidéo à une autre : on revient à la même diapo.
            self.queue.retain(|known| known.id != detour.clip);
            self.preview = Some(detour.back);
            self.tale = detour.tale;
        }
        let Some(back) = self.preview.clone() else { return };
        let Some(first) = clip.front() else { return };
        let (tale, resumes) = self.tale_put_aside();
        let id = clip.id.clone();
        self.queue.insert(0, clip);
        self.detour = Some(Detour { clip: id.clone(), back, tale, resumes });
        self.preview = Some((id, first));
        self.player = None;
        self.media_play();
    }

    /// Retour à la diapo du lien, au même mot. `false` : aucune vidéo liée devant.
    pub(super) fn leave_clip(&mut self) -> bool {
        let front = self.preview.as_ref().map(|(question, _)| question.clone());
        if self.detour.as_ref().is_none_or(|detour| front.as_ref() != Some(&detour.clip)) {
            return false;
        }
        let Some(detour) = self.detour.take() else { return false };
        self.queue.retain(|known| known.id != detour.clip);
        self.player = None;
        self.preview = Some(detour.back);
        self.tale_take_back(detour.tale, detour.resumes);
        true
    }

    /// Tout se ferme depuis la vidéo liée : la diapo se ferme avec elle, comme si elle était devant.
    pub(super) fn drop_clip(&mut self) {
        if self.leave_clip() {
            self.tale = None;
        }
    }
}

/// Ouvre dans la grande vue la vidéo d’un lien (`href`), ou la première que lie la page de devant (« lance la
/// vidéo »). La page se lit hors du fil : un partage réseau lent n’attend que lui-même. Absente ou illisible, la vidéo
/// s’ouvre quand même sur sa fiche, qui dit pourquoi.
pub(super) async fn open_linked(state: &std::sync::Arc<crate::kernel::state::AppState>, href: Option<String>) {
    let front = {
        let pill = super::pill();
        pill.preview.as_ref().and_then(|(question, item)| {
            let question = pill.question(question).ok()?;
            let show = question.item(item)?.1.show.as_ref()?;
            let path = viewer::path_of(show).map(PathBuf::from);
            let base = show.base.as_ref().map(PathBuf::from);
            Some((question.conversation.clone(), question.agent.clone(), path, base, show.body.clone()))
        })
    };
    let Some((conversation, agent, path, base, body)) = front else { return };
    let found = tokio::task::spawn_blocking(move || {
        let folder = base.or_else(|| path.as_ref().and_then(|path| path.parent().map(Path::to_path_buf)));
        match href {
            Some(href) => linked(&href, folder.as_deref()),
            None => {
                let text = match &path {
                    Some(path) => super::files::text_of(path).ok()?,
                    None => body,
                };
                first_link(&text, folder.as_deref())
            }
        }
    })
    .await
    .unwrap_or_default();
    match found {
        Some((path, at)) => {
            let clip = super::contents::of_clip(&conversation, &agent, &path, at);
            super::pill().open_clip(clip);
            super::publish(state, false);
        }
        None => super::tell::card(state, &crate::kernel::i18n::tr("Aucune vidéo sur cette page."), false),
    }
}

/// Dit à la voix et au micro ce que la vue lit. `true` : la lecture vient de commencer, la voix se tait.
pub(super) fn mirror(pill: &Pill) -> bool {
    let now = pill.media_playing();
    let before = PLAYING.swap(now, Ordering::Relaxed);
    if before && !now {
        *STOPPED.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(Instant::now());
    }
    now && !before
}

#[cfg(test)]
#[path = "player_tests.rs"]
mod tests;
