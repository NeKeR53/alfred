//! Le modèle de la recherche par le sens : lequel sert, où il calcule, quand il se charge, rend sa mémoire, se
//! télécharge ou s’efface. Le calcul est dans `adapters/embed_engines.rs`, l’index dans `module_semantic.rs`.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use serde_json::{json, Value};

use crate::ai::api::{Capability, Engines, Inference, LocalModels};
use crate::functions::adapters::embed_engines as engines;
use crate::functions::adapters::module_semantic_store as store;
use crate::functions::api::Embedder;
use crate::functions::module_semantic::kick;
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::state::AppState;

/// Les modèles connus, du préféré au plus ancien. Le premier installé sert ; « Télécharger » prend le premier.
///
/// EmbeddingGemma 300M (Google, conditions d’utilisation de Gemma, usage commercial permis) : sur
/// `docs/bancs/recherche.json`, le bon document vient en tête 89 % des fois, contre 75 % avec bge-m3, et figure dans les
/// trois premiers 95 % des fois, contre 87 %. 334 Mo au lieu de 2,3 Go, et 0,9 Go de mémoire au lieu de 2,5.
///
/// bge-m3 (XLM-RoBERTa, 1024 dimensions) : sur un banc de 36 questions sur des documents réels en français, le bon
/// fichier vient en tête 72 % des fois, contre 61 % avec multilingual-e5-small, et figure dans les trois premiers
/// 86 % des fois, contre 72 %. Il pèse 2,3 Go au lieu de 470 Mo.
pub(in crate::functions) static MODELS: [Model; 3] = [
    Model {
        spec: crate::ai::api::ModelSpec {
            repo: "ggml-org/embeddinggemma-300M-GGUF",
            legacy_dir: "embeddinggemma-300m",
            legacy_revision: "0f741b5a6585bd53aeb15cd1372c56f2a0f65e12",
            files: &["embeddinggemma-300M-Q8_0.gguf"],
        },
        size_mb: 318,
        prefixes: Some(("task: search result | query: ", "title: none | text: ")),
        kind: Kind::Gguf,
    },
    Model {
        spec: crate::ai::api::ModelSpec {
            repo: "BAAI/bge-m3",
            legacy_dir: "bge-m3",
            legacy_revision: "5617a9f61b028005a4858fdac845db406aefb181",
            files: &["config.json", "tokenizer.json", "pytorch_model.bin"],
        },
        size_mb: 2_270,
        prefixes: None,
        kind: Kind::Bert { cls: true },
    },
    Model {
        spec: crate::ai::api::ModelSpec {
            repo: "intfloat/multilingual-e5-small",
            legacy_dir: "multilingual-e5-small",
            // Révision que figeaient les versions précédentes d’Alfred.
            legacy_revision: "614241f622f53c4eeff9890bdc4f31cfecc418b3",
            files: &["config.json", "tokenizer.json", "model.safetensors"],
        },
        size_mb: 470,
        prefixes: Some(("query: ", "passage: ")),
        kind: Kind::Bert { cls: false },
    },
];
/// Modèle des vecteurs calculés avant qu’Alfred ne note le modèle de l’index.
pub(in crate::functions) const FIRST_MODEL: &str = "intfloat/multilingual-e5-small";

/// Un modèle de la recherche par le sens.
pub(in crate::functions) struct Model {
    pub(in crate::functions) spec: crate::ai::api::ModelSpec,
    /// Taille annoncée à l’utilisateur avant le téléchargement.
    size_mb: u64,
    /// Préfixes de la question et du passage ; aucun pour bge-m3.
    prefixes: Option<(&'static str, &'static str)>,
    pub(in crate::functions) kind: Kind,
}

/// Comment un modèle se lit.
#[derive(Clone, Copy)]
pub(in crate::functions) enum Kind {
    /// Un fichier GGUF, par llama.cpp (`llamavl-sys`).
    Gguf,
    /// Un encodeur BERT, par `qwentts-sys` ou candle. `cls` : le vecteur du premier jeton (bge-m3) ; sinon la moyenne
    /// des jetons (e5).
    Bert { cls: bool },
}

