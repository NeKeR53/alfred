//! Ce qui se montre : ce qui se ferme, ce qui passe de lui-même, ce qui montre un lien, les pages d’un document.

/// Ce que « Fermer » ferme, sans la pastille (AP-61).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum Surface {
    /// Réponse, résultat ou panne.
    Message,
    Question,
}

/// Ce qui se montre un instant, puis s’en va de lui-même.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Passing {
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

/// Ce qui montre un lien suivi (AP-166).
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Showing {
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
pub(super) struct Pages {
    pub(super) of: (String, String),
    pub(super) count: usize,
    pub(super) at: usize,
}
