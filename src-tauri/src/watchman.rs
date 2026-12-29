//! Le gardien des verrous (AP-185, `docs/agents-et-pastille.md`) : un verrou tenu trop longtemps se voit et se lève.
//!
//! Un fil du système, hors de tokio, essaie toutes les cinq secondes les verrous dont tout dépend, sans jamais les
//! attendre. À 30 s tenu : le journal technique nomme le fichier et la ligne. À 60 s : l’utilisateur est prévenu par
//! une notification du système, sans passer par la pastille ni par la page, puis Alfred redémarre si [`RESTART`].
//! Il faut aussi plusieurs essais ratés de suite, sur la même prise : un Mac lent, une veille ou un réveil ne sont pas
//! un gel. La veille ne compte pas (`awake.rs`). Pas de panique pour s’en sortir : en version livrée, elle ferme
//! Alfred. En copie d’essai seulement, [`TRIAL_ENV`] provoque un vrai gel.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::held::Taken;
use crate::state::AppState;

/// Redémarrer Alfred quand il est bloqué (l’utilisateur a dit oui). Éteint, il est seulement prévenu.
pub const RESTART: bool = true;
const EVERY: Duration = Duration::from_secs(5);
const LOGGED: Duration = Duration::from_secs(30);
const STUCK: Duration = Duration::from_secs(60);
/// Essais ratés de suite qu’il faut en plus du temps.
const LOGGED_PROBES: u32 = 6;
const STUCK_PROBES: u32 = 12;
/// Ce qu’un redémarrage attend au plus : la notification, puis l’arrêt des programmes.
const LAST_WORDS: Duration = Duration::from_secs(5);
/// Essais en copie isolée : un fichier qui nomme le verrou à tenir (`pastille`, `base`, `activites`, `reunions`).
const TRIAL_ENV: &str = "ALFRED_TEST_FREEZE";
/// Essais en copie isolée : un son inventé à la place du micro, qui ne s’ouvre pas.
const TRIAL_SOUND_ENV: &str = "ALFRED_TEST_SOUND";
/// Redémarrages au plus par heure : pas de boucle.
const PER_HOUR: usize = 2;
/// Un enregistrement qui n’a rien reçu depuis ce temps n’avance plus.
const RECORDING_ALIVE: Duration = Duration::from_secs(10);
const FILE: &str = "restarts.json";

/// Dernier son reçu d’une réunion ou d’une dictée, en millisecondes d’éveil. Sans verrou.
static HEARD: AtomicU64 = AtomicU64::new(0);

/// Copie d’essai au son inventé ([`TRIAL_SOUND_ENV`]).
static TRIAL_SOUND: AtomicBool = AtomicBool::new(false);

/// Une réunion ou une dictée vient de recevoir du son.
pub fn recording_beat() {
    HEARD.store(crate::awake::now().as_millis() as u64, Ordering::Relaxed);
}

fn recording(now: Duration) -> bool {
    let heard = HEARD.load(Ordering::Relaxed);
    heard != 0 && now.checked_sub(Duration::from_millis(heard)).is_some_and(|silent| silent < RECORDING_ALIVE)
}

/// Un verrou tenu depuis trop longtemps.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Held {
    name: &'static str,
    place: String,
    seconds: u64,
}

impl Held {
    fn line(&self) -> String {
        format!("Verrou « {} » tenu depuis {} s par {}", self.name, self.seconds, self.place)
    }
}

/// Une prise suivie : laquelle, depuis quand, combien de fois trouvée ainsi de suite, et déjà notée.
struct Seen {
    turn: u64,
    since: Duration,
    probes: u32,
    logged: bool,
}

/// Ce que le gardien voit d’un passage à l’autre.
#[derive(Default)]
struct Watch {
    seen: HashMap<&'static str, Seen>,
}

