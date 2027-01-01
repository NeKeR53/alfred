//! L’état de la pastille et son verrou.

use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use super::adapters::window;
use super::{contents, exchange, hearing, kept, lessons, once, opening, orders, player, settled, shortcut, stack, subject, tale, tell, typed, voices};
use super::{Agents, Answer, Done, Pages, Phase, Question, Report, Sent, APP};

/// L’état de la pastille.
#[derive(Debug, Default)]
pub struct Pill {
    /// Les suites de questions répondues (AP-182).
    pub(super) settled: settled::Settled,
    /// La nouvelle qu’on annonce en est une.
    pub(super) closing_loop: bool,
    /// Les tours déjà annoncés et dits (AP-161).
    pub(super) turns: once::Turns,
    pub phase: Phase,
    pub queue: Vec<Question>,
    /// Questions dont la réponse part : cachées, rendues si l’envoi échoue.
    pub(super) answering: HashSet<String>,
    /// Accords fermés d’une croix (AP-145) : l’agent attend toujours, sur son icône et dans sa conversation. Leur carte
    /// ne revient pas.
    pub(super) put_away: HashSet<String>,
    /// Questions déjà dites à voix haute : une seule fois, même si deux tours les rencontrent (AP-134).
    pub(super) asked_aloud: HashSet<String>,
    /// Questions pas encore sorties en pop-up : il dicte, écrit ou lit au centre (AP-150).
    pub(super) due: Vec<String>,
    /// La grande vue s’est ouverte sans geste : elle ne prend pas le clavier (AP-150).
    pub(super) quiet_preview: bool,
    /// Réponse donnée au centre : la vue qu’elle avait, rouverte si elle ne part pas (AP-156).
    pub(super) answered_at_center: Option<(String, String)>,
    /// Questions rangées (AP-150) : × ou Échap, ou gardées d’avant le redémarrage. Comptées, elles se retrouvent dans
    /// l’icône et ne ressortent jamais seules.
    pub(super) shelved: HashSet<String>,
    /// Contenu montré par le calque : question et élément.
    pub preview: Option<(String, String)>,
    /// Le contenu ouvert que la page n’a pas encore dessiné (`opening.rs`).
    pub(super) opening: Option<opening::Opening>,
    /// La question ou le contenu ouvert en grand par des mots dits : son échec se dit aussi (AP-134).
    pub(super) opened_aloud: Option<String>,
    /// Les pages du seul document montré, dites par la fenêtre une fois qu’il est ouvert.
    pub(super) pages: Option<Pages>,
    /// Le son ou la vidéo de devant (AP-179, `player.rs`), et la vidéo ouverte par un lien.
    pub(super) player: Option<player::Player>,
    pub(super) detour: Option<player::Detour>,
    /// Alfred raconte ce que montre le calque (AP-129, `tale.rs`).
    pub(super) tale: Option<tale::Tale>,
    /// Numéro de la dernière demande de l’utilisateur ; une réponse d’agent plus ancienne ne remplace rien.
    pub generation: u64,
    /// Le raccourci qui a ouvert la dernière dictée : la pastille le rappelle.
    pub(super) dictated_by: shortcut::Slot,
    /// Un appui court sur « Dicter » garde le micro ouvert (AP-34) ; vrai seulement pendant l’écoute.
    pub(super) hands_free: bool,
    /// La pastille a été fermée pendant cette demande : sa réponse ne la rouvre pas.
    pub(super) dismissed: Option<u64>,
    /// La ligne des agents, à côté de l’icône.
    pub(super) agents: Agents,
    /// Le pointeur attend sur l’icône : Alfred dit ce qu’il fait.
    pub(super) hover: bool,
    /// Une réponse courte est rappelée d’un clic : elle reste jusqu’au clic suivant.
    pub(super) opened: bool,
    /// Quand chaque nouvelle est apparue à l’écran (AP-157, `news.rs`).
    pub(super) appeared: HashMap<String, std::time::Instant>,
    /// Ce qui s’est dit et n’a pas été lu, une nouvelle par carte (AP-130).
    pub(super) unread: std::collections::VecDeque<Report>,
    /// « À retrouver » (AP-167, `kept.rs`) : derrière ce qui attend, jamais compté.
    pub(super) later: std::collections::VecDeque<kept::Seen>,
    /// Quand une carte vue est rentrée là par la dernière fermeture.
    pub(super) returned: Option<std::time::Instant>,
    /// La pile des notifications, ouverte ou non.
    pub(super) stack: stack::Stack,
    /// La dernière réponse courte, rentrée d’elle-même.
    pub(super) recent: Option<(String, Option<subject::Reminder>, std::time::Instant)>,
    /// Un oui vient de prendre effet : son geste se joue.
    pub(super) done: Option<Done>,
    /// La demande en cours, telle que dite ou tapée : la carte d’une réponse longue la rappelle.
    pub(super) asked: Option<String>,
    /// Les mots de cette demande, et à qui elle est confiée (AP-91).
    pub(super) sent: Option<Sent>,
    /// Comptes rendus qui attendent que la pastille soit libre.
    pub(super) reports: std::collections::VecDeque<Report>,
    /// Étape du plan de l’agent pendant cette demande (« 2/4 · Écrire la page »).
    pub(super) plan: Option<String>,
    /// Ce que la pastille dit de l’écoute d’une réunion.
    pub(super) hearing: Option<hearing::Note>,
    /// La réunion qui s’enregistre : son signe reste à côté de l’icône, du premier au dernier moment.
    pub(super) recording: Option<hearing::Recording>,
    /// La réunion montrée en grand, au centre de l’écran.
    pub(super) meeting: Option<hearing::Big>,
    /// La grande vue fermée en dernier : « rouvre » la rend (AP-171).
    pub(super) closed: Option<orders::Closed>,
    /// La bibliothèque de voix, pour lire « avec ma voix » (AP-171).
    /// La commande qui défait la dernière (« annule »).
    pub(super) undo: Option<crate::desk::api::Desk>,
    /// La dernière phrase dite à voix haute (« répète »).
    pub(crate) last_said: Option<String>,
    pub(super) voices: Vec<crate::voice::api::LibraryVoice>,
    /// Les derniers mots se sont faits tout de suite (AP-174).
    pub(super) acted: bool,
    /// Ce que Laya a lu pour son dernier geste (« non, pas ça »).
    pub(super) acted_read: Option<String>,
    /// L’action que Laya a lue dans les mots qui arrivent, et, sinon, ce qu’elle a lu (AP-174).
    pub(super) decided: Option<(String, orders::Order)>,
    pub(super) unseen: Option<String>,
    /// Accord irréversible parti : son geste se joue quand l’action est faite (question, ce que dit Alfred).
    pub(super) awaited: Option<(String, Option<String>)>,
    /// Accord annulable en attente de son délai : identifiant (celui de la question), réponse à envoyer.
    pub(super) pending_undo: Option<(String, Question, Answer)>,
    /// Le nom qu’Alfred vient de donner à une voix, tant qu’il s’annule.
    pub(super) named: Option<voices::Applied>,
    /// Voix déjà demandées (réunion, moment), et personnes dont la voix a été proposée à garder (réunion, nom).
    pub(super) asked_voices: Vec<(String, crate::meetings::api::Moment)>,
    pub(super) asked_keeps: Vec<(String, String)>,
    /// Mots que Laya n’a pas compris : l’agent dira le geste qu’ils voulaient (AP-112, `lessons.rs`).
    pub(super) unclear: Vec<lessons::Unclear>,
    /// Ce que l’agent d’un fil lira avec le prochain message de l’utilisateur (AP-130, `typed.rs`).
    pub(super) notes: Vec<typed::Note>,
    /// Quand chaque question en attente a été posée, depuis le lancement : une question gardée d’avant n’y est pas.
    pub(super) posed: HashMap<String, std::time::Instant>,
    /// Début de la conversation vocale en cours.
    pub(super) live_since: Option<std::time::Instant>,
    /// Questions revenues à l’écran par un geste de l’agent : la fin de son tour ne les retire pas.
    pub(super) taken_back: HashSet<String>,
    /// Le dernier geste de Laya : les mots suivants peuvent le corriger.
    pub(super) made: Option<lessons::Made>,
    /// Phrases à apprendre.
    pub(super) lessons: Vec<lessons::Lesson>,
    /// Gestes à noter dans le journal de l’aiguilleur : le fil d’Alfred les montre (AP-120).
    pub(super) noted: Vec<lessons::Noted>,
    /// Alfred mène lui-même la demande en cours. Faux pendant que Laya lit, pour un geste, et quand un autre agent l’a :
    /// son anneau ne tourne pas (AP-120).
    pub(super) took: bool,
    /// Qui vient de parler : une phrase de suite lui revient (AP-127, `exchange.rs`).
    pub(super) exchange: Option<exchange::Exchange>,
    /// Une dictée finie se transcrit : ses mots peuvent encore retenir l’accord qui attend (AP-111).
    pub(super) transcribing: bool,
    /// Contenus annoncés, les plus récents en dernier (AP-113).
    pub(super) contents: std::collections::VecDeque<contents::Announced>,
    /// Le fil que l’utilisateur a sous les yeux dans Alfred.
    pub(super) viewed: Option<String>,
    /// Le dernier montré par un message, et quand : « montre » en parle encore.
    pub(super) last_content: Option<(String, std::time::Instant)>,
}

#[track_caller]
pub(super) fn pill() -> crate::kernel::held::Guard<'static, Pill> {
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

/// L’utilisateur a ce fil sous les yeux : ce qui y arrive ne passe pas en plus par la pastille.
pub(super) fn is_viewed(conversation: &str) -> bool {
    pill().viewed.as_deref() == Some(conversation) && APP.get().is_none_or(window::alfred_focused)
}