impl Model {
    pub(in crate::functions) fn prefix(&self, query: bool) -> &'static str {
        self.prefixes.map_or("", |(question, passage)| if query { question } else { passage })
    }

    /// Ce modèle se calcule-t-il sur cet ordinateur ?
    fn runs_here(&self) -> bool {
        matches!(self.kind, Kind::Bert { .. }) || engines::gguf_available()
    }

    /// Le modèle que « Télécharger » prend.
    fn preferred() -> &'static Model {
        MODELS.iter().find(|model| model.runs_here()).expect("un modèle BERT se calcule partout")
    }

    pub(in crate::functions) fn cls(&self) -> bool {
        matches!(self.kind, Kind::Bert { cls: true })
    }

    pub(in crate::functions) fn of(repo: &str) -> Option<&'static Model> {
        MODELS.iter().find(|model| model.spec.repo == repo)
    }
}

pub(in crate::functions) fn model_error(error: impl std::fmt::Display) -> AppError {
    AppError::new(format!("Modèle de recherche sémantique : {error}"))
}

/// Premier argument qui fait de l’exécutable le processus de la recherche par le sens ; suivent `gpu` ou `cpu`, le
/// dépôt du modèle (`BAAI/bge-m3`… ; absent : multilingual-e5-small) et son dossier.
pub const WORKER_FLAG: &str = "--embed-worker";

#[cfg(any(target_os = "macos", all(windows, target_arch = "x86_64")))]
pub(in crate::functions) fn unsupported_activation(activation: &str) -> AppError {
    model_error(format!("activation {} non prise en charge", activation))
}

#[cfg(any(target_os = "macos", all(windows, target_arch = "x86_64")))]
pub(in crate::functions) fn missing_words() -> AppError {
    model_error("poids des jetons absents")
}

#[cfg(not(any(target_os = "macos", all(windows, target_arch = "x86_64"))))]
pub(in crate::functions) const NO_ENGINE: &str = "moteur absent de cet ordinateur";

/// L’exécutable lancé avec [`WORKER_FLAG`].
pub fn worker_main(args: Vec<std::ffi::OsString>) -> i32 {
    engines::worker_main(args)
}

/// Où calculer chaque modèle : 0, le processus sur la carte graphique ; 1, le processus sur le processeur ; 2, dans
/// Alfred avec candle (un modèle GGUF n’a pas ce dernier recours). Monte d’un cran à chaque panne, jusqu’au prochain
/// lancement d’Alfred.
static FALLBACK: [std::sync::atomic::AtomicU8; MODELS.len()] = [const { std::sync::atomic::AtomicU8::new(0) }; MODELS.len()];

fn fallback(info: &'static Model) -> &'static std::sync::atomic::AtomicU8 {
    &FALLBACK[MODELS.iter().position(|model| model.spec.repo == info.spec.repo).unwrap_or(0)]
}

fn fall_back(info: &'static Model, reason: &str) {
    let level = fallback(info).fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let next = match (level, info.kind) {
        (0, _) => "calcul sur le processeur",
        (_, Kind::Bert { .. }) => "calcul dans Alfred",
        (_, Kind::Gguf) => "modèle abandonné",
    };
    log::warn!("Recherche par le sens, {} : {reason} ; {next}", info.spec.repo);
}

/// L’encodeur dans son processus ; un lot qui échoue est refait au cran suivant.
struct Remote {
    dir: PathBuf,
    info: &'static Model,
    engine: Mutex<RemoteEngine>,
    /// Questions qui attendent l’encodeur : l’indexation leur laisse la place entre deux parts.
    questions: std::sync::atomic::AtomicUsize,
}

/// Une question annoncée à l’indexation, jusqu’à sa réponse.
struct Question<'a>(&'a std::sync::atomic::AtomicUsize);

impl<'a> Question<'a> {
    fn new(waiting: &'a std::sync::atomic::AtomicUsize) -> Self {
        waiting.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Self(waiting)
    }
}

impl Drop for Question<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }
}

/// Caractères d’une part d’indexation. Une question attend au plus la part en cours : sur un processeur seul, un lot
/// entier (`BATCH`) la retenait plusieurs secondes.
const PART_CHARS: usize = 800;

/// Les textes en parts d’au plus [`PART_CHARS`] caractères, dans l’ordre ; un texte plus long est une part à lui seul.
fn parts(texts: &[String]) -> Vec<&[String]> {
    let mut out = Vec::new();
    let (mut start, mut size) = (0, 0);
    for (i, text) in texts.iter().enumerate() {
        let length = text.chars().count();
        if i > start && size + length > PART_CHARS {
            out.push(&texts[start..i]);
            (start, size) = (i, 0);
        }
        size += length;
    }
    if start < texts.len() {
        out.push(&texts[start..]);
    }
    out
}

