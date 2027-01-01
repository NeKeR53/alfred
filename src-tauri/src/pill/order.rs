//! Un ordre donné à la pastille, et sur quoi il porte.

use crate::desk::api::Desk;

/// Ce que « ferme » vise.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Front {
    /// Ce qui est devant, quoi que ce soit.
    Any,
    /// La vue en grand (« la fenêtre ») : contenu, réunion ou pile.
    View,
    Card,
    Message,
    Meeting,
}

/// Un ordre d’affichage.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Order {
    Next,
    Previous,
    First,
    Last,
    /// Une page, ou le contenu de ce rang, à partir de 1.
    Page(usize),
    /// Le contenu de ce nom ou de cet identifiant (outil `screen`).
    Show(String),
    Pause,
    /// « Reprends », « continue ».
    Resume,
    /// La présentation depuis sa première diapo.
    Restart,
    /// La diapo de devant, depuis son premier mot (« recommence », « redis ça »).
    Replay,
    /// « Lance » : le récit montré, ou l’annonce qui attend.
    Start,
    /// « Stop » : met le récit en pause, ou coupe la voix.
    Stop,
    /// Le récit s’arrête et la vue se ferme.
    StopTale,
    /// L’annonce qui attend s’ouvre.
    Open,
    /// Ce qui vient d’être fermé revient.
    Reopen,
    Close(Front),
    CloseAll,
    ShowStack,
    Hush,
    ListenStart,
    ListenStop,
    /// La réunion en cours, en grand.
    ShowMeeting,
    /// La conversation vocale continue commence, ou s’arrête.
    StartConversation,
    StopConversation,
    /// Le récit repart avec cette voix de la bibliothèque (« avec ma voix »).
    Retell(String),
    OpenApp { conversation: bool },
    /// Une commande de l’ordinateur (`desk/`, AP-175).
    Desk(Desk),
    /// Défait la dernière commande qui se défait.
    Undo,
    /// « Qu’est-ce qui tourne ? »
    Running,
    /// Arrête le seul travail en cours.
    StopWork,
    Settings,
    /// Lancer le son ou la vidéo de devant (AP-179).
    Play,
    /// « Remets ce passage » : dix secondes en arrière, et ça lit.
    Rewatch,
    /// Cet instant, en secondes.
    SeekTo(u32),
    /// Avancer ou reculer de tant de secondes.
    Skip(i32),
    SeekEnd,
    /// Quitter la vidéo pour les diapos : celle du lien, ou l’étape suivante du récit.
    BackToShow,
    /// La vidéo liée sur la page de devant.
    LinkedVideo,
    /// Un fait à dire sous la barre, sans voix (la fin dépassée).
    Notice(String),
}

/// Un ordre lu dans des mots.
#[derive(Debug, Clone, PartialEq)]
pub struct Read {
    pub order: Order,
    /// Les mots nomment leur objet (« la diapo », « le récit ») : ils valent aussi sans rien à l’écran.
    pub named: bool,
}

/// Ce qui vient d’être fermé.
#[derive(Debug, Clone, PartialEq)]
pub(in crate::pill) enum Closed {
    Content(String),
    Meeting(String),
}
