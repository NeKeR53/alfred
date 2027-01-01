//! Les fichiers d’une question : présents, sinon l’agent l’apprend tout de suite.


use super::question;
use crate::kernel::error::AppResult;
use crate::kernel::state::AppState;



use super::{Question, viewer};

/// Les images (AP-57) et les fichiers à montrer : présents, sinon l’agent l’apprend tout de suite. L’image d’une maquette
/// se valide par « Valider » : son accord ouvre `place_page`. Un autre bouton (« Envoyer » une capture) garde son sens.
pub(super) fn check_files(state: &AppState, question: &mut Question) -> AppResult<()> {
    for show in question.items.iter_mut().filter_map(|item| item.show.as_mut()) {
        if let Some(file) = &mut show.file {
            let (path, size) = state.port::<dyn crate::agents::api::Sessions>().file_to_show(&file.path)?;
            (file.path, file.size) = (path.to_string_lossy().into_owned(), Some(size));
            viewer::warm(state.port(), file);
        }
        let Some(image) = &show.image else { continue };
        let path = state.port::<dyn crate::agents::api::Sessions>().image_to_show(image)?;
        show.image = Some(path.to_string_lossy().into_owned());
        let Some(title) = state.port::<dyn crate::studio::api::Mockups>().title_of_image(state, &path)? else { continue };
        let validates = |label: &str| label.to_lowercase().starts_with("valid") || label == crate::kernel::i18n::tr("Valider");
        if show.action.as_ref().is_none_or(|action| validates(&action.label)) {
            let label = show.action.take().map(|action| action.label).unwrap_or_else(|| crate::kernel::i18n::tr("Valider"));
            show.action = Some(question::ShowAction { label, irreversible: false, done: None });
            show.mockup = Some(title);
        }
    }
    Ok(())
}