enum RemoteEngine {
    Worker(engines::Process),
    Local(Box<dyn Embedder>),
}

impl Remote {
    fn load(dir: &Path, info: &'static Model) -> AppResult<Self> {
        Ok(Self { dir: dir.into(), info, engine: Mutex::new(Self::start(dir, info)?), questions: Default::default() })
    }

    fn start(dir: &Path, info: &'static Model) -> AppResult<RemoteEngine> {
        let mut last = None;
        while cfg!(any(target_os = "macos", all(windows, target_arch = "x86_64"))) {
            let mode = match fallback(info).load(std::sync::atomic::Ordering::SeqCst) {
                0 => "gpu",
                1 => "cpu",
                _ => break,
            };
            match engines::Process::start(WORKER_FLAG, mode, info.spec.repo, dir) {
                Ok(worker) => return Ok(RemoteEngine::Worker(worker)),
                Err(reason) => {
                    fall_back(info, &reason);
                    last = Some(reason);
                }
            }
        }
        if matches!(info.kind, Kind::Gguf) {
            return Err(model_error(last.unwrap_or_else(|| "le calcul s’est arrêté deux fois".into())));
        }
        Ok(RemoteEngine::Local(engines::load_local(dir, info)?))
    }
}

impl Embedder for Remote {
    fn embed(&self, texts: &[String], query: bool) -> AppResult<Vec<Vec<f32>>> {
        if query {
            let _waiting = Question::new(&self.questions);
            return self.compute(texts, true);
        }
        let mut vectors = Vec::with_capacity(texts.len());
        for part in parts(texts) {
            while self.questions.load(std::sync::atomic::Ordering::SeqCst) > 0 {
                std::thread::sleep(Duration::from_millis(2));
            }
            vectors.extend(self.compute(part, false)?);
        }
        Ok(vectors)
    }

    fn model(&self) -> &str {
        self.info.spec.repo
    }
}

impl Remote {
    /// Un calcul d’un seul tenant.
    fn compute(&self, texts: &[String], query: bool) -> AppResult<Vec<Vec<f32>>> {
        if texts.is_empty() {
            return Ok(Vec::new());
        }
        let mut engine = self.engine.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        loop {
            let reason = match &*engine {
                RemoteEngine::Local(model) => return model.embed(texts, query),
                RemoteEngine::Worker(worker) => match worker.call(texts, query) {
                    Ok(vectors) => match serde_json::from_value::<Vec<Vec<f32>>>(vectors) {
                        Ok(vectors) if vectors.len() == texts.len() => return Ok(vectors),
                        _ => "réponse inattendue".to_string(),
                    },
                    Err(reason) => reason,
                },
            };
            fall_back(self.info, &reason);
            *engine = Self::start(&self.dir, self.info)?;
        }
    }
}

/// Les vecteurs calculés par un service compatible OpenAI (`ai_providers`). Son modèle s’appelle
/// `remote:<hôte>/<modèle>` : passer d’un modèle à l’autre recalcule l’index.
struct ServiceEmbedder {
    remote: crate::ai::api::RemoteProvider,
    id: String,
    former: Box<Former>,
    inference: Arc<dyn Inference>,
}

impl ServiceEmbedder {
    fn new(inference: Arc<dyn Inference>, remote: crate::ai::api::RemoteProvider, former: Box<Former>) -> Self {
        Self { id: remote.id(), remote, former, inference }
    }
}

impl Embedder for ServiceEmbedder {
    fn embed(&self, texts: &[String], _query: bool) -> AppResult<Vec<Vec<f32>>> {
        // Appelé dans un fil bloquant (boucle de fond, recherche) : l’appel réseau y attend sa réponse, borné.
        self.inference.embed_blocking(&self.remote, texts).map_err(|error| model_error(error.message))
    }

    fn model(&self) -> &str {
        &self.id
    }

    fn former(&self, name: &str) -> Option<Arc<dyn Embedder>> {
        (self.former)(name)
    }
}

/// Sans usage pendant ce temps, et aucune fenêtre d’Alfred devant : le modèle rend sa mémoire (2 à 2,5 Go pour bge-m3).
const IDLE: Duration = Duration::from_secs(600);

/// Un modèle plus ancien, par son nom, s’il est installé.
type Former = dyn Fn(&str) -> Option<Arc<dyn Embedder>> + Send + Sync;
type Load = dyn Fn() -> AppResult<Arc<dyn Embedder>> + Send + Sync;

