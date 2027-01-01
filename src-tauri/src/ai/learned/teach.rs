//! Apprendre une tête et savoir quand la croire (AP-127), de façon stable : le même savoir donne le même résultat, dans
//! n’importe quel ordre.
//!
//! - **Tous les exemples servent deux fois** : la tête apprend sur tous, et chacun est jugé par des têtes qui ne l’ont pas
//!   vu. Avant, un quart des exemples, les derniers venus, réglait seul le seuil : leur ordre changeait tout.
//! - **La ligne** passe au-dessus des erreurs ainsi vues qui auraient agi ; une sur cent, la plus sûre, ne compte pas.
//! - **L’avis des plus proches** ([`NEAR`]) : une tête se trompe parfois avec aplomb ; les exemples les plus proches, eux, ne
//!   sont alors pas d’accord. Il ne dépend d’aucun tirage.

use super::calibrate::{self, Calibration};
use super::tete::head::{self, Head};
use super::vega;

const FOLDS: usize = 5;
/// Tirages des plis : leur moyenne lisse le hasard d’un seul. Avec beaucoup d’exemples, un seul suffit, et coûte moins.
const DRAWS: u64 = 3;
const MANY: usize = 200;
/// Une réponse ne vaut d’elle-même que si la majorité des plus proches exemples la donnent aussi.
pub const NEAR: usize = head::NEIGHBORS / 2 + 1;

/// Une tête, quand la croire, et sa justesse sur des exemples qu’elle n’a pas vus.
pub struct Taught {
    pub head: Head,
    pub calibration: Option<Calibration>,
    pub judged: usize,
    pub accuracy: Option<f64>,
}

/// Apprend sur `x`, leur option `y` et leur poids. `rest` : le choix qui n’agit pas.
pub fn teach(labels: &[String], x: &[Vec<f32>], y: &[usize], weights: &[f32], rest: Option<usize>) -> Result<Taught, String> {
    let head = Head::fit(labels, x, y, weights)?;
    let judged = head::judge_unseen(labels, x, y, weights, FOLDS, if x.len() > MANY { 1 } else { DRAWS })?.unwrap_or_default();
    let rows: Vec<(Vec<f64>, usize)> = judged.iter().map(|judged| (judged.probs.clone(), y[judged.index])).collect();
    let right = rows.iter().filter(|(probs, label)| vega::argmax(probs) == *label).count();
    // Comme à l’usage : le choix qui n’agit pas ne coûte rien, et sans l’accord des plus proches rien ne part.
    let acts = |row: usize, choice: usize| Some(choice) != rest && judged[row].near[choice] >= NEAR as f64 - 0.5;
    let calibration = calibrate::calibrate(labels, &rows).map(|calibration| calibration.above_mistakes(&rows, acts));
    Ok(Taught { head, calibration, judged: rows.len(), accuracy: (!rows.is_empty()).then(|| right as f64 / rows.len() as f64) })
}
