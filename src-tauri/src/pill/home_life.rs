//! La vie d’Alfred dans la barre des tâches (AP-126) : le réglage, la relecture de la barre et ce qui en suit. La place
//! elle-même se calcule dans `home.rs`.
//!
//! - Rien ne tourne quand le réglage est « Près de l’heure ». Sinon, une seule ronde relit la barre : tout de suite quand
//!   elle change, toutes les deux secondes au plus sinon, plus rarement quand personne n’est devant l’écran.
//! - La lecture des boutons peut se bloquer dans Windows : elle a son fil et un délai, jamais deux à la fois.
//! - Un seul Alfred à la fois : son icône près de l’heure part quand il est dans la barre, et revient au repli.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::Value;

use super::adapters::journal;
use super::adapters::screen::Screen;
use super::home::{self, Away, Bar, Follower, Lives, Spot};
use super::stage::{self, Glance};
use crate::kernel::state::AppState;

/// Où vit Alfred : `clock`, près de l’heure (par défaut), ou `bar`, avec les applications. Windows seulement.
pub const SETTING: &str = "background.home";
const IN_BAR: &str = "bar";
const BY_THE_CLOCK: &str = "clock";

static WANTED: AtomicBool = AtomicBool::new(false);
static RUNNING: AtomicBool = AtomicBool::new(false);
/// Agents que la page met en ligne ; inconnu tant qu’elle ne l’a pas dit.
static AGENTS: AtomicUsize = AtomicUsize::new(UNKNOWN);
const UNKNOWN: usize = usize::MAX;
static FOLLOWER: Mutex<Follower> = Mutex::new(Follower::new());

fn follower() -> std::sync::MutexGuard<'static, Follower> {
    FOLLOWER.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Applique la valeur enregistrée : absente, inconnue ou hors de Windows, près de l’heure.
pub fn apply_setting(value: Option<&Value>) {
    WANTED.store(cfg!(windows) && value.and_then(Value::as_str) == Some(IN_BAR), Ordering::Relaxed);
}

/// Le réglage en cours ; `None` : ce système n’a pas ce choix.
pub fn setting() -> Option<&'static str> {
    cfg!(windows).then(|| if WANTED.load(Ordering::Relaxed) { IN_BAR } else { BY_THE_CLOCK })
}

/// Sa place dans la barre, s’il y vit en ce moment.
pub fn spot() -> Option<Spot> {
    WANTED.load(Ordering::Relaxed).then(|| follower().spot()).flatten()
}

/// La page dit combien d’agents elle met en ligne : ils ont tous leur place.
pub fn set_agents(count: usize) {
    AGENTS.store(count, Ordering::Relaxed);
}

/// Deux clics de suite sur son visage ouvrent Alfred, comme sur son icône.
pub fn pressed_twice() -> bool {
    const DOUBLE: Duration = Duration::from_millis(500);
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let twice = last.take().is_some_and(|at| at.elapsed() < DOUBLE);
    if !twice {
        *last = Some(Instant::now());
    }
    twice && spot().is_some()
}

/// Le réglage a changé, ou Alfred démarre.
pub fn start(screen: &Screen) {
    if !WANTED.load(Ordering::Relaxed) || RUNNING.swap(true, Ordering::Relaxed) {
        return;
    }
    let screen = screen.clone();
    super::background(async move { live(screen).await });
}

/// Un tour de ronde.
const TURN: Duration = Duration::from_millis(500);
/// Personne devant l’écran.
const ALONE: Duration = Duration::from_secs(60);
/// La barre s’anime : elle se relit jusqu’à ce qu’elle soit posée.
const SETTLES: Duration = Duration::from_millis(1200);
/// La page n’a pas dit ses agents : Alfred vient quand même.
const PATIENCE: Duration = Duration::from_secs(8);
/// Une lecture qui dépasse ce délai a échoué.
const DEADLINE: Duration = Duration::from_secs(3);

/// Faut-il relire les boutons ? `idle` : depuis quand personne ne touche l’ordinateur.
fn is_due(changed: Duration, read: Option<Duration>, hesitates: bool, idle: Duration) -> bool {
    let rest = if idle < ALONE { Duration::from_secs(2) } else { Duration::from_secs(10) };
    hesitates || changed < SETTLES || read.is_none_or(|read| read >= rest)
}

async fn live(screen: Screen) {
    let began = Instant::now();
    let (mut last, mut changed, mut read): (Option<(Option<Glance>, usize)>, Instant, Option<Instant>) = (None, began, None);
    let mut icon = Icon::default();
    while WANTED.load(Ordering::Relaxed) {
        let glance = tokio::task::spawn_blocking(stage::glance).await.unwrap_or(None);
        let (agents, idle) = (AGENTS.load(Ordering::Relaxed), stage::idle());
        if last != Some((glance, agents)) {
            (last, changed) = (Some((glance, agents)), Instant::now());
        }
        let known = agents != UNKNOWN || began.elapsed() >= PATIENCE;
        if known && is_due(changed.elapsed(), read.map(|read| read.elapsed()), follower().hesitates(), idle) {
            let agents = if agents == UNKNOWN { 0 } else { agents };
            let (bar, found) = look(glance, agents).await;
            read = Some(Instant::now());
            let held = super::holds_still();
            let (before, now, line) = {
                let mut follower = follower();
                let before = follower.lives();
                let now = follower.follow(bar.as_ref().map(|bar| (bar.screen, bar.at, bar.scale)), found.clone(), held);
                (before, now, follower.log(bar.as_ref(), agents, &found))
            };
            if let Some(line) = line {
                journal::bar_place(&line);
            }
            settle(&screen, now, before != now, &mut icon).await;
        }
        tokio::time::sleep(if idle < ALONE { TURN } else { 4 * TURN }).await;
    }
    *follower() = Follower::new();
    settle(&screen, Lives::Clock, true, &mut icon).await;
    RUNNING.store(false, Ordering::Relaxed);
    // Remis pendant que la ronde finissait.
    start(&screen);
}

