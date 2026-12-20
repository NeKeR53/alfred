//! Micro de réunion (AP-13, `docs/agents-et-pastille.md`) : dans l’app de réunion, le micro choisi est un micro
//! virtuel (BlackHole sous macOS, VB-Cable sous Windows). Alfred y envoie le vrai micro de l’utilisateur en continu, et
//! sa propre voix quand il répond en réunion (le processus de la voix ouvre une seconde sortie sur ce micro, `route`).
//! Le système mélange les deux flux : le micro de l’utilisateur ne s’arrête jamais pendant la voix d’Alfred.
//!
//! - **Détection** : la sortie dont le nom porte « BlackHole » (macOS) ou « CABLE Input » (Windows).
//! - **Pont** : un fil audio à part ; entrée par défaut → micro virtuel, mono recopié sur chaque canal, tampon de
//!   [`MAX_BUFFER_MS`] au plus (le plus ancien part), conversion de fréquence au fil de l’eau.
//! - **Garde** : une entrée par défaut qui est elle-même le micro virtuel ferait une boucle : refusée.
//! - **Panne** : flux en erreur ou micro virtuel disparu : état « en panne », événement `voice:meetingMic` (la coquille
//!   le notifie), nouvel essai toutes les [`RETRY`].
//!
//! Le réglage (`voice.meetingMic`, éteint par défaut) est lu une fois au démarrage, puis tenu en mémoire.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc as std_mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use serde::Serialize;
use serde_json::{json, Value};

use crate::error::{AppError, AppResult};
use crate::state::AppState;

/// Réglage gardé dans la base d’Alfred : `{ "enabled": bool }`.
pub const SETTING: &str = "voice.meetingMic";
/// Événement vers la coquille : l’état du micro de réunion a changé.
pub const EVENT: &str = "voice:meetingMic";
/// Tampon du pont au plus : au-delà, le plus ancien son part (faible latence côté réunion).
pub const MAX_BUFFER_MS: u32 = 60;
/// Entre deux vérifications du pont (micro virtuel présent, flux vivants, nouvel essai après une panne).
pub const RETRY: Duration = Duration::from_secs(3);
/// Un flux qui ne s’ouvre pas dans ce délai est en panne.
const START_TIMEOUT: Duration = Duration::from_secs(8);

/// État du micro de réunion, pour les Réglages, la pastille et la coquille.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "state")]
pub enum Status {
    /// Interrupteur éteint ; `device` : le micro virtuel trouvé, s’il y en a un.
    Off { device: Option<String> },
    /// Aucun micro virtuel : les Réglages disent comment l’installer.
    Missing,
    /// Le vrai micro part dans le micro virtuel.
    Active { device: String, input: String },
    /// La réunion n’entend plus l’utilisateur : pourquoi.
    Failed { device: Option<String>, error: String },
}

impl Status {
    /// Le micro virtuel, s’il est prêt à recevoir la voix d’Alfred.
    pub fn ready_device(&self) -> Option<&str> {
        match self {
            Status::Active { device, .. } => Some(device),
            _ => None,
        }
    }
}

/// Le micro virtuel parmi les sorties : BlackHole (2ch d’abord), puis le câble de VB-Audio (« CABLE Input »).
pub fn find_virtual(names: &[String]) -> Option<String> {
    let lower = |name: &String| name.to_lowercase();
    names
        .iter()
        .find(|name| lower(name).contains("blackhole 2ch"))
        .or_else(|| names.iter().find(|name| lower(name).contains("blackhole")))
        .or_else(|| names.iter().find(|name| lower(name).contains("cable input")))
        .or_else(|| names.iter().find(|name| lower(name).contains("vb-audio")))
        .cloned()
}

/// Ce nom est-il celui d’un micro virtuel (côté entrée comme côté sortie) ?
pub fn is_virtual(name: &str) -> bool {
    let lower = name.to_lowercase();
    lower.contains("blackhole") || lower.contains("cable output") || lower.contains("cable input") || lower.contains("vb-audio")
}

fn name_of(device: &cpal::Device) -> Option<String> {
    device.description().ok().map(|description| description.name().to_string())
}

