//! Ce qu’une lecture rend : la décision, son attente et son issue.

use std::time::Duration;

use serde::Serialize;
use serde_json::Value;

use crate::kernel::error::{AppError, AppResult};

/// Longueur maximale d’un texte décidé ou appris.
pub(super) const MAX_TEXT: usize = 4000;

/// Une décision rendue.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Decided {
    pub decision: String,
    /// Le choix le plus probable ; jamais un choix hors de la liste.
    pub choice: String,
    pub probabilities: serde_json::Map<String, Value>,
    pub confidence: f64,
    /// `auto` : le choix vaut de lui-même ; `review` : à revoir (abstention, trop peu d’exemples, choix changés).
    pub route: &'static str,
    pub abstain: bool,
    pub reason: String,
    pub examples: usize,
    pub min_examples: usize,
    pub shadow: bool,
    /// La tête apprise a répondu, et sa calibration vaut.
    pub served: bool,
    pub ms: u64,
    /// Ce que la pastille lit pour le sujet en main (AP-141). Jamais dans la réponse.
    #[serde(skip)]
    pub weighable: Option<Weighable>,
}

/// Une réponse servie avec sa ligne, avant tout poids : de quoi la rejuger.
#[derive(Clone, Debug, PartialEq)]
pub struct Weighable {
    pub labels: Vec<String>,
    /// Probabilités passées par la température, dans l’ordre des choix.
    pub probs: Vec<f64>,
    /// La ligne de la calibration.
    pub line: f64,
    /// Parmi les plus proches exemples, combien donnent chaque choix.
    pub near: Vec<usize>,
}

impl Decided {
    pub fn auto(&self) -> bool {
        self.route == "auto"
    }
}

/// Attente maximale de la pastille pour une décision. Un tour d’agent prend plusieurs secondes : un ordinateur sans carte
/// graphique, qui lit en un tiers de seconde environ, a le temps de lui en éviter un. Une lecture normale finit bien avant.
pub const WAIT: Duration = Duration::from_millis(900);

pub type Reading = tokio::task::JoinHandle<AppResult<Decided>>;

/// Une décision attendue par la pastille.
pub enum Waited {
    Decided(Decided),
    Missing,
    /// Le processus démarre encore ; la lecture continue.
    Cold(Reading),
    /// Plus lent que [`WAIT`] ; la lecture continue.
    Slow(Reading),
    Failed(AppError),
}

/// Ce que la pastille a tiré d’une lecture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Sûre : Laya a décidé seule (un agent, Alfred, un geste).
    Sure,
    /// Pas sûre : un agent tranche.
    Unsure,
    Slow,
    Cold,
    Failed,
}