impl Watch {
    /// Les verrous bloqués (60 s). `log` reçoit ceux qui passent 30 s, une fois chacun. Rendu entre deux essais, même
    /// repris aussitôt, le compte repart.
    fn look(&mut self, now: Duration, taken: &[Taken], mut log: impl FnMut(&str)) -> Vec<Held> {
        self.seen.retain(|name, seen| taken.iter().any(|taken| taken.name == *name && taken.turn == seen.turn));
        let mut stuck = Vec::new();
        for lock in taken {
            let seen = self.seen.entry(lock.name).or_insert(Seen { turn: lock.turn, since: now, probes: 0, logged: false });
            seen.probes = seen.probes.saturating_add(1);
            let age = now.saturating_sub(seen.since);
            let held = Held {
                name: lock.name,
                place: lock.place.map_or_else(|| "?".to_string(), |place| format!("{}:{}", place.file(), place.line())),
                seconds: age.as_secs(),
            };
            if age >= LOGGED && seen.probes >= LOGGED_PROBES && !seen.logged {
                seen.logged = true;
                log(&held.line());
            }
            if age >= STUCK && seen.probes >= STUCK_PROBES {
                stuck.push(held);
            }
        }
        stuck
    }
}

/// Les redémarrages faits, et ce qui était en cours au dernier.
#[derive(Default, Serialize, Deserialize)]
struct Restarts {
    /// Heures (secondes depuis 1970) des redémarrages de la dernière heure.
    at: Vec<u64>,
    /// À dire au retour : les automatisations qui étaient en cours.
    #[serde(default)]
    resume: Option<Vec<String>>,
}

impl Restarts {
    fn read(file: &Path) -> Self {
        std::fs::read(file).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
    }

    fn write(&self, file: &Path) -> std::io::Result<()> {
        std::fs::write(file, serde_json::to_vec(self)?)
    }
}

/// Ce que le gardien fait au système. Un témoin le remplace dans les essais.
trait Effects {
    fn notify(&mut self, title: &str, body: &str);
    /// Les automatisations en cours, à nommer au retour.
    fn running(&mut self) -> Vec<String>;
    fn restart(&mut self);
}

/// Décide quoi faire d’un blocage : une notification ; un redémarrage et un seul, si c’est permis et sans risque.
struct Guard {
    file: PathBuf,
    restart_allowed: bool,
    /// Déjà prévenu de ce blocage.
    told: bool,
    /// Redémarrage demandé : plus rien à décider.
    restarted: bool,
}

impl Guard {
    fn new(file: PathBuf, restart_allowed: bool) -> Self {
        Self { file, restart_allowed, told: false, restarted: false }
    }

    fn act(&mut self, stuck: &[Held], now: Duration, epoch: u64, effects: &mut dyn Effects) {
        if stuck.is_empty() {
            self.told = false;
            return;
        }
        if self.restarted {
            return;
        }
        let title = crate::i18n::tr("Alfred est bloqué.");
        let mut history = Restarts::read(&self.file);
        history.at.retain(|at| epoch.saturating_sub(*at) < 3600);
        let may = self.restart_allowed && history.at.len() < PER_HOUR;
        // Un enregistrement qui avance encore ne se coupe pas : on réessaiera quand il se taira.
        if recording(now) {
            if !std::mem::replace(&mut self.told, true) {
                let body = if may {
                    crate::i18n::tr("L’enregistrement continue. Alfred redémarrera quand il sera fini.")
                } else {
                    crate::i18n::tr("L’enregistrement continue. Quittez Alfred et rouvrez-le quand il sera fini.")
                };
                effects.notify(&title, &body);
            }
            return;
        }
        // Sans trace écrite, rien ne borne la boucle : pas de redémarrage.
        self.restarted = may && {
            history.at.push(epoch);
            history.resume = Some(effects.running());
            history.write(&self.file).is_ok()
        };
        if self.restarted {
            for held in stuck {
                crate::journal_local::blocked(&format!("{} : Alfred redémarre", held.line()));
            }
            effects.notify(&title, &crate::i18n::tr("Il redémarre pour reprendre."));
            effects.restart();
        } else if !std::mem::replace(&mut self.told, true) {
            effects.notify(&title, &crate::i18n::tr("Relancez-le pour reprendre."));
        }
    }
}

/// Au retour d’un redémarrage : ce qui a repris, à dire une fois.
fn came_back(file: &Path, name_of: impl Fn(&str) -> Option<String>) -> Option<(String, String)> {
    let mut history = Restarts::read(file);
    let resume = history.resume.take()?;
    if let Err(error) = history.write(file) {
        log::warn!("reprise non notée : {error}");
    }
    let names: Vec<String> = resume.iter().filter_map(|id| name_of(id)).collect();
    let body = if names.is_empty() {
        crate::i18n::tr("Les automatisations et les messages reprennent.")
    } else {
        crate::i18n::tr(&format!("Il reprend : {}.", names.join(", ")))
    };
    Some((crate::i18n::tr("Alfred a redémarré après un blocage."), body))
}