/// Le modèle local, chargé au premier calcul (0,7 à 0,9 s, fichier en cache) et rendu au repos ([`IDLE`]). Son nom se lit
/// sans le charger : la boucle de fond et l’index de la mémoire n’en ont besoin que s’il y a un texte à calculer.
struct OnDemand {
    name: &'static str,
    load: Box<Load>,
    former: Box<Former>,
    /// Le verrou est gardé pendant le chargement : un second calcul attend le même modèle.
    loaded: Mutex<Option<Arc<dyn Embedder>>>,
    used: Mutex<std::time::Instant>,
}

impl OnDemand {
    fn new(name: &'static str, load: Box<Load>, former: Box<Former>) -> Self {
        Self { name, load, former, loaded: Mutex::default(), used: Mutex::new(std::time::Instant::now()) }
    }

    fn touch(&self) {
        *self.used.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = std::time::Instant::now();
    }

    fn engine(&self) -> AppResult<Arc<dyn Embedder>> {
        self.touch();
        let mut loaded = self.loaded.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(engine) = &*loaded {
            return Ok(engine.clone());
        }
        let engine = (self.load)()?;
        self.touch();
        *loaded = Some(engine.clone());
        Ok(engine)
    }
}

impl Embedder for OnDemand {
    fn embed(&self, texts: &[String], query: bool) -> AppResult<Vec<Vec<f32>>> {
        if texts.is_empty() {
            return Ok(Vec::new());
        }
        let vectors = self.engine()?.embed(texts, query);
        self.touch();
        if vectors.is_err() {
            // Le prochain calcul le recharge ; s’il ne se charge plus, il est noté abîmé et un modèle plus ancien sert.
            *self.loaded.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        }
        vectors
    }

    fn model(&self) -> &str {
        self.name
    }

    fn former(&self, name: &str) -> Option<Arc<dyn Embedder>> {
        (self.former)(name)
    }

    fn warm(&self) {
        if let Err(error) = self.engine() {
            log::warn!("{}", error.message);
        }
    }

    fn rest(&self, idle: Duration) {
        // Verrou pris : il se charge, donc il sert.
        let Ok(mut loaded) = self.loaded.try_lock() else { return };
        let unused = self.used.lock().unwrap_or_else(std::sync::PoisonError::into_inner).elapsed();
        if loaded.is_some() && unused >= idle {
            log::info!("Recherche par le sens : modèle rendu après {} min sans usage", unused.as_secs() / 60);
            *loaded = None;
        }
    }
}

/// Les fenêtres d’Alfred qui ont le focus (une au plus, deux un instant quand il passe de l’une à l’autre).
static FOCUSED: Mutex<std::collections::BTreeSet<String>> = Mutex::new(std::collections::BTreeSet::new());

/// Une fenêtre passe devant : le modèle se prépare pendant que l’utilisateur va à sa recherche.
pub fn focus(state: Option<&Arc<AppState>>, window: &str, focused: bool) {
    {
        let mut windows = FOCUSED.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if !focused {
            windows.remove(window);
            return;
        }
        windows.insert(window.to_string());
    }
    if let Some(state) = state {
        warm(state);
    }
}

/// Une recherche par le sens est-elle possible : un module a un index, ou la mémoire a des vecteurs ? Activée d’office,
/// une mémoire encore vide ne charge pas le modèle.
fn searchable(state: &AppState) -> bool {
    let module = state.try_space().is_some_and(|space| space.module_ids().iter().any(|id| space.module(id).is_ok_and(|manifest| !manifest.semantic.is_empty())));
    module || state.port::<dyn crate::memory::api::Index>().has_vectors(state)
}

/// Charge le modèle en arrière-plan, s’il peut servir : la première question ne l’attendra pas.
pub fn warm(state: &Arc<AppState>) {
    static WARMING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    use std::sync::atomic::Ordering;
    if cfg!(test) || WARMING.swap(true, Ordering::AcqRel) {
        return;
    }
    let state = state.clone();
    let spawned = std::thread::Builder::new().name("semantic-warm".into()).spawn(move || {
        if searchable(&state) {
            if let Ok(Some(model)) = embedder(&state) {
                model.warm();
            }
        }
        WARMING.store(false, Ordering::Release);
    });
    if spawned.is_err() {
        WARMING.store(false, Ordering::Release);
    }
}

