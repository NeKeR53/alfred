//! Ce qu’un passage laisse derrière lui.

use serde_json::Value;
use super::context::Context;

/// Ce qu’un passage laisse pour son compte rendu (A-28) : chaque étape, le contexte final (lu par la condition
/// d’exception), et l’arrêt faute de réponse à une question (A-30).
#[derive(Debug, Default)]
pub(super) struct Trace {
    pub(super) steps: Vec<Value>,
    pub(super) context: Context,
    /// Une question est restée sans réponse : le passage s’est arrêté là, sans échec.
    pub(super) unanswered: bool,
    /// L’utilisateur a arrêté le passage (AP-66) : ni réussi, ni en échec.
    pub(super) stopped: bool,
    /// La dernière étape a tourné (ni passée, ni coupée avant) : le passage « agit » (A-32).
    pub(super) acted: bool,
    /// Passage vide d’une écoute (A-35) : il n’a rien reçu et n’a rien fait.
    pub(super) idle: bool,
    /// Sortie de la dernière étape lancée, si c’est une fonction ou un script : la seule où `launch` se lit (A-36),
    /// avec son rang.
    pub(super) decider: Option<(usize, Value)>,
    /// A-24 : un module secret dont une fonction a tourné ; ses données ne vont qu’à un modèle secret.
    pub(super) secret: Option<String>,
    /// Le cas que dit le script (`why`), et l’agent que le passage lance.
    pub(super) why: Option<String>,
    pub(super) launching: Option<String>,
    /// La phrase du passage : agent lancé ou non, et pourquoi.
    pub(super) said: Option<String>,
}
