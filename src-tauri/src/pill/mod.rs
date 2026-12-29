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

pub mod activities;
mod clipboard;
pub mod closing;
pub(crate) mod consent;
pub(crate) mod contents;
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
pub(crate) mod launch;
pub mod live;
pub mod meeting;
pub mod orders;
#[cfg(windows)]
mod promotion;
mod news;
mod once;
pub(crate) mod opening;
pub(crate) mod request;
pub(crate) mod settled;
pub(crate) mod subject;
mod triage;
pub mod questions;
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
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Duration;

use serde::Serialize;
use serde_json::{json, Value};
use tauri::AppHandle;

use crate::error::{arg, opt_arg, AppError, AppResult};
use crate::learned::pastille::By;
use crate::state::AppState;
use crate::voice::reply::Origin;
use crate::voice::vad::{Endpointer, Endpointing, VadEvent};
use gestures::{Act, Heard};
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
const NOT_ASKED: [&str; 6] = ["task:", "automation-", "lateral:", "watch:", "mission-", "worker-"];
/// Windows a déjà reçu la demande de montrer l’icône près de l’heure : une seule fois, son choix compte ensuite.
#[cfg(windows)]
const PROMOTED_SETTING: &str = "pill.trayPromoted";
/// Raccourcis de la fenêtre d’Alfred que l’utilisateur a changés (`src/shell/shortcuts.ts`).
const WINDOW_SHORTCUTS: &str = "shell.shortcuts";
/// Une réponse plus longue ne tient pas dans la pastille : elle se lit dans sa carte (AP-54).
pub const SHORT_REPLY: usize = 140;
/// Délai d’« Annuler » après un accord (D-688 de socle-ui).
pub const UNDO_MS: i64 = 5_000;
/// « Copié » reste ce temps sur l’icône d’une carte.
const COPIED: Duration = Duration::from_millis(1_600);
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
/// La page replie la pastille, puis le dit ; sans nouvelles, la fenêtre se cache quand même.
const REST_AFTER: Duration = Duration::from_millis(2_500);
/// Un tour d’agent peut être long : au-delà, la pastille dit que la coquille n’a pas répondu.
const AGENT_WAIT: Duration = Duration::from_secs(60 * 60);
/// Ce qu’une carte montre au plus d’une réponse ; la suite se lit dans la conversation.
const MAX_SHOWN: usize = 12_000;
/// Texte tapé ou dit, au plus.
const MAX_TEXT: usize = 4_000;
/// Relevé du micro pendant la dictée mains libres (AP-41).
const SILENCE_TICK: Duration = Duration::from_millis(50);
/// Attente au plus de la fin d’une conversation vocale ou d’une réponse en réunion, avant d’ouvrir le micro.
const FREE_AFTER: Duration = Duration::from_secs(2);
/// Sans parole pendant ce temps après un appui court, le micro se ferme (AP-41).
const NO_SPEECH_MS: u32 = 8_000;

