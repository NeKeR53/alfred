//! La pastille d’Alfred (AP-2 à AP-5, `docs/agents-et-pastille.md`) : parler à Alfred sans ouvrir sa fenêtre.
//!
//! - **Raccourci global** (`shortcut.rs`) maintenu : la dictée commence à l’appui (micro de la voix d’Alfred, au nom
//!   de la pastille) ; au relâchement, le texte part. Un appui court ouvre la saisie au clavier. Échap ferme.
//! - **Conversation « Pastille »** de l’agent Alfred : ce qui est dit y part, par la coquille de la fenêtre principale
//!   qui fait tourner les conversations (`pill:agent`, comme les passages agentiques des automatisations). La réponse
//!   courte d’Alfred s’affiche dans la pastille ; une longue se lit dans une carte qui défile (AP-54).
//! - **Questions** (`questions.rs`, outil `ask_user`) : une à la fois, les autres attendent (« +n ») ; gardées dans la
//!   base d’Alfred, elles survivent à un redémarrage. La réponse (clic, touche, voix) revient à l’agent comme un
//!   message de sa conversation. Sans réponse, la question reste ; elle se retrouve aussi dans la conversation, où
//!   l’appel d’outil est écrit.
//! - **« Montre-moi »** : le calque plein écran, flouté par le système, montre le contenu d’un élément. L’accord
//!   d’une action annulable attend 5 s (« Annuler ») avant de partir vers l’agent : c’est ce minuteur, côté Alfred,
//!   qui la rend définitive. Une action irréversible part au seul accord explicite.
//! - **Accord des actions vers l’extérieur** (AP-5) : une carte d’accord d’Alfred (« Accord à chaque action ») est
//!   doublée dans la pastille quand aucune fenêtre d’Alfred n’a le focus ; répondre d’un côté ferme l’autre.
//! - **Conversation vocale continue** (AP-12, `live.rs`) : son raccourci (Alt+Maj+C) ; on parle, Alfred répond à
//!   voix haute, la pastille réécoute.
//! - **Répondre en réunion** (AP-13, `meeting.rs`) : un second raccourci ; Alfred repère la question posée en réunion,
//!   prépare une réponse courte, et la dit en son nom dans la réunion sur « Dire ».
//! - L’état vit ici ; les fenêtres (`windows.rs`) l’affichent (`pill.state`, événement `pill:state`) et ne s’ouvrent
//!   que si quelque chose est à montrer.
//! - **Un seul point de départ** (AP-103) : l’icône d’Alfred près de l’heure (`icon.rs`). Son anneau tourne quand il
//!   travaille. Le texte se déroule à côté d’elle (`stage.rs`), puis rentre :
//!   ce qui n’a pas été lu attend dans l’icône (`unread`).
//! - **La pile** (AP-130, `stack.rs`) : l’icône porte le nombre de ce qui attend. Un clic montre les cartes, l’une sur
//!   l’autre, et la ligne des agents.

pub mod api;
pub mod provide;

mod answers;
pub mod activities;
mod aloud;
mod route;
mod dismiss;
mod queue;
mod preview;
mod pointer;
mod replies;
mod view;
mod asking;
mod clipboard;
pub mod closing;
mod commands;
mod dictation;
pub(crate) mod consent;
pub(crate) mod contents;
mod contents_store;
mod conversations_store;
mod launch_store;
mod exchange;
mod face;
pub mod files;
pub(crate) mod followup;
mod gestures;
pub(crate) mod heard_over;
pub mod hearing;
mod home;
pub mod home_life;
pub mod lessons;
pub(crate) mod media_words;
pub(crate) mod player;
mod prepared;
mod shown;
#[cfg(all(test, unix))]
mod tests_envoi_reel;
#[cfg(all(test, unix))]
mod tests_montre_reel;
pub mod icon;
mod kept;
mod ties;
pub(crate) mod launch;
pub mod live;
pub mod meeting;
pub mod orders;
#[cfg(windows)]
mod promotion;
mod publish;
mod news;
mod once;
pub(crate) mod opening;
pub(crate) mod request;
pub(crate) mod settled;
pub(crate) mod subject;
mod triage;
pub mod questions;
mod send;
pub mod shortcut;
mod stack;
pub mod stage;
mod tale;
pub mod tell;
pub(crate) mod typed;
pub mod veil;
#[cfg(windows)]
mod veil_windows;
pub mod viewer;
pub mod voices;
mod written;
pub mod windows;

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use serde::Serialize;
use serde_json::{json, Value};
use tauri::AppHandle;

use crate::kernel::error::{arg, opt_arg, AppError, AppResult};
use crate::ai::api::By;
use crate::kernel::state::AppState;
use crate::voice::api::Origin;
use crate::voice::api::vad::{Endpointer, Endpointing, VadEvent};
use commands::command_result;
pub use aloud::end_of_turn;
#[cfg(test)]
use aloud::spoken;
use aloud::{speak_reply, voice_context, voice_request, voiced};
pub(crate) use asking::{answered_already, approval_answered};
#[cfg(all(test, unix))]
pub use asking::queued_for;
#[cfg(test)]
pub use asking::{announced_as, announced_content, launched, queued};
pub use asking::{approval_closed, ask, ask_and_wait, mirror_approval};
pub use dictation::on_shortcut;
pub(crate) use dictation::listening_failed;
use asking::check_files;
use dictation::{cancel_listening, prepare_to_hear, send_dictation, write};
#[cfg(test)]
use dictation::{silence_verdict, Silence, NO_SPEECH_MS};
pub use pointer::{icon_left, icon_pointed, icon_pressed};
use pointer::{hovered, toggle_agents};
use gestures::{Act, Heard};
#[cfg(test)]
pub(crate) use send::arrows;
pub(crate) use send::{follows, send, send_corrected_later};
use send::{ask_agent, perform, send_routed, send_to_alfred, FreeRequest};
pub(crate) use publish::{keep_changed, refresh_icon};
use publish::{holds_still, publish, rest, stays, wants_overlay, wants_window};
use questions::{Answer, Question};