/// Le modèle au repos rend sa mémoire, sauf si une fenêtre d’Alfred est devant.
pub(in crate::functions) fn rest() {
    if !FOCUSED.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_empty() {
        return;
    }
    let (loaded, former) = model_state().lock().map(|current| (current.loaded.clone(), current.former.clone())).unwrap_or_default();
    for model in loaded.into_iter().chain(former) {
        model.rest(IDLE);
    }
}

#[derive(Default)]
struct ModelState {
    loaded: Option<Arc<dyn Embedder>>,
    /// Le modèle de l’index d’avant, pendant que le nouveau se prépare.
    former: Option<Arc<dyn Embedder>>,
    downloading: Option<(u64, u64)>,
    error: Option<String>,
    /// Modèle installé qu’Alfred n’a pas pu charger (format non pris en charge, fichier illisible) : son nom, l’erreur.
    damaged: Option<(&'static str, String)>,
}

fn model_state() -> &'static Mutex<ModelState> {
    static STATE: OnceLock<Mutex<ModelState>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(ModelState::default()))
}

/// Le modèle à charger : le premier installé de `MODELS` qui se calcule ici et n’est pas abîmé.
fn installed(state: &AppState) -> Option<(&'static Model, crate::ai::api::Installed)> {
    let damaged = model_state().lock().ok().and_then(|current| current.damaged.as_ref().map(|(name, _)| *name));
    MODELS
        .iter()
        .filter(|model| model.runs_here() && damaged != Some(model.spec.repo))
        .find_map(|model| Some((model, model.spec.installed(&state.data_dir)?)))
}

/// La recherche par le sens sert sur cet ordinateur, avec le modèle préféré ou un plus ancien.
pub fn serving(state: &AppState) -> bool {
    installed(state).is_some()
}

/// Remplace le modèle (tests).
#[cfg(test)]
pub(in crate::functions) fn use_embedder(embedder: Arc<dyn Embedder>) {
    model_state().lock().unwrap().loaded = Some(embedder);
}

/// Le modèle, s’il est installé ; `None` sinon. Un modèle local se charge à son premier calcul ([`OnDemand`]). Un modèle qu’Alfred n’a pas su charger (une révision au
/// format changé) n’est pas rechargé à chaque passage : l’erreur reste jusqu’au prochain téléchargement.
pub(crate) fn embedder(state: &AppState) -> AppResult<Option<Arc<dyn Embedder>>> {
    // Un service (celui de l’utilisateur ou le service IA d’Alfred) : aucun modèle local à charger.
    if let Some(remote) = state.port::<dyn Engines>().resolve_blocking(state, Capability::Embeddings)?.remote() {
        return Ok(Some(Arc::new(ServiceEmbedder::new(state.port::<dyn Inference>(), remote.clone(), former_models(state)))));
    }
    local_embedder(state)
}

/// Le modèle de cet ordinateur, s’il est installé, même quand un service est réglé.
pub(crate) fn local_embedder(state: &AppState) -> AppResult<Option<Arc<dyn Embedder>>> {
    if let Some(loaded) = model_state().lock().map_err(|_| model_error("indisponible"))?.loaded.clone() {
        return Ok(Some(loaded));
    }
    let Some((info, installed)) = installed(state) else {
        return match model_state().lock().map_err(|_| model_error("indisponible"))?.damaged.clone() {
            Some((_, damaged)) => Err(AppError::new(damaged)),
            None => Ok(None),
        };
    };
    let loaded = on_demand(info, installed, state.events.clone(), former_models(state));
    model_state().lock().map_err(|_| model_error("indisponible"))?.loaded = Some(loaded.clone());
    Ok(Some(loaded))
}

/// Les modèles plus anciens de cet ordinateur, pour l’index d’avant.
fn former_models(state: &AppState) -> Box<Former> {
    let (data_dir, events) = (state.data_dir.clone(), state.events.clone());
    Box::new(move |name| {
        let mut current = model_state().lock().ok()?;
        if let Some(former) = current.former.as_ref().filter(|former| former.model() == name) {
            return Some(former.clone());
        }
        let info = Model::of(name).filter(|info| info.runs_here())?;
        if current.damaged.as_ref().is_some_and(|(damaged, _)| *damaged == name) {
            return None;
        }
        let former = on_demand(info, info.spec.installed(&data_dir)?, events.clone(), Box::new(|_| None));
        current.former = Some(former.clone());
        Some(former)
    })
}

