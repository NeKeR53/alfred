//! La calibration d’une décision apprise et sa route (`vegaml.calibrate`, `vegaml.band`, `laya.vega`) : une
//! température par question, un seuil conforme sur les probabilités corrigées, la bande de revue tenue à une précision
//! visée, puis « auto » ou « à revoir ». Jamais un seuil de confiance choisi à la main.

use serde::{Deserialize, Serialize};

const CLAMP: f64 = 1e-6;
const GOLD: f64 = 0.618_033_988_749_894_9;
/// Miscouverture des ensembles conformes (`alpha`).
pub const ALPHA: f64 = 0.1;
/// Précision que la bande doit tenir, avec une borne de Wilson à 95 %.
pub const TARGET_PRECISION: f64 = 0.95;
const BAND_CONFIDENCE_Z: f64 = 1.6449;
/// Une bande plus étroite ne dit rien de sa précision.
const MIN_AUTO: usize = 10;
/// Exemples au moins pour calibrer.
pub const MIN_CALIBRATION_ROWS: usize = 10;
/// Part des exemples gardée à l’écart des têtes pour les calibrer.
pub const CALIBRATION_SHARE: f64 = 0.25;

/// Les probabilités corrigées par une température (`_rescale`).
pub fn rescale(probs: &[f64], temperature: f64) -> Vec<f64> {
    let logits: Vec<f64> = probs.iter().map(|p| p.clamp(CLAMP, 1.0 - CLAMP).ln() / temperature).collect();
    crate::ai::learned::vega::softmax64(&logits, 1.0)
}

fn nll(rows: &[(Vec<f64>, usize)], temperature: f64) -> f64 {
    rows.iter().map(|(probs, label)| -rescale(probs, temperature)[*label].max(CLAMP).ln()).sum::<f64>() / rows.len() as f64
}

/// La température qui minimise la perte, par section d’or sur [0,05 ; 20] en échelle log, arrondie à 1e-4.
pub fn fit_temperature(rows: &[(Vec<f64>, usize)]) -> f64 {
    let (mut a, mut b) = (0.05f64.ln(), 20f64.ln());
    let mut c = b - GOLD * (b - a);
    let mut d = a + GOLD * (b - a);
    let mut fc = nll(rows, c.exp());
    let mut fd = nll(rows, d.exp());
    for _ in 0..60 {
        if fc <= fd {
            b = d;
            d = c;
            fd = fc;
            c = b - GOLD * (b - a);
            fc = nll(rows, c.exp());
        } else {
            a = c;
            c = d;
            fc = fd;
            d = a + GOLD * (b - a);
            fd = nll(rows, d.exp());
        }
    }
    (((a + b) / 2.0).exp() * 1e4).round() / 1e4
}

/// Le quantile conforme : la couverture tient à 1 − α sur des données échangeables.
pub fn conformal_qhat(scores: &[f64], alpha: f64) -> f64 {
    let n = scores.len();
    let rank = (((n + 1) as f64) * (1.0 - alpha)).ceil().min(n as f64) as usize;
    let mut sorted = scores.to_vec();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    sorted[rank.max(1) - 1]
}

/// Erreur de calibration attendue, dix classes égales.
pub fn ece(rows: &[(f64, bool)]) -> f64 {
    let bins = 10;
    let mut total = 0.0;
    for bin in 0..bins {
        let (lo, hi) = (bin as f64 / bins as f64, (bin + 1) as f64 / bins as f64);
        let inside: Vec<&(f64, bool)> = rows.iter().filter(|(c, _)| (lo <= *c && *c < hi) || (bin == bins - 1 && *c == 1.0)).collect();
        if !inside.is_empty() {
            let conf = inside.iter().map(|(c, _)| c).sum::<f64>() / inside.len() as f64;
            let acc = inside.iter().filter(|(_, ok)| *ok).count() as f64 / inside.len() as f64;
            total += inside.len() as f64 / rows.len() as f64 * (acc - conf).abs();
        }
    }
    total
}

