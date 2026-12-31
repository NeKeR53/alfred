//! La lecture d’un fichier dans un processus à part : un fichier abîmé ne ferme pas Alfred.

use crate::kernel::error::AppResult;

#[cfg(not(test))]
pub(in crate::documents) use crate::platform::isolated::Failure;

/// Relance Alfred avec `flag`, lui écrit `input` et attend sa réponse, `wait` au plus.
#[cfg(not(test))]
pub(in crate::documents) fn read(flag: &str, input: Vec<u8>, wait: std::time::Duration) -> Result<Vec<u8>, Failure> {
    crate::platform::isolated::read(flag, input, wait)
}

/// Côté processus : lit la demande, la traite par `work`, écrit la réponse et rend le code de sortie.
pub(in crate::documents) fn serve(work: impl FnOnce(Vec<u8>) -> AppResult<Vec<u8>>) -> i32 {
    use crate::platform::isolated;
    isolated::end_on_panic();
    isolated::answer(isolated::request().and_then(work))
}