struct Desktop {
    app: tauri::AppHandle,
    state: Arc<AppState>,
}

/// Fait `work` sur des fils à part et attend au plus [`LAST_WORDS`] : rien ici ne retient le gardien.
fn bounded(work: Vec<Box<dyn FnOnce() + Send>>) -> bool {
    let (done, ended) = std::sync::mpsc::channel();
    let count = work.len();
    for one in work {
        let done = done.clone();
        std::thread::spawn(move || {
            one();
            let _ = done.send(());
        });
    }
    let deadline = std::time::Instant::now() + LAST_WORDS;
    (0..count).all(|_| ended.recv_timeout(deadline.saturating_duration_since(std::time::Instant::now())).is_ok())
}

/// Les arguments du redémarrage : sans grande fenêtre.
fn hide(args: &mut Vec<std::ffi::OsString>) {
    if !crate::background::starts_hidden(args.iter()) {
        args.push(crate::background::HIDDEN_FLAG.into());
    }
}

impl Effects for Desktop {
    fn notify(&mut self, title: &str, body: &str) {
        let identifier = tauri::Manager::config(&self.app).identifier.clone();
        let (title, body) = (title.to_string(), body.to_string());
        let sent = bounded(vec![Box::new(move || {
            if let Err(error) = crate::system_notifications::show_now(&identifier, &title, &body) {
                log::warn!("blocage non notifié : {}", error.message);
            }
        })]);
        if !sent {
            log::warn!("blocage : la notification du système n’est pas partie à temps");
        }
    }

    fn running(&mut self) -> Vec<String> {
        crate::automations::running_ids()
    }

    /// Ni par la boucle de la fenêtre ni par sa fin normale : le fil principal attend peut-être le verrou bloqué.
    fn restart(&mut self) {
        let app = self.app.clone();
        let state = self.state.clone();
        // Comme à une fermeture : écoutes, agents et Python s’arrêtent. L’un bloqué ne retient pas les autres.
        bounded(vec![
            Box::new(move || crate::automations::shutdown(&state)),
            Box::new(crate::agents::shutdown),
            Box::new(|| {
                crate::python::kernel::kernels().stop_all("Alfred redémarre.");
            }),
        ]);
        tauri_plugin_single_instance::destroy(&app);
        let mut env = tauri::Manager::env(&app);
        hide(&mut env.args_os);
        #[cfg(target_os = "macos")]
        if relaunch(&env.args_os) {
            std::process::exit(0);
        }
        tauri::process::restart(&env);
    }
}

/// Relance par macOS, comme le fait Tauri, mais sans passer devant (`-g`) : l’utilisateur regarde peut-être une vidéo.
#[cfg(target_os = "macos")]
fn relaunch(args: &[std::ffi::OsString]) -> bool {
    let Ok(program) = std::env::current_exe() else { return false };
    let Some(bundle) = program.ancestors().find(|folder| folder.extension().is_some_and(|extension| extension == "app")) else { return false };
    std::process::Command::new("/usr/bin/open")
        .args(["-g", "-n"])
        .arg(bundle)
        .arg("--args")
        .args(args.iter().skip(1))
        .stdin(std::process::Stdio::null())
        .output()
        .is_ok_and(|output| output.status.success())
}

/// Le fichier de gel d’essai, pour une copie d’essai seulement : jamais sous l’identifiant de l’utilisateur.
fn trial_file(identifier: &str, value: Option<std::ffi::OsString>) -> Option<PathBuf> {
    // En morceaux : la copie d’essai remplace l’identifiant partout dans le programme, cette comparaison doit rester.
    if identifier.split('.').eq(["app", "alfred", "desktop"]) {
        return None;
    }
    value.filter(|value| !value.is_empty()).map(PathBuf::from)
}

/// Le micro se remplace-t-il par un son inventé ? Jamais dans l’Alfred de l’utilisateur.
pub(crate) fn trial_sound() -> bool {
    TRIAL_SOUND.load(Ordering::Relaxed)
}