/// Borne basse de Wilson, unilatérale à 95 %.
pub fn wilson_lower(hits: usize, n: usize) -> f64 {
    if n == 0 {
        return 0.0;
    }
    let (p, n) = (hits as f64 / n as f64, n as f64);
    let z2 = BAND_CONFIDENCE_Z * BAND_CONFIDENCE_Z;
    let centre = p + z2 / (2.0 * n);
    let half = BAND_CONFIDENCE_Z * (p * (1.0 - p) / n + z2 / (4.0 * n * n)).sqrt();
    ((centre - half) / (1.0 + z2 / n)).max(0.0)
}

fn round6(value: f64) -> f64 {
    (value * 1e6).round() / 1e6
}

/// La ligne de revue d’une décision, et ce qu’elle fait sur les exemples de calibration.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct BandLine {
    pub threshold: f64,
    /// Faux : aucune ligne ne tient la précision visée sur ces exemples ; la règle conforme décide.
    pub reachable: bool,
    pub review_rate: f64,
    /// Ce que la même règle fait sur les exemples qu’elle n’a pas vus (`crossfit`), s’il y en a assez.
    #[serde(default)]
    pub held_out_precision: Option<f64>,
}

/// `fit_threshold` à une précision visée : la bande automatique la plus large dont la borne basse tient la cible.
pub fn fit_threshold(rows: &[(f64, bool)]) -> BandLine {
    let n = rows.len();
    let mut candidates: Vec<f64> = rows.iter().map(|(c, _)| *c).chain([0.0]).collect();
    candidates.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    candidates.dedup();
    let mut best: Option<(f64, f64)> = None;
    for t in candidates {
        let auto: Vec<bool> = rows.iter().filter(|(c, _)| *c >= t).map(|(_, ok)| *ok).collect();
        let hits = auto.iter().filter(|ok| **ok).count();
        let review_rate = 1.0 - auto.len() as f64 / n as f64;
        if auto.len() >= MIN_AUTO && wilson_lower(hits, auto.len()) >= TARGET_PRECISION && best.is_none_or(|(rate, _)| review_rate < rate) {
            best = Some((review_rate, t));
        }
    }
    match best {
        Some((review_rate, threshold)) => BandLine { threshold: round6(threshold), reachable: true, review_rate, held_out_precision: None },
        None => {
            let top = rows.iter().map(|(c, _)| *c).fold(0.0, f64::max);
            BandLine { threshold: round6(top + 1e-6), reachable: false, review_rate: 1.0, held_out_precision: None }
        }
    }
}

/// La précision de la bande sur les exemples qu’elle n’a pas choisis (`crossfit`, cinq plis par rang).
pub fn crossfit(rows: &[(f64, bool)]) -> Option<f64> {
    let folds = 5;
    if rows.len() < 2 * folds {
        return None;
    }
    let (mut hits, mut auto) = (0, 0);
    for fold in 0..folds {
        let train: Vec<(f64, bool)> = rows.iter().enumerate().filter(|(i, _)| i % folds != fold).map(|(_, r)| *r).collect();
        let t = fit_threshold(&train).threshold;
        for (c, ok) in rows.iter().enumerate().filter(|(i, _)| i % folds == fold).map(|(_, r)| r) {
            if *c >= t {
                auto += 1;
                hits += usize::from(*ok);
            }
        }
    }
    (auto > 0).then(|| hits as f64 / auto as f64)
}

/// La calibration d’une décision, ajustée sur des exemples que sa tête n’a pas vus.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Calibration {
    pub labels: Vec<String>,
    pub temperature: f64,
    pub qhat: f64,
    pub examples: usize,
    pub ece_before: f64,
    pub ece_after: f64,
    pub band: BandLine,
    /// Les erreurs qui auraient agi sont dessous ([`Calibration::above_mistakes`]) : une réponse ne vaut d’elle-même
    /// qu’au-dessus. Absente, la bande décide.
    #[serde(default)]
    pub line: Option<f64>,
}