/// Noms des sorties du système. Lit le système (quelques millisecondes) : hors du fil principal.
pub fn output_names() -> Vec<String> {
    let Ok(devices) = cpal::default_host().output_devices() else { return Vec::new() };
    devices.filter_map(|device| name_of(&device)).collect()
}

/// La sortie de ce nom.
pub fn output_device(name: &str) -> Option<cpal::Device> {
    cpal::default_host().output_devices().ok()?.find(|device| name_of(device).as_deref() == Some(name))
}

// ---------------------------------------------------------------------------------------------------------------
// Le pont
// ---------------------------------------------------------------------------------------------------------------

/// Le son du vrai micro, déjà à la fréquence du micro virtuel, en attente de sortie.
#[derive(Default)]
pub struct Buffer {
    samples: Mutex<VecDeque<f32>>,
}

impl Buffer {
    /// Ajoute ; garde au plus `max` échantillons, les plus récents.
    pub fn push(&self, samples: &[f32], max: usize) {
        let Ok(mut queue) = self.samples.lock() else { return };
        queue.extend(samples.iter().copied());
        let excess = queue.len().saturating_sub(max);
        queue.drain(..excess);
    }

    /// Remplit `out` (entrelacé sur `channels`) ; du silence s’il manque du son.
    pub fn fill<T: cpal::Sample + cpal::FromSample<f32>>(&self, out: &mut [T], channels: usize) {
        let Ok(mut queue) = self.samples.lock() else { return out.fill(T::from_sample(0.0)) };
        for frame in out.chunks_mut(channels.max(1)) {
            frame.fill(T::from_sample(queue.pop_front().unwrap_or(0.0)));
        }
    }
}

/// Une panne de flux qui l’arrête (pas une surcharge passagère).
fn fatal(kind: cpal::ErrorKind) -> bool {
    use cpal::ErrorKind::{DeviceChanged, RealtimeDenied, Xrun};
    !matches!(kind, DeviceChanged | RealtimeDenied | Xrun)
}

/// Le pont ouvert : de quoi l’arrêter, et sa panne s’il en a une.
struct Bridge {
    device: String,
    input: String,
    failed: Arc<Mutex<Option<String>>>,
    stop: std_mpsc::Sender<()>,
}

impl Drop for Bridge {
    fn drop(&mut self) {
        let _ = self.stop.send(());
    }
}

/// Ouvre le pont vers `device`. Bloquant (jusqu’à [`START_TIMEOUT`]) : hors du fil principal.
fn open(device: &str) -> Result<Bridge, String> {
    let failed: Arc<Mutex<Option<String>>> = Arc::default();
    let (ready_tx, ready_rx) = std_mpsc::sync_channel::<Result<String, String>>(1);
    let (stop_tx, stop_rx) = std_mpsc::channel::<()>();
    let name = device.to_string();
    let errors = failed.clone();
    std::thread::Builder::new()
        .name("alfred-meeting-mic".into())
        .spawn(move || {
            let opened = (|| -> Result<(cpal::Stream, cpal::Stream, String), String> {
                let host = cpal::default_host();
                let input = host.default_input_device().ok_or_else(|| crate::i18n::fr("aucun micro").to_string())?;
                let input_name = name_of(&input).unwrap_or_default();
                if is_virtual(&input_name) {
                    return Err(crate::i18n::fr(format!(
                        "le micro par défaut du système est le micro virtuel « {input_name} » : choisissez votre vrai micro dans les réglages du son du système"
                    )));
                }
                let output = output_device(&name).ok_or_else(|| crate::i18n::fr(format!("« {name} » est introuvable")))?;
                let out_config = output.default_output_config().map_err(|error| error.to_string())?;
                let out_rate = out_config.sample_rate();
                let out_channels = usize::from(out_config.channels());
                let buffer = Arc::new(Buffer::default());
                let max = (out_rate * MAX_BUFFER_MS / 1_000) as usize;
                let in_config = input.default_input_config().map_err(|error| error.to_string())?;
                let in_stream = build_input(&input, in_config, out_rate, buffer.clone(), max, errors.clone())?;
                let out_stream = build_output(&output, out_config, out_channels, buffer, errors.clone())?;
                in_stream.play().map_err(|error| error.to_string())?;
                out_stream.play().map_err(|error| error.to_string())?;
                Ok((in_stream, out_stream, input_name))
            })();
            match opened {
                Ok((in_stream, out_stream, input_name)) => {
                    let _ = ready_tx.send(Ok(input_name));
                    let _ = stop_rx.recv();
                    drop(in_stream);
                    drop(out_stream);
                }
                Err(error) => {
                    let _ = ready_tx.send(Err(error));
                }
            }
        })
        .map_err(|error| error.to_string())?;
    match ready_rx.recv_timeout(START_TIMEOUT) {
        Ok(Ok(input)) => Ok(Bridge { device: device.to_string(), input, failed, stop: stop_tx }),
        Ok(Err(error)) => Err(error),
        Err(_) => {
            let _ = stop_tx.send(());
            Err(crate::i18n::fr(format!("le micro ne répond pas après {} s", START_TIMEOUT.as_secs())))
        }
    }
}