fn on_demand(
    info: &'static Model,
    installed: crate::ai::api::Installed,
    events: tokio::sync::broadcast::Sender<crate::kernel::events::AppEvent>,
    former: Box<Former>,
) -> Arc<dyn Embedder> {
    let load = move || -> AppResult<Arc<dyn Embedder>> {
        Remote::load(&installed.dir, info).map(|model| Arc::new(model) as Arc<dyn Embedder>).map_err(|error| {
            let detail = error.message.trim_start_matches("Modèle de recherche sémantique : ").to_string();
            let error = model_error(crate::ai::api::unsupported(&info.spec, &installed, &detail));
            if let Ok(mut current) = model_state().lock() {
                current.damaged = Some((info.spec.repo, error.message.clone()));
                // Le prochain usage prend un modèle plus ancien, s’il y en a un.
                current.loaded.take_if(|model| model.model() == info.spec.repo);
                current.former.take_if(|model| model.model() == info.spec.repo);
            }
            // Aucun abonné : l’événement est simplement perdu.
            let _ = events.send(crate::kernel::events::AppEvent { name: "semantic:changed".into(), payload: Value::Null });
            error
        })
    };
    Arc::new(OnDemand::new(info.spec.repo, Box::new(load), former))
}

/// État du modèle préféré. `current` : le modèle qui sert en attendant, s’il est plus ancien.
pub fn model_status(state: &AppState) -> Value {
    let preferred = Model::preferred();
    let installed = installed(state);
    let current = model_state().lock().ok();
    let downloading = current.as_ref().and_then(|current| current.downloading);
    let error = current.as_ref().and_then(|current| current.error.clone());
    let damaged = current.as_ref().and_then(|current| current.damaged.clone()).filter(|(name, _)| *name == preferred.spec.repo).map(|(_, message)| message);
    let ready = installed.as_ref().is_some_and(|(model, _)| std::ptr::eq(*model, preferred));
    let status = if downloading.is_some() {
        "downloading"
    } else if damaged.is_some() {
        "damaged"
    } else if ready {
        "ready"
    } else {
        "missing"
    };
    json!({
        "model": preferred.spec.repo,
        "sizeMb": preferred.size_mb,
        "status": status,
        "received": downloading.map(|(received, _)| received),
        "total": downloading.map(|(_, total)| total),
        "error": error,
        "damaged": damaged,
        "revision": installed.as_ref().filter(|_| ready).map(|(_, installed)| crate::ai::api::short_revision(&installed.revision)),
        "current": installed.as_ref().filter(|_| !ready).map(|(model, _)| model.spec.repo),
        "former": if ready { former_installed(state) } else { Vec::new() },
    })
}

/// Les modèles d’avant restés sur le disque, que plus aucun index ne lit : l’utilisateur peut en libérer la place.
/// Alfred ne les efface jamais seul, le cache de Hugging Face peut servir à d’autres programmes.
fn former_installed(state: &AppState) -> Vec<Value> {
    let preferred = Model::preferred();
    let kept: Vec<(&Model, crate::ai::api::Installed)> = MODELS
        .iter()
        .filter(|model| model.spec.repo != preferred.spec.repo)
        .filter_map(|model| Some((model, model.spec.installed(&state.data_dir)?)))
        .collect();
    if kept.is_empty() {
        return Vec::new();
    }
    match models_in_use(state) {
        Ok(used) => kept
            .into_iter()
            .filter(|(model, _)| !used.iter().any(|name| name == model.spec.repo))
            .map(|(model, installed)| {
                let bytes = engines::size_on_disk(&installed.dir, model.spec.files);
                json!({ "id": model.spec.repo, "label": model.spec.repo.rsplit('/').next(), "bytes": bytes, "installed": true, "recommended": false, "summary": model.spec.repo })
            })
            .collect(),
        Err(error) => {
            log::warn!("Recherche par le sens : modèles d’avant non proposés ({})", error.message);
            Vec::new()
        }
    }
}

/// Les modèles dont les vecteurs répondent encore : ceux de l’espace ouvert et de la mémoire.
pub(in crate::functions) fn models_in_use(state: &AppState) -> AppResult<Vec<String>> {
    let mut used = Vec::new();
    if let Some(space) = state.try_space() {
        let db = space.open_database()?;
        store::ensure_tables(&db)?;
        used.extend(store::noted_model(&db)?);
    }
    used.extend(state.port::<dyn crate::memory::api::Index>().vector_model(state)?);
    Ok(used)
}