impl Calibration {
    /// Pose la ligne au-dessus des erreurs de `rows` qui auraient agi (`acts` : rang et option), et de la moitié :
    /// en dessous, les autres options réunies sont plus probables. Ne pas agir à tort passe avant le nombre de réponses sûres.
    /// Une erreur sur cent, la plus sûre, ne compte pas (une au moins) : un seul exemple mal rangé ferait taire la décision.
    pub fn above_mistakes(mut self, rows: &[(Vec<f64>, usize)], acts: impl Fn(usize, usize) -> bool) -> Self {
        let mut mistakes: Vec<f64> = rows
            .iter()
            .enumerate()
            .filter_map(|(row, (probs, label))| {
                let probs = rescale(probs, self.temperature);
                let choice = crate::ai::learned::vega::argmax(&probs);
                (choice != *label && acts(row, choice)).then(|| probs[choice])
            })
            .collect();
        mistakes.sort_by(|a, b| b.total_cmp(a));
        self.line = Some(mistakes.get((rows.len() / 100).max(1)).copied().unwrap_or(0.0).max(0.5));
        self
    }
}

/// Ajuste la calibration sur `rows` : les probabilités rendues par la lecture servie (tête ou moteur) et l’option juste.
pub fn calibrate(labels: &[String], rows: &[(Vec<f64>, usize)]) -> Option<Calibration> {
    if rows.len() < MIN_CALIBRATION_ROWS {
        return None;
    }
    let temperature = fit_temperature(rows);
    let scaled: Vec<(Vec<f64>, usize)> = rows.iter().map(|(p, y)| (rescale(p, temperature), *y)).collect();
    let qhat = conformal_qhat(&scaled.iter().map(|(p, y)| 1.0 - p[*y]).collect::<Vec<_>>(), ALPHA);
    let judged = |rows: &[(Vec<f64>, usize)]| -> Vec<(f64, bool)> {
        rows.iter().map(|(p, y)| (p.iter().copied().fold(0.0, f64::max), crate::ai::learned::vega::argmax(p) == *y)).collect()
    };
    let band_rows = judged(&scaled);
    let mut band = fit_threshold(&band_rows);
    band.held_out_precision = crossfit(&band_rows);
    Some(Calibration {
        labels: labels.to_vec(),
        temperature,
        qhat: round6(qhat),
        examples: rows.len(),
        ece_before: ece(&judged(rows)),
        ece_after: ece(&band_rows),
        band,
        line: None,
    })
}

/// Une réponse prête à servir : probabilités (ordre des options), ensemble, abstention, et la route.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Answer {
    pub probs: Vec<f64>,
    pub choice: usize,
    pub confidence: f64,
    pub set: Option<Vec<usize>>,
    pub abstain: Option<bool>,
    /// `true` : « auto », la décision vaut d’elle-même ; `false` : « à revoir ».
    pub auto: bool,
    pub reason: String,
    pub calibrated: bool,
}

