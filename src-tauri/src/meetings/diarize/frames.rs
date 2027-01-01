//! Les mesures du son que la séparation découpe : fenêtres, pas, tranches et images.

pub(super) const WINDOW: f64 = 10.0;

pub const WINDOW_SAMPLES: usize = 160_000;

/// Pas des fenêtres : 2 s, pour des changements de locuteur précis à la seconde près (pyannote en prend 1 s ; 5 s
/// collait les tours sur une grille de 5 s).
pub(super) const STEP: f64 = 2.0;

/// Son traité par demande au processus.
pub(super) const SPAN: f64 = 120.0;

/// Parole seule nécessaire pour une empreinte.
pub(super) const MIN_EXCLUSIVE: f32 = 1.0;

pub const FRAME_SAMPLES: usize = 270;