/// Ce que les fenêtres écoutent.
pub const STATE_EVENT: &str = "pill:state";
/// Demande à la coquille : faire dire un texte à un agent, dans sa conversation, et rendre sa réponse.
pub const AGENT_REQUEST: &str = "pill:agent";
/// Demande à la coquille : ouvrir une conversation dans la page Agent.
pub const OPEN_EVENT: &str = "pill:open";

pub(crate) use kept::KEEP_SETTING;
const CONVERSATION_SETTING: &str = "pill.conversation";
const QUESTIONS_SETTING: &str = "pill.questions";
/// Les tours que l’utilisateur n’a pas écrits (`model.ts`).
const NOT_ASKED: &[&str] = request::NOT_HIS;
/// Windows a déjà reçu la demande de montrer l’icône près de l’heure : une seule fois, son choix compte ensuite.
#[cfg(windows)]
const PROMOTED_SETTING: &str = "pill.trayPromoted";
/// Raccourcis de la fenêtre d’Alfred que l’utilisateur a changés (`src/shell/shortcuts.ts`).
const WINDOW_SHORTCUTS: &str = "shell.shortcuts";
/// Une réponse plus longue ne tient pas dans la pastille : elle se lit dans sa carte (AP-54).
pub const SHORT_REPLY: usize = 140;
/// Délai d’« Annuler » après un accord (D-688 de socle-ui).
pub const UNDO_MS: i64 = 5_000;
/// Une réponse courte reste ce temps, et tant que la voix la dit ; puis elle rentre dans l’icône.
const REPLY_MS: u64 = 6_000;
/// « J’écoute la réunion », ou sa panne.
const HEARING_MS: u64 = 4_500;
/// « Fait », « Mails s’en occupe ».
const BRIEF_MS: u64 = 2_600;
/// Une réponse rentrée se retrouve d’un clic sur l’icône pendant ce temps.
const RECENT: Duration = Duration::from_secs(5 * 60);
/// Le pointeur est parti : la ligne des agents se referme.
const AGENTS_AFTER: Duration = Duration::from_secs(3);
/// Une question posée depuis moins longtemps est fraîche : les mots de l’utilisateur y répondent (AP-117).
const FRESH: Duration = Duration::from_secs(2 * 60);
/// Ce qu’une carte montre au plus d’une réponse ; la suite se lit dans la conversation.
const MAX_SHOWN: usize = 12_000;
/// Texte tapé ou dit, au plus.
const MAX_TEXT: usize = 4_000;

static APP: OnceLock<AppHandle> = OnceLock::new();

/// Ce que montre la pastille, en dehors de la question.
#[derive(Debug, Clone, PartialEq, Serialize, Default)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum Phase {
    #[default]
    Closed,
    Listening,
    /// Saisie au clavier ; `change` : la modification d’un élément montré (question, élément).
    Typing {
        #[serde(skip_serializing_if = "Option::is_none")]
        change: Option<(String, String)>,
    },
    Thinking,
    Reply {
        text: String,
        /// Ce qui la relie à sa demande (AP-143).
        #[serde(flatten)]
        reminder: Option<subject::Reminder>,
    },
    /// Une nouvelle, dite en une phrase ; puis elle attend dans la pile (AP-130).
    Report {
        #[serde(flatten)]
        report: Report,
    },
    Failed {
        message: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        conversation: Option<String>,
    },
    /// Répondre en réunion (AP-13) : recherche, carte question et réponse, voix, fait ou panne.
    Meeting {
        #[serde(flatten)]
        view: meeting::View,
    },
    /// Accord donné ; `undo` tant que l’action peut encore être retenue.
    Confirmed {
        #[serde(skip_serializing_if = "Option::is_none")]
        message: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        undo: Option<Undo>,
    },
}

/// Compte rendu montré par la pastille.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    /// Son numéro et son heure.
    #[serde(flatten)]
    stamp: stack::Stamp,
    /// Ce que « Ouvrir » ouvre : une conversation, ou le fil d’un agent (`agent:<id>`, [`tell::AGENT_TARGET`]).
    pub conversation: String,
    pub text: String,
    /// Ce qui la relie à sa demande (AP-143).
    #[serde(flatten)]
    pub reminder: Option<subject::Reminder>,
    /// La nouvelle en quelques mots, dite par un travail de fond (AP-51).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// L’agent qui l’a trouvée ; absent : Alfred.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<activities::Worker>,
    /// Le travail n’a pas pu se faire (AP-63) : la carte montre une erreur, `text` en est la cause.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub failed: bool,
    /// Il finit par une question : il reste jusqu’au geste de l’utilisateur, il ne part jamais seul.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub asks: bool,
    /// Le contenu annoncé : « Ouvrir » le montre en grand, à la place de la conversation (AP-113, `contents.rs`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    /// La phrase que l’agent a marquée pour la voix : la barre dit la même (AP-145).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub say: Option<String>,
    /// L’utilisateur a demandé à le voir : sa carte attend qu’il la ferme (AP-145).
    #[serde(skip)]
    pub asked_to_see: bool,
    /// Il répond à ce que l’utilisateur a demandé : il n’attend ni la fin d’un appel, ni celle d’un plein écran.
    #[serde(skip)]
    pub wanted: bool,
    /// La suite d’une question répondue (AP-182) : réussie, elle s’annonce et ne se garde pas.
    #[serde(skip)]
    pub settled: bool,
    /// Il a déjà paru : il revient, sans passer devant une question.
    #[serde(skip)]
    pub said: bool,
    /// Les nouvelles qu’il réunit (« 3 nouvelles », `news.rs`).
    #[serde(skip)]
    pub members: Vec<Report>,
    /// Le tour qu’elle raconte (AP-161, `once.rs`).
    #[serde(skip)]
    pub turn: Option<String>,
    /// La suite d’une réunion à choisir (AP-147) : sa carte.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub suite: Option<Box<crate::meetings::api::View>>,
}

impl Report {
    /// Un texte à dire pour cette conversation.
    pub fn of(conversation: &str, text: &str) -> Self {
        Self { stamp: stack::Stamp::new(), conversation: conversation.into(), text: text.into(), reminder: None, title: None, agent: None, failed: false, asks: false, content: None, say: None, asked_to_see: false, wanted: false, said: false, members: Vec::new(), turn: None, suite: None, settled: false }
    }
}