/// Efface du disque un modèle d’avant, à la demande de l’utilisateur.
pub fn remove_former(state: &AppState, repo: &str) -> AppResult<()> {
    if !model_status(state)["former"].as_array().is_some_and(|former| former.iter().any(|model| model["id"] == repo)) {
        return Err(AppError::new(format!("Modèle « {repo} » : il manque, ou il sert encore à la recherche par le sens.")));
    }
    let model = Model::of(repo).ok_or_else(|| model_error("inconnu"))?;
    if let Ok(mut current) = model_state().lock() {
        current.former.take_if(|former| former.model() == repo);
    }
    let failed = |error: std::io::Error| AppError::new(format!("{repo} n’a pas pu être supprimé : {error}."));
    model.spec.remove_from_cache(&crate::ai::api::hub_cache()).map_err(failed)?;
    // La copie des premières versions d’Alfred, dans ses données.
    engines::delete_legacy_copy(&state.data_dir, model.spec.legacy_dir, model.spec.files).map_err(failed)?;
    state.emit("semantic:changed", Value::Null);
    Ok(())
}

/// Télécharge la dernière révision du modèle préféré depuis la source des modèles (Hugging Face ou un miroir),
/// fichier par fichier, en vérifiant chacun avec l’empreinte ou la taille que la source annonce.
pub fn download(state: Arc<AppState>) -> AppResult<()> {
    fetch(state, false)
}

/// Attente au démarrage d’Alfred avant le téléchargement de fond : le démarrage et les autres modèles passent d’abord.
const STARTUP_DELAY: Duration = Duration::from_secs(120);

/// Un poste qui cherche déjà par le sens avec un modèle plus ancien reçoit le modèle préféré en arrière-plan, une fois
/// par lancement d’Alfred. Une panne va au journal : le prochain lancement réessaie.
pub(in crate::functions) fn ensure_after_startup(state: &Arc<AppState>) {
    if cfg!(test) {
        return;
    }
    let state = Arc::downgrade(state);
    let _ = std::thread::Builder::new().name("semantic-download".into()).spawn(move || {
        std::thread::sleep(STARTUP_DELAY);
        let Some(state) = state.upgrade() else { return };
        let local = state.port::<dyn Engines>().resolve_blocking(&state, Capability::Embeddings).is_ok_and(|provider| provider.remote().is_none());
        if local && serving(&state) && Model::preferred().spec.installed(&state.data_dir).is_none() {
            log::info!("Recherche par le sens : nouveau modèle, téléchargement en arrière-plan ({} Mo)", Model::preferred().size_mb);
            let _ = fetch(state, true);
        }
    });
}

fn fetch(state: Arc<AppState>, automatic: bool) -> AppResult<()> {
    {
        let mut current = model_state().lock().map_err(|_| model_error("indisponible"))?;
        if current.downloading.is_some() {
            return Ok(());
        }
        current.downloading = Some((0, Model::preferred().size_mb * 1024 * 1024));
        current.error = None;
    }
    crate::kernel::blocking::spawn(async move {
        let result = fetch_all(&state).await;
        if let Ok(mut current) = model_state().lock() {
            current.downloading = None;
            current.error = result.as_ref().err().filter(|_| !automatic).map(|error| error.message.clone());
            if let Err(error) = &result {
                log::warn!("{}", error.message);
            } else {
                // La révision téléchargée sera chargée au prochain passage ; l’index se recalcule si le modèle change.
                current.damaged = None;
                current.loaded = None;
                // Des fichiers neufs : le calcul repart de la carte graphique.
                fallback(Model::preferred()).store(0, std::sync::atomic::Ordering::SeqCst);
            }
        }
        state.emit("semantic:changed", Value::Null);
        if result.is_ok() {
            kick();
            state.port::<dyn crate::memory::api::Index>().refresh();
        }
    });
    Ok(())
}