static APP: OnceLock<AppHandle> = OnceLock::new();
static STATE: OnceLock<Weak<AppState>> = OnceLock::new();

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
    pub suite: Option<Box<crate::meetings::followup::View>>,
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
    undo: Option<crate::desk::Desk>,
    /// La dernière phrase dite à voix haute (« répète »).
    pub(crate) last_said: Option<String>,
    voices: Vec<crate::voice::LibraryVoice>,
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
    asked_voices: Vec<(String, crate::meetings::identity::Moment)>,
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
    fn calls(&self, question: &Question) -> bool {
        !self.answering.contains(&question.id) && !self.put_away.contains(&question.id)
    }

    fn waiting(&self) -> usize {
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

    /// « Voir » une question en attente : la pile s’ouvre dessus.
    pub fn reveal(&mut self, id: &str) -> AppResult<()> {
        self.question(id)?;
        self.close_preview();
        self.open_stack(Some(id.to_string()));
        self.uncover_stack();
        Ok(())
    }

    /// L’utilisateur a arrêté la réponse commencée à `since` : les questions qu’elle a posées n’ont plus d’objet.
    pub fn withdraw(&mut self, conversation: &str, since: i64) -> bool {
        let gone: Vec<String> = self
            .persisted()
            .into_iter()
            .filter(|question| question.conversation == conversation && question.asked_at >= since && !self.answering.contains(&question.id))
            .map(|question| question.id)
            .collect();
        gone.iter().fold(false, |changed, id| self.forget(id) || changed)
    }

    /// L’utilisateur attend encore la réponse à cette demande dans la pastille.
    fn waits_for(&self, generation: u64) -> bool {
        generation == self.generation && self.dismissed != Some(generation)
    }

    /// Une demande est en cours : Laya la lit, ou un agent y travaille.
    fn thinks(&self) -> bool {
        self.phase == Phase::Thinking
    }

    /// Alfred y réfléchit lui-même : son anneau tourne.
    fn reflects(&self) -> bool {
        self.took && self.thinks()
    }

    /// Alfred prend la demande, que Laya n’a confiée à personne. `true` : ce que montre la pastille change.
    fn takes(&mut self, generation: u64) -> bool {
        let current = self.phase == Phase::Thinking;
        if !current || !self.waits_for(generation) || self.took {
            return false;
        }
        self.took = true;
        self.thinks()
    }

    /// Alfred a confié le travail : il attend le compte rendu, au repos. `true` : ce que montre la pastille change.
    fn entrusts(&mut self) -> bool {
        let thought = self.reflects();
        self.took = false;
        self.hand_over() || thought
    }

    /// La demande dont les mots se montrent : Alfred y réfléchit, ou un agent l’a reçue.
    fn sent(&self) -> Option<&Sent> {
        self.sent.as_ref().filter(|sent| {
            let handed = !sent.to.is_empty() || sent.given_back;
            self.waits_for(sent.generation) && (self.phase == Phase::Thinking || (handed && self.phase == Phase::Closed))
        })
    }

    /// La pastille attend la réponse à sa demande, chez Alfred ou chez l’agent qui l’a reçue.
    fn awaits_reply(&self) -> bool {
        self.thinks() || self.sent().is_some()
    }

    /// L’utilisateur parle, écrit ou écoute déjà autre chose.
    fn is_taken(&self) -> bool {
        matches!(self.phase, Phase::Listening | Phase::Typing { .. } | Phase::Meeting { .. })
    }

    /// La demande est confiée sans tour d’Alfred (aiguilleur sûr de lui, ou correction) : « → Mails », et la barre
    /// d’Alfred se repose (AP-91).
    fn hand_to(&mut self, generation: u64, text: &str, id: &str, name: &str) {
        if !self.waits_for(generation) || self.is_taken() {
            return;
        }
        let to = vec![Handed { id: id.to_string(), name: name.to_string(), worked: false }];
        self.sent = Some(Sent { generation, text: text.to_string(), to, given_back: false, told: false });
        self.hand_over();
    }

    /// L’agent dit que la demande n’est pas pour lui : Alfred la reprend, la flèche s’en va.
    fn give_back(&mut self, generation: u64, text: &str) {
        if !self.waits_for(generation) || self.is_taken() {
            return;
        }
        self.sent = Some(Sent { generation, text: text.to_string(), to: Vec::new(), given_back: true, told: false });
        if self.phase == Phase::Closed {
            self.phase = Phase::Thinking;
        }
        self.took = true;
    }

    /// Alfred confie à un agent la demande qu’il a reprise : la flèche suit. `true` : ce que montre la pastille change.
    fn follow(&mut self, text: &str, id: &str, name: &str) -> bool {
        let Some(sent) = self.sent.as_mut().filter(|sent| sent.given_back && sent.text == text) else { return false };
        if sent.to.iter().any(|known| known.id == id) {
            return false;
        }
        sent.to.push(Handed { id: id.to_string(), name: name.to_string(), worked: false });
        sent.told = false;
        true
    }

    /// L’agent a rendu sa réponse, ou s’est arrêté : il n’a plus la demande.
    fn settle(&mut self, id: &str) -> bool {
        let Some(sent) = self.sent.as_mut() else { return false };
        let before = sent.to.len();
        sent.to.retain(|known| known.id != id);
        let changed = sent.to.len() != before;
        if changed && sent.to.is_empty() {
            self.sent = None;
        }
        changed
    }

    /// Le travail d’un agent change. Celui à qui Alfred a confié la demande reprise et qui s’arrête a fini.
    fn agent_works(&mut self, id: &str, busy: bool) -> bool {
        let Some(sent) = self.sent.as_mut().filter(|sent| sent.given_back) else { return false };
        let Some(agent) = sent.to.iter_mut().find(|known| known.id == id) else { return false };
        if busy {
            agent.worked = true;
            return false;
        }
        agent.worked && self.settle(id)
    }

    /// Le tour d’Alfred est fini : sans agent, la demande n’attend plus personne.
    fn alfred_done(&mut self, generation: u64) {
        if self.sent.as_ref().is_some_and(|sent| sent.generation == generation && sent.to.is_empty()) {
            self.sent = None;
        }
    }

    /// Un autre agent travaille à la demande : Alfred ne réfléchit plus, sa barre attend, au repos. La réponse se
    /// montrera quand même. Rend `true` si la pastille a changé.
    fn hand_over(&mut self) -> bool {
        if self.phase != Phase::Thinking {
            return false;
        }
        self.phase = Phase::Closed;
        true
    }

    /// La ligne des agents se montre quand rien d’autre ne parle.
    fn shows_agents(&self) -> bool {
        self.agents != Agents::Closed && !self.speaks()
    }

    /// Alfred montre un message, une question, une écoute ou une saisie. Quand il réfléchit, seule l’icône tourne.
    fn speaks(&self) -> bool {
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
    fn look(&self, works: bool, listens: bool, muted: bool) -> icon::Look {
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

    /// Ce qui passe tout seul, et combien de temps. Ouvert d’un clic, ou en attente d’une réponse : il reste. Une
    /// question ne passe jamais : elle reste dans sa pop-up jusqu’à un geste (AP-150).
    fn passing(&self) -> Option<(Passing, u64)> {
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
    fn pass(&mut self, what: Passing) {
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
    fn keep(&mut self, news: Phase) {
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

    /// Clic sur l’icône. Il replie ce qui est ouvert ; sinon il ouvre la pile et les agents. Sans rien qui attende, la
    /// réponse récente, sauf si une carte est rentrée depuis ; sinon ce qui se retrouve ; sinon les agents.
    fn press(&mut self) {
        self.hover = false;
        if self.stack_seen() && !self.is_taken() {
            self.fold_stack();
        } else if self.says_news() {
            self.open_said();
        } else if self.speaks() || self.agents != Agents::Closed || self.preview.is_some() || self.meeting.is_some() {
            self.dismiss();
        } else if self.count() > 0 {
            self.open_stack(None);
        } else {
            self.prune_later();
            let fresh = self.recent.as_ref().filter(|(_, _, at)| at.elapsed() < RECENT).map(|(_, _, at)| *at);
            if fresh.is_some_and(|at| self.returned.is_none_or(|back| at > back)) || (fresh.is_some() && self.later.is_empty()) {
                if let Some((text, reminder, _)) = self.recent.take() {
                    self.phase = Phase::Reply { text, reminder };
                    self.opened = true;
                }
            } else if !self.later.is_empty() {
                self.open_kept();
            } else {
                self.agents = Agents::Pointed;
            }
        }
    }

    fn says_news(&self) -> bool {
        matches!(self.phase, Phase::Report { .. } | Phase::Failed { .. })
    }

    /// Clic sur la phrase : la pile s’ouvre sur sa carte. Sans carte, le texte entier s’ouvre en grand ; une phrase
    /// qui dit déjà tout s’efface.
    fn open_said(&mut self) {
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
    fn current_conversation(&self) -> String {
        let told = self.news().first().map(|report| report.conversation.clone());
        told.or_else(|| self.shown().map(|question| question.conversation.clone())).unwrap_or_default()
    }

    /// Le contenu de cette carte n’est plus gardé : son texte, entier, s’il dépasse la carte.
    fn open_gone(&mut self, content: &str) {
        let report = self.all_news().find(|report| report.content.as_deref() == Some(content)).cloned();
        if let Some(report) = report {
            self.open_text(Report { content: None, ..report });
        }
    }

    /// Le texte entier d’une nouvelle, au centre, même court : sa carte n’en montre que trois lignes (AP-155).
    fn open_news(&mut self, id: &str) {
        let Some(report) = self.all_news().find(|report| report.stamp.id == id).cloned() else { return };
        if report.content.is_some() || contents::is_long(&report.text) {
            return self.open_text(report);
        }
        let agent = report.agent.as_ref().map_or("Alfred", |agent| agent.name.as_str());
        let title = report.reminder.as_ref().map(|reminder| reminder.subject.clone()).or_else(|| report.title.clone()).unwrap_or_else(|| crate::i18n::tr("Réponse"));
        let content = Some(self.announce(contents::of_text(&report.conversation, agent, &title, &report.text), false));
        self.open_text(Report { content, ..report });
    }

    fn open_text(&mut self, report: Report) {
        let title = report.reminder.as_ref().map(|reminder| reminder.subject.clone()).or_else(|| report.title.clone()).unwrap_or_else(|| crate::i18n::tr("Réponse"));
        let agent = report.agent.as_ref().map(|agent| agent.name.as_str());
        let id = report.content.clone().or_else(|| self.announce_text(&report.conversation, agent, &title, &report.text));
        let Some(question) = id.and_then(|id| self.contents.iter().find(|known| known.question.id == id)).map(|known| known.question.clone()) else { return };
        self.link(&report.stamp.id, &question.id);
        self.open_content(question);
    }

    /// Cette nouvelle se lit dans ce contenu : lue au centre, sa carte quitte la pile (AP-162).
    fn link(&mut self, news: &str, content: &str) {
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

    /// Le pointeur s’arrête sur l’icône, ou s’en va. `busy` : Alfred a de quoi dire ce qu’il fait.
    fn point(&mut self, over: bool, busy: bool) -> bool {
        let hover = over && !self.speaks() && !self.stack_seen() && self.agents == Agents::Closed && (busy || self.awaits_reply() || self.count() > 0);
        std::mem::replace(&mut self.hover, hover) != hover
    }

    /// L’utilisateur regarde cette conversation dans Alfred : ses nouvelles sont lues.
    fn seen(&mut self, conversation: &str, agent: Option<&str>) -> bool {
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

    /// Les contenus se ferment. L’agent ne demandait rien : c’est fini. Il attend une réponse : la question reste.
    fn close_preview(&mut self) {
        // Fermé depuis la vidéo d’un lien, c’est la diapo du lien qui se ferme.
        self.drop_clip();
        let Some((question, _)) = self.preview.take() else { return };
        self.closed = Some(orders::Closed::Content(question.clone()));
        if self.question(&question).is_ok_and(|question| !question.awaits()) {
            self.forget(&question);
        }
    }

    /// Ce qui est devant l’utilisateur et peut porter un lien : le centre, sinon la pile, sinon le message de la barre.
    fn showing(&self) -> Option<Showing> {
        if let Some((question, _)) = &self.preview {
            return Some(Showing::Content(question.clone()));
        }
        if self.stack_seen() {
            return self.front().map(Showing::Card);
        }
        if let Some(big) = &self.meeting {
            return Some(Showing::Meeting(big.id.clone()));
        }
        matches!(self.phase, Phase::Reply { .. } | Phase::Report { .. } | Phase::Failed { .. }).then_some(Showing::Message)
    }

    /// Le lien est ouvert, dans une autre application (AP-166) : ce qui le montrait s’en va, sans répondre à la question.
    /// Au centre, la carte revient (AP-162) ; une pop-up se range dans l’icône. Ce qui a changé depuis le clic reste, et ce
    /// que l’utilisateur dicte ou écrit aussi.
    fn leave_for_link(&mut self, from: &Showing) {
        if self.is_taken() || self.showing().as_ref() != Some(from) {
            return;
        }
        match from {
            Showing::Content(id) => {
                self.close_preview();
                // Un contenu annoncé attend de nouveau, compté : c’est le chemin pour le retrouver (AP-167).
                if self.opening.as_ref().is_some_and(|opening| opening.question.id == *id) {
                    self.leave_view(kept::Exit::Waits);
                    if let Some(known) = self.contents.iter_mut().find(|known| known.question.id == *id) {
                        known.changed();
                    }
                }
            }
            Showing::Card(_) => {
                self.fold_stack();
            }
            Showing::Meeting(id) => {
                self.reduce(Some(id));
            }
            // Déjà lu : une réponse se retrouve dans sa conversation, une panne attend dans la pile.
            Showing::Message => {
                self.pass(Passing::Message);
                self.opened = false;
            }
        }
    }

    /// Un autre contenu passe devant. `false` : on était déjà au bout (pas de boucle, AP-92).
    fn browse(&mut self, to: &questions::Browse) -> bool {
        let Some((question, front)) = self.preview.clone() else { return false };
        if self.pages().is_some() {
            return self.turn(to);
        }
        let next = self.question(&question).ok().and_then(|question| question.browse(&front, to)).map(str::to_string);
        let moved = next.as_ref().is_some_and(|item| *item != front);
        if let Some(item) = next {
            self.preview = Some((question, item));
        }
        moved
    }

    /// Les pages du document montré, s’il est seul et se parcourt.
    fn pages(&self) -> Option<&Pages> {
        self.pages.as_ref().filter(|pages| pages.count > 1 && self.preview.as_ref() == Some(&pages.of))
    }

    /// La fenêtre a ouvert le document de devant : son nombre de pages. Seul un contenu unique se parcourt par pages.
    fn paged(&mut self, item: &str, count: usize) {
        let Some(of) = self.preview.clone().filter(|(_, front)| front == item) else { return };
        let alone = self.question(&of.0).is_ok_and(|question| question.items.iter().filter(|item| item.show.is_some()).count() == 1);
        let at = self.pages.take().filter(|pages| pages.of == of).map_or(1, |pages| pages.at);
        self.pages = alone.then(|| Pages { of, count, at: at.clamp(1, count.max(1)) });
    }

    /// Une autre page passe devant. `false` : on était déjà au bout.
    fn turn(&mut self, to: &questions::Browse) -> bool {
        let Some(Pages { count, at, .. }) = self.pages().cloned() else { return false };
        let page = match to {
            questions::Browse::Next => (at + 1).min(count),
            questions::Browse::Previous => (at - 1).max(1),
            questions::Browse::First => 1,
            questions::Browse::Last => count,
            questions::Browse::Page(page) => (*page).clamp(1, count),
            questions::Browse::Item(_) => at,
        };
        if let Some(pages) = &mut self.pages {
            pages.at = page;
        }
        page != at
    }

    fn question(&self, id: &str) -> AppResult<&Question> {
        self.queue
            .iter()
            .find(|question| question.id == id && !self.answering.contains(id))
            .ok_or_else(|| AppError::new("Cette question n’attend plus de réponse."))
    }

    /// Une question de plus. Aucun plafond (AP-101) : elles attendent leur tour.
    pub fn enqueue(&mut self, question: Question) -> AppResult<usize> {
        self.posed.retain(|id, _| self.queue.iter().any(|asked| asked.id == *id));
        let id = question.id.clone();
        self.posed.insert(id.clone(), std::time::Instant::now());
        self.exchange = exchange::Exchange::of_question(&question);
        self.queue.push(question);
        // Toute question sort tout de suite en pop-up (AP-150), sauf s’il dicte, écrit ou lit au centre.
        self.due.push(id);
        self.pop_due();
        Ok(self.waiting())
    }

    /// La pop-up d’une question attend la fin de ce que fait l’utilisateur. Une question d’Alfred sur une voix de la
    /// réunion (AP-114) parle de celle qu’il regarde en grand : elle sort par-dessus.
    fn popup_waits(&self, own: bool) -> bool {
        self.transcribing || self.is_taken() || self.preview.is_some() || (self.meeting.is_some() && !own)
    }

    /// Les questions pas encore sorties ouvrent leur pop-up. Ouverte, la pile ne change pas la question qu’il lit : le
    /// compte monte. Devant la carte d’un agent, elle attend qu’il la referme.
    pub(super) fn pop_due(&mut self) {
        let waiting: Vec<String> = self.queue.iter().filter(|question| self.calls(question) && !question.is_announced()).map(|question| question.id.clone()).collect();
        self.due.retain(|id| waiting.contains(id));
        let Some(first) = self.due.first().cloned() else { return };
        let own = self.queue.iter().any(|question| question.id == first && question.own.is_some());
        if self.popup_waits(own) || self.stack_shows_agent() {
            return;
        }
        self.due.clear();
        self.open_popup(first);
    }

    /// Le raccourci est appuyé : la dictée commence, la question en attente revient.
    pub fn start_listening(&mut self) {
        self.set_news_aside();
        self.talk_of_card();
        self.hands_free = false;
        self.generation += 1;
        self.dismissed = None;
        self.agents = Agents::Closed;
        self.opened = false;
        self.took = false;
        self.phase = Phase::Listening;
    }

    /// Appui court (AP-34, AP-41) : le micro reste ouvert, un autre appui envoie.
    pub fn keep_listening(&mut self) {
        self.hands_free = self.phase == Phase::Listening;
    }

    /// La dictée tourne-t-elle sans touche tenue ?
    pub fn is_hands_free(&self) -> bool {
        self.hands_free && self.phase == Phase::Listening
    }

    /// Personne n’a parlé pendant cette dictée mains libres : la pastille se ferme, la question en attente reste.
    fn close_unheard(&mut self, generation: u64) -> bool {
        let closes = self.generation == generation && self.is_hands_free();
        if closes {
            self.phase = Phase::Closed;
        }
        closes
    }

    /// « Écrire » ou « Parler à Alfred » : saisie au clavier.
    pub fn start_typing(&mut self) {
        self.set_news_aside();
        self.generation += 1;
        self.dismissed = None;
        self.agents = Agents::Closed;
        self.opened = false;
        self.phase = Phase::Typing { change: None };
    }

    /// Échap : tout ce qui est ouvert rentre dans l’icône ; les questions se rangent, les nouvelles attendent.
    pub fn dismiss(&mut self) {
        self.dismissed = Some(self.generation);
        self.fold_stack();
        self.agents = Agents::Closed;
        self.opened = false;
        self.done = None;
        self.heard();
        self.close_preview();
        self.meeting = None;
        self.leaves_meeting();
        let left = std::mem::take(&mut self.phase);
        self.keep(left);
    }

    /// Ce qui est à l’écran s’en va, lu : la cloche ne le reprendra pas.
    fn close_news(&mut self) {
        if let Phase::Report { report } = std::mem::take(&mut self.phase) {
            let told = if report.members.is_empty() { vec![report] } else { report.members };
            for report in told {
                self.told_read(report);
            }
        }
        self.opened = false;
    }

    /// Échap devant des contenus : d’abord ce qu’on dit ou écrit à leur sujet, puis les contenus (AP-90), puis la
    /// réunion en grand. Devant la pile : la dictée ou la saisie, puis la pile.
    fn step_back(&mut self) {
        if (self.preview.is_some() || self.meeting.is_some() || (self.stack.open && self.is_taken())) && self.phase != Phase::Closed {
            self.dismissed = Some(self.generation);
            self.phase = Phase::Closed;
        } else if self.leave_clip() {
            // La diapo du lien revient.
        } else if self.preview.is_some() && (self.meeting.is_some() || self.stack.open) {
            self.close_preview();
        } else if self.meeting.is_some() && self.stack.open && !self.stack_seen() {
            self.reduce(None);
        } else {
            self.dismiss();
        }
    }

    /// « Fermer » sur un message ou une carte : lui seul s’en va (AP-61). Une écoute, une saisie ou une
    /// réflexion en cours continue ; une question fermée se range dans l’icône.
    fn close(&mut self, surface: Surface) {
        match surface {
            Surface::Message => {
                if matches!(
                    self.phase,
                    Phase::Reply { .. } | Phase::Report { .. } | Phase::Failed { .. } | Phase::Confirmed { .. }
                ) {
                    self.close_news();
                }
            }
            // Une question d’Alfred se range comme les autres : elle ne ressort pas seule, l’icône la compte (AP-167).
            Surface::Question => {
                self.fold_stack();
            }
        }
    }

    /// Des mots dits ou tapés : pour le contenu montré, la question affichée, ou la conversation « Pastille ».
    #[cfg(test)]
    pub fn route(&mut self, text: &str) -> Effect {
        self.route_heard(text, None)
    }

    /// `heard` : le geste que Laya a lu dans ces mots ([`gestures::understand`]). Les phrases exactes passent d’abord.
    fn route_heard(&mut self, text: &str, heard: Option<&Heard>) -> Effect {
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
            self.phase = Phase::Reply { text: crate::i18n::tr("Je n’ai rien entendu."), reminder: None };
            return Effect::None;
        }
        let text: String = text.chars().take(MAX_TEXT).collect();
        self.plan = None;
        self.asked = None;
        self.sent = None;
        self.took = false;
        // Demandée en toutes lettres, l’application s’ouvre ; « montre » reste dans la grande vue (AP-149).
        if let Some(asked) = contents::asks_app(&text) {
            self.phase = Phase::Closed;
            return match asked {
                contents::AppAsk::Window => Effect::Reveal,
                contents::AppAsk::Conversation => Effect::Open { conversation: self.current_conversation() },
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
        if let Some(effect) = self.ordered(&text, crate::voice::reply::speaking()) {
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
            let said = questions::Said { words: Some(text.clone()), mockup: None };
            return Effect::Send { conversation: Some(made.conversation()), text: made.complaint(&text), question: None, contexts: vec![pill_context()], said };
        }
        self.phase = Phase::Thinking;
        self.asked = Some(text.clone()).filter(|text| text.chars().count() <= questions::MAX_QUESTION && !text.contains('\n'));
        self.sent = Some(Sent { generation: self.generation, text: text.clone(), to: Vec::new(), given_back: false, told: false });
        let said = questions::Said { words: Some(text.clone()), mockup: None };
        let contexts = [pill_context()].into_iter().chain(behind.map(|screen| self.left_behind(&screen, &text))).chain(self.front_context()).collect();
        Effect::Send { conversation: None, text, question: None, contexts, said }
    }

    /// Posée il y a peu, ou en jeu dans la conversation vocale en cours : ses mots y répondent (AP-117).
    fn is_fresh(&self, question: &str) -> bool {
        let Some(posed) = self.posed.get(question) else { return false };
        posed.elapsed() < FRESH || self.live_since.is_some_and(|since| *posed + FRESH > since)
    }

    /// Une question rangée, ou une pop-up restée là depuis longtemps : ses mots ne s’y perdent pas (AP-117). Un contenu
    /// ouvert en grand, ou une carte de la pile qu’il a ouverte, est sous ses yeux.
    fn is_old(&self, screen: &gestures::Screen) -> bool {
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
    fn act(&mut self, question: &str, act: Act, text: String) -> Effect {
        if let Some(own) = self.own(question).filter(|_| act != Act::Words) {
            return self.act_own(own, act, Some(&text));
        }
        match act {
            Act::Browse(to) => {
                let moved = self.browse(&to);
                // Au bout, Alfred le dit ; rien ne boucle.
                self.phase = match to {
                    questions::Browse::Next if !moved => Phase::Reply { text: crate::i18n::tr("C’était le dernier."), reminder: None },
                    questions::Browse::Previous if !moved => Phase::Reply { text: crate::i18n::tr("C’était le premier."), reminder: None },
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
                let stays = !contents::asks_to_see(&text);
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

    /// La réponse part : le contenu ouvert se ferme.
    fn answer_shown(&mut self, question: &str, answer: Answer) -> Effect {
        self.preview = None;
        self.answer(question, answer)
    }

    /// Les mots d’une dictée finie. Une autre dictée ou une saisie a pu commencer pendant leur transcription (`true`) :
    /// ils partent quand même, et la pastille garde ce que l’utilisateur fait maintenant.
    fn route_said(&mut self, text: &str, heard: Option<&Heard>, generation: u64) -> (Effect, bool) {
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
    fn spoken_approval(&mut self, question: &Question, approval: &questions::Approval, text: &str) -> Effect {
        let kind = if consent::allows(text) {
            "allow"
        } else if consent::denies(text) {
            "deny"
        } else {
            self.phase = Phase::Reply { text: crate::i18n::tr("Dites « Autoriser » ou « Refuser »."), reminder: None };
            return Effect::None;
        };
        match approval.options.iter().find(|option| option.kind == kind) {
            Some(option) => self.answer(&question.id, Answer::Action { id: option.id.clone(), item: None }),
            None => Effect::None,
        }
    }

    /// Une réponse à la question `id`.
    pub fn answer(&mut self, id: &str, answer: Answer) -> Effect {
        let Ok(question) = self.question(id).cloned() else {
            self.phase = Phase::Reply { text: crate::i18n::tr("Cette question n’attend plus de réponse."), reminder: None };
            return Effect::None;
        };
        // Répondu depuis la grande vue : elle se ferme.
        if self.preview.as_ref().is_some_and(|(shown, _)| shown == id) {
            self.answered_at_center = self.preview.take();
        }
        if question.own.is_some() && !matches!(answer, Answer::Words(_)) {
            return self.act_own(question, Act::Answer(answer), None);
        }
        // Un accord donné pendant que l’agent travaille à la demande de la pastille : elle attend toujours sa réponse.
        let still_thinking = question.approval.is_some() && self.awaits_reply();
        if !still_thinking {
            self.generation += 1;
            self.dismissed = None;
        }
        // Le geste part au oui, sans attendre le service. Une action irréversible l’attend (`delivered`).
        let agrees = question.agrees(&answer);
        let waits = matches!(&answer, Answer::Approve(item) if question.item(item).is_some_and(|(_, item)| {
            item.show.as_ref().and_then(|show| show.action.as_ref()).is_some_and(|action| action.irreversible)
        }));
        // Une action préparée aussi : « Envoyé » ne se dit que si c’est vrai.
        if agrees && !waits && prepared::of(&question, &answer).is_none() {
            self.done = Some(Done { id: question.id.clone(), text: question.done.clone() });
        }
        // A-30 : la réponse revient au passage de l’automatisation qui attend (même registre que les cartes d’accord).
        if question.automation.is_some() {
            let reply = match answer {
                Answer::Choice(id) => question.choices.iter().find(|choice| choice.id == id).map(|choice| choice.label.clone()),
                Answer::Action { id, .. } => question.actions.iter().find(|action| action.id == id).map(|action| action.label.clone()),
                Answer::Item(id) => question.item(&id).map(|(_, item)| item.title.clone()),
                Answer::Words(text) | Answer::Change { text, .. } => Some(text),
                Answer::Approve(_) | Answer::Decline(_) => None,
            };
            let Some(reply) = reply else { return Effect::None };
            self.settle_question(&question);
            self.queue.retain(|asked| asked.id != question.id);
            self.phase = Phase::Closed;
            return Effect::Approval { id: question.id.clone(), option: reply };
        }
        if let Some(approval) = &question.approval {
            let Answer::Action { id: option, .. } = answer else { return Effect::None };
            if !approval.options.iter().any(|known| known.id == option) {
                return Effect::None;
            }
            self.settle_question(&question);
            self.queue.retain(|asked| asked.id != question.id);
            if !still_thinking {
                self.phase = Phase::Closed;
            }
            return Effect::Approval { id: approval.id.clone(), option };
        }
        self.settle_question(&question);
        self.answering.insert(question.id.clone());
        self.drop_twin(&question);
        self.took = false;
        self.phase = Phase::Thinking;
        leaves(question, answer)
    }

    /// L’action préparée est faite : la question part, et Alfred le dit.
    fn ran(&mut self, question: &Question, answer: &Answer) {
        self.answering.remove(&question.id);
        self.queue.retain(|asked| asked.id != question.id);
        self.awaited.take_if(|(id, _)| *id == question.id);
        self.done = Some(Done { id: question.id.clone(), text: questions::done_text(question, answer) });
        if self.phase == Phase::Thinking {
            self.phase = Phase::Closed;
        }
    }

    /// L’action préparée n’a pas marché : c’est dit, et l’agent reprend la main. La question reste prise jusque-là.
    fn stumbled(&mut self, generation: u64, question: &Question, message: String) {
        self.awaited.take_if(|(id, _)| *id == question.id);
        if self.waits_for(generation) && !self.is_taken() {
            self.opened = false;
            self.phase = Phase::Failed { message, conversation: Some(question.conversation.clone()) };
        }
    }

    /// « Montre-moi » : le calque s’ouvre sur le contenu de l’élément.
    pub fn show(&mut self, question: &str, item: &str) -> AppResult<Effect> {
        let found = self.question(question)?;
        // Sans élément : « Voir en grand » montre le texte de la question (AP-150), même quand elle a des contenus (AP-162).
        let has = item.is_empty() || found.item(item).is_some_and(|(_, item)| item.show.is_some());
        if !has {
            return Err(AppError::new("Cet élément n’a rien à montrer."));
        }
        self.pages = None;
        self.quiet_preview = false;
        self.preview = Some((question.to_string(), item.to_string()));
        if matches!(self.phase, Phase::Reply { .. } | Phase::Failed { .. }) {
            self.phase = Phase::Closed;
        }
        Ok(Effect::None)
    }

    /// L’accord pour l’action du contenu montré : annulable, il attend 5 s ; irréversible, il part tout de suite.
    pub fn approve(&mut self, question_id: &str, item_id: &str) -> Effect {
        let Ok(question) = self.question(question_id).cloned() else { return Effect::None };
        let Some(action) = question.item(item_id).and_then(|(_, item)| item.show.as_ref()).and_then(|show| show.action.clone())
        else {
            return Effect::None;
        };
        if let Some(view) = self.preview.take().filter(|(shown, _)| shown == question_id) {
            self.answered_at_center = Some(view);
        }
        if action.irreversible {
            self.awaited = Some((question.id.clone(), action.done.clone()));
            return self.answer(question_id, Answer::Approve(item_id.to_string()));
        }
        self.generation += 1;
        self.dismissed = None;
        self.answering.insert(question.id.clone());
        let answer = Answer::Approve(item_id.to_string());
        // Rien n’est parti : « Envoyé à Paul » et son geste attendent que ce soit vrai (AP-111).
        let waits = prepared::of(&question, &answer).is_some();
        self.phase = Phase::Confirmed {
            message: if waits { Some(format!("{}…", action.label)) } else { action.done.clone() },
            undo: Some(Undo { id: question.id.clone(), expires_at: now_ms() + UNDO_MS, waits }),
        };
        self.pending_undo = Some((question.id.clone(), question, answer));
        Effect::Delay { id: question_id.to_string() }
    }

    /// « Annuler » pendant le délai : l’action ne part pas ; l’agent apprend le refus.
    pub fn undo(&mut self, id: &str) -> Effect {
        if let Some(effect) = self.undo_name(id) {
            return effect;
        }
        if self.undo_closing(id) {
            return Effect::None;
        }
        match self.pending_undo.take() {
            Some((pending, question, Answer::Approve(item))) if pending == id => {
                self.undone(&question.id);
                self.answering.remove(&question.id);
                self.answer(&question.id, Answer::Decline(item))
            }
            other => {
                self.pending_undo = other;
                Effect::None
            }
        }
    }

    /// Le délai d’« Annuler » est passé : l’accord part vers l’agent.
    pub fn undo_expired(&mut self, id: &str) -> Effect {
        if let Some(effect) = self.closing_expired(id) {
            return effect;
        }
        // L’utilisateur parle : il dit peut-être « attends ». Rien ne part avant ses mots.
        let speaks = self.transcribing || self.phase == Phase::Listening;
        if speaks && self.pending_undo.as_ref().is_some_and(|(pending, ..)| pending == id) {
            return Effect::Delay { id: id.to_string() };
        }
        match self.pending_undo.take() {
            Some((pending, question, answer)) if pending == id => {
                if matches!(&self.phase, Phase::Confirmed { undo: Some(undo), .. } if undo.id == id) {
                    self.took = false;
                    self.phase = if prepared::of(&question, &answer).is_some() { Phase::Thinking } else { Phase::Closed };
                }
                leaves(question, answer)
            }
            other => {
                self.pending_undo = other;
                Effect::None
            }
        }
    }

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
        if !contents::is_long(text) && say.as_deref().is_none_or(|say| say == text) {
            self.opened = false;
            self.phase = Phase::Reply { text: text.to_string(), reminder };
        } else {
            // Trop longue pour la barre : sa phrase, et un clic ouvre le texte.
            let title = self.asked.clone().unwrap_or_else(|| crate::i18n::tr("Réponse"));
            let content = self.announce_text(conversation, None, reminder.as_ref().map_or(&title, |reminder| &reminder.subject), text);
            let say = say.or_else(|| crate::voice::reply::fallback(text));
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
    fn reported(&mut self, conversation: &str, agent: &str, name: &str, text: &str, started: i64, reminder: Option<subject::Reminder>) -> bool {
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
        let title = reminder.as_ref().map_or_else(|| crate::i18n::tr("Compte rendu"), |reminder| reminder.subject.clone());
        let content = self.announce_text(conversation, Some(name), &title, whole);
        let say = say.or_else(|| content.as_ref().and_then(|_| crate::voice::reply::fallback(whole)));
        self.told(Report { agent: Some(agent), reminder, content, say, wanted: true, ..Report::of(conversation, &text) });
        true
    }

    /// Une réponse qui finit après la question qu’elle pose dit de quoi elle parle : la carte le reprend (AP-145).
    fn recall(&mut self, conversation: &str, reminder: Option<&subject::Reminder>) {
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
        let title = reminder.as_ref().map_or_else(|| crate::i18n::tr("Compte rendu"), |reminder| reminder.subject.clone());
        let content = self.announce_text(conversation, agent.as_ref().map(|agent| agent.name.as_str()), &title, text);
        let say = say.or_else(|| content.as_ref().and_then(|_| crate::voice::reply::fallback(text)));
        self.told(Report { asks, failed, content, agent, reminder, say, ..Report::of(conversation, &shown) });
        true
    }

    /// Ce que le travail commencé à `since` a montré attend encore l’utilisateur : sa phrase de fin (« Voilà le mail »)
    /// ne ferait que le redire. Un long compte rendu se dit toujours.
    fn already_told(&self, conversation: &str, since: i64, text: &str) -> bool {
        let since_then = |id: &String| self.contents.iter().any(|known| known.question.id == *id && known.question.asked_at >= since);
        !contents::is_long(text) && self.news().into_iter().any(|report| report.conversation == conversation && report.content.as_ref().is_some_and(since_then))
    }

    /// Cette conversation, ou cette réunion, est effacée : ce qu’elle demandait et ses nouvelles simples ne mènent plus à
    /// rien. Un contenu annoncé se lit encore.
    fn forget_source(&mut self, target: &str) -> bool {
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
    fn remember_content(&mut self) {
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

    /// L’envoi de la réponse a échoué : la question attend de nouveau, sans changer ce que montre la pastille.
    pub fn release(&mut self, question: &str) {
        self.answering.remove(question);
        self.unsent(question);
        self.back_to_center(question);
    }

    /// La réponse donnée au centre n’est pas partie : la vue revient, avec la note et l’erreur (AP-156), sans prendre le
    /// clavier. Occupé ailleurs (dictée, réunion, autre contenu), sa carte seule le dit.
    fn back_to_center(&mut self, question: &str) {
        let Some(view) = self.answered_at_center.take_if(|(known, _)| known == question) else { return };
        if !self.transcribing && !self.is_taken() && self.preview.is_none() && self.meeting.is_none() && self.question(question).is_ok() {
            (self.preview, self.quiet_preview, self.pages) = (Some(view), true, None);
        }
    }

    /// La réponse n’est pas partie : la carte revient, le dit, et garde la note écrite.
    fn unsent(&mut self, question: &str) {
        self.shelved.remove(question);
        self.due.push(question.to_string());
        if let Some(asked) = self.queue.iter_mut().find(|asked| asked.id == question) {
            asked.problem = Some(crate::i18n::tr("Votre réponse n’est pas partie. Réessayez."));
        }
    }

    /// La réponse est arrivée chez l’agent : la question part. `finished` : il a fini ; le geste d’une action irréversible,
    /// accordée et faite, se joue maintenant.
    pub fn delivered(&mut self, question: &str, finished: bool) {
        self.answered_at_center.take_if(|(known, _)| known == question);
        if self.taken_back.remove(question) {
            return;
        }
        self.unclear.retain(|known| !known.is_for(question));
        self.asks_again(question);
        self.answering.remove(question);
        if let Some(text) = self.awaited.take_if(|(id, _)| id == question).filter(|_| finished).map(|(_, text)| text) {
            self.done = Some(Done { id: question.to_string(), text });
        }
        self.queue.retain(|asked| asked.id != question);
    }

    /// La carte d’accord `approval` va-t-elle dans la pastille ? Pas quand Alfred est devant l’utilisateur (`focused`),
    /// sauf si la pastille travaille à sa demande : c’est elle qu’il regarde.
    fn mirrors(&self, approval: &str, focused: bool) -> bool {
        (!focused || self.awaits_reply()) && !self.queue.iter().any(|asked| asked.approval.as_ref().is_some_and(|known| known.id == approval))
    }

    /// Une carte d’accord fermée ailleurs (réponse dans la conversation, délai) : son double part.
    pub fn forget_approval(&mut self, approval: &str) -> bool {
        let before = self.queue.len();
        self.queue.retain(|question| question.approval.as_ref().is_none_or(|known| known.id != approval));
        before != self.queue.len()
    }

    /// Questions à garder dans la base : celles des agents (les doubles de cartes d’accord meurent avec Alfred).
    fn persisted(&self) -> Vec<Question> {
        // Une question d’automatisation meurt avec le passage qui l’attend, celle d’Alfred avec la réunion ; un contenu annoncé
        // ne demande rien.
        self.queue
            .iter()
            .filter(|question| question.approval.is_none() && question.automation.is_none() && question.own.is_none() && !question.is_announced())
            .cloned()
            .collect()
    }

    /// La question `id` ne doit plus attendre (délai passé) : elle quitte la file.
    pub fn forget(&mut self, id: &str) -> bool {
        let before = self.queue.len();
        self.queue.retain(|question| question.id != id);
        self.answering.remove(id);
        self.put_away.remove(id);
        self.shelved.remove(id);
        if self.preview.as_ref().is_some_and(|(question, _)| question == id) {
            self.preview = None;
        }
        before != self.queue.len()
    }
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
    crate::inline_text::cut(text, MAX_SHOWN)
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
    let data: Value = crate::blocking::run(|| {
        let db = state.app_db.lock().ok()?;
        let data: String = db.query_row("SELECT data FROM conversations WHERE id = ?1", [conversation], |row| row.get(0)).ok()?;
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
fn pill() -> crate::held::Guard<'static, Pill> {
    let mut pill = pill_lock().lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    tell::note_ended(&mut pill);
    pill
}

fn pill_lock() -> &'static crate::held::Mutex<Pill> {
    static PILL: OnceLock<crate::held::Mutex<Pill>> = OnceLock::new();
    PILL.get_or_init(|| crate::held::Mutex::new("pastille", Pill::default()))
}

/// La pastille est-elle prise, et d’où (gardien des verrous, AP-185) ? Sans l’attendre.
pub(crate) fn taken() -> Option<crate::held::Taken> {
    pill_lock().taken()
}

/// Gel d’essai (copie isolée, AP-185) : la tenir sans la rendre.
pub(crate) fn freeze() -> ! {
    let _pill = pill();
    crate::watchman::forever()
}

/// Essais : la prendre sans la rendre, comme le défaut d’AP-184.
#[cfg(all(test, unix))]
pub(crate) fn hold_for_test() -> crate::held::Guard<'static, Pill> {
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

/// Montre l’état : événement vers les fenêtres, fenêtres ouvertes ou fermées, questions gardées.
///
/// L’état se lit et part sous le même verrou : sans lui, un appelant retardé (Échap pris au système, base) envoyait son
/// ancien état après le nouveau, et la barre disait « Alfred réfléchit… » pendant qu’elle écoutait (AP-64).
fn publish(state: &AppState, focus: bool) {
    static ORDER: Mutex<()> = Mutex::new(());
    let (view, kept, cards, marks, passing) = {
        let _order = ORDER.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let (view, (pill_window, overlay), kept, cards, marks, passing, quiet) = {
            let mut pill = pill();
            pill.follow_tale();
            pill.follow_media();
            // La vidéo part : la voix se tait avec elle (AP-179).
            if player::mirror(&pill) {
                crate::voice::reply::hush_now();
            }
            pill.follow_opening();
            pill.pop_due();
            pill.prune_later();
            pill.settle_stack();
            pill.hover &= !pill.speaks() && !pill.stack_seen() && pill.agents == Agents::Closed;
            (pill.view(&shortcut_text(&pill)), pill.windows(), pill.persisted(), pill.saved_cards(), serde_json::json!(pill.saved_settled()), pill.passing(), pill.quiet_preview)
        };
        state.emit(STATE_EVENT, serde_json::to_value(&view).unwrap_or(Value::Null));
        // Alfred parle de lui-même : la notification posée dans son coin passe avant lui. Une pop-up n’attend pas (AP-150).
        let unasked = matches!(view.phase, Phase::Report { .. }) && view.stack.is_none();
        show_windows(windows::Change { shown: Some((pill_window, overlay)), focus, patient: unasked && !focus && !stage::shown(), quiet });
        (view, kept, cards, marks, passing)
    };
    refresh_icon();
    if !matches!(view.phase, Phase::Typing { .. }) && view.question.is_none() && view.stack.is_none() {
        if let Some(app) = APP.get() {
            windows::release_keyboard(app);
        }
    }
    pass_later(&view, passing);
    leave_later();
    rest_later();
    news::release(state);
    if let Some(state) = shared() {
        tale::follow(&state);
    }
    sync_escape(view.hands_free);
    persist(&KEPT_QUESTIONS, serde_json::to_value(&kept).unwrap_or(Value::Null));
    persist(&KEPT_CARDS, cards);
    persist(&KEPT_SETTLED, marks);
    contents::save_later();
    followup::dismiss_later(state);
}

/// L’icône dit où en est Alfred, sans la page.
pub(crate) fn refresh_icon() {
    let running = activities::running();
    // Barrée aussi pendant un silence demandé (AP-175).
    let muted = crate::voice::reply::muted().is_some() || crate::desk::silence::active();
    let (look, count) = {
        let pill = pill();
        (pill.look(running.alfred, running.listens, muted), pill.count())
    };
    icon::show(look, count);
}

/// Ce qui se lit d’un coup d’œil s’en va de lui-même, une fois vu. Le pointeur dessus, ou la voix, le retient, au plus
/// [`news::LONGEST`] après son apparition (AP-157).
fn pass_later(view: &View, passing: Option<(Passing, u64)>) {
    /// Ce qui passe en ce moment : un état remontré sans changement ne relance pas son temps.
    static LAST: Mutex<Option<String>> = Mutex::new(None);
    let Some((what, wait)) = passing else {
        *LAST.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
        return;
    };
    let said = match what {
        Passing::Message | Passing::News => format!("{:?}", view.phase),
        Passing::Sent => format!("{:?}", view.sent),
        Passing::Hearing => format!("{:?}", view.hearing),
        Passing::Done => format!("{:?}", view.done),
    };
    let key = format!("{what:?} {said}");
    if LAST.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).replace(key.clone()) == Some(key.clone()) {
        return;
    }
    let Some(state) = shared() else { return };
    background(async move {
        const STEP: u64 = 250;
        let (mut seen, mut late, mut since) = (0, 0, None);
        loop {
            tokio::time::sleep(Duration::from_millis(STEP)).await;
            if LAST.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).as_ref() != Some(&key) {
                return;
            }
            // Une fenêtre qui attend son tour, ou qui se charge, n’a encore rien montré.
            if since.is_none() && APP.get().is_some() && !stage::shown() && (passes_seen(what) || late < 60) {
                late += 1;
                continue;
            }
            let since = *since.get_or_insert_with(|| pill().appeared(std::time::Instant::now()));
            let voiced = matches!(what, Passing::Message | Passing::News) && crate::voice::reply::speaking();
            let away = passes_seen(what) && stage::idle() >= news::AWAY;
            seen = news::counted(seen, STEP, voiced || stage::pointed_at(), away);
            if news::leaves(seen, wait, since.elapsed(), voiced) {
                break;
            }
        }
        {
            let mut last = LAST.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            if last.as_ref() != Some(&key) {
                return;
            }
            *last = None;
        }
        pill().expire(what, std::time::Instant::now());
        publish(&state, false);
    });
}

/// La prochaine notification quitte la liste à son heure, même si rien ne bouge (AP-176). Un seul réveil prévu.
fn leave_later() {
    static NEXT: Mutex<Option<i64>> = Mutex::new(None);
    let next = pill().next_leaving();
    {
        let mut known = NEXT.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if *known == next {
            return;
        }
        *known = next;
    }
    let (Some(at), Some(state)) = (next, shared()) else { return };
    background(async move {
        tokio::time::sleep(Duration::from_millis(u64::try_from(at - now_ms()).unwrap_or(0)) + Duration::from_secs(1)).await;
        {
            let mut known = NEXT.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            if *known != Some(at) {
                return;
            }
            // Encore sous ses yeux : le changement qui la referme la retire.
            if pill().card_read().is_none() {
                *known = None;
            }
        }
        publish(&state, false);
    });
}

/// La durée des notifications dans la liste a changé : celles qui l’ont dépassée partent tout de suite.
pub(crate) fn keep_changed(state: &AppState, value: &Value) {
    kept::set_keep(Some(value));
    publish(state, false);
}

/// Une nouvelle passe seulement si l’utilisateur a pu la voir.
fn passes_seen(what: Passing) -> bool {
    matches!(what, Passing::News)
}

/// Plus rien à montrer : la page replie la pastille et le dit (`pill.rest`). Si elle ne répond pas, la fenêtre se cache
/// quand même.
fn rest_later() {
    if !stage::shown() || stays() {
        return;
    }
    background(async {
        tokio::time::sleep(REST_AFTER).await;
        rest();
    });
}

/// La pastille a-t-elle encore quelque chose à montrer ?
fn wants_window() -> bool {
    pill().windows().0
}

fn wants_overlay() -> bool {
    pill().windows().1
}

/// La fenêtre reste à l’écran : elle a quelque chose à montrer, ou Alfred vit dans la barre (AP-126).
fn stays() -> bool {
    wants_window() || home_life::spot().is_some()
}

/// Il parle, une phrase est affichée ou la souris est sur lui : sa place dans la barre ne bouge pas (AP-126).
fn holds_still() -> bool {
    let says = {
        let pill = pill();
        pill.speaks() || pill.stack_seen() || pill.agents != Agents::Closed || pill.hover
    };
    says || stage::pointed_at()
}

/// La fenêtre se cache, si rien n’est revenu entre-temps.
fn rest() {
    if let Some(app) = APP.get().filter(|_| !stays()) {
        stage::hide(app);
    }
}

/// Clic sur l’icône d’Alfred.
pub fn icon_pressed() {
    let Some(state) = shared() else { return };
    background(async move {
        let resting = pill().phase == Phase::Closed;
        if resting || !stop_what_runs(&state).await {
            pill().press();
        }
        publish(&state, false);
    });
}

/// Alfred s’ouvre (double clic) : ce que le premier clic a montré se referme.
pub fn icon_left() {
    let Some(state) = shared() else { return };
    {
        let mut pill = pill();
        pill.agents = Agents::Closed;
        pill.hover = false;
        pill.leave_stack();
    }
    publish(&state, false);
}

/// Le pointeur arrive sur l’icône.
pub fn icon_pointed(icon: stage::Rect) {
    stage::pointed(icon);
}

/// Le pointeur attend sur l’icône (`true`), ou a quitté l’icône et la pastille.
fn hovered(over: bool) {
    let Some(state) = shared() else { return };
    let running = activities::running();
    // Chez lui dans la barre, ses agents se voient déjà : il ne parle que de lui.
    let works = if home_life::spot().is_some() { running.alfred } else { running.anyone };
    let busy = works || running.listens || crate::voice::reply::muted().is_some();
    let (changed, says, agents) = {
        let mut pill = pill();
        (pill.point(over, busy), pill.hover, pill.agents == Agents::Pointed)
    };
    if changed {
        // Alfred le dit lui-même : le nom de l’icône ne le recouvre pas.
        if let Some(app) = APP.get() {
            crate::background::show_tooltip(app, !says);
        }
        publish(&state, false);
    }
    if over || !agents {
        return;
    }
    background(async move {
        tokio::time::sleep(AGENTS_AFTER).await;
        let closes = {
            let mut pill = pill();
            let closes = pill.agents == Agents::Pointed && !stage::pointed_at();
            if closes {
                pill.agents = Agents::Closed;
            }
            closes
        };
        if closes {
            publish(&state, false);
        }
    });
}

/// Un réglage que la pastille garde d’un lancement à l’autre.
struct Stored {
    key: &'static str,
    last: Mutex<Option<Value>>,
}

static KEPT_QUESTIONS: Stored = Stored { key: QUESTIONS_SETTING, last: Mutex::new(None) };
static KEPT_CARDS: Stored = Stored { key: kept::CARDS_SETTING, last: Mutex::new(None) };
static KEPT_SETTLED: Stored = Stored { key: settled::SETTING, last: Mutex::new(None) };

/// Garde une valeur, seulement quand elle change : un appui sur le raccourci (fil des événements) ne touche pas la base.
/// L’écriture part en arrière-plan : une base occupée n’arrête ni le fil principal ni l’icône.
fn persist(stored: &'static Stored, kept: Value) {
    {
        let mut last = stored.last.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if last.as_ref() == Some(&kept) {
            return;
        }
        *last = Some(kept);
    }
    let Some(state) = shared() else { return };
    drop(tauri::async_runtime::spawn_blocking(move || {
        let Ok(db) = state.app_db.lock() else { return };
        // La dernière valeur, relue une fois la base libre : deux écritures croisées gardent la plus récente.
        let last = stored.last.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone();
        if let Err(error) = crate::app_db::set_setting(&db, stored.key, &last.unwrap_or(Value::Null)) {
            log::warn!("Réglage « {} » de la pastille non gardé : {}", stored.key, error.message);
        }
    }));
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
        None => crate::agent_roster::agent_of(state, conversation),
    };
    if agent != crate::agent_roster::ALFRED {
        let name = crate::agent_roster::find(state, &agent).ok().flatten().map(|found| found.definition.name);
        return Some((agent.clone(), name.unwrap_or(agent)));
    }
    crate::agents::delegation::is_delegate_conversation(state, conversation)
        .then(|| (crate::agent_traces::WORKER.to_string(), crate::i18n::tr("Worker")))
}

/// La réponse de cette conversation se lit-elle dans le fil d’Alfred (ni un autre agent, ni un délégué) ?
pub(crate) fn in_alfred_thread(state: &AppState, conversation: &str) -> bool {
    other_leader(state, conversation).is_none()
}

/// Le raccourci « Voir les agents » : leur ligne s’ouvre à côté de l’icône, un second appui la referme.
fn toggle_agents(state: &Arc<AppState>) {
    let keys = {
        let mut pill = pill();
        // Cachée derrière le centre (AP-162), elle ne se replie pas sans effet visible : elle repasse devant.
        if pill.stack_seen() && pill.fold_stack() {
            false
        } else if pill.shows_agents() {
            pill.agents = Agents::Closed;
            false
        } else if !pill.is_taken() && !pill.holds_nothing() {
            // Demandée au clavier, la pile se parcourt au clavier (AP-130).
            pill.open_kept();
            pill.uncover_stack();
            pill.give_keys()
        } else if !pill.is_taken() {
            // Une nouvelle reste due : elle revient quand la ligne se ferme.
            pill.set_news_aside();
            pill.dismiss();
            pill.agents = Agents::Kept;
            false
        } else {
            false
        }
    };
    publish(state, keys);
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
    STATE.get().and_then(Weak::upgrade)
}

/// Tâche de fond de la pastille. Elle part de n’importe quel fil (raccourci global, menu de l’icône) et cède son fil
/// d’exécution pendant un accès à la base ou au disque (`blocking::off_workers`).
pub(crate) fn background<F>(future: F)
where
    F: std::future::Future + Send + 'static,
    F::Output: Send + 'static,
{
    drop(tauri::async_runtime::spawn(crate::blocking::off_workers(future)));
}

impl Pill {
    /// Les questions gardées d’avant l’arrêt reviennent rangées : rien ne surgit, l’icône les compte (AP-150).
    fn restore_questions(&mut self, kept: Vec<Question>) {
        self.shelved = kept.iter().map(|question| question.id.clone()).collect();
        self.queue = kept;
    }
}

/// Branche la pastille au démarrage : questions gardées, raccourci, événement « Parler à Alfred ».
pub fn install(app: &AppHandle, state: &Arc<AppState>) {
    let _ = APP.set(app.clone());
    let _ = STATE.set(Arc::downgrade(state));
    let mut cut = Vec::new();
    let stored_questions = match state.app_db.lock() {
        Ok(db) => {
            let read = |key: &str| crate::app_db::get_setting(&db, key).ok().flatten();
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
            crate::app_db::get_setting(&db, QUESTIONS_SETTING).ok().flatten()
        }
        Err(_) => None,
    };
    if let Some(kept) = stored_questions.and_then(|value| serde_json::from_value::<Vec<Question>>(value).ok()) {
        pill().restore_questions(kept);
    }
    // L’agent se lit hors du verrou de la base.
    for report in cut {
        let agent = tell::worker(state, &crate::agent_roster::agent_of(state, &report.conversation));
        pill().file(Report { agent, ..report });
    }
    shortcut::apply(app);
    activities::install(state);
    publish(state, false);
    crate::desk::silence::restore(state);
    // Programmé avant l’arrêt : à l’heure, ou en retard, il part ou le dit.
    launch::watch(state);
    // La page se charge cachée : le premier mot d’Alfred n’attendra pas.
    let prepared = app.clone();
    background(async move { windows::prepare(&prepared) });
    home_life::start(app);
    #[cfg(windows)]
    keep_icon_visible(state);
    // L’aiguilleur télécharge son modèle s’il manque (AP-91).
    crate::learned::model::ensure_after_startup(state);
}

/// Windows range toute nouvelle icône sous « ^ ». Alfred demande une fois qu’elle reste près de l’heure ; s’il la range
/// ensuite, l’utilisateur décide.
#[cfg(windows)]
fn keep_icon_visible(state: &Arc<AppState>) {
    let state = state.clone();
    std::thread::spawn(move || {
        let done = state.app_db.lock().ok().and_then(|db| crate::app_db::get_setting(&db, PROMOTED_SETTING).ok().flatten()).is_some();
        promotion::promote_once(done, || {
            if let Ok(db) = state.app_db.lock() {
                let _ = crate::app_db::set_setting(&db, PROMOTED_SETTING, &json!(true));
            }
        });
    });
}

/// Événement d’un raccourci global (plugin `global-shortcut`).
pub fn on_shortcut(slot: shortcut::Slot, pressed: bool) {
    let Some(state) = shared() else { return };
    if pressed && matches!(slot, shortcut::Slot::Pill | shortcut::Slot::Dictate) {
        prepare_to_hear(&state);
    }
    match slot {
        shortcut::Slot::Pill | shortcut::Slot::Dictate => on_talk(&state, slot, pressed),
        // Chaque raccourci fait toujours la même chose (AP-71) : ce qui tourne lui laisse la place.
        shortcut::Slot::Write if pressed => {
            stop_running();
            write(&state);
        }
        // Un second appui arrête.
        shortcut::Slot::Live if pressed => {
            if !live::stop() {
                meeting::stop();
                live::start(&state);
            }
        }
        shortcut::Slot::Bar if pressed => toggle_agents(&state),
        // « Répondre en réunion » (AP-13) : un appui lance la recherche, un second l’annule.
        shortcut::Slot::Meeting if pressed => {
            if pill().is_hands_free() {
                cancel_listening(&state);
            }
            meeting::toggle(&state);
        }
        _ => {}
    }
}

/// Finit la réponse en réunion (AP-13), si elle tourne. La conversation continue est un enregistrement : dicter ou
/// écrire ne la finit pas.
fn stop_running() -> bool {
    meeting::stop()
}

/// Les raccourcis qui dictent (AP-2, AP-34, AP-71) : maintenu, relâcher envoie ; un appui court ouvre le micro, un second
/// envoie.
fn on_talk(state: &Arc<AppState>, slot: shortcut::Slot, pressed: bool) {
    let gesture = shortcut::gesture(slot, pressed, std::time::Instant::now());
    // Dictée mains libres : un appui l’envoie.
    if gesture == shortcut::Gesture::Start && pill().is_hands_free() {
        shortcut::swallow_release(slot);
        send_dictation(state);
        return;
    }
    match gesture {
        shortcut::Gesture::Start => {
            // La conversation vocale ou la réponse en réunion laisse la place à la dictée.
            stop_running();
            // Dès l’appui, avant même que le micro d’Alfred s’ouvre : la réunion en cours n’écrit pas ces mots.
            crate::meetings::alfred::dictation(true);
            {
                let mut pill = pill();
                pill.dictated_by = slot;
                pill.start_listening();
            }
            publish(state, false);
            let state = state.clone();
            background(async move {
                // Une nouvelle dictée coupe la voix d’Alfred tout de suite (AP-11).
                crate::voice::reply::stop().await;
                // Pris avant l’attente : un relâchement, ou un second appui, passe après l’ouverture du micro.
                let _voice = voice_lock().lock().await;
                wait_until_free().await;
                if let Err(error) = crate::voice::listen_start(&state, crate::voice::PILL_OWNER).await {
                    crate::meetings::alfred::dictation(false);
                    let generation = pill().generation;
                    pill().failed(generation, None, &error.message, None);
                    publish(&state, false);
                }
            });
        }
        shortcut::Gesture::Hold => send_dictation(state),
        shortcut::Gesture::Tap => {
            pill().keep_listening();
            publish(state, false);
            close_unspoken(state);
        }
        shortcut::Gesture::Ignore => {}
    }
}

/// La réponse en réunion rend le micro et la voix en quelques instants.
async fn wait_until_free() {
    let asked = std::time::Instant::now();
    while meeting::active() && asked.elapsed() < FREE_AFTER {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// Appui court (AP-71) : le micro reste ouvert jusqu’au second appui. Personne ne parle : il se ferme, rien ne part.
fn close_unspoken(state: &Arc<AppState>) {
    let generation = pill().generation;
    let state = state.clone();
    background(async move {
        let settings = live::load(&state);
        let mut vad = Endpointer::new(Endpointing { idle_ms: NO_SPEECH_MS, ..settings.endpointing() });
        let mut sink = None;
        let mut read = 0;
        loop {
            tokio::time::sleep(SILENCE_TICK).await;
            {
                let pill = pill();
                if pill.generation != generation || !pill.is_hands_free() {
                    return;
                }
            }
            // Le micro peut s’ouvrir après le relâchement (modèle à charger).
            if sink.is_none() {
                sink = crate::voice::listen_sink(&state, crate::voice::PILL_OWNER).await;
            }
            let Some(sink) = &sink else { continue };
            let samples = sink.since(read);
            read += samples.len();
            match silence_verdict(&vad.push(&samples)) {
                Silence::Wait => {}
                Silence::Spoken => return,
                Silence::Close => {
                    let closed = pill().close_unheard(generation);
                    if closed {
                        publish(&state, false);
                        cancel_listening(&state);
                    }
                    return;
                }
            }
        }
    });
}

#[derive(Debug, PartialEq, Eq)]
enum Silence {
    Wait,
    /// L’utilisateur parle : lui seul finit sa dictée.
    Spoken,
    Close,
}

fn silence_verdict(events: &[VadEvent]) -> Silence {
    if events.iter().any(|event| matches!(event, VadEvent::Started | VadEvent::Utterance(_))) {
        Silence::Spoken
    } else if events.contains(&VadEvent::Idle) {
        Silence::Close
    } else {
        Silence::Wait
    }
}

/// Finit la dictée et envoie ce qui a été dit.
fn send_dictation(state: &Arc<AppState>) {
    {
        let mut pill = pill();
        if pill.phase != Phase::Listening {
            return;
        }
        pill.took = false;
        pill.phase = Phase::Thinking;
        pill.transcribing = true;
    }
    let generation = pill().generation;
    publish(state, false);
    let state = state.clone();
    background(async move {
        // Le verrou ne couvre que le micro : pendant une transcription longue, un nouvel appui l’ouvre tout de suite.
        let heard = {
            let _voice = voice_lock().lock().await;
            crate::voice::listen_end(&state, crate::voice::PILL_OWNER).await
        };
        let said = match heard {
            Ok(heard) => heard.text().await,
            Err(error) => Err(error),
        };
        match said {
            Ok(text) => {
                let heard = gestures::understand(&state, &text).await;
                let (mut effect, newer) = pill().route_said(&text, heard.as_ref(), generation);
                lessons::learn_later(&state);
                voice_request(&mut effect);
                match effect {
                    // La réponse de ces mots-là viendra en compte rendu, quand la pastille sera libre.
                    Effect::Send { conversation, text, question, contexts, said } if newer => {
                        publish(&state, false);
                        send(&state, generation, conversation, text, question, contexts, said).await;
                    }
                    _ => run(&state, effect).await,
                }
            }
            // Le micro n’a pas pu s’ouvrir : la panne est déjà dite par l’appui.
            Err(_) if matches!(pill().phase, Phase::Failed { .. }) => pill().transcribing = false,
            Err(error) => {
                pill().transcribing = false;
                pill().failed(generation, None, &error.message, None);
                publish(&state, false);
            }
        }
    });
}

/// La dictée ne peut pas aboutir (modèle qui ne se charge pas, micro muet) : le micro se ferme, la pastille le dit.
pub(crate) async fn listening_failed(state: &Arc<AppState>, message: &str) {
    let _voice = voice_lock().lock().await;
    let generation = {
        let pill = pill();
        if pill.phase != Phase::Listening {
            return;
        }
        pill.generation
    };
    let _ = crate::voice::listen_cancel(state, crate::voice::PILL_OWNER).await;
    pill().failed(generation, None, message, None);
    publish(state, false);
}

/// L’utilisateur commence à parler ou à écrire, par n’importe quel chemin : Laya et la recherche se chargent pendant ce
/// temps (AP-91, AP-120). Sa demande ne les attendra pas.
fn prepare_to_hear(state: &Arc<AppState>) {
    crate::learned::ready(state);
    crate::module_semantic::warm(state);
}

/// La pastille s’ouvre en saisie au clavier ; la voix d’Alfred et le micro se ferment.
fn write(state: &Arc<AppState>) {
    prepare_to_hear(state);
    pill().start_typing();
    publish(state, true);
    cancel_listening(state);
}

/// Ferme le micro de la pastille sans rien envoyer, et coupe la voix d’Alfred.
fn cancel_listening(state: &Arc<AppState>) {
    let state = state.clone();
    background(async move {
        crate::voice::reply::stop().await;
        let _voice = voice_lock().lock().await;
        let _ = crate::voice::listen_cancel(&state, crate::voice::PILL_OWNER).await;
    });
}

/// Le démarrage et l’arrêt du micro se suivent : un relâchement attend que l’appui ait fini d’ouvrir le micro.
fn voice_lock() -> &'static tokio::sync::Mutex<()> {
    static LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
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

fn voice_request(effect: &mut Effect) {
    if let Effect::Send { contexts, .. } | Effect::Run { contexts, .. } = effect {
        contexts.push(voice_context());
    }
}

fn voice_context() -> Value {
    json!({
        "title": crate::voice::reply::SPOKEN_CONTEXT_TITLE,
        "text": crate::voice::reply::spoken_context_text(),
    })
}

/// La demande porte la consigne vocale : sa réponse se dit (AP-38). Chaque demande porte la sienne : la suivante ne
/// rend pas la première muette.
fn voiced(contexts: &[Value]) -> bool {
    contexts.iter().any(|context| context["title"] == crate::voice::reply::SPOKEN_CONTEXT_TITLE)
}

/// La question `ask_user` qu’une conversation a posée depuis `since`, à dire (AP-11) ; une seule fois.
fn asked_since(conversation: &str, since: i64) -> Option<String> {
    let mut pill = pill();
    let (id, question) = pill.asked_since(conversation, since).map(|question| (question.id.clone(), question.question.clone()))?;
    let waiting: HashSet<String> = pill.queue.iter().map(|question| question.id.clone()).collect();
    pill.asked_aloud.retain(|known| waiting.contains(known));
    pill.asked_aloud.insert(id).then_some(question)
}

impl Pill {
    fn asked_since(&self, conversation: &str, since: i64) -> Option<&Question> {
        self.queue
            .iter()
            .rev()
            // Écrite dans la réponse, la voix dit déjà la réponse entière (AP-150).
            .find(|question| question.is_from(conversation) && question.asked_at >= since && question.approval.is_none() && !question.from_reply)
    }
}

/// Ce que dit Alfred à la fin du tour d’une demande faite à la voix. Le travail confié ne s’annonce pas : seule une question
/// posée se dit (AP-58), ou ce que l’utilisateur a demandé à entendre. `working` : un sous-agent travaille encore.
fn spoken(conversation: &str, started: i64, text: &str, asked: Option<String>, entrusts: bool, working: bool) -> Option<String> {
    let question = asked_since(conversation, started).or(asked);
    let origin = if entrusts { Origin::Typed } else { Origin::Voice };
    let text = if activities::only_waits(text, working) { "" } else { text };
    crate::voice::reply::phrase(conversation, started, text, question.as_deref(), origin)
}

/// Ce que dit Alfred à la fin d’un tour mené par la coquille (AP-134). `asked` : la question qui finit la réponse écrite.
pub fn end_of_turn(state: &AppState, conversation: &str, since: i64, text: &str, asked: Option<&str>, origin: Origin, working: bool) -> Option<String> {
    let asked = asked.map(crate::voice::reply::speakable).filter(|asked| crate::voice::reply::check(asked).is_ok());
    if origin == Origin::Voice {
        return spoken(conversation, since, text, asked, activities::only_entrusts(conversation, since, text), working);
    }
    // Sa conversation sous les yeux, l’utilisateur y lit déjà la question.
    let question = if origin == Origin::Background || is_viewed(conversation) {
        None
    } else {
        // Un délégué pose sa question chez celle qui lui a confié la tâche (`ask`).
        let above = || asked_since(&crate::blocking::run(|| crate::agents::delegation::root_coordinator(state, conversation))?, since);
        asked_since(conversation, since).or_else(above).or(asked)
    };
    // Une phrase marquée `<say aloud>` se dit même à qui a écrit (AP-159).
    let text = if activities::only_waits(text, working) { "" } else { text };
    let phrase = crate::voice::reply::phrase(conversation, since, text, question.as_deref(), origin)?;
    // Un autre agent parle : la voix dit qui (AP-64).
    let from = crate::blocking::run(|| tell::worker(state, &crate::agent_roster::agent_of(state, conversation)));
    Some(tell::named(from.as_ref().map(|agent| agent.name.as_str()), &phrase))
}

/// Le sujet d’un tour que la coquille raconte (AP-143). `subject` : écrit par l’agent ; `mission` : la tâche dont il rend
/// compte ; `asked` : la demande du tour.
fn about_turn(state: &AppState, args: &Value) -> AppResult<Option<subject::Reminder>> {
    let mission = opt_arg::<String>(args, "mission")?;
    let mission = mission.as_deref();
    let key = mission.and_then(|id| crate::blocking::run(|| crate::agents::delegation::key_of(state, id)));
    let request = opt_arg::<String>(args, "asked")?.or_else(|| mission.and_then(crate::learned::pastille::asked_for));
    let (written, summary) = (subject::written(args), subject::summary(args));
    Ok(subject::resolve(subject::About { written, summary, mission: key, request }))
}

/// Dit la réponse d’une demande partie à la voix, même si la pastille a été fermée ou reprise par une autre demande
/// depuis (AP-38) : son compte rendu paraît, la voix le dit aussi, à son tour.
/// `from` : l’agent qui répond, si ce n’est pas Alfred ; la phrase le nomme (AP-64).
/// `working` : un sous-agent de son harnais travaille encore.
#[allow(clippy::too_many_arguments)]
async fn speak_reply(state: &Arc<AppState>, generation: u64, conversation: &str, text: &str, started: i64, entrusts: bool, working: bool, from: Option<&str>, turn: Option<&str>) {
    // Pendant la conversation continue, rien d’autre ne signale une réponse qui se lit : Alfred dit qu’elle est là (AP-134).
    let quiet = entrusts || activities::only_waits(text, working);
    let here = || crate::voice::reply::signal(text).filter(|_| live::active() && !quiet);
    let Some(phrase) = spoken(conversation, started, text, None, entrusts, working).or_else(here) else { return };
    // La coquille a pu dire ce tour (AP-161).
    if !first_aloud(conversation, turn) {
        return;
    }
    let phrase = tell::named(from, &phrase);
    let speaker = crate::voice::reply::Speaker::of_reply(state, conversation).written_in(state, text, started);
    if let Err(error) = crate::voice::reply::say_in_turn(state, &phrase, true, &speaker).await {
        log::warn!("Réponse de la pastille non dite : {}", error.message);
        let failed = {
            let mut pill = pill();
            let still = pill.generation == generation && pill.dismissed != Some(generation);
            if still {
                pill.failed(generation, None, &error.message, Some(conversation.to_string()));
            }
            still
        };
        if failed {
            publish(state, false);
        }
    }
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
    if let Some(id) = crate::app_db::get_setting(&db, CONVERSATION_SETTING)?.and_then(|value| value.as_str().map(str::to_string)) {
        return Ok(id);
    }
    let id = format!("pastille-{}", uuid::Uuid::new_v4().simple());
    crate::app_db::set_setting(&db, CONVERSATION_SETTING, &json!(id))?;
    Ok(id)
}

/// Fait ce que le changement demande, hors du verrou.
fn run(state: &Arc<AppState>, effect: Effect) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + '_>> {
    Box::pin(async move {
        match effect {
            Effect::None => publish(state, false),
            Effect::Approval { id, option } => {
                crate::agents::session::answer_own(&id, &option);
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
                crate::background::open(crate::background::Reason::Conversation);
                publish(state, false);
            }
            Effect::Reveal => {
                publish(state, false);
                crate::background::open(crate::background::Reason::Voice);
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
                if conversation.as_deref().is_some_and(|id| crate::blocking::run(|| other_leader(state, id)).is_some()) {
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

/// Lance l’action préparée (AP-111). Rend ce qu’Alfred en dit, et ce qu’il reste à faire : rien si elle est faite (le fil de
/// l’agent en garde la trace), sinon l’accord et l’erreur partent à l’agent, qui reprend la main.
async fn perform(state: &Arc<AppState>, generation: u64, question: Question, answer: Answer, contexts: Vec<Value>) -> (Option<String>, Effect) {
    let outcome = prepared::run(state, &question, &answer).await;
    let label = questions::label_of(&question, &answer).unwrap_or_default();
    let (message, told) = match outcome {
        prepared::Outcome::Running => return (None, Effect::None),
        prepared::Outcome::Done | prepared::Outcome::Already => {
            pill().ran(&question, &answer);
            publish(state, false);
            let done = questions::done_text(&question, &answer).unwrap_or_else(|| crate::i18n::tr("C’est fait."));
            let text = questions::answer_told(&question, &answer, Some("Alfred a lancé l’action que tu avais préparée, et elle est faite : ne la refais pas."));
            let (state, said) = (state.clone(), done.clone());
            background(async move {
                let noted = ask_agent(&state, uuid::Uuid::new_v4().to_string(), &question.conversation, false, text, contexts, questions::said(&question, &answer), Some(&said)).await;
                if let Err(error) = noted {
                    log::warn!("Action préparée faite, sans trace dans le fil de l’agent : {}", error.message);
                }
            });
            return (Some(done), Effect::None);
        }
        prepared::Outcome::Failed(error) => (
            format!("{label} : {} {error}", crate::i18n::tr("ça n’a pas marché, l’agent s’en occupe.")),
            format!("Alfred a lancé l’action que tu avais préparée, et elle a échoué : {error}\nVérifie d’abord qu’elle n’a rien fait, puis fais-la, telle que montrée, et dis-le en une phrase."),
        ),
        prepared::Outcome::Unknown(error) => (
            format!("{label} : {} {error}", crate::i18n::tr("je ne sais pas si c’est fait, l’agent vérifie.")),
            format!("Alfred a lancé l’action que tu avais préparée, et personne ne sait si elle a eu lieu : {error}\nVérifie chez le service. Ne la refais que si elle n’a pas eu lieu, telle que montrée, puis dis en une phrase ce qu’il en est."),
        ),
    };
    pill().stumbled(generation, &question, message.clone());
    let rest = Effect::Send {
        conversation: Some(question.conversation.clone()),
        text: questions::answer_told(&question, &answer, Some(&told)),
        question: Some(question.id.clone()),
        contexts,
        said: questions::said(&question, &answer),
    };
    (Some(message), rest)
}

/// Dit le texte à l’agent par la coquille, puis montre sa réponse.
pub(crate) async fn send(
    state: &Arc<AppState>,
    generation: u64,
    conversation: Option<String>,
    text: String,
    question: Option<String>,
    contexts: Vec<Value>,
    said: questions::Said,
) {
    let pastille = conversation.is_none();
    // Une demande libre de la pastille passe d’abord par l’aiguilleur (AP-91) : sûr de lui, il la confie seule à
    // l’agent qui la couvre ; sinon, ou au-delà d’un court délai, Alfred la prend comme avant.
    let mut request = None;
    if pastille && question.is_none() {
        let routed = route_free(state, &text).await;
        let by = routed.by();
        if let Some(target) = routed.target {
            send_routed(state, generation, routed.request, text, contexts, said, target, by).await;
            return;
        }
        request = Some(FreeRequest { id: routed.request, rerouted: None });
    }
    send_to_alfred(state, generation, conversation, text, question, contexts, said, request).await;
}

/// L’aiguilleur lit une demande libre, en sachant quel agent vient de parler. Une suite garde l’échange ; une nouvelle
/// demande le finit.
async fn route_free(state: &Arc<AppState>, text: &str) -> crate::learned::pastille::Routed {
    let speaking = exchange::current(state);
    let routed = crate::learned::pastille::route(state, text, speaking).await;
    if !routed.follows {
        pill().exchange = None;
    }
    routed
}

/// Une demande libre de la pastille, suivie par l’aiguilleur.
struct FreeRequest {
    /// Sa ligne dans le journal de l’aiguilleur.
    id: String,
    /// L’agent qui a dit qu’elle n’était pas pour lui.
    rerouted: Option<String>,
}

impl FreeRequest {
    /// Alfred la prend, dictée, écrite ou dite dans la conversation vocale : elle se suit de la même façon. Rend la
    /// consigne à joindre.
    fn taken(&self, state: &AppState, turn: &str, conversation: &str, text: &str, started: i64) -> Option<Value> {
        let missing = crate::blocking::run(|| crate::learned::pastille::missing_examples(state));
        let context = crate::learned::pastille::alfred_context(Some(&self.id), self.rerouted.as_deref(), &missing);
        crate::learned::pastille::sent_to_alfred(conversation, &self.id, text, started, self.rerouted.is_some());
        // Le message garde cet identifiant dans le fil d’Alfred (`PILL_TURN`, `agentBridge.ts`).
        crate::blocking::run(|| crate::learned::journal::in_turn(state, &self.id, &format!("pill-{turn}")));
        pill().carried(text, crate::agent_roster::ALFRED);
        context
    }

    /// Le tour d’Alfred est fini : son choix devient un exemple.
    fn finished(&self, state: &Arc<AppState>, generation: u64, conversation: &str, text: &str, answer: &AppResult<Value>) {
        let done = answer.as_ref().is_ok_and(|answer| answer["status"].as_str().unwrap_or("done") == "done");
        pill().sorted(text, done);
        lessons::learn_later(state);
        pill().alfred_done(generation);
        let used = answer.as_ref().ok().and_then(|answer| answer["conversation"].as_str()).unwrap_or(conversation);
        crate::blocking::run(|| crate::learned::pastille::alfred_finished(state, conversation, &self.id, used, done));
    }
}

/// La demande n’a pas abouti : la pastille le montre.
fn not_done(generation: u64, question: Option<&str>, message: &str, conversation: Option<String>) {
    pill().failed(generation, question, message, conversation);
}

/// La demande va chez Alfred (ou chez l’agent qui a posé la question). `request` : une demande libre de la pastille ; le
/// choix final d’Alfred est noté pour l’aiguilleur.
#[allow(clippy::too_many_arguments)]
async fn send_to_alfred(
    state: &Arc<AppState>,
    generation: u64,
    conversation: Option<String>,
    text: String,
    question: Option<String>,
    mut contexts: Vec<Value>,
    said: questions::Said,
    request: Option<FreeRequest>,
) -> bool {
    let pastille = conversation.is_none();
    let conversation = match conversation {
        Some(conversation) => conversation,
        None => match pill_conversation(state) {
            Ok(id) => id,
            Err(error) => {
                pill().failed(generation, None, &error.message, None);
                publish(state, false);
                return false;
            }
        },
    };
    let started = now_ms();
    let voiced = voiced(&contexts);
    let turn = uuid::Uuid::new_v4().to_string();
    // Une réponse à une question : ce que ce tour en fait n’est pas à garder (AP-182).
    if question.is_some() {
        pill().settle_turn(&format!("pill-{turn}"));
    }
    if let Some(request) = &request {
        contexts.extend(request.taken(state, &turn, &conversation, &text, started));
        if request.rerouted.is_some() {
            given_back(state, generation, &text);
        }
    }
    // Un autre agent avait posé la question : c’est lui qui tourne, pas Alfred (AP-120).
    if (pastille || crate::blocking::run(|| other_leader(state, &conversation)).is_none()) && pill().takes(generation) {
        publish(state, false);
    }
    let asked = text.clone();
    let answer = ask_agent(state, turn, &conversation, pastille, text, contexts, said, None).await;
    if let Some(request) = &request {
        request.finished(state, generation, &conversation, &asked, &answer);
    }
    match answer {
        Ok(answer) => {
            let used = answer["conversation"].as_str().unwrap_or(&conversation).to_string();
            let status = answer["status"].as_str().unwrap_or("done");
            // Le tour a pu commencer après la demande (il attendait le précédent) : son début compte.
            let since = answer["startedAt"].as_i64().unwrap_or(started).max(started);
            let text = answer["text"].as_str().unwrap_or_default();
            // « C’est confié à Mails » passe dans la barre (AP-145) et ne se dit pas : le résultat viendra (AP-58).
            let entrusts = status == "done" && activities::only_entrusts(&used, since, text);
            // De quoi elle parle (AP-143) : écrit par l’agent, sinon les premiers mots de sa demande.
            let about = subject::resolve(subject::About {
                written: subject::written(&answer),
                summary: subject::summary(&answer),
                request: (pastille && question.is_none()).then(|| asked.clone()),
                ..Default::default()
            });
            // Un autre agent a répondu : son nom paraît et se dit, et le fil d’Alfred en garde la trace (AP-64).
            let other = crate::blocking::run(|| other_leader(state, &used));
            if let (Some((agent, _)), "done", false) = (&other, status, text.trim().is_empty()) {
                crate::blocking::run(|| {
                    crate::agent_traces::record(state, crate::agent_traces::Kind::Answer, agent, crate::agent_roster::ALFRED, text);
                });
            }
            {
                let mut pill = pill();
                if let Some(question) = &question {
                    pill.delivered(question, status == "done");
                }
                if status == "done" {
                    let from = other.as_ref().map(|(agent, name)| (agent.as_str(), name.as_str()));
                    pill.answered(generation, answer["turn"].as_str(), &used, from, text, started, about);
                }
            }
            if status == "error" {
                pill().broke(generation, answer["turn"].as_str(), &used, &unfinished(&answer));
            } else if status != "done" {
                not_done(generation, None, &unfinished(&answer), Some(used.clone()));
            }
            publish(state, false);
            if status == "done" && voiced {
                let from = other.as_ref().map(|(_, name)| name.as_str());
                speak_reply(state, generation, &used, text, started, entrusts, still_working(&answer), from, answer["turn"].as_str()).await;
            }
            status == "done"
        }
        Err(error) => {
            not_done(generation, question.as_deref(), &error.message, None);
            publish(state, false);
            false
        }
    }
}

/// La demande part seule dans le fil de l’agent choisi par l’aiguilleur (AP-91), avec la marque « demande de
/// l’utilisateur » (AP-83 : un tour de la pastille, ses mots notés). Le fil d’Alfred garde « Confié à … » ; la réponse
/// paraît et se dit comme celle d’un agent (AP-64), par la voix d’Alfred. Si l’agent dit qu’elle n’est pas pour lui,
/// Alfred la reprend, et son choix vaut correction. `by` : l’aiguilleur, ou Alfred qui le corrige (`learned_correct`) ;
/// la seconde ne compte pas comme une route de l’aiguilleur.
#[allow(clippy::too_many_arguments)]
async fn send_routed(
    state: &Arc<AppState>,
    generation: u64,
    request: String,
    text: String,
    mut contexts: Vec<Value>,
    said: questions::Said,
    target: crate::learned::pastille::Target,
    by: By,
) -> bool {
    handed_to(state, generation, &text, &target);
    let asked = text.clone();
    let kept_contexts = contexts.clone();
    let kept_said = said.clone();
    {
        let (name, trace) = (&target.name, uuid::Uuid::new_v4().to_string());
        crate::blocking::run(|| {
            let told = match by {
                By::Router | By::Follow => {
                    crate::learned::routed(state, crate::learned::pastille::ID, &text);
                    crate::learned::journal::in_trace(state, &request, &trace);
                    crate::i18n::fr(format!("Confié à {name} par l’aiguilleur de la pastille : « {text} »"))
                }
                By::Alfred => crate::i18n::fr(format!("Confié à {name} par Alfred, qui corrige l’aiguilleur de la pastille : « {text} »")),
            };
            crate::agent_traces::record_as(state, &trace, crate::agent_traces::Kind::Mission, crate::agent_roster::ALFRED, &target.id, &told, None);
        });
    }
    crate::learned::pastille::routed_to(state, &target.id, &request);
    contexts.push(crate::learned::pastille::routed_context(by));
    let conversation = format!("{}{}", tell::AGENT_TARGET, target.id);
    let started = now_ms();
    let voiced = voiced(&contexts);
    pill().carried(&text, &target.id);
    let answer = ask_agent(state, uuid::Uuid::new_v4().to_string(), &conversation, false, text.clone(), contexts, said, None).await;
    if crate::learned::pastille::routed_finished(state, &target.id, &request) {
        log::info!("Aiguilleur : {} rend la demande, Alfred la reprend", target.name);
        return Box::pin(send_to_alfred(state, generation, None, text, None, kept_contexts, kept_said, Some(FreeRequest { id: request, rerouted: Some(target.name) }))).await;
    }
    pill().sorted(&text, answer.as_ref().is_ok_and(|answer| answer["status"].as_str().unwrap_or("done") == "done"));
    lessons::learn_later(state);
    pill().settle(&target.id);
    match answer {
        Ok(answer) => {
            let used = answer["conversation"].as_str().unwrap_or(&conversation).to_string();
            let status = answer["status"].as_str().unwrap_or("done");
            let text = answer["text"].as_str().unwrap_or_default();
            let words = subject::About {
                written: subject::written(&answer),
                summary: subject::summary(&answer),
                request: Some(asked.clone()),
                ..Default::default()
            };
            let about = subject::resolve(words);
            if status == "done" && !text.trim().is_empty() {
                crate::blocking::run(|| {
                    crate::agent_traces::record(state, crate::agent_traces::Kind::Answer, &target.id, crate::agent_roster::ALFRED, text);
                });
            }
            if status == "done" {
                pill().answered(generation, answer["turn"].as_str(), &used, Some((&target.id, &target.name)), text, started, about);
            } else if status == "error" {
                pill().broke(generation, answer["turn"].as_str(), &used, &unfinished(&answer));
            } else {
                not_done(generation, None, &unfinished(&answer), Some(used.clone()));
            }
            publish(state, false);
            if status == "done" && voiced {
                speak_reply(state, generation, &used, text, started, false, still_working(&answer), Some(&target.name), answer["turn"].as_str()).await;
            }
            status == "done"
        }
        Err(error) => {
            not_done(generation, None, &error.message, None);
            publish(state, false);
            false
        }
    }
}

/// La réponse est là, et un sous-agent du harnais travaille encore : la suite viendra dans un autre tour (AP-87).
fn still_working(answer: &Value) -> bool {
    answer["working"] == true
}

/// Pourquoi le tour n’a pas abouti.
fn unfinished(answer: &Value) -> String {
    answer["error"].as_str().map(str::to_string).unwrap_or_else(|| crate::i18n::tr("L’agent n’a pas fini sa réponse."))
}

/// « → Mails » : la demande est chez cet agent, sans tour d’Alfred (AP-91).
fn handed_to(state: &AppState, generation: u64, text: &str, target: &crate::learned::pastille::Target) {
    #[cfg(test)]
    arrows::note(text, Some(&target.id));
    pill().hand_to(generation, text, &target.id, &target.name);
    publish(state, false);
}

/// L’agent rend la demande : la flèche s’en va, Alfred réfléchit.
fn given_back(state: &AppState, generation: u64, text: &str) {
    #[cfg(test)]
    arrows::note(text, None);
    pill().give_back(generation, text);
    publish(state, false);
}

/// Alfred confie à `agent` une demande qu’un autre agent a rendue : la flèche suit son choix (AP-91).
pub(crate) fn follows(text: &str, agent: &str) {
    #[cfg(test)]
    arrows::note(text, Some(agent));
    let Some(state) = shared() else { return };
    let name = crate::agent_roster::find(&state, agent).ok().flatten().map(|found| found.definition.name);
    if pill().follow(text, agent, name.as_deref().unwrap_or(agent)) {
        publish(&state, false);
    }
}

/// Un agent travaille, ou s’est arrêté (`activities::work`).
fn agent_works(state: &AppState, agent: &str, busy: bool) {
    let changed = pill().agent_works(agent, busy);
    if changed {
        publish(state, false);
    }
}

/// Les flèches demandées, par texte : la pastille est commune à tous les tests, son état ne se lit pas entre eux.
#[cfg(test)]
pub(crate) mod arrows {
    use std::sync::Mutex;

    static NOTED: Mutex<Vec<(String, Option<String>)>> = Mutex::new(Vec::new());

    pub fn note(text: &str, agent: Option<&str>) {
        NOTED.lock().unwrap().push((text.to_string(), agent.map(str::to_string)));
    }

    pub fn of(text: &str) -> Vec<Option<String>> {
        NOTED.lock().unwrap().iter().filter(|(known, _)| known == text).map(|(_, agent)| agent.clone()).collect()
    }
}

/// Une demande corrigée repart seule vers le bon agent (`learned_correct`), en arrière-plan.
pub(crate) fn send_corrected_later(state: &Arc<AppState>, request: String, text: String, target: crate::learned::pastille::Target) {
    let state = state.clone();
    let generation = pill().generation;
    // Tout de suite : la flèche suit la correction avant même que la demande reparte.
    handed_to(&state, generation, &text, &target);
    background(async move {
        let said = questions::Said { words: Some(text.clone()), mockup: None };
        let mut contexts = vec![pill_context()];
        // Dans la conversation vocale, la réponse du bon agent se dit aussi.
        contexts.extend(live::active().then(voice_context));
        send_routed(&state, generation, request, text, contexts, said, target, By::Alfred).await;
    });
}

/// Dit le texte à l’agent de `conversation` par la coquille et attend sa réponse. La coquille a pu recréer la
/// conversation « Pastille » (supprimée ou archivée) : son nouvel identifiant est gardé.
///
/// `said` : l’avis donné sur une maquette est noté avant l’envoi, sinon l’agent créerait la page trop tôt et serait
/// refusé. Les mots de l’utilisateur partent avec le message : la coquille connaît la conversation qui les reçoit.
/// `id` : l’identifiant de la demande, que le message garde dans son fil.
/// `done` : Alfred a déjà fait ce que dit le texte ; le fil le garde, sans tour d’agent.
#[allow(clippy::too_many_arguments)]
async fn ask_agent(
    state: &Arc<AppState>,
    id: String,
    conversation: &str,
    pastille: bool,
    text: String,
    contexts: Vec<Value>,
    said: questions::Said,
    done: Option<&str>,
) -> AppResult<Value> {
    if let Some((image, accepted)) = &said.mockup {
        let noted = crate::blocking::run(|| crate::mockup_gate::judged_by_image(state, std::path::Path::new(image), *accepted));
        if let Err(error) = noted {
            // La réponse part quand même : `place_page` redemandera l’accord.
            log::warn!("Avis sur la maquette non noté : {}", error.message);
        }
    }
    let payload = json!({
        "said": said.words,
        "conversation": conversation,
        "text": text,
        "contexts": contexts,
        "pastille": pastille,
        "done": done,
    });
    let answer = state.ask_ui_as(id, AGENT_REQUEST, payload, AGENT_WAIT).await?;
    let used = answer["conversation"].as_str().unwrap_or(conversation).to_string();
    if pastille && used != conversation {
        crate::blocking::run(|| {
            if let Ok(db) = state.app_db.lock() {
                let _ = crate::app_db::set_setting(&db, CONVERSATION_SETTING, &json!(used));
            }
        });
    }
    Ok(answer)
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

/// Les images (AP-57) et les fichiers à montrer : présents, sinon l’agent l’apprend tout de suite. L’image d’une maquette
/// se valide par « Valider » : son accord ouvre `place_page`. Un autre bouton (« Envoyer » une capture) garde son sens.
fn check_files(state: &AppState, question: &mut Question) -> AppResult<()> {
    for show in question.items.iter_mut().filter_map(|item| item.show.as_mut()) {
        if let Some(file) = &mut show.file {
            let (path, size) = crate::conversations::file_to_show(&file.path)?;
            (file.path, file.size) = (path.to_string_lossy().into_owned(), Some(size));
            viewer::warm(file);
        }
        let Some(image) = &show.image else { continue };
        let path = crate::conversations::image_to_show(image)?;
        show.image = Some(path.to_string_lossy().into_owned());
        let Some(title) = crate::mockup_gate::title_of_image(state, &path)? else { continue };
        let validates = |label: &str| label.to_lowercase().starts_with("valid") || label == crate::i18n::tr("Valider");
        if show.action.as_ref().is_none_or(|action| validates(&action.label)) {
            let label = show.action.take().map(|action| action.label).unwrap_or_else(|| crate::i18n::tr("Valider"));
            show.action = Some(questions::ShowAction { label, irreversible: false, done: None });
            show.mockup = Some(title);
        }
    }
    Ok(())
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
    viewer::respond(query, range, shown_path)
}

/// Outil `ask_user` : la question entre dans la file de la pastille ; la réponse reviendra comme un message.
pub async fn ask(state: &Arc<AppState>, conversation: &str, args: &Value) -> AppResult<Value> {
    // `show` seul devient un élément, avant toute lecture : son `action.run` se prépare comme les autres.
    let cwd = crate::agents::session::cwd_of(state, conversation).map(std::path::PathBuf::from);
    let given = crate::blocking::run(|| files::opened(args, cwd.as_deref()));
    let args = &questions::spread(&given);
    // Des éléments et des choix : `spread` a fait des choix des boutons.
    let buttons = given["choices"].as_array().is_some_and(|choices| !choices.is_empty()) && args["choices"].is_null();
    let ignored = questions::unknown(args);
    let agent_id = crate::agent_roster::agent_of(state, conversation);
    let agent = crate::agent_roster::find(state, &agent_id)
        .ok()
        .flatten()
        .map(|agent| agent.definition.name)
        .unwrap_or_else(|| "Alfred".to_string());
    // Un passage finit avant la réponse : elle ira au fil de l’agent (AP-53).
    let passage = tell::passage_of(state, conversation);
    // Un délégué finit aussi avant la réponse : elle ira à la conversation que l’utilisateur lit, en haut de la chaîne.
    let coordinator = passage.is_none().then(|| crate::agents::delegation::root_coordinator(state, conversation)).flatten();
    let target = passage.as_ref().map(|_| format!("{}{agent_id}", tell::AGENT_TARGET)).or_else(|| coordinator.clone());
    let mut question = questions::parse(args, target.as_deref().unwrap_or(conversation), &agent, now_ms())?;
    crate::blocking::run(|| check_files(state, &mut question))?;
    // La voix du récit (AP-169) : un nom inconnu ne bloque rien, la réponse le dit.
    let voice = crate::blocking::run(|| crate::voice::library::wanted(state, args["voice"].as_str().unwrap_or_default()));
    question.told_by(&voice);
    if question.request.is_none() && passage.is_none() {
        question.request = request_of(state, conversation);
    }
    // Ce qui ne peut pas être préparé n’empêche pas la question : l’agent le fera après l’accord.
    let unready = crate::blocking::run(|| prepared::attach(state, conversation, &agent_id, args, &mut question));
    let ready = question.plan.is_some();
    let told = |mut answer: Value| {
        if ready {
            answer["prepared"] = json!("Alfred lancera l’action dès l’accord, une seule fois ; ton fil en gardera la trace. Ne la fais pas toi-même.");
        }
        let mut hints = Vec::new();
        hints.extend(voice.hint.clone());
        if buttons {
            hints.push("Avec des éléments, les choix sont montrés en boutons ; la `description` d’un choix n’est pas affichée sur un bouton.".to_string());
        }
        if !unready.is_empty() {
            hints.push(format!("Action non préparée : {} La question est posée quand même ; après la réponse « Accord : … », fais-le toi-même.", unready.join(" ")));
        }
        if !ignored.is_empty() {
            hints.push(format!("Champs inconnus de `show`, ignorés : {}. Un texte libre va dans `body`, en Markdown.", ignored.join(", ")));
        }
        if !hints.is_empty() {
            answer["hint"] = json!(hints.join(" "));
        }
        answer
    };
    question.passage.clone_from(&passage);
    question.turn = crate::agents::session::turn_of(state, conversation);
    let replaced = args["replaces"].as_str().map(str::trim).filter(|old| !old.is_empty());
    let asked_in = question.conversation.clone();
    let id = question.id.clone();
    let shows = question.only_shows() && question.proposal().is_none();
    // Rien ne couvre l’écran sans un geste de l’utilisateur, même pour répondre à sa demande : il est peut-être en cours de
    // quelque chose (AP-125). Le contenu s’annonce ; un clic, une touche ou « ouvre » le montre en grand.
    if shows && !question.awaits() {
        // À l’heure dite (AP-170) : gardé, il partira seul.
        if let Some(at) = args["openAt"].as_str().map(str::trim).filter(|at| !at.is_empty()) {
            let planned = launch::plan(state, &agent_id, question, at)?;
            if let Some(old) = replaced {
                closing::replace(state, conversation, old).await;
            }
            return Ok(told(planned));
        }
        // Il vient de demander à le voir : la grande vue s’ouvre, sans lui prendre le clavier (AP-150). Il a demandé de le
        // lancer : devant un plein écran, une réunion ou ce qu’il lisait (AP-170).
        let asked = if passage.is_none() { request::take(state, conversation, question.is_told(), args["openNow"] == true) } else { None };
        let free = news::may_come().await;
        let shown = tell::show(state, conversation, &agent_id, passage.as_deref(), question);
        if let Some(old) = replaced {
            closing::replace(state, conversation, old).await;
        }
        let (opened, busy) = {
            let mut pill = pill();
            let opened = match asked {
                Some(request::Asked::Launch) => pill.open_launched(&shown),
                Some(request::Asked::See) => free && pill.open_asked(&shown),
                None => false,
            };
            (opened, pill.is_speaking_or_writing())
        };
        if opened {
            publish(state, false);
            return Ok(told(json!({ "asked": shown, "shown": true, "opened": true, "next": "Ouvert en grand devant l’utilisateur, qui venait de le demander. Rien à attendre, ne le recopie pas : une phrase suffit." })));
        }
        // La vraie raison, une seule : l’agent sait quoi dire.
        let why = match asked {
            None if passage.is_some() => "Un passage d’automatisation s’annonce toujours.",
            None => "Rien dans son dernier message ne demandait de l’ouvrir ou de le lancer. S’il l’avait demandé, mets `openNow` la prochaine fois ; ne le remontre pas maintenant.",
            Some(_) if busy => "Il parlait ou écrivait à cet instant.",
            Some(_) if !free => "Un appel, une réunion écoutée ou une application en plein écran occupait l’écran.",
            Some(_) => "Il lisait déjà un autre contenu en grand.",
        };
        return Ok(told(json!({ "asked": shown, "shown": true, "announced": true, "opened": false, "next": "Annoncé : l’utilisateur a une notification et ouvre le contenu en grand quand il veut. Ne dis pas qu’il est ouvert. Rien à attendre, ne le recopie pas : une phrase suffit.", "why": why })));
    }
    // Le fil l’écrit comme un message (AP-159).
    let name = (agent_id != crate::agent_roster::ALFRED).then_some(agent.as_str());
    let written = questions::written(&question, name);
    pill().enqueue(question)?;
    // La nouvelle est entrée : l’ancienne peut partir (AP-158).
    if let Some(old) = replaced.filter(|old| *old != id) {
        closing::replace(state, conversation, old).await;
    }
    let still = closing::others(&asked_in, &id);
    let told = |mut answer: Value| {
        if !still.is_empty() {
            answer["stillWaiting"] = json!(still);
            answer["waitingHint"] = json!("Ces questions attendent encore ici : retire celles qui ne tiennent plus (`alfred close_question <id>`).");
        }
        told(answer)
    };
    let waiting = pill().waiting();
    publish(state, false);
    // Écrite avant la fin du tour : la voix saura où elle se lit.
    crate::blocking::run(|| {
        let source = passage.as_deref().and_then(|run| tell::source_of(state, run));
        crate::agent_traces::record_asked(state, &agent_id, &asked_in, &written, source.as_deref());
    });
    // La réponse sera peut-être dite : Laya se tient prêt à la lire (AP-110).
    if let Some(shared) = shared() {
        crate::learned::ready(&shared);
    }
    if let Some(passage) = passage {
        tell::asked(&passage);
        return Ok(told(json!({ "asked": id, "waiting": waiting, "next": "Alfred pose la question à l’utilisateur. La réponse arrivera dans ton fil, avec ce que tu as montré : termine ton tour sans l’attendre." })));
    }
    let next = if coordinator.is_some() {
        "Question posée dans la pastille. La réponse arrivera à ta coordinatrice : finis ta tâche sans l’attendre, avec ce qu’il lui faut pour continuer dans ton rapport.".to_string()
    } else if waiting > 1 {
        format!("Question posée dans la pastille ; {} autres passent avant. La réponse arrivera comme un message dans cette conversation : termine ton tour sans l’attendre.", waiting - 1)
    } else {
        "Question posée dans la pastille. La réponse arrivera comme un message dans cette conversation : termine ton tour sans l’attendre.".to_string()
    };
    Ok(told(json!({ "asked": id, "waiting": waiting, "next": next })))
}

/// Étape « Demander à l’utilisateur » d’une automatisation (A-30) : la carte entre dans la file de la pastille comme
/// une question `ask_user`, et sa réponse (le libellé du choix, ou les mots dits) revient ici, par le registre des
/// cartes d’accord d’Alfred. Sans réponse à `wait` : rien, et la carte quitte la file.
pub async fn ask_and_wait(state: &AppState, question: Question, wait: Duration) -> AppResult<Option<String>> {
    let id = question.id.clone();
    let waiting = crate::agents::session::expect_own(&id).ok_or_else(|| AppError::new("La pastille est indisponible."))?;
    pill().enqueue(question)?;
    // Retirée quoi qu’il arrive : un passage arrêté pendant sa question ne la laisse pas affichée (AP-66).
    let _asked = Asked { state, id };
    publish(state, false);
    Ok(waiting.answer(wait).await)
}

/// Question d’une automatisation tant que son passage l’attend.
struct Asked<'a> {
    state: &'a AppState,
    id: String,
}

impl Drop for Asked<'_> {
    fn drop(&mut self) {
        let forgotten = pill().forget(&self.id);
        if forgotten {
            publish(self.state, false);
        }
    }
}

/// Retire de la file la question `id` et la rend, pour les tests des autres domaines.
#[cfg(test)]
pub fn queued(id: &str) -> Option<Question> {
    let mut pill = pill();
    let question = pill.queue.iter().find(|question| question.id == id).cloned();
    pill.forget(id);
    question
}

/// Le contenu annoncé `id`, pour les tests des autres domaines.
#[cfg(test)]
pub fn announced_content(id: &str) -> Option<Question> {
    pill().contents.iter().find(|known| known.question.id == id).map(|known| known.question.clone())
}

/// Le dernier contenu annoncé sous ce titre, pour les tests des autres domaines.
#[cfg(test)]
pub fn announced_as(title: &str) -> Option<Question> {
    pill().contents.iter().rev().find(|known| known.question.question == title).map(|known| known.question.clone())
}

/// Lance l’action préparée du bouton `action`, pour les tests des autres domaines.
#[cfg(test)]
pub async fn launched(state: &Arc<AppState>, question: &Question, action: &str) -> String {
    format!("{:?}", prepared::run(state, question, &Answer::Action { id: action.into(), item: None }).await)
}

/// Question posée par l’étape « Demander à l’utilisateur » de l’automatisation `automation`, pour les tests.
#[cfg(all(test, unix))]
pub fn queued_for(automation: &str) -> Option<Question> {
    pill().queue.iter().find(|question| question.automation.as_deref() == Some(automation)).cloned()
}

/// Une carte d’accord d’Alfred (« Accord à chaque action », dossier, écoute) : doublée dans la pastille si l’utilisateur n’est pas
/// dans Alfred, ou s’il attend une réponse dans la pastille. `always` : même s’il est dans Alfred. Une carte déjà
/// doublée ne l’est pas deux fois. Rend `true` si la pastille la montre : le système n’a rien à répéter.
pub fn mirror_approval(
    state: &AppState,
    conversation: &str,
    id: &str,
    title: &str,
    detail: &str,
    options: &[crate::agents::event::ApprovalOption],
    always: bool,
) -> bool {
    let Some(app) = APP.get() else { return false };
    let focused = !always && windows::alfred_focused(app);
    if !pill().mirrors(id, focused) {
        return false;
    }
    let kind = |kind: crate::agents::event::OptionKind| match kind {
        crate::agents::event::OptionKind::Allow => "allow",
        crate::agents::event::OptionKind::AllowAlways => "allowAlways",
        crate::agents::event::OptionKind::Deny => "deny",
    };
    let agent_id = crate::agent_roster::agent_of(state, conversation);
    let agent = crate::agent_roster::find(state, &agent_id).ok().flatten().map(|agent| agent.definition.name).unwrap_or_else(|| "Alfred".into());
    let question = Question {
        id: uuid::Uuid::new_v4().simple().to_string(),
        conversation: conversation.to_string(),
        agent: agent.clone(),
        context: None,
        question: title.to_string(),
        items: Vec::new(),
        together: false,
        choices: Vec::new(),
        actions: Vec::new(),
        sheet: Some(questions::Sheet::Confirm { caption: agent.clone(), title: title.to_string() }),
        done: None,
        approval: Some(questions::Approval {
            id: id.to_string(),
            detail: detail.to_string(),
            options: options.iter().map(|option| questions::ApprovalOption { id: option.id.clone(), kind: kind(option.kind).into() }).collect(),
        }),
        automation: None,
        passage: None,
        plan: None,
        own: None,
        from_reply: false,
        full: None,
        asked_at: now_ms(),
        subject: None,
        request: request_of(state, conversation),
        room: None,
        note: None,
        problem: None,
        turn: crate::agents::session::turn_of(state, conversation),
    };
    let queued = pill().enqueue(question);
    match queued {
        Ok(_) => publish(state, false),
        Err(error) => {
            log::warn!("Carte d’accord non doublée dans la pastille : {}", error.message);
            return false;
        }
    }
    true
}

/// Ce que fait cette conversation descend-il d’une question répondue (AP-182) ?
pub(crate) fn answered_already(state: &AppState, conversation: &str) -> bool {
    settled::working_follows_answer(state, conversation)
}

/// L’utilisateur a répondu à la carte d’accord dans sa conversation (AP-182).
pub(crate) fn approval_answered(id: &str) {
    pill().approval_answered(id);
}

/// La carte d’accord s’est fermée (réponse, délai) : son double quitte la pastille.
pub fn approval_closed(state: &AppState, id: &str) {
    if APP.get().is_none() {
        return;
    }
    if pill().forget_approval(id) {
        publish(state, false);
    }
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
    crate::voice::reply::stop().await;
    if listening && !stopped {
        let _ = crate::voice::listen_cancel(state, crate::voice::PILL_OWNER).await;
    }
    stopped
}

async fn command_result(state: &Arc<AppState>, command: &str, args: &Value) -> AppResult<Value> {
    let effect = match command {
        "pill.state" => return Ok(view_value()),
        // Place de l’icône et de sa barre (AP-103) ; `null` tant que la pastille ne s’est jamais montrée.
        "pill.place" => return Ok(json!(stage::place())),
        // Où la souris agit : ailleurs, les clics traversent la fenêtre.
        "pill.areas" => {
            stage::set_zones(arg(args, "areas")?);
            return Ok(Value::Null);
        }
        // La pastille s’est repliée : la fenêtre se cache.
        "pill.rest" => {
            rest();
            return Ok(Value::Null);
        }
        // La grande vue a son contenu : le fond flou monte avec lui.
        "pill.drawn" => {
            let dark: bool = arg(args, "dark")?;
            if let Some(app) = APP.get().cloned() {
                background(async move { veil::drawn(&app, dark).await });
            }
            if let Some(content) = opt_arg::<String>(args, "content")? {
                opening::seen(state, &content)?;
            }
            return Ok(Value::Null);
        }
        // Elle n’a rien pu montrer : elle se ferme, et le contenu attend.
        "pill.undrawn" => {
            let cause = veil::cause(&arg::<String>(args, "cause")?);
            opening::failed(cause, &opt_arg::<String>(args, "place")?.unwrap_or_default());
            return Ok(Value::Null);
        }
        "pill.accent" => {
            icon::set_accent(opt_arg::<String>(args, "color")?.as_deref());
            return Ok(Value::Null);
        }
        // Clic sur Alfred dans la fenêtre : le même que sur l’icône.
        "pill.icon" => {
            if home_life::pressed_twice() {
                icon_left();
                crate::background::open(crate::background::Reason::DoubleClick);
            } else {
                icon_pressed();
            }
            return Ok(Value::Null);
        }
        // Les agents en ligne à côté de lui, dans la barre (AP-126).
        "pill.home" => {
            home_life::set_agents(arg(args, "agents")?);
            return Ok(Value::Null);
        }
        // Clic droit sur son visage, dans la barre : le menu de son icône.
        "pill.menu" => {
            crate::background::show_menu(windows::PILL);
            return Ok(Value::Null);
        }
        // Clic sur la phrase : la pile s’ouvre sur sa carte. Une réponse courte, entière, reste.
        "pill.read" => {
            let mut pill = pill();
            if pill.says_news() {
                pill.open_said();
            } else {
                pill.opened = matches!(pill.phase, Phase::Reply { .. });
            }
            Effect::None
        }
        // Un champ s’ouvre dans une carte : la fenêtre prend le clavier.
        "pill.stack" if opt_arg::<String>(args, "action")?.as_deref() == Some("field") => {
            let keys = pill().give_keys();
            publish(state, keys);
            return Ok(view_value());
        }
        // La pile (AP-130).
        "pill.stack" => {
            let target = opt_arg::<String>(args, "id")?.filter(|_| args["action"] == "tell");
            let threads = match target.as_deref().and_then(|target| target.strip_prefix(tell::AGENT_TARGET)) {
                Some(agent) => {
                    // La base se lit sans tenir la pastille.
                    let asking = pill().asking();
                    crate::blocking::run(|| asking.into_iter().filter(|thread| crate::agent_roster::agent_of(state, thread) == agent).collect())
                }
                None => Vec::new(),
            };
            pill().stack_command(args, &threads)?
        }
        // L’utilisateur regarde cette conversation dans Alfred : ses nouvelles sont lues.
        "pill.seen" => {
            let (conversation, agent) = (arg::<String>(args, "conversation")?, opt_arg::<String>(args, "agent")?);
            // Une page lue n’est pas un fil : celui qu’il regarde ne change pas.
            if !conversation.starts_with(tell::PAGE_TARGET) {
                pill().viewed = Some(conversation.clone());
            }
            if !pill().seen(&conversation, agent.as_deref()) {
                return Ok(Value::Null);
            }
            Effect::None
        }
        // Il ne regarde plus ce fil. Une autre fenêtre a pu en montrer un entre-temps.
        "pill.left" => {
            let conversation: String = arg(args, "conversation")?;
            let mut pill = pill();
            pill.viewed = pill.viewed.take().filter(|viewed| *viewed != conversation);
            return Ok(Value::Null);
        }
        "pill.dismiss" => {
            if stop_what_runs(state).await {
                return Ok(view_value());
            }
            pill().step_back();
            Effect::None
        }
        // « Fermer » d’un message ou d’une carte : lui seul (AP-61).
        "pill.close" => {
            pill().close(arg(args, "surface")?);
            crate::voice::reply::stop().await;
            Effect::None
        }
        // Un lien suivi depuis la pop-up ou la grande vue (AP-166) : ouvert, il prend la place de ce qui le montrait.
        "pill.link" => {
            let url: String = arg(args, "url")?;
            let from = crate::links::leaves(&url).then(|| pill().showing()).flatten();
            let opened = crate::links::open(&url).await;
            let mut pill = pill();
            match (opened, from) {
                (Ok(()), Some(from)) => pill.leave_for_link(&from),
                (Ok(()), None) => {}
                // Le lien n’a mené nulle part : la vue reste, et la barre dit pourquoi.
                (Err(error), _) if pill.phase == Phase::Closed => pill.phase = Phase::Reply { text: error.message, reminder: None },
                (Err(error), _) => return Err(error),
            }
            Effect::None
        }
        // La réunion en grand, au centre de l’écran ; sans réunion, elle se ferme.
        "pill.meeting" => {
            let view = opt_arg::<hearing::Part>(args, "view")?;
            let shown = match opt_arg::<String>(args, "id")? {
                Some(id) => {
                    let shown = pill().enlarge(&id, view);
                    voices::follow(state, &id);
                    shown
                }
                None => pill().reduce(None),
            };
            if !shown {
                return Ok(view_value());
            }
            Effect::None
        }
        // L’accord pour l’action d’un contenu, donné dans la bulle (AP-104).
        "pill.approve" => {
            let (question, item) = (arg::<String>(args, "question")?, arg::<String>(args, "item")?);
            pill().approve(&question, &item)
        }
        // « Autre chose » : ce qu’il faut changer s’écrit.
        "pill.change" => {
            let (question, item) = (arg::<String>(args, "question")?, arg::<String>(args, "item")?);
            let mut pill = pill();
            pill.question(&question)?;
            pill.phase = Phase::Typing { change: Some((question, item)) };
            Effect::None
        }
        "pill.talk" => {
            write(state);
            return Ok(view_value());
        }
        "pill.submit" => {
            let text: String = arg(args, "text")?;
            let heard = gestures::understand(state, &text).await;
            let mut effect = pill().route_heard(&text, heard.as_ref());
            lessons::learn_later(state);
            // Tapée, la demande n’est dite que si le réglage le veut (Réglages › Voix, AP-11).
            if crate::voice::reply::reads_typed(state) {
                voice_request(&mut effect);
            }
            effect
        }
        "pill.answer" => {
            let question: String = arg(args, "question")?;
            let item: Option<String> = opt_arg(args, "item")?;
            // Écrits dans la carte : une modification d’un élément, ou une réponse.
            let text = opt_arg::<String>(args, "text")?.map(|text| text.trim().chars().take(MAX_TEXT).collect::<String>()).filter(|text| !text.is_empty());
            {
                let mut pill = pill();
                if let Some(asked) = pill.queue.iter_mut().find(|asked| asked.id == question) {
                    // La note reste sur la carte tant que la réponse n’est pas arrivée.
                    (asked.note, asked.problem) = (text.clone(), None);
                }
            }
            if let Some(text) = text {
                let answer = match item {
                    Some(item) => Answer::Change { item, text },
                    None => Answer::Words(text),
                };
                let effect = pill().answer(&question, answer);
                run(state, effect).await;
                return Ok(view_value());
            }
            let answer = match (opt_arg::<String>(args, "action")?, opt_arg::<String>(args, "choice")?) {
                (Some(action), _) => Answer::Action { id: action, item },
                (None, Some(choice)) => Answer::Choice(choice),
                (None, None) => Answer::Item(item.ok_or_else(|| AppError::new("Réponse sans élément, choix ni bouton."))?),
            };
            pill().answer(&question, answer)
        }
        "pill.show" => {
            let question: String = arg(args, "question")?;
            let item: Option<String> = opt_arg(args, "item")?;
            let mut pill = pill();
            // Sans élément choisi : celui qui se lit d’abord.
            let item = item.or_else(|| pill.question(&question).ok()?.front()).unwrap_or_default();
            pill.show(&question, &item)?
        }
        "pill.reveal" => {
            {
                let mut pill = pill();
                pill.reveal(&arg::<String>(args, "question")?)?;
                pill.give_keys();
            }
            publish(state, true);
            return Ok(view_value());
        }
        // « Retirer » une question du panneau de l’agent : elle n’attend plus, l’agent n’est pas relancé.
        "pill.forget" => {
            pill().forget(&arg::<String>(args, "question")?);
            Effect::None
        }
        // L’utilisateur répond dans un fil. Rend la question traitée : la fenêtre dit ensuite si le message est parti.
        "pill.typed" => {
            let typed: typed::Typed = serde_json::from_value(args.clone())?;
            let answered = pill().typed(&typed);
            if answered.is_some() {
                publish(state, false);
            } else {
                orders::learn_voices(state);
                let mut order = pill().typed_order(&typed, crate::voice::reply::speaking());
                // Après les règles, la même couche de décision qu’à la voix (AP-174).
                if order.is_none() && typed.agent == crate::agent_roster::ALFRED {
                    order = orders::decide(state, &typed.text).await;
                    if order.is_some() {
                        let mut pill = pill();
                        pill.decided = None;
                        pill.done_in_thread(&typed.conversation);
                    }
                }
                if let Some(order) = order {
                    orders::make(state, &order).await;
                }
            }
            return Ok(json!(answered));
        }
        "pill.typed.sent" => {
            let question: String = arg(args, "question")?;
            if arg::<bool>(args, "sent")? {
                // Le tour que son message vient d’ouvrir, s’il en a ouvert un (AP-182).
                if let Some(turn) = opt_arg::<String>(args, "turn")? {
                    pill().settle_turn(&turn);
                }
                pill().delivered(&question, false);
            } else {
                pill().release(&question);
            }
            Effect::None
        }
        "pill.withdraw" => {
            let (conversation, since) = (arg::<String>(args, "conversation")?, arg::<i64>(args, "since")?);
            if !pill().withdraw(&conversation, since) {
                return Ok(Value::Null);
            }
            Effect::None
        }
        // Le fichier de devant : de quoi l’ouvrir, ou un geste sur lui. La fenêtre le nomme, elle ne donne pas de chemin.
        "pill.file" => {
            let (question, item): (String, String) = (arg(args, "question")?, arg(args, "item")?);
            let gesture: Option<String> = opt_arg(args, "gesture")?;
            let path = shown_path(&question, &item).ok_or_else(|| AppError::new("Ce contenu n’est plus affiché."))?;
            let work = move || match gesture {
                Some(gesture) => viewer::act_on(&path, &gesture).map(|()| Value::Null),
                None => viewer::prepare(&question, &item, &path),
            };
            // Une conversion ou un partage réseau prend des secondes.
            return tokio::task::spawn_blocking(work).await.unwrap_or_else(|_| Err(AppError::new("Ce fichier n’a pas pu être lu.")));
        }
        "pill.preview" => {
            let action: String = arg(args, "action")?;
            let mut pill = pill();
            match action.as_str() {
                // Une flèche, ou un clic sur une fenêtre de derrière.
                "front" => {
                    pill.browse(&questions::Browse::Item(arg(args, "item")?));
                    Effect::None
                }
                // Le document de devant est ouvert ; une flèche ou une vignette y tourne une page.
                "pages" => {
                    pill.paged(&arg::<String>(args, "item")?, arg(args, "count")?);
                    Effect::None
                }
                "page" => {
                    pill.browse(&questions::Browse::Page(arg(args, "page")?));
                    Effect::None
                }
                "close" => {
                    if !pill.leave_clip() {
                        pill.close_preview();
                    }
                    Effect::None
                }
                other => return Err(AppError::new(format!("Action inconnue : « {other} »."))),
            }
        }
        // Où en est le lecteur (AP-179) : rien ne se redessine si rien ne change.
        "pill.media" => {
            let heard: player::Heard = serde_json::from_value(args.clone())?;
            if !pill().media_heard(&heard) {
                return Ok(Value::Null);
            }
            Effect::None
        }
        // Un lien vers une vidéo du disque, suivi dans la grande vue (AP-179).
        "pill.video" => {
            player::open_linked(state, Some(arg(args, "href")?)).await;
            return Ok(view_value());
        }
        "pill.undo" => {
            let id: String = arg(args, "id")?;
            let effect = pill().undo(&id);
            lessons::learn_later(state);
            effect
        }
        // « Ouvrir » : ce qui est annoncé, en grand (AP-113) ; sans contenu gardé, la conversation.
        "pill.open" => {
            // Le texte plié d’une carte (AP-155).
            if let Some(news) = opt_arg::<String>(args, "news")? {
                pill().open_news(&news);
                run(state, Effect::None).await;
                return Ok(view_value());
            }
            let (content, item) = (opt_arg::<String>(args, "content")?, opt_arg::<String>(args, "item")?);
            let shown = content.as_ref().is_some_and(|id| {
                contents::open(state, id).unwrap_or_else(|error| {
                    log::warn!("Contenu annoncé non relu : {}", error.message);
                    false
                })
            });
            // « Voir » d’une carte, sans conversation : un contenu qui n’est plus gardé se lit dans le texte de la carte,
            // jamais dans l’application (AP-149).
            let conversation = opt_arg::<String>(args, "conversation")?;
            if let (false, Some(content), None) = (shown, &content, &conversation) {
                pill().open_gone(content);
                run(state, Effect::None).await;
                return Ok(view_value());
            }
            if shown {
                // « Voir ici » d’un fichier parmi cinq : lui devant, les autres à sa suite.
                if let (Some(content), Some(item)) = (&content, &item) {
                    if let Err(error) = pill().show(content, item) {
                        log::warn!("Le premier contenu reste devant : {}", error.message);
                    }
                }
                run(state, Effect::None).await;
                return Ok(view_value());
            }
            pill().dismiss();
            Effect::Open { conversation: conversation.unwrap_or_default() }
        }
        // Un agent au travail, suivi par la coquille : la demande de la pastille, un fil, ou une tâche confiée.
        "pill.work" => {
            let conversation: String = arg(args, "conversation")?;
            let coordinator: Option<String> = opt_arg(args, "coordinator")?;
            let worker: activities::Worker = arg(args, "worker")?;
            let step = opt_arg::<activities::PlanStep>(args, "step")?.map(activities::PlanStep::checked).transpose()?;
            let work = activities::Work {
                conversation,
                coordinator,
                worker,
                title: opt_arg(args, "title")?,
                asked: opt_arg(args, "asked")?,
                quiet: opt_arg::<bool>(args, "quiet")?.unwrap_or(false),
                step,
            };
            if opt_arg::<bool>(args, "pill")?.unwrap_or(false) {
                let plan = work.step.as_ref().filter(|step| step.progress.is_some()).map(|step| step.label.clone());
                let changed = {
                    let mut pill = pill();
                    let changed = pill.plan != plan;
                    pill.plan = plan;
                    changed && pill.reflects()
                };
                if changed {
                    publish(state, false);
                }
            }
            activities::work(state, work);
            return Ok(Value::Null);
        }
        // Un travail a fini hors de la pastille : elle montre le compte rendu d’elle-même.
        "pill.report" => {
            let conversation: String = arg(args, "conversation")?;
            // Une question en bloc vient avec la réponse entière : ses choix y sont.
            let text = opt_arg::<String>(args, "written")?.filter(|reply| written::asks(reply)).map_or_else(|| arg(args, "text"), Ok)?;
            let since = opt_arg::<i64>(args, "since")?.unwrap_or(i64::MAX);
            let asks = opt_arg::<bool>(args, "asks")?.unwrap_or(false);
            let failed = opt_arg::<bool>(args, "failed")?.unwrap_or(false);
            // Alfred a confié le travail : rien n’est fini, l’agent rendra le résultat (AP-58).
            let entrusted = activities::only_entrusts(&conversation, since, &text);
            // Sans pastille à l’écran, l’app prévient elle-même.
            // Lu avant de prendre la pastille : la fiche est sur le disque.
            let agent = crate::blocking::run(|| tell::worker(state, &crate::agent_roster::agent_of(state, &conversation)));
            let about = about_turn(state, args)?;
            // Le tour qui a fini (AP-161) : la réponse d’une demande de la pastille a pu l’annoncer.
            let turn = opt_arg::<String>(args, "turn")?;
            let turn = turn.as_deref();
            // Ce tour, et celui qui a lancé le sous-agent dont il rend le retour : descendent-ils d’une question
            // répondue (AP-182) ? Lu avant de prendre la pastille : la base de l’espace est sur le disque.
            let from = opt_arg::<Vec<String>>(args, "from")?.unwrap_or_default();
            let over = from
                .iter()
                .map(String::as_str)
                .chain(turn)
                .any(|turn| settled::follows_answer(state, turn));
            if let Some(turn) = turn.filter(|_| over) {
                pill().settle_turn(turn);
            }
            let told = pill().worked(turn, &conversation, &text, since, asks, failed, agent, about) && APP.get().is_some();
            // Une question écrite dans la réponse n’a pas de nouvelle : la ligne de ce tour est la sienne, et part avec elle.
            // Un seul verrou pour les deux lectures : repris dans la même expression, Alfred s’attendrait lui-même (AP-184).
            let news = {
                let pill = pill();
                let line = || pill.news_line(&conversation, turn).or_else(|| asks.then(|| pill.asked_line(&conversation)).flatten());
                (!entrusted).then(line).flatten()
            };
            publish(state, false);
            // `news` : la ligne de la cloche et la carte de la pile sont la même nouvelle.
            return Ok(json!({ "told": told, "entrusted": entrusted, "news": news, "settled": over }));
        }
        // La réponse d’une demande de la pastille : son tour est-il la suite d’une question répondue (AP-182) ?
        "pill.settled" => return Ok(json!(pill().is_settled(&arg::<String>(args, "turn")?))),
        // « Copier », sur une carte : un texte, ou des fichiers (AP-130).
        "pill.copy" => {
            let (text, paths) = (opt_arg::<String>(args, "text")?, opt_arg::<Vec<String>>(args, "paths")?.unwrap_or_default());
            crate::blocking::run(|| match &text {
                Some(text) => clipboard::copy_text(text),
                None => clipboard::copy_files(&paths),
            })?;
            // « Copié » se lit un instant sur l’icône de la carte. Une autre copie prend sa place.
            if let Some(what) = opt_arg::<String>(args, "what")? {
                let copy = pill().mark_copied(what);
                publish(state, false);
                let state = state.clone();
                background(async move {
                    tokio::time::sleep(COPIED).await;
                    if pill().unmark_copied(copy) {
                        publish(&state, false);
                    }
                });
            }
            return Ok(Value::Null);
        }
        // « Envoyer » pendant la dictée mains libres (AP-34).
        "pill.send" => {
            send_dictation(state);
            return Ok(view_value());
        }
        "pill.shortcuts.get" => return Ok(shortcut::statuses()),
        "pill.shortcuts.set" => {
            let slot = shortcut::Slot::from_id(&arg::<String>(args, "id")?)?;
            let wanted: String = arg(args, "shortcut")?;
            let wanted = if wanted.trim().is_empty() { String::new() } else { shortcut::normalize(&wanted)? };
            if shortcut::taken_by_other(slot, &wanted) {
                return Err(AppError::new(format!(
                    "Le raccourci {wanted} sert déjà à une autre action de la pastille : choisissez-en un autre."
                )));
            }
            crate::blocking::run(|| -> AppResult<()> {
                let db = state.app_db.lock().map_err(|_| AppError::new("La base d’Alfred est indisponible."))?;
                crate::app_db::set_setting(&db, slot.setting(), &json!(wanted))?;
                Ok(())
            })?;
            shortcut::remember(slot, &wanted);
            if let Some(app) = APP.get() {
                crate::blocking::run(|| shortcut::apply(app));
            }
            return Ok(shortcut::statuses());
        }
        "pill.shortcuts.pause" => {
            let paused: bool = arg(args, "paused")?;
            if let Some(app) = APP.get() {
                if paused {
                    let number = crate::blocking::run(|| shortcut::pause(app));
                    let app = app.clone();
                    background(async move {
                        tokio::time::sleep(shortcut::PAUSE_MAX).await;
                        shortcut::resume(&app, Some(number));
                    });
                } else {
                    crate::blocking::run(|| shortcut::resume(app, None));
                }
            }
            return Ok(Value::Null);
        }
        command => return Err(AppError::new(format!("Commande inconnue : {command}"))),
    };
    let focus = matches!(pill().phase, Phase::Typing { .. });
    if focus {
        publish(state, true);
    }
    run(state, effect).await;
    Ok(view_value())
}

#[cfg(test)]
mod tests_dit;

#[cfg(test)]
mod tests_une_fois;

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(conversation: &str, text: &str) -> Report {
        Report::of(conversation, text)
    }

    fn question(args: Value, conversation: &str) -> Question {
        questions::parse(&args, conversation, "Alfred", now_ms()).unwrap()
    }

    fn tickets() -> Question {
        question(
            json!({
                "question": "Je lance le premier ?",
                "items": [
                    { "title": "PRJ-412" },
                    { "title": "PRJ-415", "show": { "label": "Mail à Paul", "body": "Bonjour Paul", "action": { "label": "Envoyer", "done": "Envoyé à Paul" } } },
                ],
                "actions": [{ "id": "go", "label": "Lance le 1", "primary": true }],
            }),
            "c1",
        )
    }

    #[test]
    fn one_question_at_a_time_the_others_wait() {
        let mut pill = Pill::default();
        assert_eq!(pill.windows(), (false, false), "rien à dire : il ne reste que l’icône");
        let first = tickets();
        let second = question(json!({ "question": "Et celui-ci ?", "actions": ["Oui"] }), "c2");
        assert_eq!(pill.enqueue(first.clone()).unwrap(), 1);
        assert_eq!(pill.enqueue(second.clone()).unwrap(), 2);
        let view = pill.view("Alt+Space");
        assert_eq!(view.question.as_ref().unwrap().id, first.id);
        assert_eq!(view.pending, 1, "« +1 » dans la pastille");
        // Le menu de gauche compte les questions par conversation (AP-6).
        let waiting = |pill: &Pill| pill.view("").waiting.into_iter().map(|asked| asked.conversation).collect::<Vec<_>>();
        assert_eq!(waiting(&pill), ["c1", "c2"]);
        assert_eq!(pill.windows(), (true, false));

        // Échap : la question attend dans la pile, et l’icône la compte ; elle revient au prochain raccourci.
        pill.dismiss();
        assert!(pill.view("").question.is_none());
        assert_eq!(pill.windows(), (false, false));
        assert_eq!((pill.look(false, false, false), pill.count()), (icon::Look::Rest, 2));
        assert_eq!(pill.queue.len(), 2);
        pill.start_listening();
        assert!(pill.view("").question.is_none(), "rangée, elle ne ressort pas seule");
        pill.phase = Phase::Closed;
        pill.open_stack(None);
        assert_eq!(pill.view("").question.unwrap().id, first.id);

        // Répondre fait partir la réponse ; la question suivante s’affiche pendant l’envoi.
        let effect = pill.answer(&first.id, Answer::Item("2".into()));
        assert!(matches!(&effect, Effect::Send { conversation: Some(c), question: Some(q), .. } if c == "c1" && *q == first.id));
        assert_eq!(pill.view("").question.unwrap().id, second.id);
        assert_eq!(pill.view("").pending, 0);
        assert_eq!(waiting(&pill), ["c2"], "une question en cours d’envoi n’attend plus");
        pill.delivered(&first.id, true);
        assert_eq!(pill.queue.len(), 1);
    }

    /// AP-64 : la réponse à la question d’un autre agent le fait travailler, lui ; la barre d’Alfred attend.
    #[test]
    fn alfred_does_not_think_while_another_agent_works() {
        let mut pill = Pill::default();
        let asked = question(json!({ "question": "Lequel ?", "choices": ["A", "B"] }), "fil-mails");
        pill.enqueue(asked.clone()).unwrap();
        pill.answer(&asked.id, Answer::Choice("1".into()));
        assert!(pill.hand_over());
        assert_eq!(pill.phase, Phase::Closed);
        pill.settle_stack();
        assert_eq!(pill.windows(), (false, false), "rien à montrer");
        pill.delivered(&asked.id, true);
        pill.reported("fil-mails", "mails", "Mails", "C’est trié.", now_ms(), None);
        pill.next_report();
        assert!(
            matches!(&pill.phase, Phase::Report { report } if report.text == "C’est trié." && report.agent.as_ref().is_some_and(|agent| agent.name == "Mails")),
            "sa réponse se montre à son nom"
        );
        // Une dictée commencée entre-temps garde la place.
        pill.start_listening();
        assert!(!pill.hand_over());
        assert_eq!(pill.phase, Phase::Listening);
    }

    #[test]
    fn the_agent_who_asked_is_the_one_who_works() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::new(&dir.path().join("donnees")).unwrap();
        let leader = |conversation: &str| other_leader(&state, conversation).map(|(id, _)| id);
        assert_eq!(leader("fil-alfred"), None);
        assert_eq!(leader("agent:alfred"), None);
        assert_eq!(leader("agent:mails").as_deref(), Some("mails"));
        state
            .app_db
            .lock()
            .unwrap()
            .execute("INSERT INTO agent_bindings (conversation, agent) VALUES ('fil-mails', 'mails')", [])
            .unwrap();
        assert_eq!(leader("fil-mails").as_deref(), Some("mails"));
    }

    /// AP-91 : les mots restent ; « → Mails » quand l’aiguilleur confie seul ; une correction fait suivre la flèche.
    #[test]
    fn the_arrow_names_who_has_the_request_and_follows_a_correction() {
        let shown = |pill: &Pill| pill.view("").sent.map(|sent| (sent.text, sent.agent));
        let words = |agent: Option<&str>| Some(("Quand est mon rendez-vous ?".to_string(), agent.map(str::to_string)));
        let text = "Quand est mon rendez-vous ?";
        let asked = || {
            let mut pill = Pill::default();
            pill.start_listening();
            pill.route(text);
            pill
        };
        // Sans certitude : les mots seuls, Alfred réfléchit ; il confie, ce n’est pas une correction.
        let mut pill = asked();
        assert_eq!((shown(&pill), pill.phase.clone()), (words(None), Phase::Thinking));
        assert!(!pill.follow(text, "agenda", "Agenda"));
        assert_eq!(shown(&pill), words(None), "jamais de flèche dans le doute");
        pill.hand_over();
        assert_eq!(shown(&pill), None);

        // Confiée seule à Mails : la barre d’Alfred se repose. Un accord demandé par Mails garde la flèche.
        let mut pill = asked();
        let generation = pill.generation;
        pill.hand_to(generation, text, "mails", "Mails");
        assert_eq!((shown(&pill), pill.phase.clone()), (words(Some("Mails")), Phase::Closed));
        assert!(pill.mirrors("accord", true), "la pastille travaille à sa demande");
        // Mails la rend : Alfred la reprend, puis la confie à Agenda.
        pill.give_back(generation, text);
        assert_eq!((shown(&pill), pill.phase.clone()), (words(None), Phase::Thinking));
        assert!(pill.follow(text, "agenda", "Agenda"));
        assert!(!pill.follow(text, "agenda", "Agenda"), "une relance ne change rien");
        pill.hand_over();
        pill.alfred_done(generation);
        assert_eq!(shown(&pill), words(Some("Agenda")));
        // Deux agents : plus de certitude, plus de flèche ; un seul encore au travail : c’est lui.
        pill.follow(text, "mails", "Mails");
        assert_eq!(shown(&pill), words(None));
        assert!(!pill.agent_works("mails", false), "pas encore commencé");
        pill.agent_works("mails", true);
        assert!(pill.agent_works("mails", false));
        assert_eq!(shown(&pill), words(Some("Agenda")));
        pill.agent_works("agenda", true);
        assert!(pill.agent_works("agenda", false));
        assert_eq!(shown(&pill), None, "fini : rien ne reste");

        // `learned_correct` : la demande repart vers Agenda ; la réponse de Mails, arrêté, n’efface pas la flèche.
        let mut pill = asked();
        let generation = pill.generation;
        pill.hand_to(generation, text, "mails", "Mails");
        pill.hand_to(generation, text, "agenda", "Agenda");
        assert!(!pill.settle("mails"));
        assert_eq!(shown(&pill), words(Some("Agenda")));
        // Échap, ou une nouvelle demande, l’efface ; une correction n’interrompt pas une dictée.
        pill.dismiss();
        assert_eq!(shown(&pill), None);
        pill.start_listening();
        pill.hand_to(pill.generation, text, "agenda", "Agenda");
        assert_eq!((shown(&pill), pill.phase.clone()), (None, Phase::Listening));
    }

    /// AP-61 : « Fermer » sur un message ne ferme que lui ; Échap ferme tout ce qui est ouvert.
    #[test]
    fn closing_a_message_leaves_the_rest() {
        let mut pill = Pill::default();
        pill.start_listening();
        pill.route("");
        assert!(matches!(pill.phase, Phase::Reply { .. }), "rien entendu");
        pill.close(Surface::Message);
        assert_eq!((pill.phase.clone(), pill.windows()), (Phase::Closed, (false, false)));

        // Une question fermée pendant la réflexion : elle attend, et la réponse paraît quand même.
        pill.start_listening();
        pill.route("Trie mes tickets");
        let generation = pill.generation;
        pill.enqueue(question(json!({ "question": "Lesquels ?", "actions": ["Oui"] }), "c2")).unwrap();
        pill.close(Surface::Question);
        assert!(pill.view("").question.is_none());
        assert_eq!(pill.view("").waiting.len(), 1);
        assert_eq!(pill.phase, Phase::Thinking);
        pill.close(Surface::Message);
        assert_eq!(pill.phase, Phase::Thinking, "fermer un message n’arrête pas une réflexion");
        pill.replied(generation, "pastille-1", "C’est trié.", now_ms(), None);
        assert_eq!(pill.phase, Phase::Reply { text: "C’est trié.".into(), reminder: None });
        pill.dismiss();
        assert_eq!((pill.phase.clone(), pill.windows()), (Phase::Closed, (false, false)));
    }

    /// AP-103 : l’icône seule dit où en est Alfred. Quand il réfléchit, rien d’autre ne se montre.
    #[test]
    fn the_icon_alone_says_that_alfred_works() {
        let mut pill = Pill::default();
        assert_eq!(pill.look(false, false, false), icon::Look::Rest);
        assert_eq!(pill.look(false, false, true), icon::Look::Muted);
        assert_eq!(pill.look(false, true, true), icon::Look::Listening);
        assert_eq!(pill.look(true, true, true), icon::Look::Working);
        pill.start_listening();
        assert_eq!(pill.windows(), (true, false));
        pill.route("Trie mes tickets");
        assert_eq!((pill.phase.clone(), pill.windows()), (Phase::Thinking, (false, false)));
        assert_eq!(pill.look(false, false, false), icon::Look::Rest, "Laya lit : Alfred ne réfléchit pas (AP-120)");
        // Confiée à Mails : il le dit une fois, puis se repose. Le survol dit encore qui s’en occupe (AP-115).
        pill.hand_to(pill.generation, "Trie mes tickets", "mails", "Mails");
        assert_eq!((pill.windows(), pill.passing()), ((true, false), Some((Passing::Sent, BRIEF_MS))));
        pill.pass(Passing::Sent);
        assert_eq!((pill.windows(), pill.passing()), ((false, false), None));
        assert_eq!(pill.look(false, false, false), icon::Look::Rest);
        assert!(pill.point(true, false) && pill.windows().0);
    }

    /// AP-130, AP-145 : ce qui attend une action se dit un instant, puis l’icône le compte ; un clic ouvre la pile.
    #[test]
    fn news_waits_in_the_icon_until_it_is_read() {
        let mut pill = Pill::default();
        for (conversation, text) in [("c1", "Le rapport part ?"), ("c2", "Je trie les mails ?")] {
            pill.told(Report { asks: true, ..Report::of(conversation, text) });
            pill.next_report();
            assert!(matches!(&pill.phase, Phase::Report { report } if report.text == text), "chacune se dit");
            assert_eq!(pill.passing(), Some((Passing::News, news::NEWS_MS)));
            pill.pass(Passing::News);
        }
        assert_eq!((pill.windows(), pill.look(true, false, false), pill.count()), ((false, false), icon::Look::Working, 2));
        // Le survol dit qu’elles attendent, un clic montre la dernière devant, et les agents dessous.
        assert!(pill.point(true, false) && pill.windows().0);
        pill.press();
        assert!(pill.view("").agents && pill.passing().is_none() && !pill.hover);
        // Lue dans Alfred, l’autre n’attend plus.
        assert!(pill.seen("c1", None));
        assert_eq!(pill.count(), 1, "celle de devant reste tant que la pile est ouverte");
        pill.press();
        assert_eq!((pill.windows(), pill.count()), ((false, false), 1), "l’autre attend encore son geste");
        assert!(pill.seen("c2", None));
        assert_eq!(pill.count(), 0);

        // Une phrase à l’écran : le clic ouvre sa carte. Une panne ne part pas en étant vue.
        pill.failed(pill.generation, None, "Service injoignable.", None);
        pill.press();
        assert!(pill.phase == Phase::Closed && pill.stack.open && pill.news()[0].failed);
        pill.press();
        assert_eq!(pill.count(), 1);
        let id = pill.news()[0].stamp.id.clone();
        assert_eq!(pill.close_card(&id), Effect::None);
        // Une réponse rentrée se retrouve, une fois.
        pill.start_listening();
        pill.route("Quelle heure ?");
        pill.replied(pill.generation, "p", "Il est 18 h.", now_ms(), None);
        pill.pass(Passing::Message);
        assert_eq!((pill.look(false, false, false), pill.count()), (icon::Look::Rest, 0), "lue ou non, une réponse n’insiste pas");
        pill.press();
        assert_eq!(pill.phase, Phase::Reply { text: "Il est 18 h.".into(), reminder: None });
        pill.press();
        pill.press();
        assert_eq!((pill.phase.clone(), pill.shows_agents()), (Phase::Closed, true), "rien à dire : ses agents");
    }

    /// AP-130 : une nouvelle qui attend se dit cinq secondes ; puis elle attend dans la pile, comptée. Une question (AP-150),
    /// elle, s’ouvre et reste.
    #[test]
    fn what_asks_is_said_then_counted() {
        let mut pill = Pill::default();
        pill.told(Report { asks: true, ..Report::of("c1", "Je publie la page ?") });
        assert!(pill.report("c2", "Trois mails triés.", false));
        pill.next_report();
        assert!(matches!(&pill.phase, Phase::Report { report } if report.asks && report.conversation == "c1"), "dite seule");
        assert_eq!(pill.passing(), Some((Passing::News, news::NEWS_MS)));
        let mut cards = Pill::default();
        cards.enqueue(tickets()).unwrap();
        assert_eq!((cards.passing(), cards.windows().0), (None, true));
        assert!(cards.view("").stack.is_some() && cards.view("").question.is_some(), "sans clic, et elle reste");
        cards.press();
        assert_eq!((cards.windows().0, cards.count()), (false, 1), "un clic la range");
        // Rien à montrer : l’app prévient elle-même.
        assert!(!pill.report("c3", "   ", false));
    }

    /// Une conversation effacée ne demande plus rien et n’a plus de nouvelle simple ; les autres restent.
    #[test]
    fn a_deleted_conversation_leaves_the_pill() {
        let mut pill = Pill::default();
        pill.enqueue(question(json!({ "question": "Lesquels ?", "actions": ["Oui"] }), "c1")).unwrap();
        pill.enqueue(question(json!({ "question": "Et là ?", "actions": ["Oui"] }), "c2")).unwrap();
        pill.report("c3", "Trois mails triés.", false);
        pill.keep(Phase::Failed { message: "Service injoignable.".into(), conversation: Some("c3".into()) });
        assert!(pill.forget_source("c1") && pill.forget_source("c3") && !pill.forget_source("c1"));
        assert_eq!(pill.queue.iter().map(|question| question.conversation.as_str()).collect::<Vec<_>>(), ["c2"]);
        assert!(pill.reports.is_empty() && pill.unread.is_empty());
        // À l’écran, elle se ferme.
        let mut pill = Pill::default();
        pill.report("c3", "Trois mails triés.", false);
        pill.next_report();
        assert!(pill.forget_source("c3") && pill.phase == Phase::Closed);
    }

    /// AP-121 : un compte rendu porte le nom de l’agent qui a travaillé, jamais un titre de conversation.
    #[test]
    fn a_report_carries_the_name_of_its_agent() {
        let mut pill = Pill::default();
        let courrier = activities::Worker { id: "courrier".into(), name: "Courrier".into(), icon: None };
        assert!(pill.report_by("fil-courrier", "Trois mails triés.", false, false, Some(courrier), None));
        assert!(pill.next_report());
        let Phase::Report { report } = &pill.phase else { panic!("un compte rendu") };
        assert_eq!(report.agent.as_ref().map(|agent| agent.name.as_str()), Some("Courrier"));
        assert_eq!((report.title.as_deref(), report.conversation.as_str()), (None, "fil-courrier"));
    }

    fn about(subject: &str) -> subject::Reminder {
        subject::Reminder::of(subject)
    }

    fn subject_of(report: &Report) -> Option<&str> {
        report.reminder.as_ref().map(|reminder| reminder.subject.as_str())
    }

    /// AP-143 : le fil d’Alfred est unique. La réponse à une demande n’y efface pas celle d’une autre ; la suite d’une
    /// même demande la remplace.
    #[test]
    fn one_answer_replaces_only_its_own_subject() {
        let mut pill = Pill::default();
        for (subject, text) in [("Icônes", "Une image."), ("Chargeur", "Dans le panier."), ("Icônes", "Trois images.")] {
            assert!(pill.report_by("fil", text, false, false, None, Some(about(subject))));
        }
        let kept: Vec<_> = pill.reports.iter().map(|report| (subject_of(report), report.text.as_str())).collect();
        assert_eq!(kept, [(Some("Chargeur"), "Dans le panier."), (Some("Icônes"), "Trois images.")]);
        // Ensemble, chaque ligne dit son sujet.
        assert!(pill.next_report());
        let Phase::Report { report } = &pill.phase else { panic!("une nouvelle") };
        assert_eq!((subject_of(report), report.text.as_str()), (None, "- Chargeur : Dans le panier.\n- Icônes : Trois images."));
    }

    /// AP-143 : la réponse garde son sujet, et sa ligne cachée ne se montre jamais. Une réponse longue avec un sujet ne
    /// met plus la demande entière en titre.
    #[test]
    fn an_answer_carries_its_subject_to_the_pill() {
        let mut pill = Pill::default();
        pill.start_listening();
        pill.route("Quelle heure à Tokyo ?");
        pill.replied(pill.generation, "p", "<!-- sujet : Heure à Tokyo -->\nIl est 18 h.", now_ms(), None);
        assert_eq!(pill.phase, Phase::Reply { text: "Il est 18 h.".into(), reminder: Some(about("Heure à Tokyo")) });
        pill.pass(Passing::Message);
        pill.press();
        assert_eq!(pill.phase, Phase::Reply { text: "Il est 18 h.".into(), reminder: Some(about("Heure à Tokyo")) }, "rappelée avec son sujet");
        // Arrivée pendant qu’il dicte : elle attend, avec son sujet.
        pill.start_listening();
        let past = pill.generation;
        pill.start_listening();
        pill.replied(past, "p", "Fini.", now_ms(), Some(about("Devis")));
        assert_eq!(pill.reports.back().and_then(subject_of), Some("Devis"));
        pill.route("Donne le détail du chargeur, avec les prix et les délais.");
        pill.replied(pill.generation, "p", &"mot ".repeat(60), now_ms(), Some(about("Chargeur du Mac")));
        // La barre la dit, avec son sujet.
        let Phase::Report { report } = &pill.phase else { panic!("{:?}", pill.phase) };
        assert_eq!((report.title.as_deref(), subject_of(report)), (None, Some("Chargeur du Mac")));
    }

    /// File : des nouvelles qui attendent ensemble se disent en une fois, et aucune ne manque (AP-116).
    #[test]
    fn no_news_is_lost_or_said_twice() {
        let mut pill = Pill::default();
        for rank in 0..25 {
            pill.report(&format!("c{rank}"), &format!("Nouvelle {rank}"), false);
        }
        assert!(pill.next_report());
        let Phase::Report { report } = pill.phase.clone() else { panic!("une nouvelle") };
        assert_eq!(report.title.as_deref(), Some("25 nouvelles"));
        assert_eq!(report.text, (0..25).map(|rank| format!("- Nouvelle {rank}")).collect::<Vec<_>>().join("\n"), "toutes, dans l’ordre");
        assert_eq!(pill.count(), 0, "une information ne se compte pas (AP-145)");
        pill.pass(Passing::News);
        assert!(!pill.next_report(), "dites une fois");
        assert!(pill.news().is_empty(), "et ne fait aucune carte");
    }

    /// File : une nouvelle arrivée pendant qu’il parle, écrit, attend ou répond en réunion paraît après (AP-116) ; celle
    /// qui s’affichait quand il commence ne revient pas (AP-145).
    #[test]
    fn news_never_interrupts_and_is_never_cut() {
        let busy: [fn(&mut Pill); 4] = [
            |pill| pill.start_listening(),
            |pill| pill.start_typing(),
            |pill| pill.phase = Phase::Thinking,
            |pill| pill.phase = Phase::Meeting { view: meeting::View::default() },
        ];
        for begin in busy {
            let mut pill = Pill::default();
            begin(&mut pill);
            let doing = pill.phase.clone();
            pill.report("c1", "Le rapport est prêt.", false);
            pill.next_report();
            assert_eq!(pill.phase, doing, "rien ne coupe {doing:?}");
            pill.phase = Phase::Closed;
            pill.next_report();
            assert!(matches!(pill.phase, Phase::Report { .. }), "elle paraît après {doing:?}");
        }
        for begin in &busy[..2] {
            let mut pill = Pill::default();
            pill.report("c1", "Le rapport est prêt.", false);
            pill.next_report();
            begin(&mut pill);
            pill.dismiss();
            assert!(!pill.next_report() && pill.count() == 0, "dite, elle ne revient pas (AP-145)");
        }
    }

    /// AP-103 : au repos, le clic montre les agents ; le survol n’ouvre rien si Alfred n’a rien à dire.
    /// AP-120 : l’anneau d’Alfred ne part que quand Alfred prend vraiment la demande.
    #[test]
    fn the_ring_turns_only_once_alfred_has_the_request() {
        let turns = |pill: &Pill| {
            assert_eq!(pill.view("").thinks, pill.look(false, false, false) == icon::Look::Working);
            pill.view("").thinks
        };
        let asked = || {
            let mut pill = Pill::default();
            pill.start_listening();
            pill.route("Trie mes tickets");
            pill
        };
        // Laya hésite : Alfred la prend, une seule fois. Il confie : il attend, au repos.
        let mut pill = asked();
        let generation = pill.generation;
        assert!(!turns(&pill));
        assert!(pill.takes(generation) && turns(&pill));
        assert!(!pill.takes(generation), "rien à redessiner");
        assert!(pill.entrusts() && !turns(&pill));
        // Laya confie : jamais un tour d’anneau. L’agent la rend : Alfred la prend.
        let mut pill = asked();
        pill.hand_to(generation, "Trie mes tickets", "mails", "Mails");
        assert!(!pill.takes(generation) && !turns(&pill));
        pill.give_back(generation, "Trie mes tickets");
        assert!(turns(&pill));
        // Une autre demande est partie depuis : l’ancienne n’allume rien.
        pill.start_listening();
        assert!(!turns(&pill));
        pill.route("Et mes mails ?");
        assert!(!pill.takes(generation) && !turns(&pill));

        // Un geste : la réponse part à l’agent qui demandait, Alfred ne bouge pas.
        let mut pill = Pill::default();
        let asked = question(json!({ "question": "Quel jour ?", "choices": ["Mardi", "Jeudi"] }), "fil-agenda");
        pill.enqueue(asked.clone()).unwrap();
        pill.answer(&asked.id, Answer::Choice(asked.choices[1].id.clone()));
        assert_eq!((pill.phase.clone(), turns(&pill)), (Phase::Thinking, false));
    }

    #[test]
    fn a_click_at_rest_shows_the_agents_and_any_word_takes_their_place() {
        let mut pill = Pill::default();
        assert!(!pill.point(true, false) && !pill.windows().0);
        assert!(pill.point(true, true) && pill.windows().0);
        pill.press();
        assert!(pill.shows_agents() && !pill.hover);
        pill.press();
        assert_eq!(pill.windows(), (false, false));
        pill.press();
        pill.enqueue(tickets()).unwrap();
        assert!(!pill.shows_agents(), "la question passe devant");
        assert!(pill.stack.open && pill.shown().is_some(), "sans aucun clic");
        pill.press();
        assert_eq!((pill.windows(), pill.count()), ((false, false), 1), "un clic la range");
        pill.press();
        assert!(pill.stack.open && pill.shown().is_some(), "un autre la retrouve");
        pill.press();
        pill.start_listening();
        assert_eq!(pill.agents, Agents::Closed);
    }

    /// AP-104 : le geste part au oui. Irréversible, il attend que ce soit fait ; refusé, l’objet revient avec la raison.
    #[test]
    fn the_gesture_plays_at_the_yes_or_waits_for_an_irreversible_action() {
        let mut pill = Pill::default();
        let price = json!({ "kind": "change", "caption": "Devis Fournier", "before": "14 200 €", "after": "12 400 €", "done": "Devis changé" });
        let ask = |object: &Value| question(json!({ "question": "Je change le prix ?", "object": object, "actions": [{ "id": "y", "label": "Changer", "primary": true }, { "id": "n", "label": "Plus tard" }] }), "c1");
        let asked = ask(&price);
        assert!(matches!(&asked.sheet, Some(questions::Sheet::Change { after, .. }) if after == "12 400 €"));
        pill.enqueue(asked.clone()).unwrap();
        pill.answer(&asked.id, Answer::Action { id: "y".into(), item: None });
        assert_eq!(pill.view("").done, Some(Done { id: asked.id.clone(), text: Some("Devis changé".into()) }), "sans attendre l’agent");
        assert_eq!(pill.passing(), Some((Passing::Done, BRIEF_MS)));
        pill.failed(pill.generation, Some(&asked.id), "Le devis est fermé.", None);
        assert_eq!((pill.done.clone(), pill.shown().map(|shown| shown.id.clone())), (None, Some(asked.id.clone())));
        pill.answer(&asked.id, Answer::Action { id: "n".into(), item: None });
        assert_eq!(pill.done, None, "« Plus tard » n’est pas un oui");

        let publish = json!({ "question": "Je publie ?", "items": [{ "title": "Annonce", "show": { "label": "Annonce", "body": "Texte", "action": { "label": "Publier", "irreversible": true, "done": "Publié" } } }] });
        for finished in [true, false] {
            let mut pill = Pill::default();
            let asked = question(publish.clone(), "c1");
            assert!(matches!(asked.sheet, Some(questions::Sheet::Confirm { .. })));
            pill.enqueue(asked.clone()).unwrap();
            assert!(pill.preview.is_none(), "l’action proposée tient dans la bulle");
            pill.approve(&asked.id, "1");
            assert_eq!(pill.done, None, "pas avant que ce soit fait");
            pill.delivered(&asked.id, finished);
            assert_eq!(pill.done.is_some(), finished);
        }
    }

    /// « Voir » ouvre la pile sur une question fermée par Échap ; arrêter une réponse retire les siennes.
    #[test]
    fn a_hidden_question_comes_back_and_a_stopped_answer_takes_its_questions_away() {
        let mut pill = Pill::default();
        let (first, second) = (tickets(), question(json!({ "question": "Et celui-ci ?", "actions": ["Oui"] }), "c2"));
        pill.enqueue(first.clone()).unwrap();
        pill.enqueue(second.clone()).unwrap();
        pill.dismiss();
        assert!(pill.view("").question.is_none());
        pill.reveal(&second.id).unwrap();
        assert_eq!(pill.view("").question.unwrap().id, second.id);
        assert!(pill.windows().0, "la fenêtre revient");
        assert!(!pill.withdraw("c2", second.asked_at + 1), "posée avant la réponse arrêtée : elle attend toujours");
        assert!(pill.withdraw("c2", second.asked_at));
        assert_eq!(pill.view("").waiting.len(), 1);
        assert!(pill.reveal(&second.id).is_err());
    }

    /// AP-71 : après un appui court, seul le second appui envoie ; sans parole, le micro se ferme sans rien envoyer.
    #[test]
    fn a_short_press_waits_for_the_second_one_and_closes_when_nobody_speaks() {
        use crate::voice::vad::tests::{noise, voice};
        let config = || Endpointing { idle_ms: NO_SPEECH_MS, ..live::Settings::default().endpointing() };
        let mut seed = 7;
        let mut vad = Endpointer::new(config());
        assert_eq!(silence_verdict(&vad.push(&noise(400, 0.003, &mut seed))), Silence::Wait);
        assert_eq!(silence_verdict(&vad.push(&voice(1_500, &mut seed))), Silence::Spoken, "le micro reste à l’utilisateur");
        let mut vad = Endpointer::new(config());
        assert_eq!(silence_verdict(&vad.push(&noise(NO_SPEECH_MS as usize + 100, 0.003, &mut seed))), Silence::Close);

        let mut pill = Pill::default();
        pill.start_listening();
        assert!(!pill.close_unheard(pill.generation), "touche tenue : rien ne se ferme");
        pill.keep_listening();
        assert!(!pill.close_unheard(pill.generation - 1), "une dictée plus ancienne ne ferme pas la nouvelle");
        assert!(pill.close_unheard(pill.generation));
        assert_eq!(pill.phase, Phase::Closed);
    }

    /// Une seconde dictée commence pendant la transcription de la première : les mots partent, le micro reste montré,
    /// et la réponse de la première ne remplace pas la seconde.
    #[test]
    fn words_transcribed_late_do_not_take_the_place_of_a_new_dictation() {
        let mut pill = Pill::default();
        pill.start_listening();
        let first = pill.generation;
        pill.phase = Phase::Thinking;
        pill.start_listening();
        let (effect, newer) = pill.route_said("ouvre le suivi", None, first);
        assert!(newer && matches!(&effect, Effect::Send { text, .. } if text == "ouvre le suivi"), "{effect:?}");
        assert_eq!(pill.phase, Phase::Listening);
        pill.replied(first, "c1", "C’est ouvert.", now_ms(), None);
        assert_eq!(pill.phase, Phase::Listening);
        assert_eq!(pill.route_said("", None, first), (Effect::None, true));
        assert_eq!(pill.phase, Phase::Listening);
        // Sans rien de nouveau, comme avant.
        let current = pill.generation;
        assert!(!pill.route_said("ouvre le suivi", None, current).1);
        assert_eq!(pill.phase, Phase::Thinking);
    }

    #[test]
    fn a_hands_free_dictation_lasts_while_it_listens() {
        let mut pill = Pill::default();
        pill.keep_listening();
        assert!(!pill.is_hands_free(), "le micro n’est pas ouvert");
        pill.start_listening();
        assert!(!pill.view("").hands_free, "touche tenue");
        pill.keep_listening();
        assert!(pill.view("").hands_free);
        // Une panne, Échap ou une nouvelle dictée la finissent.
        pill.failed(pill.generation, None, "Micro refusé.", None);
        assert!(!pill.view("").hands_free);
        pill.start_listening();
        assert!(!pill.view("").hands_free);
    }

    #[test]
    fn a_failed_delivery_brings_the_question_back() {
        let mut pill = Pill::default();
        let asked = tickets();
        pill.enqueue(asked.clone()).unwrap();
        let effect = pill.answer(&asked.id, Answer::Action { id: "go".into(), item: None });
        assert!(matches!(effect, Effect::Send { .. }));
        assert!(pill.shown().is_none());
        pill.failed(pill.generation, Some(&asked.id), "L’interface d’Alfred n’a pas répondu.", None);
        assert_eq!(pill.shown().unwrap().id, asked.id, "une erreur n’est jamais une absence");
        assert!(matches!(&pill.phase, Phase::Failed { message, .. } if message.contains("n’a pas répondu")));
    }

    /// AP-145 : un envoi raté garde la carte, le dit, et la note écrite reste.
    #[test]
    fn a_failed_send_keeps_the_card_and_the_note() {
        let mut pill = Pill::default();
        let asked = tickets();
        pill.enqueue(asked.clone()).unwrap();
        pill.queue[0].note = Some("Plus petites.".into());
        pill.answer(&asked.id, Answer::Action { id: "go".into(), item: None });
        pill.release(&asked.id);
        let shown = pill.shown().unwrap();
        assert_eq!(shown.note.as_deref(), Some("Plus petites."));
        assert!(shown.problem.as_deref().is_some_and(|problem| problem.contains("pas partie")));
        assert_eq!(pill.count(), 1);
    }

    #[test]
    fn the_queue_has_no_cap() {
        let mut pill = Pill::default();
        for _ in 0..30 {
            pill.enqueue(question(json!({ "question": "Q ?", "actions": ["Oui"] }), "c1")).unwrap();
        }
        assert_eq!(pill.queue.len(), 30);
    }

    #[test]
    fn spoken_words_go_to_the_question_or_to_the_pill_conversation() {
        let mut pill = Pill::default();
        // Sans question : la conversation « Pastille », avec la consigne de la pastille.
        pill.start_listening();
        let effect = pill.route("Réponds à Paul que la livraison glisse à mardi");
        match effect {
            Effect::Send { conversation: None, text, question: None, contexts, .. } => {
                assert!(text.contains("mardi"));
                assert!(contexts[0]["text"].as_str().unwrap().contains("ask_user"));
                // Un contenu demandé s’ouvre au centre, une fenêtre chacun (AP-90).
                assert!(contexts[0]["text"].as_str().unwrap().contains("`together`"));
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(pill.phase, Phase::Thinking);
        assert!(matches!(pill.route("   "), Effect::None));
        assert!(matches!(pill.phase, Phase::Reply { .. }));

        // Avec une question : « le premier » y répond, « montre-moi le 2 » ouvre le calque.
        let asked = tickets();
        pill.enqueue(asked.clone()).unwrap();
        assert!(matches!(pill.route("montre-moi le 2"), Effect::None));
        assert_eq!(pill.preview, Some((asked.id.clone(), "2".into())));
        assert_eq!(pill.windows(), (false, true), "la pop-up se cache derrière la grande vue (AP-162)");
        // « Envoie pas » n’est pas un accord : les mots vont à l’agent, rien ne part.
        let mut refusing = Pill::default();
        refusing.enqueue(asked.clone()).unwrap();
        refusing.route("montre-moi le 2");
        assert!(matches!(refusing.route("envoie pas"), Effect::Send { text, .. } if text.contains("envoie pas")));
        assert!(refusing.pending_undo.is_none());
        // « Envoie » pendant le calque : l’accord, annulable 5 s.
        assert_eq!(pill.route("envoie"), Effect::Delay { id: asked.id.clone() });
        assert!(pill.preview.is_none());
        assert!(matches!(&pill.phase, Phase::Confirmed { message: Some(m), undo: Some(_) } if m == "Envoyé à Paul"));
    }

    /// AP-156 : une réponse donnée au centre ferme la vue ; si elle ne part pas, la vue revient avec l’erreur, sans le
    /// clavier. Arrivée chez l’agent, rien ne revient.
    #[test]
    fn a_reply_from_the_center_that_fails_brings_the_view_back() {
        let asked = tickets();
        let mut pill = Pill::default();
        pill.enqueue(asked.clone()).unwrap();
        pill.show(&asked.id, "2").unwrap();
        assert!(matches!(pill.answer(&asked.id, Answer::Words("Plus court".into())), Effect::Send { .. }));
        assert!(pill.preview.is_none(), "le geste se voit tout de suite");
        pill.release(&asked.id);
        assert_eq!(pill.preview, Some((asked.id.clone(), "2".into())));
        assert!(pill.quiet_preview && pill.question(&asked.id).unwrap().problem.is_some());
        pill.answer(&asked.id, Answer::Words("Plus court".into()));
        pill.delivered(&asked.id, false);
        pill.release(&asked.id);
        assert!(pill.preview.is_none());
    }

    /// AP-155 : le texte plié d’une carte s’ouvre au centre, même court ; jamais la grande fenêtre.
    #[test]
    fn a_short_news_opens_whole_at_the_center() {
        let mut pill = Pill::default();
        let report = Report::of("agent:mails", "Une réponse courte, que sa carte plie sur une quatrième ligne.");
        let id = report.stamp.id.clone();
        pill.told(report);
        pill.open_news(&id);
        let (shown, _) = pill.preview.clone().expect("la vue centrale");
        assert_eq!(pill.question(&shown).unwrap().conversation, "agent:mails");
    }

    /// AP-110 : le geste lu par Laya se fait, mais seulement devant l’écran qu’elle a lu, et jamais contre les mots exacts.
    #[test]
    fn a_gesture_read_by_laya_acts_only_on_the_screen_it_read() {
        use crate::learned::gestes::Gesture;
        let asked = tickets();
        let agrees = |front: Option<&str>| Heard::of(Gesture::Agree, Act::Approve("2".into()), &asked.id, front);
        let opened = || {
            let mut pill = Pill::default();
            pill.enqueue(asked.clone()).unwrap();
            pill.route("montre-moi le 2");
            pill
        };
        assert_eq!(opened().route_heard("Nickel, balance", Some(&agrees(Some("2")))), Effect::Delay { id: asked.id.clone() });
        // Un autre contenu est passé devant pendant la lecture : les mots vont à l’agent.
        for other in [agrees(None), agrees(Some("1")), Heard::of(Gesture::Agree, Act::Approve("2".into()), "autre", Some("2"))] {
            let mut pill = opened();
            assert!(matches!(pill.route_heard("Nickel, balance", Some(&other)), Effect::Send { text, .. } if text.contains("Nickel")));
            assert!(pill.pending_undo.is_none());
        }
        // Les phrases exactes passent d’abord.
        let mut pill = opened();
        assert_eq!(pill.route_heard("ferme", Some(&agrees(Some("2")))), Effect::None);
        assert!(pill.pending_undo.is_none() && pill.preview.is_none());
        // Une carte d’autorisation ne se lit que mot pour mot.
        let mut pill = opened();
        pill.preview = None;
        pill.queue[0].approval = Some(questions::Approval { id: "a".into(), detail: String::new(), options: Vec::new() });
        assert!(pill.screen().is_none());
    }

    /// « Attends », dit pendant le délai d’« Annuler », retient l’envoi ; une dictée en cours le fait patienter.
    #[test]
    fn words_during_the_undo_delay_hold_the_mail_back() {
        let mut pill = Pill::default();
        let asked = question(json!({ "question": "Je l’envoie ?", "items": [reply_ready("Envoyé à Paul")] }), "c1");
        let approved = |pill: &mut Pill| {
            pill.queue.retain(|_| false);
            pill.answering.clear();
            pill.enqueue(asked.clone()).unwrap();
            pill.phase = Phase::Closed;
            assert!(matches!(pill.approve(&asked.id, "1"), Effect::Delay { .. }));
        };
        for (said, refused) in [("Non, annule", false), ("annule", true), ("attends, change l’objet", false), ("euh non, pas encore", false), ("Wait, not yet", false), ("Nein, warte", false), ("no, espera", false), ("aspetta", false)] {
            approved(&mut pill);
            let effect = pill.route(said);
            assert!(pill.pending_undo.is_none(), "{said}");
            let Effect::Send { conversation, text, .. } = effect else { panic!("{said}") };
            assert_eq!(conversation.as_deref(), Some("c1"), "{said}");
            assert!(!text.contains("Accord") && (!refused || text.contains("refuse")), "{said} : {text}");
            assert!(matches!(pill.undo_expired(&asked.id), Effect::None), "{said} : rien ne part");
        }
        // Une autre demande ne retient rien.
        approved(&mut pill);
        assert!(matches!(pill.route("Quel temps fait-il demain ?"), Effect::Send { conversation: None, .. }));
        assert!(matches!(pill.undo_expired(&asked.id), Effect::Send { text, .. } if text.contains("Accord")));
        // Il parle encore, puis ses mots se transcrivent : l’envoi patiente.
        approved(&mut pill);
        pill.start_listening();
        assert_eq!(pill.undo_expired(&asked.id), Effect::Delay { id: asked.id.clone() });
        (pill.phase, pill.transcribing) = (Phase::Thinking, true);
        assert_eq!(pill.undo_expired(&asked.id), Effect::Delay { id: asked.id.clone() });
        let generation = pill.generation;
        assert!(matches!(pill.route_said("annule", None, generation).0, Effect::Send { text, .. } if text.contains("refuse")));
        assert!(matches!(pill.undo_expired(&asked.id), Effect::None));
    }

    fn letter() -> Value {
        json!({ "title": "Mail de Claire", "show": { "label": "Devis 2026-118", "caption": "Claire Fournier, 16:52", "body": "Bonjour," } })
    }

    fn reply_ready(done: &str) -> Value {
        json!({ "title": "Ta réponse", "show": { "label": "Re : Devis", "body": "C’est d’accord.", "action": { "label": "Envoyer", "done": done } } })
    }

    /// Un clic sur la carte : la question se lit en grand.
    fn open_big(pill: &mut Pill, id: &str) {
        let front = pill.question(id).unwrap().front().unwrap();
        pill.show(id, &front).unwrap();
    }

    /// AP-90 : le mail et la réponse ont chacun leur fenêtre ; « envoie » vaut pour la réponse, la seule qui part.
    #[test]
    fn a_mail_and_its_reply_are_two_contents_and_send_means_the_reply() {
        let mut pill = Pill::default();
        let asked = question(json!({ "question": "Je l’envoie ?", "together": true, "items": [letter(), reply_ready("Envoyé à Claire")] }), "c1");
        pill.enqueue(asked.clone()).unwrap();
        open_big(&mut pill, &asked.id);
        assert_eq!(pill.preview, Some((asked.id.clone(), "2".into())), "la réponse devant, le mail à côté");
        assert_eq!(pill.windows(), (false, true), "la pop-up se cache derrière la grande vue (AP-162)");
        let view = serde_json::to_value(pill.view("")).unwrap();
        assert_eq!(view["question"]["together"], true);
        assert_eq!(view["question"]["items"][0]["show"]["caption"], "Claire Fournier, 16:52");
        assert_eq!(pill.route("envoie"), Effect::Delay { id: asked.id.clone() });
        assert!(matches!(&pill.pending_undo, Some((_, _, Answer::Approve(item))) if item == "2"));

        // Deux réponses prêtes côte à côte : Alfred ne devine pas laquelle part.
        let mut pill = Pill::default();
        let both = question(json!({ "question": "Je les envoie ?", "together": true, "items": [reply_ready("a"), reply_ready("b")] }), "c1");
        pill.enqueue(both.clone()).unwrap();
        open_big(&mut pill, &both.id);
        assert!(matches!(pill.route("envoie"), Effect::Send { text, .. } if text.contains("envoie")));
        assert!(pill.pending_undo.is_none());
    }

    /// AP-90 : « suivant », « montre-moi l’agenda », puis « ferme ». Rien n’était demandé : rien n’attend plus.
    #[test]
    fn contents_are_browsed_and_closed_by_voice() {
        let mut pill = Pill::default();
        let ticket = |title: &str| json!({ "title": title, "show": { "label": title, "body": "…" } });
        let asked = question(json!({ "question": "Tes tickets en retard.", "items": [ticket("PORT-214"), ticket("Agenda"), ticket("PORT-187")] }), "c1");
        pill.enqueue(asked.clone()).unwrap();
        open_big(&mut pill, &asked.id);
        let front = |pill: &Pill| pill.preview.clone().map(|(_, item)| item).unwrap_or_default();
        // Pas de boucle (AP-92) : au bout, on y reste, et Alfred le dit.
        let last = Phase::Reply { text: "C’était le dernier.".into(), reminder: None };
        let first = Phase::Reply { text: "C’était le premier.".into(), reminder: None };
        for (said, item, phase) in [
            ("Suivant", "2", Phase::Closed),
            ("le suivant", "3", Phase::Closed),
            ("suivant", "3", last),
            ("précédent", "2", Phase::Closed),
            ("montre-moi l’agenda", "2", Phase::Closed),
            ("Montre-moi le 1", "1", Phase::Closed),
            ("précédent", "1", first),
            ("la dernière", "3", Phase::Closed),
        ] {
            pill.start_listening();
            assert_eq!(pill.route(said), Effect::None, "{said}");
            assert_eq!((front(&pill).as_str(), pill.phase.clone()), (item, phase), "{said}");
        }
        // Échap pendant la dictée n’enlève que la dictée ; ensuite, les contenus.
        pill.start_listening();
        pill.step_back();
        assert_eq!(pill.windows(), (false, true));
        assert_eq!(pill.route("ferme"), Effect::None);
        pill.settle_stack();
        assert_eq!(pill.windows(), (false, false));
        assert!(pill.queue.is_empty(), "rien à demander : rien n’attend");

        // Un contenu que rien ne porte : l’agent va le chercher, l’écran se libère pendant ce temps.
        pill.enqueue(asked.clone()).unwrap();
        open_big(&mut pill, &asked.id);
        assert!(matches!(pill.route("montre-moi ma journée de demain"), Effect::Send { conversation: Some(c), .. } if c == "c1"));
        pill.settle_stack();
        assert_eq!(pill.windows(), (false, false));
    }

    /// « Voir en grand » sur une question en texte seul : la grande vue s’ouvre ; fermée, la question attend (AP-150).
    #[test]
    fn a_text_only_question_opens_large_and_stays() {
        let mut pill = Pill::default();
        let asked = question(json!({ "question": "Demain ou vendredi ?", "choices": ["Demain", "Vendredi"] }), "c1");
        pill.enqueue(asked.clone()).unwrap();
        pill.show(&asked.id, "").unwrap();
        assert_eq!((pill.windows().1, pill.shown().map(|shown| shown.id.clone())), (true, Some(asked.id.clone())));
        assert_eq!(pill.route("ferme"), Effect::None);
        assert!(pill.preview.is_none() && pill.queue.len() == 1);
    }

    /// Deux contenus montrés de suite par le même agent : le second attend dans sa carte, aucun ne se perd (AP-113).
    #[test]
    fn a_second_content_waits_for_the_first_to_close() {
        let mut pill = Pill::default();
        let shows = |title: &str| question(json!({ "question": title, "items": [{ "title": title, "show": { "label": title, "body": "…" } }] }), "c1");
        let (one, two) = (shows("Devis"), shows("Agenda"));
        pill.enqueue(one.clone()).unwrap();
        open_big(&mut pill, &one.id);
        pill.enqueue(two.clone()).unwrap();
        assert_eq!(pill.preview, Some((one.id.clone(), "1".into())));
        pill.close_preview();
        assert_eq!(pill.shown().map(|question| question.id.clone()), Some(two.id));
    }

    /// Un document seul se tourne page par page, aux mêmes mots qu’une suite ; un autre contenu repart à la première.
    #[test]
    fn a_document_alone_turns_its_pages() {
        let mut pill = Pill::default();
        let file = |name: &str| json!({ "title": name, "show": { "label": name, "file": format!("/tmp/{name}") } });
        let alone = question(json!({ "question": "Bilan", "items": [file("bilan.pptx")] }), "c1");
        pill.enqueue(alone.clone()).unwrap();
        open_big(&mut pill, &alone.id);
        let page = |pill: &Pill| pill.view("").preview.and_then(|preview| preview.page);
        assert_eq!(page(&pill), None, "pas encore ouvert");
        pill.paged("1", 100);
        for (said, at) in [("suivant", 2), ("va à la 42", 42), ("reviens", 41), ("la 200", 100), ("la dernière", 100), ("suivant", 100), ("au début", 1)] {
            pill.route(said);
            assert_eq!(page(&pill), Some(at), "{said}");
        }
        // Rouvert, relu : la fenêtre redit ses pages, la place reste.
        pill.browse(&questions::Browse::Page(7));
        pill.paged("1", 100);
        assert_eq!(page(&pill), Some(7));
        pill.show(&alone.id, "1").unwrap();
        pill.paged("1", 100);
        assert_eq!(page(&pill), Some(1));

        // Dans une suite, « suivant » passe au fichier d’après.
        let mut pill = Pill::default();
        let several = question(json!({ "question": "Documents", "items": [file("a.pdf"), file("b.docx")] }), "c1");
        pill.enqueue(several.clone()).unwrap();
        open_big(&mut pill, &several.id);
        pill.paged("1", 12);
        pill.route("suivant");
        assert_eq!((page(&pill), pill.preview.clone().map(|(_, item)| item)), (None, Some("2".into())));
    }

    /// Une réponse attendue ne se perd pas en fermant ; des boutons ou un élément sans contenu gardent la carte.
    #[test]
    fn closing_contents_keeps_a_question_that_waits() {
        let mut pill = Pill::default();
        let asked = question(json!({ "question": "Laquelle je garde ?", "items": [letter(), letter()] }), "c1");
        pill.enqueue(asked.clone()).unwrap();
        open_big(&mut pill, &asked.id);
        assert!(!matches!(questions::interpret_browse("c’est bon", &asked, 1), Some(questions::SpokenPreview::Close)), "« c’est bon » peut être un accord");
        pill.close_preview();
        assert_eq!(pill.shown().map(|question| question.id.clone()), Some(asked.id.clone()));
        let mut pill = Pill::default();
        pill.enqueue(tickets()).unwrap();
        assert!(pill.preview.is_none(), "la carte montre les boutons");
    }

    #[test]
    fn an_undoable_action_waits_five_seconds_and_can_be_taken_back() {
        let mut pill = Pill::default();
        let asked = tickets();
        pill.enqueue(asked.clone()).unwrap();
        pill.show(&asked.id, "2").unwrap();
        assert!(pill.show(&asked.id, "1").is_err(), "le premier n’a rien à montrer");
        assert_eq!(pill.approve(&asked.id, "2"), Effect::Delay { id: asked.id.clone() });
        let Phase::Confirmed { undo: Some(undo), .. } = &pill.phase else { panic!() };
        assert!(undo.expires_at - now_ms() > UNDO_MS - 1000);
        // « Annuler » : l’agent apprend le refus, rien n’est envoyé.
        match pill.undo(&asked.id) {
            Effect::Send { text, .. } => assert!(text.contains("refuse"), "{text}"),
            other => panic!("{other:?}"),
        }
        assert!(matches!(pill.undo_expired(&asked.id), Effect::None), "le délai ne fait plus rien");

        // Sans « Annuler », le délai passé fait partir l’accord.
        let mut pill = Pill::default();
        pill.enqueue(asked.clone()).unwrap();
        pill.preview = Some((asked.id.clone(), "2".into()));
        pill.approve(&asked.id, "2");
        match pill.undo_expired(&asked.id) {
            Effect::Send { text, .. } => assert!(text.contains("Accord : « Envoyer »"), "{text}"),
            other => panic!("{other:?}"),
        }
        assert_eq!(pill.phase, Phase::Closed, "après l’action, tout se ferme");
    }

    #[test]
    fn an_irreversible_action_leaves_at_the_explicit_agreement_only() {
        let mut pill = Pill::default();
        let asked = question(
            json!({ "question": "Je publie ?", "items": [{ "title": "Annonce", "show": { "label": "Annonce", "body": "Texte", "action": { "label": "Publier", "irreversible": true } } }] }),
            "c1",
        );
        pill.enqueue(asked.clone()).unwrap();
        pill.show(&asked.id, "1").unwrap();
        // Un « oui » vague n’est pas l’accord d’une action irréversible : l’agent l’interprète.
        match pill.route("ça a l’air bien") {
            Effect::Send { text, .. } => assert!(text.contains("ça a l’air bien")),
            other => panic!("{other:?}"),
        }
        let mut pill = Pill::default();
        pill.enqueue(asked.clone()).unwrap();
        pill.show(&asked.id, "1").unwrap();
        match pill.route("Publier") {
            Effect::Send { text, .. } => assert!(text.contains("Accord : « Publier »")),
            other => panic!("{other:?}"),
        }
        assert!(pill.pending_undo.is_none(), "pas d’« Annuler » pour une action irréversible");
    }

    /// « C’est confié à Mails » ne se montre pas ; la réponse d’un autre tour, pendant que Mails travaille, se montre.
    #[test]
    fn entrusting_work_is_never_a_reply() {
        let fil = "fil-confie";
        let before = now_ms();
        assert!(!activities::only_entrusts(fil, before, "Il est 18 h."), "rien n’est confié");
        activities::entrusted(fil);
        assert!(activities::only_entrusts(fil, before, "C’est délégué à l’agent Mails."));
        assert_eq!(spoken(fil, before, "", None, true, false), None, "rien à dire non plus");
        assert!(!activities::only_entrusts(fil, before, "Lesquels, ceux de Paul ?"), "une question se montre");
        assert!(!activities::only_entrusts(fil, before, "Paul a répondu.\n\nMails lit le reste."), "un contenu se montre");
        assert!(!activities::only_entrusts(fil, now_ms() + 1, "Il est 18 h."), "le tour suivant répond");
        let mut pill = Pill::default();
        pill.start_listening();
        pill.route("Lis mes mails.");
        pill.replied(pill.generation, fil, "", before, None);
        assert_eq!(pill.phase, Phase::Closed, "l’avatar de Mails tourne, la barre attend");
    }

    #[test]
    fn the_reply_shows_short_and_whole_in_a_card_when_long() {
        let mut pill = Pill::default();
        pill.start_listening();
        pill.route("Quelle heure est-il à Tokyo ?");
        let generation = pill.generation;
        pill.replied(generation, "pastille-1", "Il est 18 h 42 à Tokyo.", now_ms(), None);
        assert_eq!(pill.phase, Phase::Reply { text: "Il est 18 h 42 à Tokyo.".into(), reminder: None });
        pill.replied(generation, "pastille-1", &"mot ".repeat(60), now_ms(), None);
        // Longue, elle passe dans la barre, sous la demande ; un clic l’ouvre en grand. Aucune carte (AP-145).
        let Phase::Report { report: front } = pill.phase.clone() else { panic!("{:?}", pill.phase) };
        assert!(!pill.stack.open && front.content.is_some());
        assert_eq!((front.conversation.as_str(), front.text.as_str()), ("pastille-1", "mot ".repeat(60).trim()));
        assert_eq!(front.title.as_deref(), Some("Quelle heure est-il à Tokyo ?"));
        assert_eq!(pill.count(), 0, "une information ne compte pas");
        // Le plan ne se montre que pendant la réflexion.
        assert_eq!(pill.view("").asked.as_deref(), Some("Quelle heure est-il à Tokyo ?"));
        pill.plan = Some("1/2 · Chercher".into());
        assert_eq!(pill.view("").plan, None);
        pill.phase = Phase::Thinking;
        assert_eq!(pill.view("").plan, None, "Laya lit, ou un autre agent l’a : ce n’est pas son plan (AP-120)");
        assert!(pill.takes(generation));
        assert_eq!(pill.view("").plan.as_deref(), Some("1/2 · Chercher"));
        // Une réponse d’une demande plus ancienne ne remplace rien ; fermée par Échap, la pastille ne se rouvre pas.
        pill.start_listening();
        pill.replied(generation, "pastille-1", "Vieux", now_ms(), None);
        assert_eq!(pill.phase, Phase::Listening);
        let current = pill.generation;
        pill.dismiss();
        pill.replied(current, "pastille-1", "Réponse", now_ms(), None);
        assert_eq!(pill.phase, Phase::Closed);
        // Rien n’est perdu : libre, la pastille montre d’elle-même la dernière réponse, jusqu’à « Fermer ».
        pill.next_report();
        assert_eq!(pill.phase, Phase::Report { report: Report { said: true, ..plain("pastille-1", "Réponse") } });
        pill.report("c2", "La page **Builds** est prête.\n\n- liste\n- détail", false);
        pill.next_report();
        assert!(matches!(&pill.phase, Phase::Report { report } if report.text == "Réponse"), "un compte rendu à la fois");
        pill.dismiss();
        pill.next_report();
        assert!(matches!(&pill.phase, Phase::Report { report } if report.conversation == "c2" && report.text == "La page **Builds** est prête.\n\n- liste\n- détail" && report.content.is_some()));
        assert_eq!(shown_text(&"é".repeat(MAX_SHOWN)).chars().count(), MAX_SHOWN);
        assert!(shown_text(&"é".repeat(MAX_SHOWN + 1)).ends_with("é…"));
        // Une question posée pendant le tour parle pour lui.
        let mut pill = Pill::default();
        pill.start_listening();
        pill.route("Trie mes tickets");
        let started = now_ms() - 10;
        pill.enqueue(question(json!({ "question": "Lequel d’abord ?", "choices": ["A", "B"] }), "pastille-1")).unwrap();
        pill.replied(pill.generation, "pastille-1", "Je vous pose la question.", started, None);
        assert_eq!(pill.phase, Phase::Closed);
        assert!(pill.shown().is_some());
    }

    #[test]
    fn a_mirrored_approval_is_answered_with_its_options() {
        let mut pill = Pill::default();
        let mut asked = question(json!({ "question": "Écrire avec jira/creer", "actions": ["x"] }), "c1");
        asked.actions.clear();
        asked.approval = Some(questions::Approval {
            id: "alfred-1".into(),
            detail: "Entrée".into(),
            options: vec![
                questions::ApprovalOption { id: "once".into(), kind: "allow".into() },
                questions::ApprovalOption { id: "deny".into(), kind: "deny".into() },
            ],
        });
        pill.enqueue(asked.clone()).unwrap();
        assert!(pill.persisted().is_empty(), "un double de carte d’accord n’est pas gardé");
        // Une réserve n’autorise rien : la carte reste.
        for said in ["oui mais attends", "autorise pas", "ok non"] {
            assert_eq!(pill.route(said), Effect::None, "{said}");
            assert_eq!(pill.queue.len(), 1, "{said}");
        }
        assert_eq!(pill.route("Autorise"), Effect::Approval { id: "alfred-1".into(), option: "once".into() });
        assert!(pill.queue.is_empty());
        pill.enqueue(asked.clone()).unwrap();
        assert!(pill.forget_approval("alfred-1"));
        assert!(pill.queue.is_empty());
    }

    /// La demande vient de la pastille : la carte d’accord s’y montre pendant qu’Alfred réfléchit, même si sa fenêtre
    /// est devant, et l’accord (au clic) la laisse attendre la réponse.
    #[test]
    fn an_approval_shows_in_the_pill_while_the_agent_works_on_its_request() {
        let mut pill = Pill::default();
        assert!(pill.mirrors("alfred-1", false) && !pill.mirrors("alfred-1", true));
        let Effect::Send { .. } = pill.route("résume la réunion d’hier") else { panic!("la demande part") };
        assert!(pill.mirrors("alfred-1", true));
        let mut asked = question(json!({ "question": "Je lance l’écoute de la réunion ?", "actions": ["x"] }), "c1");
        asked.actions.clear();
        asked.approval = Some(questions::Approval {
            id: "alfred-1".into(),
            detail: "Micro".into(),
            options: vec![
                questions::ApprovalOption { id: "once".into(), kind: "allow".into() },
                questions::ApprovalOption { id: "deny".into(), kind: "deny".into() },
            ],
        });
        pill.enqueue(asked.clone()).unwrap();
        assert!(!pill.mirrors("alfred-1", false), "pas de second double");
        assert_eq!(pill.phase, Phase::Thinking);
        assert_eq!(pill.shown().map(|shown| shown.id.clone()), Some(asked.id.clone()));
        assert_eq!(pill.windows(), (true, false));
        // Au clic : l’accord part, la réponse d’Alfred est encore attendue.
        let generation = pill.generation;
        let clicked = pill.answer(&asked.id, Answer::Action { id: "once".into(), item: None });
        assert_eq!(clicked, Effect::Approval { id: "alfred-1".into(), option: "once".into() });
        assert_eq!(pill.phase, Phase::Thinking);
        pill.replied(generation, "c1", "J’écoute la réunion.", 0, None);
        assert_eq!(pill.phase, Phase::Reply { text: "J’écoute la réunion.".into(), reminder: None });
        // À la voix : la dictée répond à la carte.
        for (said, option) in [("D’accord", "once"), ("Oui, vas-y.", "once"), ("Non", "deny")] {
            pill.route("écoute la réunion");
            pill.enqueue(asked.clone()).unwrap();
            pill.start_listening();
            assert_eq!(pill.route(said), Effect::Approval { id: "alfred-1".into(), option: option.into() }, "{said}");
        }
    }

    #[test]
    fn a_change_typed_after_show_me_goes_to_the_agent() {
        let mut pill = Pill::default();
        let asked = tickets();
        pill.enqueue(asked.clone()).unwrap();
        pill.show(&asked.id, "2").unwrap();
        assert_eq!(pill.route("modifie"), Effect::None);
        assert_eq!(pill.phase, Phase::Typing { change: Some((asked.id.clone(), "2".into())) });
        match pill.route("Mets mardi 24 au lieu de mardi 23") {
            Effect::Send { text, question: Some(q), .. } => {
                assert_eq!(q, asked.id);
                assert!(text.contains("modifier l’élément 2") && text.contains("mardi 24"), "{text}");
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_spoken_request_asks_for_the_phrase_to_say_and_a_question_is_said() {
        // AP-11 : une demande dite part avec la consigne « Demande vocale » ; la réponse de cette demande sera dite.
        let mut pill = Pill::default();
        pill.start_listening();
        let mut effect = pill.route("Quelle heure est-il à Tokyo ?");
        if let Effect::Send { contexts, .. } = &effect {
            assert!(!voiced(contexts), "une demande tapée ne se dit pas");
        }
        voice_request(&mut effect);
        let Effect::Send { contexts, .. } = &effect else { panic!("{effect:?}") };
        // La consigne part avec la demande : une autre demande, ou « Fermer », ne la rend pas muette.
        assert!(voiced(contexts));
        // Une question posée par la conversation pendant la demande : la voix dit la question, pas le contenu montré.
        let mut asked = question(
            json!({ "question": "J’ai préparé une réponse à Paul. Je l’envoie ?", "items": [{ "title": "Réponse à Paul", "show": { "label": "Mail", "body": "Bonjour Paul, c’est noté pour jeudi. Cordialement." } }] }),
            "pastille-1",
        );
        asked.asked_at = 2_000;
        pill.enqueue(asked).unwrap();
        assert_eq!(pill.asked_since("pastille-1", 1_000).map(|asked| asked.question.as_str()), Some("J’ai préparé une réponse à Paul. Je l’envoie ?"));
        assert_eq!(pill.asked_since("pastille-1", 3_000), None, "une question d’avant la demande ne parle pas pour elle");
        assert_eq!(pill.asked_since("autre", 0), None);
    }
}