impl Report {
    fn kind(&self) -> triage::Kind {
        match self {
            Report { failed: true, .. } => triage::Kind::Broken,
            Report { asks: true, .. } => triage::Kind::Question,
            Report { suite: Some(_), .. } => triage::Kind::Question,
            Report { asked_to_see: true, .. } => triage::Kind::Asked,
            _ => triage::Kind::News,
        }
    }

    /// Sa carte attend-elle dans la pile ?
    fn keeps(&self) -> bool {
        triage::keeps(self.kind())
    }
}

impl Phase {
    /// Le contenu qu’annonce ce message.
    fn content(&self) -> Option<&str> {
        match self {
            Phase::Report { report } => report.content.as_deref(),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Undo {
    pub id: String,
    pub expires_at: i64,
    /// Le geste se joue quand l’action est faite, pas maintenant.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub waits: bool,
}

/// Ce que « Fermer » ferme, sans la pastille (AP-61).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
enum Surface {
    /// Réponse, résultat ou panne.
    Message,
    Question,
}

/// Ce qui se montre un instant, puis s’en va de lui-même.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Passing {
    /// Réponse, ou accord donné.
    Message,
    /// Nouvelle ou panne : son temps se compte devant l’utilisateur (`news.rs`).
    News,
    /// « Mails s’en occupe ».
    Sent,
    /// « J’écoute la réunion », ou sa panne.
    Hearing,
    /// Le geste.
    Done,
}

/// L’état de la pastille.
#[derive(Debug, Default)]
pub struct Pill {
    /// Les suites de questions répondues (AP-182).
    settled: settled::Settled,
    /// La nouvelle qu’on annonce en est une.
    closing_loop: bool,
    /// Les tours déjà annoncés et dits (AP-161).
    turns: once::Turns,
    pub phase: Phase,
    pub queue: Vec<Question>,
    /// Questions dont la réponse part : cachées, rendues si l’envoi échoue.
    answering: HashSet<String>,
    /// Accords fermés d’une croix (AP-145) : l’agent attend toujours, sur son icône et dans sa conversation. Leur carte
    /// ne revient pas.
    put_away: HashSet<String>,
    /// Questions déjà dites à voix haute : une seule fois, même si deux tours les rencontrent (AP-134).
    asked_aloud: HashSet<String>,
    /// Questions pas encore sorties en pop-up : il dicte, écrit ou lit au centre (AP-150).
    due: Vec<String>,
    /// La grande vue s’est ouverte sans geste : elle ne prend pas le clavier (AP-150).
    quiet_preview: bool,
    /// Réponse donnée au centre : la vue qu’elle avait, rouverte si elle ne part pas (AP-156).
    answered_at_center: Option<(String, String)>,
    /// Questions rangées (AP-150) : × ou Échap, ou gardées d’avant le redémarrage. Comptées, elles se retrouvent dans
    /// l’icône et ne ressortent jamais seules.
    shelved: HashSet<String>,
    /// Contenu montré par le calque : question et élément.
    pub preview: Option<(String, String)>,
    /// Le contenu ouvert que la page n’a pas encore dessiné (`opening.rs`).
    opening: Option<opening::Opening>,
    /// La question ou le contenu ouvert en grand par des mots dits : son échec se dit aussi (AP-134).
    opened_aloud: Option<String>,
    /// Les pages du seul document montré, dites par la fenêtre une fois qu’il est ouvert.
    pages: Option<Pages>,
    /// Le son ou la vidéo de devant (AP-179, `player.rs`), et la vidéo ouverte par un lien.
    player: Option<player::Player>,
    detour: Option<player::Detour>,
    /// Alfred raconte ce que montre le calque (AP-129, `tale.rs`).
    tale: Option<tale::Tale>,
    /// Numéro de la dernière demande de l’utilisateur ; une réponse d’agent plus ancienne ne remplace rien.
    pub generation: u64,
    /// Le raccourci qui a ouvert la dernière dictée : la pastille le rappelle.
    dictated_by: shortcut::Slot,
    /// Un appui court sur « Dicter » garde le micro ouvert (AP-34) ; vrai seulement pendant l’écoute.
    hands_free: bool,
    /// La pastille a été fermée pendant cette demande : sa réponse ne la rouvre pas.
    dismissed: Option<u64>,
    /// La ligne des agents, à côté de l’icône.
    agents: Agents,
    /// Le pointeur attend sur l’icône : Alfred dit ce qu’il fait.
    hover: bool,
    /// Une réponse courte est rappelée d’un clic : elle reste jusqu’au clic suivant.
    opened: bool,
    /// Quand chaque nouvelle est apparue à l’écran (AP-157, `news.rs`).
    appeared: HashMap<String, std::time::Instant>,
    /// Ce qui s’est dit et n’a pas été lu, une nouvelle par carte (AP-130).
    unread: std::collections::VecDeque<Report>,
    /// « À retrouver » (AP-167, `kept.rs`) : derrière ce qui attend, jamais compté.
    later: std::collections::VecDeque<kept::Seen>,
    /// Quand une carte vue est rentrée là par la dernière fermeture.
    returned: Option<std::time::Instant>,
    /// La pile des notifications, ouverte ou non.
    stack: stack::Stack,
    /// La dernière réponse courte, rentrée d’elle-même.
    recent: Option<(String, Option<subject::Reminder>, std::time::Instant)>,
    /// Un oui vient de prendre effet : son geste se joue.
    done: Option<Done>,
    /// La demande en cours, telle que dite ou tapée : la carte d’une réponse longue la rappelle.
    asked: Option<String>,
    /// Les mots de cette demande, et à qui elle est confiée (AP-91).
    sent: Option<Sent>,
    /// Comptes rendus qui attendent que la pastille soit libre.
    reports: std::collections::VecDeque<Report>,
    /// Étape du plan de l’agent pendant cette demande (« 2/4 · Écrire la page »).
    plan: Option<String>,
    /// Ce que la pastille dit de l’écoute d’une réunion.
    hearing: Option<hearing::Note>,
    /// La réunion qui s’enregistre : son signe reste à côté de l’icône, du premier au dernier moment.
    recording: Option<hearing::Recording>,
    /// La réunion montrée en grand, au centre de l’écran.
    meeting: Option<hearing::Big>,
    /// La grande vue fermée en dernier : « rouvre » la rend (AP-171).
    closed: Option<orders::Closed>,
    /// La bibliothèque de voix, pour lire « avec ma voix » (AP-171).
    /// La commande qui défait la dernière (« annule »).
    undo: Option<crate::desk::api::Desk>,
    /// La dernière phrase dite à voix haute (« répète »).
    pub(crate) last_said: Option<String>,
    voices: Vec<crate::voice::api::LibraryVoice>,
    /// Les derniers mots se sont faits tout de suite (AP-174).
    acted: bool,
    /// Ce que Laya a lu pour son dernier geste (« non, pas ça »).
    acted_read: Option<String>,
    /// L’action que Laya a lue dans les mots qui arrivent, et, sinon, ce qu’elle a lu (AP-174).
    decided: Option<(String, orders::Order)>,
    unseen: Option<String>,
    /// Accord irréversible parti : son geste se joue quand l’action est faite (question, ce que dit Alfred).
    awaited: Option<(String, Option<String>)>,
    /// Accord annulable en attente de son délai : identifiant (celui de la question), réponse à envoyer.
    pending_undo: Option<(String, Question, Answer)>,
    /// Le nom qu’Alfred vient de donner à une voix, tant qu’il s’annule.
    named: Option<voices::Applied>,
    /// Voix déjà demandées (réunion, moment), et personnes dont la voix a été proposée à garder (réunion, nom).
    asked_voices: Vec<(String, crate::meetings::api::Moment)>,
    asked_keeps: Vec<(String, String)>,
    /// Mots que Laya n’a pas compris : l’agent dira le geste qu’ils voulaient (AP-112, `lessons.rs`).
    unclear: Vec<lessons::Unclear>,
    /// Ce que l’agent d’un fil lira avec le prochain message de l’utilisateur (AP-130, `typed.rs`).
    notes: Vec<typed::Note>,
    /// Quand chaque question en attente a été posée, depuis le lancement : une question gardée d’avant n’y est pas.
    posed: HashMap<String, std::time::Instant>,
    /// Début de la conversation vocale en cours.
    live_since: Option<std::time::Instant>,
    /// Questions revenues à l’écran par un geste de l’agent : la fin de son tour ne les retire pas.
    taken_back: HashSet<String>,
    /// Le dernier geste de Laya : les mots suivants peuvent le corriger.
    made: Option<lessons::Made>,
    /// Phrases à apprendre.
    lessons: Vec<lessons::Lesson>,
    /// Gestes à noter dans le journal de l’aiguilleur : le fil d’Alfred les montre (AP-120).
    noted: Vec<lessons::Noted>,
    /// Alfred mène lui-même la demande en cours. Faux pendant que Laya lit, pour un geste, et quand un autre agent l’a :
    /// son anneau ne tourne pas (AP-120).
    took: bool,
    /// Qui vient de parler : une phrase de suite lui revient (AP-127, `exchange.rs`).
    exchange: Option<exchange::Exchange>,
    /// Une dictée finie se transcrit : ses mots peuvent encore retenir l’accord qui attend (AP-111).
    transcribing: bool,
    /// Contenus annoncés, les plus récents en dernier (AP-113).
    contents: std::collections::VecDeque<contents::Announced>,
    /// Le fil que l’utilisateur a sous les yeux dans Alfred.
    viewed: Option<String>,
    /// Le dernier montré par un message, et quand : « montre » en parle encore.
    last_content: Option<(String, std::time::Instant)>,
}

/// La ligne des agents.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Agents {
    #[default]
    Closed,
    /// Ouverte d’un clic : elle se referme quand le pointeur s’en va.
    Pointed,
    /// Ouverte par son raccourci : un second appui la referme.
    Kept,
}

/// Le oui donné à cette question a pris effet (AP-104).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Done {
    /// La question : la page joue le geste sur son objet.
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

/// Une demande libre partie de la pastille. Alfred dit « Mails s’en occupe » quand l’aiguilleur l’a confiée seul, ou
/// quand une correction l’a confiée à un autre agent (AP-91).
#[derive(Debug, Clone, PartialEq)]
struct Sent {
    /// La demande de la pastille à laquelle elle appartient : une autre l’efface.
    generation: u64,
    text: String,
    /// Agents qui l’ont reçue ; la flèche n’en montre qu’un, sans doute possible.
    to: Vec<Handed>,
    /// Un agent l’a rendue : Alfred choisit, et la flèche suit son choix.
    given_back: bool,
    /// « Mails s’en occupe » a été dit.
    told: bool,
}

#[derive(Debug, Clone, PartialEq)]
struct Handed {
    id: String,
    name: String,
    /// On l’a vu au travail depuis : quand il s’arrête, il a fini.
    worked: bool,
}

/// [`Sent`], pour la fenêtre.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SentView {
    pub text: String,
    /// Nom de l’agent ; absent : Alfred s’en occupe, ou plusieurs agents.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// Déjà annoncé : il ne se redit qu’au survol de l’icône.
    pub told: bool,
}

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
    pub recording: Option<hearing::Recording>,
    /// La réunion montrée en grand, au centre de l’écran.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meeting: Option<hearing::Big>,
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
    pub cards: Vec<stack::Card>,
    /// Combien attendent : le nombre sur l’icône.
    pub awaiting: usize,
    /// La pile est ouverte.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stack: Option<stack::StackView>,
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
    pub tale: Option<tale::Telling>,
    /// Un son ou une vidéo devant : ce que la vue doit en faire (AP-179).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub media: Option<player::MediaView>,
}