async fn fetch_all(state: &Arc<AppState>) -> AppResult<String> {
    let notified = std::sync::atomic::AtomicU64::new(0);
    let notifier = state.clone();
    let preferred = Model::preferred();
    let models = state.port::<dyn LocalModels>();
    let error = |message: String| model_error(message);
    let progress = Box::new(move |received, total| {
        if let Ok(mut current) = model_state().lock() {
            current.downloading = Some((received, total));
        }
        if received >= notified.load(std::sync::atomic::Ordering::Relaxed) + 8 * 1024 * 1024 {
            notified.store(received, std::sync::atomic::Ordering::Relaxed);
            notifier.emit("semantic:changed", Value::Null);
        }
    });
    models.fetch(&preferred.spec, state, preferred.size_mb * 1024 * 1024, &error, progress).await
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Le modèle ne se charge que pour un texte, une seule fois ; au repos il rend sa mémoire, puis revient.
    #[test]
    fn a_local_model_is_loaded_for_a_text_and_given_back_at_rest() {
        use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
        struct Fake;
        impl Embedder for Fake {
            fn embed(&self, texts: &[String], _: bool) -> AppResult<Vec<Vec<f32>>> {
                Ok(vec![vec![1.0]; texts.len()])
            }
            fn model(&self) -> &str {
                "faux"
            }
        }
        let loads = Arc::new(AtomicUsize::new(0));
        let counted = loads.clone();
        let model = OnDemand::new("faux", Box::new(move || {
            std::thread::sleep(Duration::from_millis(50));
            counted.fetch_add(1, SeqCst);
            Ok(Arc::new(Fake))
        }), Box::new(|_| None));
        // Rien à calculer : la boucle de fond et l’index de la mémoire ne chargent rien.
        assert_eq!(model.model(), "faux");
        assert!(model.embed(&[], false).unwrap().is_empty());
        assert_eq!(loads.load(SeqCst), 0);
        let text = ["Bonjour".to_string()];
        std::thread::scope(|scope| {
            for _ in 0..3 {
                scope.spawn(|| assert_eq!(model.embed(&text, true).unwrap(), [[1.0]]));
            }
        });
        model.warm();
        model.rest(Duration::from_secs(60));
        assert_eq!((loads.load(SeqCst), model.loaded.lock().unwrap().is_some()), (1, true));
        model.rest(Duration::ZERO);
        assert!(model.loaded.lock().unwrap().is_none());
        assert_eq!(model.embed(&text, true).unwrap(), [[1.0]]);
        assert_eq!(loads.load(SeqCst), 2);
        // Un modèle illisible : l’erreur revient à chaque calcul, sans rien garder.
        let broken = OnDemand::new("faux", Box::new(|| Err(AppError::new("Image illisible."))), Box::new(|_| None));
        assert_eq!(broken.embed(&text, true).unwrap_err().message, "Image illisible.");
    }

    #[test]
    fn indexing_is_cut_in_parts_that_keep_every_text() {
        let texts: Vec<String> = [300, 400, 200, 2_000, 10, 10].iter().map(|n| "é".repeat(*n)).collect();
        assert_eq!(parts(&texts).iter().map(|part| part.len()).collect::<Vec<_>>(), [2, 1, 1, 2]);
        assert!(parts(&[]).is_empty());
    }

    /// Une question posée pendant une longue indexation répond avant sa fin, et tous les vecteurs arrivent dans l’ordre.
    #[cfg(unix)]
    #[test]
    fn a_question_does_not_wait_for_the_whole_batch() {
        let dir = tempfile::tempdir().unwrap();
        // Faux encodeur : 0,1 s par demande ; le vecteur d’un texte est sa longueur.
        let script = r#"
import sys, json, time
print(json.dumps({"device": "essai"}), flush=True)
for line in sys.stdin:
    texts = json.loads(line)["texts"]
    time.sleep(0.1)
    print(json.dumps({"result": [[len(t)] for t in texts]}), flush=True)
"#;
        let Some(worker) = engines::Process::fake("python3", &["-c", script], dir.path()) else { panic!("faux encodeur") };
        let remote = Remote { dir: dir.path().into(), info: &MODELS[0], engine: Mutex::new(RemoteEngine::Worker(worker)), questions: Default::default() };
        let texts: Vec<String> = (0..20).map(|i| "a".repeat(700 + i)).collect();
        std::thread::scope(|scope| {
            let indexing = scope.spawn(|| {
                let vectors = remote.embed(&texts, false).unwrap();
                (std::time::Instant::now(), vectors)
            });
            std::thread::sleep(Duration::from_millis(250));
            assert_eq!(remote.embed(&["question".into()], true).unwrap(), [[8.0]]);
            let answered = std::time::Instant::now();
            let (indexed, vectors) = indexing.join().unwrap();
            assert!(indexed > answered + Duration::from_millis(500), "la question a attendu l’indexation");
            assert_eq!(vectors, (0..20).map(|i| vec![(700 + i) as f32]).collect::<Vec<_>>());
        });
    }
}
