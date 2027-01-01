//! Ce qui retient les nouvelles : tant qu’il est occupé, elles attendent, puis sortent sans clic.





use std::sync::Mutex;
use std::time::{Duration, Instant};


use super::{pill, stage, Phase};
use crate::kernel::state::AppState;

/// Ni souris ni clavier depuis ce temps : il n’est pas devant l’écran. Lire sans bouger ne compte pas comme une absence.
pub(super) const AWAY: Duration = Duration::from_secs(12);

/// Le temps qu’une information a passé sous ses yeux, `step` plus tard. `held` : le pointeur est dessus, ou la voix la
/// dit. `away` : il n’est pas là.
pub(super) fn counted(seen: u64, step: u64, held: bool, away: bool) -> u64 {
    if held || away { seen } else { seen + step }
}

/// L’information affichée s’en va-t-elle ? Vue `seen` sur les `wait` qu’il lui faut, là depuis `age`. La voix qui la lit
/// (`voiced`) la garde jusqu’à sa fin.
pub(super) fn leaves(seen: u64, wait: u64, age: Duration, voiced: bool) -> bool {
    !voiced && (seen >= wait || age >= LONGEST)
}

/// Un appel, une réunion écoutée ou un plein écran : une nouvelle attend la fin, sans se perdre.
pub(super) async fn may_come() -> bool {
    !super::ties::in_call().await
        && !crate::kernel::state::AppState::running().is_some_and(|state| state.port::<dyn crate::meetings::api::Recording>().recording())
        && !tokio::task::spawn_blocking(stage::full_screen).await.unwrap_or(false)
}

/// Fait sortir ce qui attend, sans clic : une seule tâche, tant qu’il reste une nouvelle à montrer.
pub(super) fn release(state: &AppState, publish: fn(&AppState, bool)) {
    static RUNNING: Mutex<bool> = Mutex::new(false);
    let running = || RUNNING.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if !pill().has_news() {
        return;
    }
    // Sans fenêtre (tests), rien n’occupe l’écran.
    if super::APP.get().is_none() {
        if pill().next_report() {
            publish(state, false);
        }
        return;
    }
    if std::mem::replace(&mut *running(), true) {
        return;
    }
    super::background(async move {
        let mut behind = None;
        let mut unseen = 0;
        loop {
            let Some(state) = super::shared() else { break };
            let free = may_come().await;
            let changed = pill().let_news(free, stage::pointed_at(), Instant::now(), &mut behind);
            // La fenêtre n’a pas pu se poser (barre illisible) : elle se redemande.
            unseen = if !stage::shown() && matches!(pill().phase, Phase::Report { .. }) { unseen + 1 } else { 0 };
            if changed || unseen > 0 && unseen % 5 == 0 {
                publish(&state, false);
            }
            {
                // Sous le verrou : une nouvelle arrivée ici est vue, ou relance la tâche.
                let mut running = running();
                let pill = pill();
                if pill.reports.is_empty() && (stage::shown() || !pill.has_news()) {
                    *running = false;
                    return;
                }
            }
            tokio::time::sleep(TICK).await;
        }
        *running() = false;
    });
}

pub(super) const TICK: Duration = Duration::from_secs(1);

/// Vue ou non, une information ne reste pas affichée plus longtemps après son apparition (AP-157).
pub(super) const LONGEST: Duration = Duration::from_secs(30);
