//! Une décision apprise telle qu’elle se définit : qui la tient, sa question, ses choix.

use serde::Serialize;

use super::model::Asked;
use super::vega::Question;

/// Qui définit une décision. Seul Alfred en définit aujourd’hui ; un module (`module.json`) ou un agent en créera
/// plus tard, avec le même stockage et le même service.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Owner {
    Alfred,
}

/// Une décision apprise : sa question et ses choix du moment.
#[derive(Clone, Debug, PartialEq)]
pub struct Definition {
    pub id: String,
    pub owner: Owner,
    /// La question, en une phrase, montrée aux agents.
    pub title: String,
    /// La consigne lue par le modèle.
    pub instructions: String,
    /// (identifiant, nom montré, texte lu par le modèle).
    pub choices: Vec<(String, String, String)>,
    /// Le choix qui n’agit pas : s’y tromper ne coûte qu’un tour d’agent.
    pub rest: &'static str,
}

impl Definition {
    pub fn labels(&self) -> Vec<String> {
        self.choices.iter().map(|(id, _, _)| id.clone()).collect()
    }

    pub fn asked(&self) -> Asked {
        let options: Vec<(String, String)> = self.choices.iter().map(|(id, _, text)| (id.clone(), text.clone())).collect();
        Asked::of(&Question::choice(&self.instructions, &options))
    }
}
