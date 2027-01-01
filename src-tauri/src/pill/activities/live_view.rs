//! Le registre derrière son verrou, et ce qui se lit sans rien changer.

use super::registry::now_ms;
use super::super::limits::SHORT_REPLY;
use std::sync::{Mutex, OnceLock};
use serde_json::Value;
use super::registry::{Registry, Running};

pub(super) fn registry() -> crate::kernel::held::Guard<'static, Registry> {
    registry_lock().lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub(super) fn registry_lock() -> &'static crate::kernel::held::Mutex<Registry> {
    static REGISTRY: OnceLock<crate::kernel::held::Mutex<Registry>> = OnceLock::new();
    REGISTRY.get_or_init(|| crate::kernel::held::Mutex::new("activités", Registry::default()))
}

/// Gel d’essai (copie isolée, AP-185) : le tenir sans le rendre.
pub(crate) fn freeze() -> ! {
    let _registry = registry_lock().lock();
    crate::kernel::liveness::forever()
}

/// Pris, et d’où (gardien des verrous, AP-185) ? Sans l’attendre.
pub(crate) fn taken() -> Option<crate::kernel::held::Taken> {
    registry_lock().taken()
}

/// La vue des activités, comme `pill.activities.state` : lue aussi par le panneau d’un agent (`roster.panel`).
pub(crate) fn view_value() -> Value {
    serde_json::to_value(registry().view()).unwrap_or(Value::Null)
}

pub(crate) fn running() -> Running {
    registry().running()
}

/// Dernière tâche confiée par chaque coordinatrice (millisecondes).
pub(super) fn entrusted_at() -> &'static Mutex<std::collections::HashMap<String, i64>> {
    static ENTRUSTED: OnceLock<Mutex<std::collections::HashMap<String, i64>>> = OnceLock::new();
    ENTRUSTED.get_or_init(Default::default)
}

/// `coordinator` vient de confier ou de relancer une tâche.
pub fn entrusted(coordinator: &str) {
    if let Ok(mut entrusted) = entrusted_at().lock() {
        entrusted.insert(coordinator.to_string(), now_ms());
    }
    super::work_entrusted(coordinator);
}

/// « C’est confié à Mails » : la fin courte d’un tour commencé à `since` qui a confié le travail. L’utilisateur attend le
/// résultat, pas cette annonce (AP-58) : elle ne se montre ni ne se dit. Une vraie réponse, longue, se garde.
pub fn only_entrusts(conversation: &str, since: i64, text: &str) -> bool {
    is_brief(text) && entrusted_at().lock().is_ok_and(|entrusted| entrusted.get(conversation).is_some_and(|at| *at >= since))
}

/// « Je cherche, je vous réponds dès que c’est prêt » : la fin courte d’un tour pendant qu’un sous-agent travaille encore
/// (`working`). Elle se montre ; la voix attend le résultat (AP-134).
pub fn only_waits(text: &str, working: bool) -> bool {
    working && is_brief(text)
}

pub(super) fn is_brief(text: &str) -> bool {
    let text = text.trim();
    text.chars().count() <= SHORT_REPLY && !text.contains('\n') && !text.ends_with('?')
}