fn build_input(
    device: &cpal::Device,
    supported: cpal::SupportedStreamConfig,
    out_rate: u32,
    buffer: Arc<Buffer>,
    max: usize,
    failed: Arc<Mutex<Option<String>>>,
) -> Result<cpal::Stream, String> {
    use cpal::SampleFormat;
    let format = supported.sample_format();
    let config: cpal::StreamConfig = supported.into();
    match format {
        SampleFormat::F32 => input_stream::<f32>(device, &config, out_rate, buffer, max, failed),
        SampleFormat::I16 => input_stream::<i16>(device, &config, out_rate, buffer, max, failed),
        SampleFormat::I32 => input_stream::<i32>(device, &config, out_rate, buffer, max, failed),
        SampleFormat::U16 => input_stream::<u16>(device, &config, out_rate, buffer, max, failed),
        other => return Err(crate::i18n::fr(format!("format d’échantillon non géré : {other}"))),
    }
    .map_err(|error| error.to_string())
}

fn input_stream<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    out_rate: u32,
    buffer: Arc<Buffer>,
    max: usize,
    failed: Arc<Mutex<Option<String>>>,
) -> Result<cpal::Stream, cpal::Error>
where
    T: cpal::SizedSample,
    f32: cpal::FromSample<T>,
{
    let channels = usize::from(config.channels).max(1);
    let mut converter = super::resample::Upsampler::new(config.sample_rate, out_rate);
    let (mut mono, mut converted) = (Vec::new(), Vec::new());
    device.build_input_stream(
        *config,
        move |data: &[T], _: &cpal::InputCallbackInfo| {
            mono.clear();
            mono.extend(data.chunks(channels).map(|frame| frame.iter().map(|s| s.to_sample::<f32>()).sum::<f32>() / channels as f32));
            converted.clear();
            converter.process(&mono, &mut converted);
            buffer.push(&converted, max);
        },
        move |error| {
            if fatal(error.kind()) {
                if let Ok(mut failed) = failed.lock() {
                    failed.get_or_insert_with(|| crate::i18n::fr(format!("le vrai micro s’est arrêté : {error}")));
                }
            }
        },
        None,
    )
}

fn build_output(
    device: &cpal::Device,
    supported: cpal::SupportedStreamConfig,
    channels: usize,
    buffer: Arc<Buffer>,
    failed: Arc<Mutex<Option<String>>>,
) -> Result<cpal::Stream, String> {
    use cpal::SampleFormat;
    let format = supported.sample_format();
    let config: cpal::StreamConfig = supported.into();
    match format {
        SampleFormat::F32 => output_stream::<f32>(device, &config, channels, buffer, failed),
        SampleFormat::I16 => output_stream::<i16>(device, &config, channels, buffer, failed),
        SampleFormat::I32 => output_stream::<i32>(device, &config, channels, buffer, failed),
        SampleFormat::U16 => output_stream::<u16>(device, &config, channels, buffer, failed),
        other => return Err(crate::i18n::fr(format!("format d’échantillon non géré : {other}"))),
    }
    .map_err(|error| error.to_string())
}

