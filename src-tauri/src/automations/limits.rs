//! Combien de temps au plus dure ce qu’un passage entreprend.

use crate::kernel::space::Space;
use std::time::Duration;
use super::definition::Step;

/// Attente de la notification d’une étape (comme `alfred notify`) et d’un appel unique au modèle (deux essais de
/// 3 minutes, et le modèle de l’agent en relais).
pub(super) const NOTIFY_WAIT: Duration = Duration::from_secs(10);
pub(super) const ONE_SHOT_WAIT: Duration = Duration::from_secs(10 * 60);

/// Limite d’un appel de fonction ou de script, telle que le cœur l’applique déjà.
pub(super) fn function_limit(space: &Space, reference: &str) -> Duration {
    // Script gardé d’un agent (Code Mode) : départ, puis quinze minutes au plus, accords compris.
    if crate::agents::api::parse(reference).is_some() {
        return Duration::from_secs(17 * 60);
    }
    let runtime = reference.split_once('/').and_then(|(module, id)| {
        space.module(module).ok().and_then(|manifest| manifest.functions.iter().find(|function| function.id == id).map(|function| function.runtime))
    });
    match runtime {
        // Le premier appel peut installer ses paquets (quinze minutes au plus).
        Some(crate::space::api::Runtime::Python) => Duration::from_secs(15 * 60) + crate::functions::api::TIMEOUT,
        // Une fonction TypeScript : la page a trois minutes pour répondre.
        _ => Duration::from_secs(180),
    }
}

/// Limite d’une étape.
pub(super) fn step_limit(space: &Space, step: &Step) -> Duration {
    if let Some(ask) = &step.ask {
        Duration::from_secs(u64::from(ask.max_minutes) * 60)
    } else if step.capability.is_some() {
        ONE_SHOT_WAIT
    } else {
        function_limit(space, &step.function)
    }
}