/// Ce son inventé : un souffle, dix fois par seconde, jusqu’à l’arrêt.
pub(crate) fn invented_sound(rate: u32, mut push: impl FnMut(&[f32]) + Send + 'static) -> (std::sync::mpsc::Sender<()>, std::thread::JoinHandle<()>) {
    let (stop, stopped) = std::sync::mpsc::channel::<()>();
    let chunk: Vec<f32> = (0..rate / 10).map(|at| if at % 80 < 40 { 0.01 } else { -0.01 }).collect();
    let thread = std::thread::spawn(move || {
        while stopped.recv_timeout(Duration::from_millis(100)) == Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
            push(&chunk);
        }
    });
    (stop, thread)
}

/// Une dictée d’essai de `seconds` : la prise de son d’une vraie dictée, au son inventé.
fn dictate(seconds: u64) {
    use crate::voice::capture::AudioSource;
    let (events, _) = tokio::sync::broadcast::channel(8);
    let sink = crate::voice::capture::CaptureSink::at(events, crate::voice::audio::SAMPLE_RATE);
    match crate::voice::capture::CpalSource.start(sink) {
        Ok(capture) => {
            log::warn!("dictée d’essai commencée");
            std::thread::sleep(Duration::from_secs(seconds));
            capture.stop();
            log::warn!("dictée d’essai finie");
        }
        Err(error) => log::warn!("dictée d’essai : {error}"),
    }
}

/// Le verrou que le fichier demande, une fois : il est effacé avant le gel, pour ne pas regeler au retour.
fn asked(file: &Path) -> Option<String> {
    let text = std::fs::read_to_string(file).ok()?;
    std::fs::remove_file(file).ok()?;
    Some(text.trim().to_string())
}

/// Prend le verrou et ne le rend jamais, comme le défaut d’AP-184.
fn freeze(name: &str, state: &AppState) {
    match name {
        "pastille" => crate::pill::freeze(),
        "base" => {
            let _db = state.app_db.lock();
            forever();
        }
        "activites" => crate::pill::activities::freeze(),
        "reunions" => crate::meetings::freeze(),
        "dictee" if trial_sound() => dictate(90),
        other => log::warn!("gel d’essai inconnu : {other}"),
    }
}

/// Endort le fil pour toujours : ce qu’il tient ne sera pas rendu.
pub(crate) fn forever() -> ! {
    loop {
        std::thread::park();
    }
}

fn watch_trial(app: &tauri::AppHandle, state: &Arc<AppState>) {
    let identifier = &tauri::Manager::config(app).identifier;
    TRIAL_SOUND.store(trial_file(identifier, std::env::var_os(TRIAL_SOUND_ENV)).is_some(), Ordering::Relaxed);
    let Some(file) = trial_file(identifier, std::env::var_os(TRIAL_ENV)) else { return };
    let state = state.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(1));
        if let Some(name) = asked(&file) {
            log::error!("gel d’essai : {name}");
            let state = state.clone();
            std::thread::spawn(move || freeze(&name, &state));
        }
    });
}

fn taken(state: &AppState) -> Vec<Taken> {
    [crate::pill::taken(), state.app_db.taken(), crate::pill::activities::taken(), crate::meetings::taken()].into_iter().flatten().collect()
}

/// Lance le gardien ; appelé une fois au démarrage.
pub fn start(app: tauri::AppHandle, state: Arc<AppState>, data_dir: &Path) {
    let file = data_dir.join(FILE);
    watch_trial(&app, &state);
    let spawned = std::thread::Builder::new().name("gardien".to_string()).spawn(move || {
        let mut effects = Desktop { app, state: state.clone() };
        let mut guard = Guard::new(file.clone(), RESTART);
        let mut watch = Watch::default();
        let mut back = false;
        loop {
            std::thread::sleep(EVERY);
            let now = crate::awake::now();
            let stuck = watch.look(now, &taken(&state), crate::journal_local::blocked);
            let epoch = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_secs());
            guard.act(&stuck, now, epoch, &mut effects);
            // Au retour d’un redémarrage, une fois l’espace rouvert et la base libre.
            if !back && state.try_space().is_some() && state.app_db.taken().is_none() {
                back = true;
                if let Some((title, body)) = came_back(&file, |id| crate::automations::name_of(&state, id)) {
                    effects.notify(&title, &body);
                }
            }
        }
    });
    if let Err(error) = spawned {
        log::error!("gardien des verrous non lancé : {error}");
    }
}

#[cfg(test)]
#[path = "watchman_tests.rs"]
mod tests;