/// Ce qui montre un lien suivi (AP-166).
#[derive(Debug, Clone, PartialEq)]
enum Showing {
    /// Un contenu au centre, par sa question.
    Content(String),
    /// La carte de devant.
    Card(String),
    Meeting(String),
    /// Le message de la barre.
    Message,
}

/// Où en est un document qui se montre page par page.
#[derive(Debug, Clone, PartialEq)]
struct Pages {
    of: (String, String),
    count: usize,
    at: usize,
}

/// Ce qu’il reste à faire hors du verrou après un changement.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    None,
    /// Dire un texte à l’agent de cette conversation ; `question` : la question à retirer si l’envoi réussit.
    Send { conversation: Option<String>, text: String, question: Option<String>, contexts: Vec<Value>, said: questions::Said },
    /// Répondre à une carte d’accord d’Alfred.
    Approval { id: String, option: String },
    /// Lancer l’action que l’agent a préparée pour cette réponse (AP-111).
    Run { question: Box<Question>, answer: Answer, contexts: Vec<Value> },
    /// La réponse à une question d’Alfred sur une voix de la réunion : il agit, sans agent (AP-114).
    Own(voices::Step),
    /// Laisser courir le délai d’« Annuler ».
    Delay { id: String },
    /// Ouvrir une conversation dans la fenêtre principale. Vide : celle de la pastille.
    Open { conversation: String },
    /// « Ouvre Alfred » : la fenêtre principale vient devant, sur sa page.
    Reveal,
    /// Ce qu’un ordre d’affichage fait hors de la pastille (AP-171) : voix, écoute.
    Order(orders::Order),
    /// L’utilisateur a fermé la question sans répondre : l’agent l’apprend, sans rien montrer (AP-130).
    Closed { conversation: String, text: String },
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// Ce que la coquille sait de la demande, complété par ce que la réponse porte en caché.
fn about(known: Option<subject::Reminder>, found: Option<subject::Reminder>) -> Option<subject::Reminder> {
    let request = found.as_ref().and_then(|found| found.request.clone());
    let mut reminder = known.or(found)?;
    reminder.request = request.or(reminder.request);
    Some(reminder)
}