/// Applique la calibration (si elle existe) puis décide de la route, comme `laya.vega.VegaAgent._route` : la bande si
/// elle tient sa cible ; sinon la règle conforme (à revoir si le moteur s’abstient, si l’ensemble a plusieurs options,
/// ou si une tête répond sans calibration).
pub fn route(probs: Vec<f64>, set: Option<Vec<usize>>, abstain: Option<bool>, calibration: Option<&Calibration>) -> Answer {
    let (probs, set, abstain, band) = match calibration {
        Some(cal) => {
            let probs = rescale(&probs, cal.temperature);
            let best = crate::ai::learned::vega::argmax(&probs);
            let set: Vec<usize> = (0..probs.len()).filter(|i| probs[*i] >= 1.0 - cal.qhat).collect();
            let abstain = set.is_empty();
            (probs, Some(if set.is_empty() { vec![best] } else { set }), Some(abstain), Some(&cal.band))
        }
        None => (probs, set, abstain, None),
    };
    let choice = crate::ai::learned::vega::argmax(&probs);
    let confidence = probs[choice];
    let line = calibration.and_then(|calibration| calibration.line);
    let (auto, reason) = match band.filter(|band| band.reachable) {
        _ if line.is_some() => {
            let line = line.unwrap_or_default();
            let place = if confidence > line { "au-dessus de" } else { "sous" };
            (confidence > line, format!("confiance {confidence:.3}, {place} la ligne des erreurs {line:.3}"))
        }
        Some(band) => (
            confidence >= band.threshold,
            format!("bande : confiance {confidence:.3} {} la ligne {:.3}", if confidence >= band.threshold { "au-dessus de" } else { "sous" }, band.threshold),
        ),
        None => {
            let mut reasons = Vec::new();
            if abstain == Some(true) {
                reasons.push("le moteur s’abstient".to_string());
            }
            if let Some(set) = set.as_ref().filter(|set| set.len() > 1) {
                reasons.push(format!("l’ensemble conforme garde {} options", set.len()));
            }
            if set.is_none() && abstain.is_none() {
                reasons.push("tête sans calibration".to_string());
            }
            let prefix = if band.is_some() { "bande hors d’atteinte, règle conforme : " } else { "" };
            if reasons.is_empty() {
                (true, format!("{prefix}ensemble conforme d’une seule option"))
            } else {
                (false, format!("{prefix}{}", reasons.join(" ; ")))
            }
        }
    };
    Answer { probs, choice, confidence, set, abstain, auto, reason, calibrated: calibration.is_some() }
}

/// Exemples au moins pour apprendre une décision à `options` choix (`VegaAgent.min_rows`, 5 plis) : 54 pour 8 choix.
pub fn min_rows(options: usize) -> usize {
    let folds = 5;
    let heads = (2 * folds).max(folds * options.max(2));
    let cal = MIN_CALIBRATION_ROWS.max(((heads as f64) * CALIBRATION_SHARE / (1.0 - CALIBRATION_SHARE)).ceil() as usize);
    heads + cal
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn min_rows_follow_laya() {
        assert_eq!(min_rows(8), 54);
        assert_eq!(min_rows(5), 35);
        assert_eq!(min_rows(2), 20);
    }

    #[test]
    fn wilson_needs_many_rows_to_certify() {
        assert!(wilson_lower(10, 10) < 0.8);
        assert!(wilson_lower(52, 52) >= 0.95);
        assert!(wilson_lower(51, 51) < 0.95);
    }

    #[test]
    fn a_sure_answer_is_above_every_mistake_that_would_act() {
        let labels: Vec<String> = ["mails", "agenda", "alfred"].map(String::from).to_vec();
        let mut rows: Vec<(Vec<f64>, usize)> = (0..12).map(|i| if i % 2 == 0 { (vec![0.9, 0.05, 0.05], 0) } else { (vec![0.05, 0.9, 0.05], 1) }).collect();
        rows.push((vec![0.7, 0.2, 0.1], 1));
        rows.push((vec![0.99, 0.005, 0.005], 1));
        rows.push((vec![0.02, 0.03, 0.95], 0));
        let calibration = calibrate(&labels, &rows).unwrap().above_mistakes(&rows, |_, choice| choice != 2);
        let line = calibration.line.unwrap();
        assert!((line - rescale(&rows[12].0, calibration.temperature)[0]).abs() < 1e-9, "ni l’erreur vers Alfred, ni l’exemple mal rangé");
        assert!(route(vec![0.9, 0.05, 0.05], None, None, Some(&calibration)).auto);
        assert!(!route(vec![0.7, 0.2, 0.1], None, None, Some(&calibration)).auto);
    }

    #[test]
    fn route_without_calibration_reviews_a_head() {
        let answer = route(vec![0.9, 0.1], None, None, None);
        assert!(!answer.auto);
    }
}
