//! Ce que le protocole de la grande vue a le droit de donner : le contenu ouvert, et d’aucun autre.

use super::{pill, shared, viewer};

/// Le chemin d’un contenu ouvert en grand, et d’aucun autre.
pub(super) fn shown_path(question: &str, item: &str) -> Option<std::path::PathBuf> {
    let pill = pill();
    let (shown, _) = pill.preview.as_ref().filter(|(shown, _)| shown == question)?;
    let (_, item) = pill.question(shown).ok()?.item(item)?;
    viewer::path_of(item.show.as_ref()?).map(std::path::PathBuf::from)
}

/// Ce que répond le protocole de la grande vue.
pub(super) fn served(query: &str, range: Option<&str>) -> viewer::Served {
    let Some(state) = shared() else { return viewer::refused(404) };
    viewer::respond(&*state.port::<dyn crate::documents::api::Showing>(), query, range, shown_path)
}
