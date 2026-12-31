//! Le temps d’éveil du poste (AP-185) : il avance quand le poste travaille, pas pendant sa veille. Une échéance
//! comptée ainsi ne coupe rien au réveil d’une nuit, et arrive quand même après assez de temps éveillé.

pub use super::adapters::awake::now;