/// Le texte d’une réponse tel que la carte le montre : entier, et coupé avec « … » au-delà de `MAX_SHOWN`, sans signe
/// ouvert.
fn shown_text(text: &str) -> String {
    crate::kernel::inline_text::cut(text, MAX_SHOWN)
}

/// La réponse part : l’action préparée se lance, sinon l’agent s’en charge.
fn leaves(question: Question, answer: Answer) -> Effect {
    let contexts = questions::shown_context(&question, &answer);
    if prepared::of(&question, &answer).is_some() {
        return Effect::Run { question: Box::new(question), answer, contexts };
    }
    Effect::Send {
        conversation: Some(question.conversation.clone()),
        text: questions::answer_text(&question, &answer),
        question: Some(question.id.clone()),
        contexts,
        said: questions::said(&question, &answer),
    }
}

/// Les premiers mots de la demande à laquelle la question répond, quand l’agent ne l’a pas résumée (AP-145).
fn request_of(state: &AppState, conversation: &str) -> Option<String> {
    let data: Value = crate::kernel::blocking::run(|| {
        let db = state.app_db.lock().ok()?;
        let data = conversations_store::data_of(&db, conversation)?;
        serde_json::from_str(&data).ok()
    })?;
    let turn = data["turns"].as_array()?.iter().rev().find(|turn| !NOT_ASKED.iter().any(|start| turn["id"].as_str().is_some_and(|id| id.starts_with(start))))?;
    subject::clean_request(turn["user"]["text"].as_str()?)
}

/// Ce que l’agent apprend d’un message dit dans la pastille.
fn pill_context() -> Value {
    json!({
        "title": "Pastille",
        "text": format!(
            "Message dit dans la pastille d’Alfred, près de l’heure, sur l’écran de l’utilisateur. Réponds en une phrase courte ({SHORT_REPLY} caractères au plus), lisible d’un coup d’œil. Exception : l’utilisateur demande un contenu. Un mail, un ticket, un agenda, un document, ou ce qu’il demande de montrer : `ask_user` avec un élément et son `show` par contenu, qui s’ouvrent au centre de l’écran ; `together` s’ils se lisent ensemble. Des photos, des diapositives, plus de 3 contenus : un élément par photo ou par page, montrés en présentation. Une liste ou un résumé à lire vite : donne-le en entier, sans renvoyer à une conversation, la pastille le fait défiler. Pour une question ou un choix : `alfred ask_user`. Une question s’affiche aussitôt devant lui : elle a toujours ses choix, ou finit par « ? ». Pas de question de politesse (« Autre chose ? », « Ça vous va ? ») : une réponse dont la dernière phrase finit par « ? » devient une question à laquelle il doit répondre. Pour montrer un contenu préparé ou proposer une action chez un service (mail, ticket, message) : `ask_user` avec `show`, son `action` et le `run` qui la fait, qu’Alfred lance dès l’accord ; sans `run`, attends l’accord. Un geste à l’écran (diapo, pause, ouvrir, fermer, voix, écoute) : `alfred screen <action>` d’abord, sans enquête, puis une phrase courte au plus. {}",
            subject::INSTRUCTION
        ),
    })
}

#[track_caller]
fn pill() -> crate::kernel::held::Guard<'static, Pill> {
    let mut pill = pill_lock().lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    tell::note_ended(&mut pill);
    pill
}

fn pill_lock() -> &'static crate::kernel::held::Mutex<Pill> {
    static PILL: OnceLock<crate::kernel::held::Mutex<Pill>> = OnceLock::new();
    PILL.get_or_init(|| crate::kernel::held::Mutex::new("pastille", Pill::default()))
}

/// La pastille est-elle prise, et d’où (gardien des verrous, AP-185) ? Sans l’attendre.
pub(crate) fn taken() -> Option<crate::kernel::held::Taken> {
    pill_lock().taken()
}

/// Gel d’essai (copie isolée, AP-185) : la tenir sans la rendre.
pub(crate) fn freeze() -> ! {
    let _pill = pill();
    crate::kernel::liveness::forever()
}

/// Essais : la prendre sans la rendre, comme le défaut d’AP-184.
#[cfg(all(test, unix))]
pub(crate) fn hold_for_test() -> crate::kernel::held::Guard<'static, Pill> {
    pill()
}

/// Le raccourci que la pastille rappelle : celui qui a ouvert la dictée.
fn shortcut_text(pill: &Pill) -> String {
    shortcut::wanted(pill.dictated_by)
}

/// Pendant la dictée mains libres (AP-34), Échap est pris pour tout le système ; la réponse en réunion le tient
/// elle-même. La conversation continue ne le prend jamais : il reste à l’application active.
fn sync_escape(hands_free: bool) {
    static HELD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if HELD.swap(hands_free, std::sync::atomic::Ordering::Relaxed) == hands_free {
        return;
    }
    if hands_free {
        shortcut::escape(true);
    } else if !meeting::active() {
        shortcut::escape(false);
    }
}

