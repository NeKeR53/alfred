//! La grande pile des analyses de code.

/// Pile du fil qui analyse du code : réservée, prise en mémoire seulement si l’analyse descend.
const DEEP_STACK: usize = 256 * 1024 * 1024;

/// Analyse du code sur une grande pile. L’analyseur descend d’un cran par niveau du code, et une longue addition compte un
/// niveau par terme : une librairie minifiée ou un texte construit par `+` débordait la pile, ce qui ferme Alfred sans
/// message.
pub(crate) fn on_a_deep_stack<T: Send>(work: impl FnOnce() -> T + Send) -> T {
    std::thread::scope(|scope| {
        let reading = std::thread::Builder::new().name("lecture-du-code".into()).stack_size(DEEP_STACK).spawn_scoped(scope, work);
        reading.expect("un fil pour lire le code").join().unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    })
}
