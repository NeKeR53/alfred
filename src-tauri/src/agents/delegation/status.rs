//! Les statuts d’une tâche, ses limites de texte et les raisons d’arrêt.

pub(super) const SUMMARY_CHARS: usize = 600;

pub(super) const REPORT_PAGE: usize = 4000;

/// Réponse d’un délégué jointe à son rapport (AP-54) : dix mails y tiennent ; au-delà, `read_report`.
pub(super) const ANSWER_CHARS: usize = 8000;

pub(super) const STATUSES: &[&str] = &["success", "partial", "failed", "needs_information", "cancelled"];

/// Reprises automatiques d’une tâche interrompue ; à l’interruption suivante, elle passe en échec.
pub(super) const MAX_RESUMES: i64 = 2;

pub(super) const CLOSED_REASON: &str =
    "Interrompue : la session du délégué s’est fermée avant son rapport (interface rechargée ou CLI arrêté).";

pub(super) const STOPPED_REASON: &str = "Interrompue : Alfred s’est arrêté pendant la tâche.";

pub(super) const STOPPED_BY_COORDINATOR: &str = "Arrêtée par la coordinatrice.";

/// Statuts d’une tâche qui travaille ou va travailler.
pub(super) const WORKING: &[&str] = &["waiting", "ready", "running", "interrupted"];

pub(super) const ENDED_WITH_PASSAGE: &str = "Arrêtée à la fin du passage de l’automatisation.";

pub(super) const ENDED_WITH_DELEGATE: &str = "Arrêtée à la fin de la tâche du délégué qui l’a confiée.";

/// Début de `passage` pour les tâches qu’un délégué confie : elles vivent le temps de sa propre tâche.
pub(super) const BY_DELEGATE: &str = "tache:";