/// La réponse en réunion est finie : Échap revient au système, sauf si une dictée mains libres commencée entre-temps
/// le tient.
fn free_escape() {
    if !pill().is_hands_free() && !meeting::active() {
        shortcut::escape(false);
    }
}

/// La conversation de la pastille a confié le travail : Alfred ne réfléchit plus, il attend (AP-58). Ce qu’il répondrait
/// encore dans ce tour se montre quand même.
fn work_entrusted(conversation: &str) {
    let Some(state) = shared() else { return };
    let ours = pill().thinks() && pill_conversation(&state).is_ok_and(|id| id == conversation);
    if !ours {
        return;
    }
    let changed = pill().entrusts();
    if changed {
        publish(&state, false);
    }
}

/// Celui qui mène cette conversation (identifiant, nom), si ce n’est pas Alfred : un agent, ou un worker (AP-64).
fn other_leader(state: &AppState, conversation: &str) -> Option<(String, String)> {
    let agent = match conversation.strip_prefix(tell::AGENT_TARGET) {
        Some(agent) => agent.to_string(),
        None => state.port::<dyn crate::agents::api::Roster>().agent_of(state, conversation),
    };
    if agent != crate::agents::api::ALFRED {
        let name = state.port::<dyn crate::agents::api::Roster>().find(state, &agent).ok().flatten().map(|found| found.definition.name);
        return Some((agent.clone(), name.unwrap_or(agent)));
    }
    state.port::<dyn crate::agents::api::Delegations>().is_delegate(state, conversation)
        .then(|| (crate::agents::api::WORKER.to_string(), crate::kernel::i18n::tr("Worker")))
}

/// La réponse de cette conversation se lit-elle dans le fil d’Alfred (ni un autre agent, ni un délégué) ?
pub(crate) fn in_alfred_thread(state: &AppState, conversation: &str) -> bool {
    other_leader(state, conversation).is_none()
}

/// Une seule tâche touche les fenêtres, dans l’ordre des demandes. Une tâche par demande les croisait : une ancienne
/// petite taille s’appliquait après la grande et la carte restait coupée, ou une fermeture suivait l’ouverture.
fn show_windows(change: windows::Change) {
    static WANTED: Mutex<windows::Change> = Mutex::new(windows::Change::NONE);
    static RUNNING: Mutex<bool> = Mutex::new(false);
    let Some(app) = APP.get().cloned() else { return };
    WANTED.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).merge(change);
    if std::mem::replace(&mut *RUNNING.lock().unwrap_or_else(|poisoned| poisoned.into_inner()), true) {
        return;
    }
    // Hors du fil des événements : construire une fenêtre depuis le gestionnaire du raccourci bloquerait Windows.
    background(async move {
        loop {
            let mut change = {
                // Le verrou de la tâche couvre la lecture : une demande arrivée ici est vue, ou lance la suivante.
                let mut running = RUNNING.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                let change = std::mem::take(&mut *WANTED.lock().unwrap_or_else(|poisoned| poisoned.into_inner()));
                if change.is_empty() {
                    *running = false;
                    return;
                }
                change
            };
            // Une notification du système occupe le coin : Alfred attend qu’elle parte, dix secondes au plus.
            for _ in 0..40 {
                if !change.patient || !stage::noticed() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(250)).await;
                change.merge(std::mem::take(&mut *WANTED.lock().unwrap_or_else(|poisoned| poisoned.into_inner())));
            }
            windows::apply(&app, change).await;
        }
    });
}

pub(crate) fn shared() -> Option<Arc<AppState>> {
    AppState::running()
}

/// Tâche de fond de la pastille. Elle part de n’importe quel fil (raccourci global, menu de l’icône) et cède son fil
/// d’exécution pendant un accès à la base ou au disque (`blocking::off_workers`).
pub(crate) fn background<F>(future: F)
where
    F: std::future::Future + Send + 'static,
    F::Output: Send + 'static,
{
    drop(tauri::async_runtime::spawn(crate::kernel::blocking::off_workers(future)));
}

/// Branche la pastille au démarrage : questions gardées, raccourci, événement « Parler à Alfred ».
pub fn install(app: &AppHandle, state: &Arc<AppState>) {
    let _ = APP.set(app.clone());
    state.runs();
    let mut cut = Vec::new();
    let stored_questions = match state.app_db.lock() {
        Ok(db) => {
            let read = |key: &str| crate::kernel::app_db::get_setting(&db, key).ok().flatten();
            let wanted = shortcut::resolve(|slot| read(slot.setting()), read(WINDOW_SHORTCUTS).as_ref());
            for slot in shortcut::Slot::ALL {
                shortcut::remember(slot, &wanted[slot as usize]);
            }
            kept::set_keep(read(KEEP_SETTING).as_ref());
            if let Err(error) = kept::restore(&db, &mut pill()) {
                log::warn!("Cartes de la pile non reprises : {}", error.message);
            }
            // Avant que la fenêtre ne relance un tour : ce qui est « en cours » vient de l’arrêt.
            match kept::cut_turns(&db) {
                Ok(found) => cut = found,
                Err(error) => log::warn!("Tours coupés par l’arrêt non relus : {}", error.message),
            }
            crate::kernel::app_db::get_setting(&db, QUESTIONS_SETTING).ok().flatten()
        }
        Err(_) => None,
    };
    if let Some(kept) = stored_questions.and_then(|value| serde_json::from_value::<Vec<Question>>(value).ok()) {
        pill().restore_questions(kept);
    }
    // L’agent se lit hors du verrou de la base.
    for report in cut {
        let agent = tell::worker(state, &state.port::<dyn crate::agents::api::Roster>().agent_of(state, &report.conversation));
        pill().file(Report { agent, ..report });
    }
    shortcut::apply(app);
    activities::install(state);
    publish(state, false);
    state.port::<dyn crate::desk::api::Silence>().restore(state);
    // Programmé avant l’arrêt : à l’heure, ou en retard, il part ou le dit.
    launch::watch(state);
    // La page se charge cachée : le premier mot d’Alfred n’attendra pas.
    let prepared = app.clone();
    background(async move { windows::prepare(&prepared) });
    home_life::start(app);
    #[cfg(windows)]
    keep_icon_visible(state);
    // L’aiguilleur télécharge son modèle s’il manque (AP-91).
    state.port::<dyn crate::ai::api::Decisions>().ensure_after_startup(state);
}