fn output_stream<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    channels: usize,
    buffer: Arc<Buffer>,
    failed: Arc<Mutex<Option<String>>>,
) -> Result<cpal::Stream, cpal::Error>
where
    T: cpal::SizedSample + cpal::FromSample<f32>,
{
    device.build_output_stream(
        *config,
        move |out: &mut [T], _: &cpal::OutputCallbackInfo| buffer.fill(out, channels),
        move |error| {
            if fatal(error.kind()) {
                if let Ok(mut failed) = failed.lock() {
                    failed.get_or_insert_with(|| crate::i18n::fr(format!("le micro virtuel s’est arrêté : {error}")));
                }
            }
        },
        None,
    )
}

// ---------------------------------------------------------------------------------------------------------------
// Supervision
// ---------------------------------------------------------------------------------------------------------------

/// Ce que la supervision sait du système à chaque ronde ; un faux dans les tests.
pub trait System: Send + Sync {
    /// Noms des sorties.
    fn outputs(&self) -> Vec<String>;
    /// Ouvre le pont ; rend le nom du vrai micro.
    fn open(&self, device: &str) -> Result<String, String>;
    /// La panne du pont ouvert, s’il en a une.
    fn failure(&self) -> Option<String>;
    fn close(&self);
}

/// Une ronde : l’état suivant, d’après l’état courant, l’interrupteur et le système.
pub fn step(current: &Status, enabled: bool, system: &dyn System) -> Status {
    let found = find_virtual(&system.outputs());
    if !enabled {
        if !matches!(current, Status::Off { .. }) {
            system.close();
        }
        return Status::Off { device: found };
    }
    let Some(device) = found else {
        system.close();
        return match current {
            // Le micro virtuel a disparu pendant que le pont marchait : c’est une panne, pas une absence.
            Status::Active { device, .. } | Status::Failed { device: Some(device), .. } => Status::Failed {
                device: Some(device.clone()),
                error: crate::i18n::fr(format!("« {device} » a disparu des sorties du système")),
            },
            _ => Status::Missing,
        };
    };
    if let Status::Active { device: open, .. } = current {
        if *open == device {
            return match system.failure() {
                None => current.clone(),
                Some(error) => {
                    system.close();
                    Status::Failed { device: Some(device), error }
                }
            };
        }
        // Un autre micro virtuel a pris la place : le pont le suit.
        system.close();
    }
    match system.open(&device) {
        Ok(input) => Status::Active { device, input },
        Err(error) => Status::Failed { device: Some(device), error },
    }
}

/// Le vrai système : cpal et le pont.
#[derive(Default)]
struct Cpal {
    bridge: Mutex<Option<Bridge>>,
}

impl System for Cpal {
    fn outputs(&self) -> Vec<String> {
        output_names()
    }

    fn open(&self, device: &str) -> Result<String, String> {
        let bridge = open(device)?;
        let input = bridge.input.clone();
        *self.bridge.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(bridge);
        Ok(input)
    }

    fn failure(&self) -> Option<String> {
        let bridge = self.bridge.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let bridge = bridge.as_ref()?;
        let failed = bridge.failed.lock().ok()?.clone();
        failed.map(|error| format!("{} ({})", error, bridge.device))
    }

    fn close(&self) {
        self.bridge.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).take();
    }
}

static ENABLED: AtomicBool = AtomicBool::new(false);
static STATUS: Mutex<Option<Status>> = Mutex::new(None);
/// Réveille la supervision tout de suite (interrupteur changé).
static WAKE: std::sync::OnceLock<tokio::sync::Notify> = std::sync::OnceLock::new();

fn wake() -> &'static tokio::sync::Notify {
    WAKE.get_or_init(tokio::sync::Notify::new)
}

/// L’état connu (avant la première ronde : éteint, micro virtuel inconnu).
pub fn status() -> Status {
    STATUS.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone().unwrap_or(Status::Off { device: None })
}

fn load_enabled(state: &AppState) -> bool {
    state
        .app_db
        .lock()
        .ok()
        .and_then(|db| crate::app_db::get_setting(&db, SETTING).ok().flatten())
        .and_then(|value| value["enabled"].as_bool())
        .unwrap_or(false)
}