/// Lit la barre et cherche sa place. Tout ce qui échoue ici se dit, et ramène Alfred près de l’heure.
async fn look(glance: Option<Glance>, agents: usize) -> (Option<Bar>, Result<Spot, Away>) {
    /// Une lecture bloquée dans Windows garde la place : la suivante n’en ajoute pas une autre.
    static BUSY: AtomicBool = AtomicBool::new(false);
    struct Free;
    impl Drop for Free {
        fn drop(&mut self) {
            BUSY.store(false, Ordering::Relaxed);
        }
    }
    let unread = |why: &str| Err(Away::Unread(why.to_string()));
    let Some(glance) = glance else { return (None, unread("barre des tâches introuvable")) };
    let mut bar = Bar { screen: glance.screen, at: glance.bar, scale: glance.scale, centered: glance.centered, buttons: Vec::new(), clock: None };
    if glance.covered {
        return (Some(bar), Err(Away::Covered));
    }
    if bar.at.height > bar.at.width {
        return (Some(bar), Err(Away::Upright));
    }
    if BUSY.swap(true, Ordering::Relaxed) {
        return (Some(bar), unread("lecture précédente encore en cours"));
    }
    let reading = tokio::task::spawn_blocking(move || {
        let _free = Free;
        stage::buttons()
    });
    let found = match tokio::time::timeout(DEADLINE, reading).await {
        Ok(Ok(Ok((buttons, clock)))) => {
            (bar.buttons, bar.clock) = (buttons, clock);
            home::find(&bar, agents)
        }
        Ok(Ok(Err(why))) => unread(&why),
        Ok(Err(_)) => unread("lecture interrompue"),
        Err(_) => unread("délai dépassé"),
    };
    (Some(bar), found)
}

/// L’icône près de l’heure, telle qu’elle a été laissée.
#[derive(Default)]
struct Icon {
    is_hidden: bool,
}

/// Fait ce que la place demande : la fenêtre, puis l’icône. Jamais un instant sans Alfred.
async fn settle(screen: &Screen, lives: Lives, moved: bool, icon: &mut Icon) {
    let screen = screen.clone();
    let was_hidden = icon.is_hidden;
    let done = tokio::task::spawn_blocking(move || {
        let mut is_hidden = was_hidden;
        let mut show_icon = |shown: bool| {
            if is_hidden == shown {
                let Some(state) = AppState::running() else { return };
                state.port::<dyn crate::kernel::contracts::app::TrayMenu>().show_icon(shown);
                is_hidden = !shown;
            }
        };
        match lives {
            Lives::Bar(_) => {
                if !stage::shown() {
                    stage::show(&screen);
                } else if moved {
                    stage::refresh(&screen);
                }
                if stage::shown() {
                    show_icon(false);
                }
            }
            Lives::Covered => super::rest(),
            Lives::Clock => {
                show_icon(true);
                super::rest();
                if moved && stage::shown() {
                    stage::refresh(&screen);
                }
            }
        }
        is_hidden
    });
    if let Ok(is_hidden) = done.await {
        icon.is_hidden = is_hidden;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn he_lives_by_the_clock_until_asked_and_only_windows_has_the_choice() {
        apply_setting(None);
        assert_eq!(setting(), cfg!(windows).then_some(BY_THE_CLOCK));
        apply_setting(Some(&Value::from(IN_BAR)));
        assert_eq!(setting(), cfg!(windows).then_some(IN_BAR));
        assert_eq!(spot(), None, "aucune barre lue : il n’y est pas");
        apply_setting(Some(&Value::from("ailleurs")));
        assert_eq!(setting(), cfg!(windows).then_some(BY_THE_CLOCK));
    }

    #[test]
    fn the_bar_is_read_when_it_changes_and_seldom_otherwise() {
        let (now, long) = (Duration::ZERO, Duration::from_secs(3600));
        let since = |seconds| Some(Duration::from_secs(seconds));
        assert!(is_due(now, since(0), false, now), "elle vient de changer");
        assert!(is_due(long, None, false, now), "jamais lue");
        assert!(!is_due(long, since(1), false, now));
        assert!(is_due(long, since(1), true, now), "une lecture ratée se vérifie tout de suite");
        assert!(is_due(long, since(2), false, now));
        assert!(!is_due(long, since(2), false, long), "personne devant l’écran");
        assert!(is_due(long, since(10), false, long));
    }
}