/// Windows range toute nouvelle icône sous « ^ ». Alfred demande une fois qu’elle reste près de l’heure ; s’il la range
/// ensuite, l’utilisateur décide.
#[cfg(windows)]
fn keep_icon_visible(state: &Arc<AppState>) {
    let state = state.clone();
    std::thread::spawn(move || {
        let done = state.app_db.lock().ok().and_then(|db| crate::kernel::app_db::get_setting(&db, PROMOTED_SETTING).ok().flatten()).is_some();
        promotion::promote_once(done, || {
            if let Ok(db) = state.app_db.lock() {
                let _ = crate::kernel::app_db::set_setting(&db, PROMOTED_SETTING, &json!(true));
            }
        });
    });
}

/// La demande part à la voix (ou tapée, si le réglage le veut) : l’agent apprend qu’il doit donner sa phrase à dire
/// (`alfred say`), et sa réponse sera dite.
/// Le contenu annoncé `id` s’ouvre s’il vient de le demander (AP-171). Sans demande, ou devant un appel, une réunion ou
/// des mots en cours, il reste annoncé.
pub(crate) async fn open_if_asked(state: &Arc<AppState>, conversation: &str, id: &str, told: bool, now: bool) -> bool {
    let opened = match request::take(state, conversation, told, now) {
        Some(request::Asked::Launch) => pill().open_launched(id),
        Some(request::Asked::See) => news::may_come().await && pill().open_asked(id),
        None => false,
    };
    if opened {
        run(state, Effect::None).await;
    }
    opened
}

/// Une présentation est ouverte : Laya reste chaude.
pub(crate) fn has_tale() -> bool {
    pill().tale.is_some()
}

/// Échap pris pour tout le système (AP-13, AP-34) : la réponse en réunion ou la dictée mains libres s’arrête.
pub fn on_escape() {
    meeting::stop();
    let Some(state) = shared() else { return };
    let dictating = {
        let mut pill = pill();
        let dictating = pill.is_hands_free();
        if dictating {
            pill.dismiss();
        }
        dictating
    };
    if dictating {
        publish(&state, false);
        cancel_listening(&state);
    }
}

/// La pastille montre l’étape de « Répondre en réunion ».
fn meeting_show(state: &AppState, view: meeting::View) {
    {
        let mut pill = pill();
        if !matches!(pill.phase, Phase::Meeting { .. }) {
            pill.set_news_aside();
            pill.generation += 1;
            pill.dismissed = None;
            pill.agents = Agents::Closed;
            pill.preview = None;
        }
        pill.phase = Phase::Meeting { view };
    }
    publish(state, false);
}

/// Le parcours est fini : la pastille se ferme, ou garde la panne affichée (« Ouvrir », « Fermer »).
fn meeting_ended(state: &AppState, end: meeting::End) {
    {
        let mut pill = pill();
        if !matches!(pill.phase, Phase::Meeting { .. }) {
            return;
        }
        if !matches!(end, meeting::End::Failed(_)) {
            pill.phase = Phase::Closed;
        }
    }
    publish(state, false);
}

/// Ferme une carte de « Répondre en réunion » restée affichée.
fn meeting_close(state: &AppState) {
    {
        let mut pill = pill();
        if !matches!(pill.phase, Phase::Meeting { .. }) {
            return;
        }
        pill.phase = Phase::Closed;
    }
    publish(state, false);
}

/// « Parler en continu » (menu de l’icône, AP-146) : la conversation commence.
pub fn talk_live() {
    if let Some(state) = shared() {
        live::start(&state);
    }
}

/// Un clic sur une notification du système : la pile s’ouvre sur sa carte la plus récente, sinon les agents (AP-149).
#[cfg(target_os = "macos")]
pub fn show_news() {
    let Some(state) = shared() else { return };
    {
        let mut pill = pill();
        if !pill.stack_seen() && !pill.holds_nothing() {
            pill.open_kept();
            pill.uncover_stack();
        } else if !pill.stack.open {
            pill.agents = Agents::Pointed;
        }
    }
    publish(&state, false);
}

/// « Parler à Alfred » (menu de l’icône) : la pastille s’ouvre en saisie au clavier.
pub fn talk() {
    let Some(state) = shared() else { return };
    write(&state);
}

/// Conversation « Pastille » de l’agent Alfred : celle gardée, ou un identifiant neuf que la coquille créera.
fn pill_conversation(state: &AppState) -> AppResult<String> {
    let db = state.app_db.lock().map_err(|_| AppError::new("La base d’Alfred est indisponible."))?;
    if let Some(id) = crate::kernel::app_db::get_setting(&db, CONVERSATION_SETTING)?.and_then(|value| value.as_str().map(str::to_string)) {
        return Ok(id);
    }
    let id = format!("pastille-{}", uuid::Uuid::new_v4().simple());
    crate::kernel::app_db::set_setting(&db, CONVERSATION_SETTING, &json!(id))?;
    Ok(id)
}