/// Lance la supervision : une ronde tout de suite, puis toutes les [`RETRY`] ou quand l’interrupteur change.
pub fn install(state: &Arc<AppState>) {
    let weak = Arc::downgrade(state);
    drop(crate::blocking::spawn(async move {
        let system = Arc::new(Cpal::default());
        if let Some(state) = weak.upgrade() {
            let enabled = crate::blocking::run(move || load_enabled(&state));
            ENABLED.store(enabled, Ordering::SeqCst);
        }
        loop {
            let Some(state) = weak.upgrade() else { return };
            let current = status();
            let enabled = ENABLED.load(Ordering::SeqCst);
            let ronde = system.clone();
            let next = tokio::task::spawn_blocking(move || step(&current, enabled, ronde.as_ref())).await;
            if let Ok(next) = next {
                publish(&state, next);
            }
            drop(state);
            tokio::select! {
                _ = tokio::time::sleep(RETRY) => {}
                _ = wake().notified() => {}
            }
        }
    }));
}

/// Garde l’état ; un changement part vers la coquille (panne, retour, interrupteur) et au journal.
fn publish(state: &AppState, next: Status) {
    let previous = {
        let mut slot = STATUS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if slot.as_ref() == Some(&next) {
            return;
        }
        slot.replace(next.clone())
    };
    match &next {
        Status::Failed { error, .. } => log::warn!("Micro de réunion en panne : {error}"),
        Status::Active { device, input } => log::info!("Micro de réunion : « {input} » part dans « {device} »"),
        _ => {}
    }
    let was_active = matches!(previous, Some(Status::Active { .. }));
    state.emit(EVENT, json!({ "status": translated(&next), "wasActive": was_active }));
}

fn translated(status: &Status) -> Value {
    let mut value = serde_json::to_value(status).unwrap_or(Value::Null);
    crate::i18n::translate_fields(&mut value, &["error"]);
    value
}

/// Commandes `voice.meetingMic.*` : état (avec les sorties trouvées) et interrupteur.
pub async fn command(state: &Arc<AppState>, command: &str, args: &Value) -> AppResult<Value> {
    match command {
        "voice.meetingMic.state" => {
            let current = status();
            // Avant la première ronde, l’état est éteint ; le micro virtuel se cherche ici, hors du fil principal.
            let found = if matches!(current, Status::Off { device: None }) {
                tokio::task::spawn_blocking(|| find_virtual(&output_names())).await.ok().flatten()
            } else {
                None
            };
            let current = match (current, found) {
                (Status::Off { device: None }, Some(device)) => Status::Off { device: Some(device) },
                (current, _) => current,
            };
            Ok(json!({ "enabled": ENABLED.load(Ordering::SeqCst), "status": translated(&current), "platform": platform() }))
        }
        "voice.meetingMic.set" => {
            let enabled: bool = crate::error::arg(args, "enabled")?;
            {
                let state = state.clone();
                crate::blocking::run(move || -> AppResult<()> {
                    let db = state.app_db.lock().map_err(|_| AppError::new("La base d’Alfred est indisponible."))?;
                    crate::app_db::set_setting(&db, SETTING, &json!({ "enabled": enabled }))
                })?;
            }
            ENABLED.store(enabled, Ordering::SeqCst);
            wake().notify_one();
            Ok(json!({ "enabled": enabled, "status": translated(&status()), "platform": platform() }))
        }
        _ => Err(AppError::new(format!("Commande inconnue : {command}"))),
    }
}

