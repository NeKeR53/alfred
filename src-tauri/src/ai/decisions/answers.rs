//! Les réponses du modèle, décodées puis mises en forme pour le SDK.

use serde_json::{json, Map, Value};

use super::questions::{Kind, Question, Request};

/// Une réponse décodée comme `_decode_answers` du paquet, avant mise en forme pour le SDK.
#[derive(Debug, Clone)]
pub(super) struct Answer {
    pub(super) kind: Kind,
    pub(super) labels: Vec<String>,
    pub(super) probabilities: Vec<f64>,
    /// Probabilité de la réponse retenue (`answer_confidence` du paquet).
    pub(super) confidence: f64,
    /// Concentration de toute la distribution, 1 − H(p)/log k (`confidence` du paquet pour un choix ou une échelle).
    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) concentration: f64,
    pub(super) truncated: bool,
}

pub(super) fn round4(value: f64) -> f64 {
    (value * 10_000.0).round() / 10_000.0
}

impl Answer {
    pub(super) fn decode(question: &Question, logits: &[f32], temperature: f64, truncated: bool) -> Self {
        let scaled: Vec<f64> = logits.iter().map(|&logit| f64::from(logit) / temperature).collect();
        let max = scaled.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let exp: Vec<f64> = scaled.iter().map(|value| (value - max).exp()).collect();
        let sum: f64 = exp.iter().sum();
        let probabilities: Vec<f64> = exp.iter().map(|value| value / sum).collect();
        let k = probabilities.len();
        let confidence = probabilities.iter().copied().fold(0.0, f64::max).clamp(0.0, 1.0);
        let concentration = if k < 2 {
            1.0
        } else {
            let entropy: f64 = -probabilities.iter().map(|p| p * p.clamp(1e-12, 1.0).ln()).sum::<f64>();
            (1.0 - entropy / (k as f64).ln()).clamp(0.0, 1.0)
        };
        Answer { kind: question.kind, labels: question.labels.clone(), probabilities, confidence, concentration, truncated }
    }

    /// Indice de la plus forte probabilité (la première en cas d’égalité, comme `argmax`).
    pub(super) fn best(&self) -> usize {
        let mut best = 0;
        for (index, value) in self.probabilities.iter().enumerate() {
            if *value > self.probabilities[best] {
                best = index;
            }
        }
        best
    }

    pub(super) fn expected_level(&self) -> f64 {
        self.probabilities.iter().enumerate().map(|(index, p)| index as f64 * p).sum()
    }

    pub(super) fn to_json(&self) -> Value {
        let confidence = round4(self.confidence);
        match self.kind {
            Kind::Choice => {
                let probabilities: Map<String, Value> =
                    self.labels.iter().zip(&self.probabilities).map(|(label, p)| (label.clone(), json!(round4(*p)))).collect();
                json!({ "type": "choice", "choice": self.labels[self.best()], "confidence": confidence, "probabilities": probabilities })
            }
            Kind::Score => json!({
                "type": "score",
                "score": round4(self.expected_level()),
                "level": self.best(),
                "confidence": confidence,
                "probabilities": self.probabilities.iter().map(|p| round4(*p)).collect::<Vec<_>>(),
            }),
            Kind::YesNo => {
                let yes = self.probabilities[1];
                json!({ "type": "yesno", "answer": yes >= 0.5, "probability": round4(yes), "confidence": confidence })
            }
        }
    }
}

pub(super) fn result_json(request: &Request, answers: &[(String, Answer)]) -> Value {
    let truncated = answers.iter().any(|(_, answer)| answer.truncated);
    if request.single {
        let mut value = answers[0].1.to_json();
        if let Some(map) = value.as_object_mut() {
            map.remove("type");
            map.insert("truncated".into(), json!(truncated));
        }
        return value;
    }
    let answers: Map<String, Value> = answers.iter().map(|(id, answer)| (id.clone(), answer.to_json())).collect();
    json!({ "answers": answers, "truncated": truncated })
}
