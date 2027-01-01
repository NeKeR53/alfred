//! Ce qu’on répond à une question, et ce que des mots dits y désignent.

/// Ce que l’utilisateur a répondu.
#[derive(Debug, Clone, PartialEq)]
pub enum Answer {
    Item(String),
    Choice(String),
    /// Un bouton, avec l’élément choisi s’il y en a un.
    Action { id: String, item: Option<String> },
    /// L’accord pour l’action du contenu montré (« Envoyer »).
    Approve(String),
    /// Le refus de l’action du contenu montré.
    Decline(String),
    /// Une modification demandée pour un élément.
    Change { item: String, text: String },
    /// Des mots, dits ou tapés, que l’agent interprète.
    Words(String),
}

/// Ce qu’une réponse dit au contrôle des maquettes (`mockup_gate.rs`) : les mots de l’utilisateur, tels quels, et son
/// avis sur la maquette montrée.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Said {
    pub words: Option<String>,
    pub mockup: Option<(String, bool)>,
}

/// Ce que des mots dits à la voix veulent dire pour la question affichée, si Alfred le reconnaît sans l’agent.
#[derive(Debug, Clone, PartialEq)]
pub enum Spoken {
    /// L’élément ou le choix de ce rang (à partir de 1).
    Pick(usize),
    /// « Montre-moi le 2 ».
    Show(usize),
    /// Un bouton de la question.
    Action(String),
    /// Rien de reconnu : l’agent interprète.
    Free,
}

/// Où aller parmi les contenus montrés.
#[derive(Debug, Clone, PartialEq)]
pub enum Browse {
    Next,
    Previous,
    First,
    Last,
    Item(String),
    /// Une page du seul document montré, à partir de 1.
    Page(usize),
}

/// Ce que des mots dits pendant « Montre-moi » veulent dire.
#[derive(Debug, Clone, PartialEq)]
pub enum SpokenPreview {
    /// Un autre contenu devant : « suivant », « montre-moi le calendrier ».
    Browse(Browse),
    /// « Ferme ».
    Close,
    Approve,
    Decline,
    Change(String),
    Free,
}