fn platform() -> &'static str {
    if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(windows) {
        "windows"
    } else {
        "other"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blackhole_or_vb_cable_is_found_among_the_outputs() {
        let names = |list: &[&str]| list.iter().map(|name| name.to_string()).collect::<Vec<_>>();
        assert_eq!(find_virtual(&names(&["MacBook Pro Speakers", "BlackHole 16ch", "BlackHole 2ch"])).as_deref(), Some("BlackHole 2ch"));
        assert_eq!(find_virtual(&names(&["Speakers (Realtek)", "CABLE Input (VB-Audio Virtual Cable)"])).as_deref(), Some("CABLE Input (VB-Audio Virtual Cable)"));
        assert_eq!(find_virtual(&names(&["AirPods", "MacBook Pro Speakers"])), None);
        assert!(is_virtual("CABLE Output (VB-Audio Virtual Cable)") && is_virtual("BlackHole 2ch") && !is_virtual("MacBook Pro Microphone"));
    }

    #[test]
    fn the_bridge_buffer_stays_short_and_fills_with_silence() {
        let buffer = Buffer::default();
        buffer.push(&[0.1; 10], 4);
        let mut out = [1.0f32; 12];
        buffer.fill(&mut out, 2);
        // Les 4 plus récents, recopiés sur les deux canaux, puis du silence.
        assert_eq!(out, [0.1, 0.1, 0.1, 0.1, 0.1, 0.1, 0.1, 0.1, 0.0, 0.0, 0.0, 0.0]);
    }

    #[derive(Default)]
    struct Fake {
        outputs: Mutex<Vec<String>>,
        open_error: Mutex<Option<String>>,
        failure: Mutex<Option<String>>,
        opened: Mutex<u32>,
        closed: Mutex<u32>,
    }

    impl System for Fake {
        fn outputs(&self) -> Vec<String> {
            self.outputs.lock().unwrap().clone()
        }
        fn open(&self, _device: &str) -> Result<String, String> {
            *self.opened.lock().unwrap() += 1;
            match self.open_error.lock().unwrap().clone() {
                Some(error) => Err(error),
                None => Ok("MacBook Pro Microphone".into()),
            }
        }
        fn failure(&self) -> Option<String> {
            self.failure.lock().unwrap().clone()
        }
        fn close(&self) {
            *self.closed.lock().unwrap() += 1;
        }
    }

    #[test]
    fn the_bridge_opens_fails_loudly_and_comes_back() {
        let fake = Fake::default();
        // Éteint, sans micro virtuel : rien à ouvrir.
        let off = step(&Status::Off { device: None }, false, &fake);
        assert_eq!(off, Status::Off { device: None });
        // Allumé sans micro virtuel : « absent », les Réglages disent comment l’installer.
        assert_eq!(step(&off, true, &fake), Status::Missing);
        // BlackHole installé : le pont s’ouvre.
        *fake.outputs.lock().unwrap() = vec!["MacBook Pro Speakers".into(), "BlackHole 2ch".into()];
        let active = step(&Status::Missing, true, &fake);
        assert_eq!(active, Status::Active { device: "BlackHole 2ch".into(), input: "MacBook Pro Microphone".into() });
        // Tant que rien ne casse, la ronde ne rouvre rien.
        assert_eq!(step(&active, true, &fake), active);
        assert_eq!(*fake.opened.lock().unwrap(), 1);
        // Un flux qui casse : panne dite, pont fermé.
        *fake.failure.lock().unwrap() = Some("le micro virtuel s’est arrêté".into());
        let failed = step(&active, true, &fake);
        assert!(matches!(&failed, Status::Failed { error, .. } if error.contains("arrêté")), "{failed:?}");
        // La ronde suivante réessaie et revient.
        *fake.failure.lock().unwrap() = None;
        assert_eq!(step(&failed, true, &fake), active);
        // BlackHole disparaît pendant que le pont marche : c’est une panne, avec son nom, jamais un silence.
        fake.outputs.lock().unwrap().retain(|name| !name.contains("BlackHole"));
        let gone = step(&active, true, &fake);
        assert!(matches!(&gone, Status::Failed { error, device: Some(_) } if error.contains("BlackHole 2ch")), "{gone:?}");
        // L’ouverture refusée (micro par défaut = micro virtuel) : la raison est gardée.
        *fake.outputs.lock().unwrap() = vec!["BlackHole 2ch".into()];
        *fake.open_error.lock().unwrap() = Some("le micro par défaut du système est le micro virtuel".into());
        assert!(matches!(step(&Status::Missing, true, &fake), Status::Failed { error, .. } if error.contains("micro virtuel")));
        // Éteint : le pont se ferme, le micro virtuel reste connu.
        let closed_before = *fake.closed.lock().unwrap();
        assert_eq!(step(&active, false, &fake), Status::Off { device: Some("BlackHole 2ch".into()) });
        assert_eq!(*fake.closed.lock().unwrap(), closed_before + 1);
        assert!(Status::Active { device: "BlackHole 2ch".into(), input: "Mic".into() }.ready_device().is_some());
        assert!(failed.ready_device().is_none());
    }
}
