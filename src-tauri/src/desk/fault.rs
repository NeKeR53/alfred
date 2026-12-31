//! Ce qu’un appel au système n’a pas pu faire, et la phrase dite à l’utilisateur.

use crate::kernel::error::AppError;

/// La cause rendue par un adaptateur. Chaque système n’en rend qu’une partie.
#[derive(Debug)]
#[allow(dead_code)]
pub enum Fault {
    /// Ni Mac ni Windows.
    Unsupported,
    MacSilent,
    /// La réponse de macOS n’est pas le JSON attendu.
    MacUnreadable(serde_json::Error),
    NoSoundOutput,
    FixedSoundOutput,
    NoMacBrightness,
    FixedBrightness,
    NoMacMedia,
    NothingPlaying,
    UnreadableAppPath,
    AppNotOpened(String),
    AppsUnread(String),
    MacNotLocked,
    WindowsNotLocked,
    CaptureForbidden,
    NoHome,
    NoCaptureFolder(String),
    CaptureNotWritten,
    CaptureFailed(String),
    /// Ce que la commande de capture a écrit sur sa sortie d’erreur.
    CaptureRefused(String),
    NoComputerCalendar,
    CalendarForbidden,
    NoCom,
    NoBatteryState,
}

impl From<Fault> for AppError {
    fn from(fault: Fault) -> Self {
        match fault {
            Fault::Unsupported => AppError::new("Cette commande n’existe que sur Mac et Windows."),
            Fault::MacSilent => AppError::new("macOS n’a pas répondu."),
            Fault::MacUnreadable(error) => error.into(),
            Fault::NoSoundOutput => AppError::new("Aucune sortie son sur cet ordinateur."),
            Fault::FixedSoundOutput => AppError::new("Cette sortie son ne se règle pas d’ici : son volume se change sur l’appareil."),
            Fault::NoMacBrightness => AppError::new("Cette version de macOS ne donne pas la luminosité à Alfred : réglez-la au clavier."),
            Fault::FixedBrightness => AppError::new("La luminosité de cet écran ne se règle pas d’ici : utilisez ses boutons."),
            Fault::NoMacMedia => AppError::new("Cette version de macOS ne laisse pas Alfred piloter la musique : utilisez les touches du clavier."),
            Fault::NothingPlaying => AppError::new("Aucune application ne joue de musique."),
            Fault::UnreadableAppPath => AppError::new("Chemin d’application illisible."),
            Fault::AppNotOpened(error) => AppError::new(format!("L’application ne s’est pas ouverte : {error}")),
            Fault::AppsUnread(error) => AppError::new(format!("La liste des applications n’a pas pu être lue : {error}")),
            Fault::MacNotLocked => AppError::new("Cette version de macOS ne laisse pas Alfred verrouiller l’écran : faites Contrôle, Commande, Q."),
            Fault::WindowsNotLocked => AppError::new("Windows n’a pas verrouillé l’écran : faites Windows, L."),
            Fault::CaptureForbidden => AppError::new("Autorisez l’enregistrement de l’écran pour Alfred dans Réglages Système, puis redites-le."),
            Fault::NoHome => AppError::new("Dossier personnel introuvable."),
            Fault::NoCaptureFolder(error) => AppError::new(format!("Le dossier des captures est introuvable : {error}")),
            Fault::CaptureNotWritten => AppError::new("La capture d’écran n’a pas été écrite."),
            Fault::CaptureFailed(error) => AppError::new(format!("La capture d’écran a échoué : {error}")),
            Fault::CaptureRefused(why) => AppError::new(format!("La capture d’écran a échoué : {why}")),
            Fault::NoComputerCalendar => AppError::new("Windows ne donne pas son calendrier à Alfred : demandez à Alfred de lire votre agenda en ligne."),
            Fault::CalendarForbidden => AppError::new("Autorisez le calendrier pour Alfred dans Réglages Système, puis redites-le."),
            Fault::NoCom => AppError::new("COM de Windows est indisponible."),
            Fault::NoBatteryState => AppError::new("Windows ne donne pas l’état de la batterie."),
        }
    }
}