/// Fait ce que le changement demande, hors du verrou.
fn run(state: &Arc<AppState>, effect: Effect) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + '_>> {
    Box::pin(async move {
        match effect {
            Effect::None => publish(state, false),
            Effect::Approval { id, option } => {
                state.port::<dyn crate::agents::api::Approvals>().answer(&id, &option);
                publish(state, false);
            }
            Effect::Open { conversation } => {
                // Une réunion annoncée se montre en grand, sans ouvrir l’application.
                if let Some((meeting, view)) = hearing::offered(&conversation) {
                    hearing::enlarge(state, Some(meeting), Some(view));
                    return publish(state, false);
                }
                let conversation = match conversation {
                    empty if empty.is_empty() => pill_conversation(state).unwrap_or(empty),
                    known => known,
                };
                state.emit(OPEN_EVENT, open_target(&conversation));
                state.port::<dyn crate::entry::api::MainWindow>().open(crate::entry::api::Reason::Conversation);
                publish(state, false);
            }
            Effect::Reveal => {
                publish(state, false);
                state.port::<dyn crate::entry::api::MainWindow>().open(crate::entry::api::Reason::Voice);
            }
            Effect::Order(order) => {
                publish(state, false);
                orders::carry_out(state, order);
            }
            Effect::Closed { conversation, text } => {
                publish(state, false);
                let state = state.clone();
                background(async move {
                    let told = ask_agent(&state, uuid::Uuid::new_v4().to_string(), &conversation, false, text, Vec::new(), questions::Said::default(), None).await;
                    if let Err(error) = told {
                        log::warn!("Question fermée, sans trace chez l’agent : {}", error.message);
                    }
                });
            }
            Effect::Delay { id } => {
                publish(state, false);
                let state = state.clone();
                background(async move {
                    tokio::time::sleep(Duration::from_millis(UNDO_MS as u64)).await;
                    let effect = pill().undo_expired(&id);
                    run(&state, effect).await;
                });
            }
            Effect::Own(step) => {
                publish(state, false);
                let state = state.clone();
                background(async move { voices::perform(&state, step).await });
            }
            Effect::Run { question, answer, contexts } => {
                publish(state, false);
                let generation = pill().generation;
                let state = state.clone();
                background(async move {
                    let voiced = voiced(&contexts);
                    let started = now_ms();
                    let (said, rest) = perform(&state, generation, *question, answer, contexts).await;
                    if let (true, Some(said)) = (voiced, &said) {
                        speak_reply(&state, generation, "", said, started, false, false, None, None).await;
                    }
                    if let Effect::Send { conversation, text, question, contexts, said } = rest {
                        send(&state, generation, conversation, text, question, contexts, said).await;
                    }
                });
            }
            Effect::Send { conversation, text, question, contexts, said } => {
                // La réponse va à l’agent qui a posé la question : c’est lui qui travaille, pas Alfred (AP-64).
                if conversation.as_deref().is_some_and(|id| crate::kernel::blocking::run(|| other_leader(state, id)).is_some()) {
                    pill().hand_over();
                }
                publish(state, false);
                let generation = pill().generation;
                let state = state.clone();
                background(async move { send(&state, generation, conversation, text, question, contexts, said).await });
            }
        }
    })
}

/// Un agent travaille, ou s’est arrêté (`activities::work`).
fn agent_works(state: &AppState, agent: &str, busy: bool) {
    let changed = pill().agent_works(agent, busy);
    if changed {
        publish(state, false);
    }
}

/// Le numéro de la dernière nouvelle de cette conversation : sa ligne dans la cloche est la même (AP-130).
pub(crate) fn news_of(conversation: &str) -> Option<String> {
    pill().news_line(conversation, None)
}

/// La fin de ce tour ne se dit à voix haute qu’une fois (AP-161).
pub(crate) fn first_aloud(conversation: &str, turn: Option<&str>) -> bool {
    pill().says_first(conversation, turn)
}

/// Ce que la fenêtre principale ouvre : une conversation, ou le fil d’un agent.
fn open_target(target: &str) -> Value {
    if let Some(page) = target.strip_prefix(tell::PAGE_TARGET) {
        return json!({ "page": page });
    }
    match target.strip_prefix(tell::AGENT_TARGET) {
        Some(agent) => json!({ "agent": agent }),
        None => json!({ "conversation": target }),
    }
}

/// Une conversation est effacée : la pastille n’en dit plus rien.
pub(crate) fn conversation_deleted(state: &AppState, conversation: &str) {
    let changed = pill().forget_source(conversation);
    if changed {
        publish(state, false);
    }
}

/// L’utilisateur a ce fil sous les yeux : ce qui y arrive ne passe pas en plus par la pastille.
fn is_viewed(conversation: &str) -> bool {
    pill().viewed.as_deref() == Some(conversation) && APP.get().is_none_or(windows::alfred_focused)
}

/// Le chemin d’un contenu ouvert en grand, et d’aucun autre.
fn shown_path(question: &str, item: &str) -> Option<std::path::PathBuf> {
    let pill = pill();
    let (shown, _) = pill.preview.as_ref().filter(|(shown, _)| shown == question)?;
    let (_, item) = pill.question(shown).ok()?.item(item)?;
    viewer::path_of(item.show.as_ref()?).map(std::path::PathBuf::from)
}

/// Réponse du protocole de la grande vue ([`viewer::SCHEME`]).
pub(crate) fn shown_bytes(query: &str, range: Option<&str>) -> tauri::http::Response<Vec<u8>> {
    let Some(state) = shared() else {
        let mut missing = tauri::http::Response::new(Vec::new());
        *missing.status_mut() = tauri::http::StatusCode::NOT_FOUND;
        return missing;
    };
    viewer::respond(&*state.port::<dyn crate::documents::api::Showing>(), query, range, shown_path)
}

/// Commandes des fenêtres de la pastille et des réglages.
pub async fn handle(state: &Arc<AppState>, command: &str, args: &Value) -> Option<AppResult<Value>> {
    if !command.starts_with("pill.") {
        return None;
    }
    if command.starts_with("pill.activities.") {
        return Some(activities::command(state, command, args).await);
    }
    if command.starts_with("pill.live.") {
        return Some(live::command(state, command, args).await);
    }
    if command.starts_with("pill.meeting.") {
        return Some(meeting::command(state, command, args).await);
    }
    Some(command_result(state, command, args).await)
}

fn view_value() -> Value {
    let pill = pill();
    serde_json::to_value(pill.view(&shortcut_text(&pill))).unwrap_or(Value::Null)
}

/// Finit ce qui tourne dans la pastille : réponse en réunion (AP-13), dictée. La voix se
/// tait dans tous les cas (AP-11). `true` : l’étape finie a déjà changé l’état.
async fn stop_what_runs(state: &Arc<AppState>) -> bool {
    let stopped = meeting::stop();
    let listening = pill().phase == Phase::Listening;
    ties::stop_voice().await;
    if listening && !stopped {
        let _ = state.port::<dyn crate::voice::api::Microphone>().cancel(state, crate::voice::api::PILL_OWNER).await;
    }
    stopped
}

#[cfg(test)]
mod tests_dit;

#[cfg(test)]
mod tests_une_fois;

#[cfg(test)]
mod tests;
