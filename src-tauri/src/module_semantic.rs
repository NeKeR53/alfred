//! Recherche sémantique : retrouver des lignes par le sens (« facture d’électricité » trouve « note EDF de mars »),
//! sans que les données quittent l’ordinateur. Le module déclare ses index dans `semantic` de `module.json` ;
//! Alfred calcule pour chaque ligne un vecteur avec un modèle local (bge-m3, français compris ; calculé par ggml sur la
//! carte graphique, par paquets), le range dans la base de l’espace, et compare la question à toutes les lignes.
//!
//! Le modèle (environ 2,3 Go) se télécharge une fois, quand l’utilisateur l’accepte dans Réglages → Général ; tant
//! qu’il manque, multilingual-e5-small sert s’il est installé. Des déclencheurs d’Alfred mettent chaque ligne écrite
//! en file ; une boucle de fond calcule les vecteurs en attente. L’index note son modèle : un autre modèle le fait
//! recalculer en entier.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use rusqlite::{params, Connection};
use serde_json::{json, Value};

use crate::error::{arg, opt_arg, AppError, AppResult};
use crate::permissions::Subject;
use crate::space::{valid_id, IndexDecl, Space};
use crate::space_db::{owned_tables, table_prefix, MigrationProblem};
use crate::compute_worker::{Failure, Worker};
use crate::state::AppState;

/// Les modèles connus, du préféré au plus ancien. Le premier installé sert ; « Télécharger » prend le premier.
///
/// bge-m3 (XLM-RoBERTa, 1024 dimensions) : sur un banc de 36 questions sur des documents réels en français, le bon
/// fichier vient en tête 72 % des fois, contre 61 % avec multilingual-e5-small, et figure dans les trois premiers
/// 86 % des fois, contre 72 %. Il pèse 2,3 Go au lieu de 470 Mo.
const MODELS: [Model; 2] = [
    Model {
        spec: crate::model_files::ModelSpec {
            repo: "BAAI/bge-m3",
            legacy_dir: "bge-m3",
            legacy_revision: "5617a9f61b028005a4858fdac845db406aefb181",
            files: &["config.json", "tokenizer.json", "pytorch_model.bin"],
        },
        size_mb: 2_270,
        prefixes: None,
        cls: true,
    },
    Model {
        spec: crate::model_files::ModelSpec {
            repo: "intfloat/multilingual-e5-small",
            legacy_dir: "multilingual-e5-small",
            // Révision que figeaient les versions précédentes d’Alfred.
            legacy_revision: "614241f622f53c4eeff9890bdc4f31cfecc418b3",
            files: &["config.json", "tokenizer.json", "model.safetensors"],
        },
        size_mb: 470,
        prefixes: Some(("query: ", "passage: ")),
        cls: false,
    },
];
/// Modèle des vecteurs calculés avant qu’Alfred ne note le modèle de l’index.
const FIRST_MODEL: &str = "intfloat/multilingual-e5-small";

/// Un modèle de la recherche par le sens.
pub struct Model {
    spec: crate::model_files::ModelSpec,
    /// Taille annoncée à l’utilisateur avant le téléchargement.
    size_mb: u64,
    /// Préfixes de la question et du passage (e5) ; aucun pour bge-m3.
    prefixes: Option<(&'static str, &'static str)>,
    /// Vecteur du premier jeton (bge-m3) ; sinon moyenne des jetons (e5).
    cls: bool,
}

impl Model {
    fn prefix(&self, query: bool) -> &'static str {
        self.prefixes.map_or("", |(question, passage)| if query { question } else { passage })
    }

    fn of(repo: &str) -> Option<&'static Model> {
        MODELS.iter().find(|model| model.spec.repo == repo)
    }
}

const BATCH: usize = 32;
const MAX_TOKENS: usize = 512;
/// Jetons d’un passage de calcul sur la carte : les textes courts y sont mis bout à bout. Au-delà, le masque
/// (longueur²) coûte plus que le lot ne fait gagner : mesuré sur bge-m3, 2 048 jetons donnent 20 passages/s contre
/// 33 un par un.
const PACK_TOKENS: usize = 512;
const MAX_RESULTS: usize = 100;

fn quoted(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

fn literal(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

// ---------------------------------------------------------------------------------------------------------------
// Modèle
// ---------------------------------------------------------------------------------------------------------------

/// Calcule des vecteurs normalisés. `query` : une question ; sinon un passage indexé.
pub trait Embedder: Send + Sync {
    fn embed(&self, texts: &[String], query: bool) -> AppResult<Vec<Vec<f32>>>;
    /// Le modèle, noté avec l’index : un autre modèle fait tout recalculer.
    fn model(&self) -> &str;
    /// Charge le modèle d’avance, s’il se charge.
    fn warm(&self) {}
    /// Rend la mémoire du modèle s’il n’a pas servi depuis `idle`.
    fn rest(&self, _idle: Duration) {}
}

fn model_error(error: impl std::fmt::Display) -> AppError {
    AppError::new(format!("Modèle de recherche sémantique : {error}"))
}

/// Ce que la configuration du modèle dit de son architecture.
#[derive(serde::Deserialize)]
struct Config {
    hidden_size: usize,
    num_attention_heads: usize,
    intermediate_size: usize,
    num_hidden_layers: usize,
    max_position_embeddings: usize,
    layer_norm_eps: f64,
    hidden_act: String,
    #[serde(default)]
    model_type: String,
    #[serde(default = "two")]
    type_vocab_size: usize,
    #[serde(default)]
    pad_token_id: u32,
}

fn two() -> usize {
    2
}

impl Config {
    fn read(dir: &Path) -> AppResult<(Self, String)> {
        let text = std::fs::read_to_string(dir.join("config.json"))?;
        Ok((serde_json::from_str(&text).map_err(model_error)?, text))
    }

    fn roberta(&self) -> bool {
        self.model_type == "xlm-roberta"
    }

    /// Position du premier jeton : XLM-RoBERTa numérote après le jeton de remplissage.
    fn position_offset(&self) -> usize {
        if self.roberta() { self.pad_token_id as usize + 1 } else { 0 }
    }
}

/// Le découpeur en jetons du modèle. Un long texte est coupé à `MAX_TOKENS` jetons, marques de début et de fin
/// comprises, comme le fait sentence-transformers : le vecteur est celui de la référence.
fn tokenizer(dir: &Path) -> AppResult<tokenizers::Tokenizer> {
    let mut tokenizer = tokenizers::Tokenizer::from_file(dir.join("tokenizer.json")).map_err(model_error)?;
    tokenizer
        .with_truncation(Some(tokenizers::TruncationParams { max_length: MAX_TOKENS, ..Default::default() }))
        .map_err(model_error)?;
    tokenizer.with_padding(None);
    Ok(tokenizer)
}

/// Les poids du modèle, en safetensors ou au format de PyTorch (`pytorch_model.bin`, lu sans Python).
fn weights(dir: &Path) -> AppResult<std::collections::HashMap<String, candle_core::Tensor>> {
    let safetensors = dir.join("model.safetensors");
    if safetensors.is_file() {
        return candle_core::safetensors::load(safetensors, &candle_core::Device::Cpu).map_err(model_error);
    }
    Ok(candle_core::pickle::read_all(dir.join("pytorch_model.bin")).map_err(model_error)?.into_iter().collect())
}

/// Calcul dans Alfred avec candle, en dernier recours.
struct Candle {
    model: CandleModel,
    tokenizer: tokenizers::Tokenizer,
    info: &'static Model,
    pad: u32,
}

enum CandleModel {
    Bert(candle_transformers::models::bert::BertModel),
    Roberta(candle_transformers::models::xlm_roberta::XLMRobertaModel),
}

impl Candle {
    fn load(dir: &Path, info: &'static Model) -> AppResult<Self> {
        use candle_core::{DType, Device};
        let (config, text) = Config::read(dir)?;
        let tokenizer = tokenizer(dir)?;
        let vb = candle_nn::VarBuilder::from_tensors(weights(dir)?, DType::F32, &Device::Cpu);
        let model = if config.roberta() {
            let config = serde_json::from_str(&text).map_err(model_error)?;
            CandleModel::Roberta(candle_transformers::models::xlm_roberta::XLMRobertaModel::new(&config, vb).map_err(model_error)?)
        } else {
            let config = serde_json::from_str(&text).map_err(model_error)?;
            CandleModel::Bert(candle_transformers::models::bert::BertModel::load(vb, &config).map_err(model_error)?)
        };
        Ok(Candle { model, tokenizer, info, pad: config.pad_token_id })
    }
}

impl Embedder for Candle {
    fn embed(&self, texts: &[String], query: bool) -> AppResult<Vec<Vec<f32>>> {
        use candle_core::{Device, Tensor};
        if texts.is_empty() {
            return Ok(Vec::new());
        }
        let prefix = self.info.prefix(query);
        let inputs: Vec<String> = texts.iter().map(|text| format!("{prefix}{text}")).collect();
        let encodings = self.tokenizer.encode_batch(inputs, true).map_err(model_error)?;
        let length = encodings.iter().map(|encoding| encoding.get_ids().len().min(MAX_TOKENS)).max().unwrap_or(1).max(1);
        let mut ids = Vec::with_capacity(texts.len() * length);
        let mut mask = Vec::with_capacity(texts.len() * length);
        for encoding in &encodings {
            let tokens = &encoding.get_ids()[..encoding.get_ids().len().min(MAX_TOKENS)];
            for index in 0..length {
                ids.push(tokens.get(index).copied().unwrap_or(self.pad));
                mask.push(u32::from(index < tokens.len()));
            }
        }
        let shape = (texts.len(), length);
        let ids = Tensor::from_vec(ids, shape, &Device::Cpu).map_err(model_error)?;
        let mask = Tensor::from_vec(mask, shape, &Device::Cpu).map_err(model_error)?;
        let types = ids.zeros_like().map_err(model_error)?;
        let output = match &self.model {
            CandleModel::Bert(model) => model.forward(&ids, &types, Some(&mask)),
            CandleModel::Roberta(model) => model.forward(&ids, &mask, &types, None, None, None),
        }
        .map_err(model_error)?;
        let pooled = if self.info.cls {
            output.narrow(1, 0, 1).and_then(|first| first.squeeze(1)).map_err(model_error)?
        } else {
            // Moyenne des jetons réels.
            let mask = mask.to_dtype(candle_core::DType::F32).map_err(model_error)?.unsqueeze(2).map_err(model_error)?;
            let summed = output.broadcast_mul(&mask).and_then(|masked| masked.sum(1)).map_err(model_error)?;
            let counts = mask.sum(1).map_err(model_error)?;
            summed.broadcast_div(&counts).map_err(model_error)?
        };
        // Norme 1 : le produit scalaire devient la similarité cosinus.
        let norm = pooled.sqr().and_then(|squared| squared.sum_keepdim(1)).and_then(|sum| sum.sqrt()).map_err(model_error)?;
        pooled.broadcast_div(&norm).and_then(|normalized| normalized.to_vec2::<f32>()).map_err(model_error)
    }

    fn model(&self) -> &str {
        self.info.spec.repo
    }
}

/// Premier argument qui fait de l’exécutable le processus de la recherche par le sens ; suivent `gpu` ou `cpu`, le
/// dépôt du modèle (`BAAI/bge-m3` ; absent : multilingual-e5-small) et son dossier.
pub const WORKER_FLAG: &str = "--embed-worker";

/// Encodeur calculé par ggml (`qwentts-sys`) : la carte graphique (Metal, Vulkan), ou le processeur seul.
#[cfg(any(target_os = "macos", all(windows, target_arch = "x86_64")))]
struct Ggml {
    network: Mutex<qwentts_sys::E5>,
    tokenizer: tokenizers::Tokenizer,
    info: &'static Model,
    /// Plongements des jetons, sur le processeur, en demi-précision (500 Mo pour bge-m3 au lieu de 1 Go).
    words: candle_core::Tensor,
}

#[cfg(any(target_os = "macos", all(windows, target_arch = "x86_64")))]
impl Ggml {
    fn load(dir: &Path, info: &'static Model, cpu_only: bool) -> AppResult<Self> {
        use candle_core::DType;
        let (config, _) = Config::read(dir)?;
        if config.hidden_act != "gelu" {
            return Err(model_error(format!("activation {} non prise en charge", config.hidden_act)));
        }
        let tokenizer = tokenizer(dir)?;
        let mut weights = weights(dir)?;
        let words = weights
            .remove("embeddings.word_embeddings.weight")
            .ok_or_else(|| model_error("poids des jetons absents"))?
            .to_dtype(DType::F16)
            .map_err(model_error)?;
        let shape = qwentts_sys::E5Shape {
            width: config.hidden_size,
            heads: config.num_attention_heads,
            mlp: config.intermediate_size,
            layers: config.num_hidden_layers,
            positions: config.max_position_embeddings,
            eps: config.layer_norm_eps as f32,
            token_types: config.type_vocab_size,
            position_offset: config.position_offset(),
            cls: info.cls,
            // Sur la carte, les matrices en demi-précision : même classement, moitié de la mémoire. Le processeur
            // garde la pleine précision.
            half: !cpu_only,
        };
        let network = qwentts_sys::E5::load(shape, cpu_only, crate::compute_worker::threads(), |name| {
            weights.remove(name)?.to_dtype(DType::F32).ok()?.flatten_all().ok()?.to_vec1::<f32>().ok()
        })
        .map_err(model_error)?;
        Ok(Self { network: Mutex::new(network), tokenizer, info, words })
    }

    fn device(&self) -> String {
        self.network.lock().unwrap_or_else(std::sync::PoisonError::into_inner).device()
    }
}

#[cfg(any(target_os = "macos", all(windows, target_arch = "x86_64")))]
impl Embedder for Ggml {
    /// Les textes vont à la carte par paquets d’au plus `PACK_TOKENS` jetons, bout à bout : sans remplissage, chaque
    /// vecteur est celui du texte calculé seul.
    fn embed(&self, texts: &[String], query: bool) -> AppResult<Vec<Vec<f32>>> {
        use candle_core::{DType, Device, Tensor};
        let prefix = self.info.prefix(query);
        let network = self.network.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut tokens: Vec<Vec<u32>> = Vec::with_capacity(texts.len());
        for text in texts {
            let encoding = self.tokenizer.encode(format!("{prefix}{text}"), true).map_err(model_error)?;
            tokens.push(encoding.get_ids()[..encoding.get_ids().len().min(MAX_TOKENS)].to_vec());
        }
        let mut vectors = Vec::with_capacity(texts.len());
        let mut start = 0;
        while start < tokens.len() {
            let mut end = start + 1;
            let mut total = tokens[start].len();
            while end < tokens.len() && total + tokens[end].len() <= PACK_TOKENS {
                total += tokens[end].len();
                end += 1;
            }
            let ids: Vec<u32> = tokens[start..end].concat();
            let words = Tensor::new(ids.as_slice(), &Device::Cpu)
                .and_then(|ids| self.words.index_select(&ids, 0))
                .and_then(|words| words.to_dtype(DType::F32))
                .and_then(|words| words.flatten_all())
                .and_then(|words| words.to_vec1::<f32>())
                .map_err(model_error)?;
            let lengths: Vec<usize> = tokens[start..end].iter().map(Vec::len).collect();
            vectors.extend(network.embed(&words, &lengths).map_err(model_error)?);
            start = end;
        }
        Ok(vectors)
    }

    fn model(&self) -> &str {
        self.info.spec.repo
    }
}

/// Le processus de la recherche par le sens, jusqu’à la fin de son entrée.
#[cfg(any(target_os = "macos", all(windows, target_arch = "x86_64")))]
pub fn worker_main(args: Vec<std::ffi::OsString>) -> i32 {
    let (mode, dir, info) = match &args[..] {
        [mode, dir] => (mode, dir, &MODELS[1]),
        [mode, repo, dir] => match Model::of(&repo.to_string_lossy()) {
            Some(info) => (mode, dir, info),
            None => return 2,
        },
        _ => return 2,
    };
    crate::compute_worker::serve(
        || {
            let model = Ggml::load(Path::new(dir), info, mode == "cpu")?;
            // À blanc : la carte y prépare ses programmes, et un pilote qui ne va pas se voit.
            model.embed(&["Bonjour".to_string()], true)?;
            let device = model.device();
            Ok((model, device))
        },
        |model, args| {
            let texts: Vec<String> = serde_json::from_value(args["texts"].clone()).map_err(model_error)?;
            Ok(json!(model.embed(&texts, args["query"] == json!(true))?))
        },
    )
}

#[cfg(not(any(target_os = "macos", all(windows, target_arch = "x86_64"))))]
pub fn worker_main(_args: Vec<std::ffi::OsString>) -> i32 {
    println!("{}", json!({ "error": "moteur absent de cet ordinateur" }));
    1
}

/// Où calculer : 0, le processus sur la carte graphique ; 1, le processus sur le processeur ; 2, dans Alfred avec
/// candle. Monte d’un cran à chaque panne, jusqu’au prochain lancement d’Alfred.
static FALLBACK: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

fn fall_back(reason: &str) {
    let level = FALLBACK.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    log::warn!("Recherche par le sens : {reason} ; calcul {}", if level == 0 { "sur le processeur" } else { "dans Alfred" });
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
    Worker(Worker),
    Local(Box<Candle>),
}

impl Remote {
    fn load(dir: &Path, info: &'static Model) -> AppResult<Self> {
        Ok(Self { dir: dir.into(), info, engine: Mutex::new(Self::start(dir, info)?), questions: Default::default() })
    }

    fn start(dir: &Path, info: &'static Model) -> AppResult<RemoteEngine> {
        while cfg!(any(target_os = "macos", all(windows, target_arch = "x86_64"))) {
            let mode = match FALLBACK.load(std::sync::atomic::Ordering::SeqCst) {
                0 => "gpu",
                1 => "cpu",
                _ => break,
            };
            // Le dossier vient en dernier : `Worker::start` l’ajoute.
            let launch = std::env::current_exe()
                .map_err(|error| Failure::Crashed(error.to_string()))
                .and_then(|exe| Worker::start(&exe, &[WORKER_FLAG, mode, info.spec.repo], dir));
            match launch {
                Ok(worker) => return Ok(RemoteEngine::Worker(worker)),
                Err(failure) => fall_back(&failure.into_error().message),
            }
        }
        Ok(RemoteEngine::Local(Box::new(Candle::load(dir, info)?)))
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
                RemoteEngine::Worker(worker) => match worker.call(&json!({ "texts": texts, "query": query })) {
                    Ok(vectors) => match serde_json::from_value::<Vec<Vec<f32>>>(vectors) {
                        Ok(vectors) if vectors.len() == texts.len() => return Ok(vectors),
                        _ => "réponse inattendue".to_string(),
                    },
                    Err(failure) => failure.into_error().message,
                },
            };
            fall_back(&reason);
            *engine = Self::start(&self.dir, self.info)?;
        }
    }
}

/// Les vecteurs calculés par un service compatible OpenAI (`ai_providers`). Son modèle s’appelle
/// `remote:<hôte>/<modèle>` : passer d’un modèle à l’autre recalcule l’index.
struct ServiceEmbedder {
    remote: crate::ai_providers::RemoteProvider,
    id: String,
}

impl ServiceEmbedder {
    fn new(remote: crate::ai_providers::RemoteProvider) -> Self {
        Self { id: remote.id(), remote }
    }
}

impl Embedder for ServiceEmbedder {
    fn embed(&self, texts: &[String], _query: bool) -> AppResult<Vec<Vec<f32>>> {
        // Appelé dans un fil bloquant (boucle de fond, recherche) : l’appel réseau y attend sa réponse, borné.
        crate::ai_providers::block_on(crate::ai_providers::embed(&self.remote, texts)).map_err(|error| model_error(error.message))
    }

    fn model(&self) -> &str {
        &self.id
    }
}

/// Sans usage pendant ce temps, et aucune fenêtre d’Alfred devant : le modèle rend sa mémoire (2 à 2,5 Go pour bge-m3).
const IDLE: Duration = Duration::from_secs(600);

type Load = dyn Fn() -> AppResult<Arc<dyn Embedder>> + Send + Sync;

/// Le modèle local, chargé au premier calcul (0,7 à 0,9 s, fichier en cache) et rendu au repos ([`IDLE`]). Son nom se lit
/// sans le charger : la boucle de fond et l’index de la mémoire n’en ont besoin que s’il y a un texte à calculer.
struct OnDemand {
    name: &'static str,
    load: Box<Load>,
    /// Le verrou est gardé pendant le chargement : un second calcul attend le même modèle.
    loaded: Mutex<Option<Arc<dyn Embedder>>>,
    used: Mutex<std::time::Instant>,
}

impl OnDemand {
    fn new(name: &'static str, load: Box<Load>) -> Self {
        Self { name, load, loaded: Mutex::default(), used: Mutex::new(std::time::Instant::now()) }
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
        vectors
    }

    fn model(&self) -> &str {
        self.name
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

/// Une recherche par le sens est-elle possible : un module a un index, ou la mémoire sert ?
fn searchable(state: &AppState) -> bool {
    let module = state.try_space().is_some_and(|space| space.module_ids().iter().any(|id| space.module(id).is_ok_and(|manifest| !manifest.semantic.is_empty())));
    module || crate::memory::settings::load(state).is_ok_and(|settings| settings.any_active())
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
fn rest() {
    if !FOCUSED.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_empty() {
        return;
    }
    let loaded = model_state().lock().ok().and_then(|current| current.loaded.clone());
    if let Some(model) = loaded {
        model.rest(IDLE);
    }
}

#[derive(Default)]
struct ModelState {
    loaded: Option<Arc<dyn Embedder>>,
    downloading: Option<(u64, u64)>,
    error: Option<String>,
    /// Modèle installé qu’Alfred n’a pas pu charger (format non pris en charge, fichier illisible).
    damaged: Option<String>,
}

fn model_state() -> &'static Mutex<ModelState> {
    static STATE: OnceLock<Mutex<ModelState>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(ModelState::default()))
}

/// Le modèle à charger : le premier installé de `MODELS`.
fn installed(state: &AppState) -> Option<(&'static Model, crate::model_files::Installed)> {
    MODELS.iter().find_map(|model| Some((model, model.spec.installed(&state.data_dir)?)))
}

/// Remplace le modèle (tests).
#[cfg(test)]
fn use_embedder(embedder: Arc<dyn Embedder>) {
    model_state().lock().unwrap().loaded = Some(embedder);
}

/// Le modèle, s’il est installé ; `None` sinon. Un modèle local se charge à son premier calcul ([`OnDemand`]). Un modèle qu’Alfred n’a pas su charger (une révision au
/// format changé) n’est pas rechargé à chaque passage : l’erreur reste jusqu’au prochain téléchargement.
pub(crate) fn embedder(state: &AppState) -> AppResult<Option<Arc<dyn Embedder>>> {
    // Un service (celui de l’utilisateur ou le service IA d’Alfred) : aucun modèle local à charger.
    if let Some(remote) = crate::ai_providers::resolve_blocking(state, crate::ai_providers::Capability::Embeddings)?.remote() {
        return Ok(Some(Arc::new(ServiceEmbedder::new(remote.clone()))));
    }
    {
        let current = model_state().lock().map_err(|_| model_error("indisponible"))?;
        if let Some(loaded) = current.loaded.clone() {
            return Ok(Some(loaded));
        }
        if let Some(damaged) = current.damaged.clone() {
            return Err(AppError::new(damaged));
        }
    }
    let Some((info, installed)) = installed(state) else {
        return Ok(None);
    };
    let events = state.events.clone();
    let load = move || -> AppResult<Arc<dyn Embedder>> {
        Remote::load(&installed.dir, info).map(|model| Arc::new(model) as Arc<dyn Embedder>).map_err(|error| {
            let detail = error.message.trim_start_matches("Modèle de recherche sémantique : ").to_string();
            let error = model_error(crate::model_files::unsupported(&info.spec, &installed, &detail));
            if let Ok(mut current) = model_state().lock() {
                current.damaged = Some(error.message.clone());
                current.loaded = None;
            }
            // Aucun abonné : l’événement est simplement perdu.
            let _ = events.send(crate::events::AppEvent { name: "semantic:changed".into(), payload: Value::Null });
            error
        })
    };
    let loaded: Arc<dyn Embedder> = Arc::new(OnDemand::new(info.spec.repo, Box::new(load)));
    model_state().lock().map_err(|_| model_error("indisponible"))?.loaded = Some(loaded.clone());
    Ok(Some(loaded))
}

/// État du modèle préféré (`MODELS[0]`). `current` : le modèle qui sert en attendant, s’il est plus ancien.
pub fn model_status(state: &AppState) -> Value {
    let preferred = &MODELS[0];
    let current = model_state().lock().ok();
    let downloading = current.as_ref().and_then(|current| current.downloading);
    let error = current.as_ref().and_then(|current| current.error.clone());
    let damaged = current.as_ref().and_then(|current| current.damaged.clone());
    let installed = installed(state);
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
        "revision": installed.as_ref().filter(|_| ready).map(|(_, installed)| crate::model_files::short_revision(&installed.revision)),
        "current": installed.as_ref().filter(|_| !ready).map(|(model, _)| model.spec.repo),
    })
}

/// Télécharge la dernière révision du modèle préféré depuis la source des modèles (Hugging Face ou un miroir),
/// fichier par fichier, en vérifiant chacun avec l’empreinte ou la taille que la source annonce.
pub fn download(state: Arc<AppState>) -> AppResult<()> {
    {
        let mut current = model_state().lock().map_err(|_| model_error("indisponible"))?;
        if current.downloading.is_some() {
            return Ok(());
        }
        current.downloading = Some((0, MODELS[0].size_mb * 1024 * 1024));
        current.error = None;
    }
    crate::blocking::spawn(async move {
        let result = fetch_all(&state).await;
        if let Ok(mut current) = model_state().lock() {
            current.downloading = None;
            current.error = result.as_ref().err().map(|error| error.message.clone());
            if result.is_ok() {
                // La révision téléchargée sera chargée au prochain passage ; l’index se recalcule si le modèle change.
                current.damaged = None;
                current.loaded = None;
            }
        }
        state.emit("semantic:changed", Value::Null);
        if result.is_ok() {
            kick();
        }
    });
    Ok(())
}

async fn fetch_all(state: &Arc<AppState>) -> AppResult<String> {
    let notified = std::sync::atomic::AtomicU64::new(0);
    let notifier = state.clone();
    let preferred = &MODELS[0];
    crate::model_files::fetch(&preferred.spec, state, preferred.size_mb * 1024 * 1024, model_error, move |received, total| {
        if let Ok(mut current) = model_state().lock() {
            current.downloading = Some((received, total));
        }
        if received >= notified.load(std::sync::atomic::Ordering::Relaxed) + 8 * 1024 * 1024 {
            notified.store(received, std::sync::atomic::Ordering::Relaxed);
            notifier.emit("semantic:changed", Value::Null);
        }
    })
    .await
}

// ---------------------------------------------------------------------------------------------------------------
// Index
// ---------------------------------------------------------------------------------------------------------------

fn ensure_tables(db: &Connection) -> AppResult<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS _alfred_semantic (
           module TEXT NOT NULL, id TEXT NOT NULL, definition TEXT NOT NULL, PRIMARY KEY (module, id));
         CREATE TABLE IF NOT EXISTS _alfred_vectors (
           module TEXT NOT NULL, idx TEXT NOT NULL, row_id INTEGER NOT NULL, vector BLOB NOT NULL,
           PRIMARY KEY (module, idx, row_id));
         CREATE TABLE IF NOT EXISTS _alfred_vector_queue (
           module TEXT NOT NULL, idx TEXT NOT NULL, row_id INTEGER NOT NULL, PRIMARY KEY (module, idx, row_id));
         CREATE TABLE IF NOT EXISTS _alfred_vector_model (id INTEGER PRIMARY KEY CHECK (id = 1), model TEXT NOT NULL);",
    )?;
    Ok(())
}

/// Les vecteurs de l’espace sont-ils ceux de `model` ? Sinon, ils ne se comparent pas à ses questions : tout est
/// effacé et remis en file, et la boucle de fond recalcule l’index avec le nouveau modèle. Les vecteurs d’avant
/// cette note sont ceux de multilingual-e5-small.
fn match_model(db: &Connection, model: &str) -> AppResult<()> {
    let noted: Option<String> = db.query_row("SELECT model FROM _alfred_vector_model WHERE id = 1", [], |row| row.get(0)).ok();
    let noted = match noted {
        Some(noted) if noted == model => return Ok(()),
        Some(noted) => noted,
        None => {
            let any: bool = db.query_row("SELECT EXISTS (SELECT 1 FROM _alfred_vectors)", [], |row| row.get(0))?;
            if any { FIRST_MODEL.to_string() } else { model.to_string() }
        }
    };
    db.execute_batch("BEGIN IMMEDIATE;")?;
    let result = (|| -> AppResult<()> {
        if noted != model {
            db.execute("DELETE FROM _alfred_vectors", [])?;
            let mut statement = db.prepare("SELECT module, id, definition FROM _alfred_semantic")?;
            let indexes: Vec<(String, String, String)> =
                statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?.filter_map(Result::ok).collect();
            drop(statement);
            for (module, id, definition) in indexes {
                let Ok(index) = serde_json::from_str::<IndexDecl>(&definition) else { continue };
                // Une table disparue (module en cours de migration) se remettra en file à la prochaine synchronisation.
                let _ = db.execute(
                    &format!("INSERT OR IGNORE INTO _alfred_vector_queue SELECT ?1, ?2, rowid FROM {}", quoted(&index.table)),
                    params![module, id],
                );
            }
        }
        db.execute("INSERT OR REPLACE INTO _alfred_vector_model (id, model) VALUES (1, ?1)", [model])?;
        Ok(())
    })();
    match result {
        Ok(()) => db.execute_batch("COMMIT;")?,
        Err(error) => {
            let _ = db.execute_batch("ROLLBACK;");
            return Err(error);
        }
    }
    Ok(())
}

fn trigger_names(module: &str, index: &str) -> [String; 3] {
    let base = format!("_alfred_sem_{}{}", table_prefix(module), index.replace('-', "_"));
    ["ai", "au", "ad"].map(|suffix| format!("{base}_{suffix}"))
}

fn drop_index(db: &Connection, module: &str, id: &str) -> AppResult<()> {
    for name in trigger_names(module, id) {
        db.execute_batch(&format!("DROP TRIGGER IF EXISTS {};", quoted(&name)))?;
    }
    for table in ["_alfred_vectors", "_alfred_vector_queue"] {
        db.execute(&format!("DELETE FROM {table} WHERE module = ?1 AND idx = ?2"), params![module, id])?;
    }
    db.execute("DELETE FROM _alfred_semantic WHERE module = ?1 AND id = ?2", params![module, id])?;
    Ok(())
}

fn create_index(db: &Connection, module: &str, index: &IndexDecl) -> AppResult<()> {
    let [ai, au, ad] = trigger_names(module, &index.id).map(|name| quoted(&name));
    let target = quoted(&index.table);
    let (module_literal, id_literal) = (literal(module), literal(&index.id));
    let watched = index.columns.iter().chain(&index.files).map(|column| quoted(column)).collect::<Vec<_>>().join(", ");
    // Les fichiers cités partent en file : leur texte s’ajoute à la ligne quand il est lu (`file_text.rs`).
    crate::file_text::ensure_table(db)?;
    let enqueue = crate::file_text::enqueue_sql(module, &index.files);
    db.execute_batch(&format!(
        "CREATE TRIGGER {ai} AFTER INSERT ON {target} BEGIN
           {enqueue}
           INSERT OR IGNORE INTO _alfred_vector_queue VALUES ({module_literal}, {id_literal}, new.rowid);
         END;
         CREATE TRIGGER {au} AFTER UPDATE OF {watched} ON {target} BEGIN
           {enqueue}
           INSERT OR IGNORE INTO _alfred_vector_queue VALUES ({module_literal}, {id_literal}, new.rowid);
         END;
         CREATE TRIGGER {ad} AFTER DELETE ON {target} BEGIN
           DELETE FROM _alfred_vectors WHERE module = {module_literal} AND idx = {id_literal} AND row_id = old.rowid;
           DELETE FROM _alfred_vector_queue WHERE module = {module_literal} AND idx = {id_literal} AND row_id = old.rowid;
         END;
         INSERT OR IGNORE INTO _alfred_vector_queue SELECT {module_literal}, {id_literal}, rowid FROM {target};"
    ))?;
    crate::file_text::enqueue_existing(db, module, index)?;
    Ok(())
}

fn intact(db: &Connection, module: &str, id: &str) -> AppResult<bool> {
    let [ai, au, ad] = trigger_names(module, id);
    let count: i64 = db.query_row(
        "SELECT count(*) FROM sqlite_master WHERE type = 'trigger' AND name IN (?1, ?2, ?3)",
        params![ai, au, ad],
        |row| row.get(0),
    )?;
    Ok(count == 3)
}

fn validate(db: &Connection, space: &Space, module: &str, index: &IndexDecl) -> Result<(), String> {
    if !valid_id(&index.id) {
        return Err(format!("Identifiant d’index invalide : « {} ».", index.id));
    }
    if !owned_tables(db, space, module).map_err(|error| error.message)?.contains(&index.table) {
        return Err(format!("La table « {} » n’existe pas dans le module.", index.table));
    }
    let mut statement = db.prepare("SELECT name FROM pragma_table_info(?1)").map_err(|error| error.to_string())?;
    let existing: Vec<String> =
        statement.query_map([&index.table], |row| row.get(0)).map_err(|error| error.to_string())?.filter_map(Result::ok).collect();
    if index.columns.is_empty() {
        return Err("Un index sémantique nomme au moins une colonne (`columns`).".into());
    }
    for column in index.columns.iter().chain(&index.files).chain(std::iter::once(&index.key().to_string())) {
        if !existing.contains(column) {
            return Err(format!("La colonne « {column} » n’existe pas dans « {} ».", index.table));
        }
    }
    Ok(())
}

/// Met les index d’un module en accord avec sa déclaration ; une ligne déjà calculée garde son vecteur tant que la
/// déclaration ne change pas.
pub fn sync(space: &Space, module: &str, problems: &mut Vec<MigrationProblem>) -> AppResult<()> {
    let Ok(manifest) = space.module(module) else { return Ok(()) };
    let db = crate::space_db::open(space)?;
    ensure_tables(&db)?;
    let mut statement = db.prepare("SELECT id, definition FROM _alfred_semantic WHERE module = ?1")?;
    let applied: Vec<(String, String)> =
        statement.query_map([module], |row| Ok((row.get(0)?, row.get(1)?)))?.filter_map(Result::ok).collect();
    drop(statement);
    for (id, _) in applied.iter().filter(|(id, _)| !manifest.semantic.iter().any(|index| &index.id == id)) {
        drop_index(&db, module, id)?;
    }
    for index in &manifest.semantic {
        let definition = serde_json::to_string(index)?;
        let current = applied.iter().find(|(id, _)| id == &index.id).map(|(_, definition)| definition.as_str());
        let file = format!("module.json (semantic « {} »)", index.id);
        if let Err(message) = validate(&db, space, module, index) {
            problems.push(MigrationProblem { module: module.to_string(), file, message });
            continue;
        }
        if current == Some(definition.as_str()) && intact(&db, module, &index.id)? {
            continue;
        }
        db.execute_batch("BEGIN;")?;
        let result = (|| -> AppResult<()> {
            if current == Some(definition.as_str()) {
                // Même déclaration, déclencheurs emportés (table recréée) : on les repose et on recalcule tout,
                // les numéros de ligne ayant pu changer.
                for name in trigger_names(module, &index.id) {
                    db.execute_batch(&format!("DROP TRIGGER IF EXISTS {};", quoted(&name)))?;
                }
                db.execute("DELETE FROM _alfred_vectors WHERE module = ?1 AND idx = ?2", params![module, index.id])?;
            } else {
                drop_index(&db, module, &index.id)?;
            }
            create_index(&db, module, index)?;
            db.execute(
                "INSERT OR REPLACE INTO _alfred_semantic (module, id, definition) VALUES (?1, ?2, ?3)",
                params![module, index.id, definition],
            )?;
            Ok(())
        })();
        match result {
            Ok(()) => db.execute_batch("COMMIT;")?,
            Err(error) => {
                let _ = db.execute_batch("ROLLBACK;");
                problems.push(MigrationProblem { module: module.to_string(), file, message: error.message });
            }
        }
    }
    Ok(())
}

pub fn drop_module(db: &Connection, module: &str) -> AppResult<()> {
    ensure_tables(db)?;
    let mut statement = db.prepare("SELECT id FROM _alfred_semantic WHERE module = ?1")?;
    let ids: Vec<String> = statement.query_map([module], |row| row.get(0))?.filter_map(Result::ok).collect();
    drop(statement);
    for id in ids {
        drop_index(db, module, &id)?;
    }
    Ok(())
}

fn to_blob(vector: &[f32]) -> Vec<u8> {
    vector.iter().flat_map(|value| value.to_le_bytes()).collect()
}

/// Produit scalaire d’un vecteur rangé (`to_blob`) et de la question, lu dans la base sans copie. Seize sommes
/// avancent ensemble : le compilateur les calcule en parallèle. Mesuré sur 23 131 vecteurs : 40 ms au lieu de 69 à 176.
fn similarity(bytes: &[u8], query: &[f32]) -> f32 {
    let (blocks, rest) = bytes.as_chunks::<4>().0.as_chunks::<16>();
    let (query_blocks, query_rest) = query.as_chunks::<16>();
    let mut sums = [0f32; 16];
    for (block, values) in blocks.iter().zip(query_blocks) {
        for i in 0..16 {
            sums[i] += f32::from_le_bytes(block[i]) * values[i];
        }
    }
    let tail: f32 = rest.iter().zip(query_rest).map(|(a, b)| f32::from_le_bytes(*a) * b).sum();
    sums.iter().sum::<f32>() + tail
}

/// Calcule les vecteurs en attente de l’espace, par lots ; rend le nombre de lignes traitées.
#[cfg(test)]
pub fn index_pending(space: &Space, model: &dyn Embedder, limit: usize) -> AppResult<usize> {
    index_pending_except(space, model, limit, &std::collections::BTreeSet::new())
}

/// Comme [`index_pending`], sans les lignes des modules `excluded` : un module secret ne part pas vers une API
/// d’embeddings publique (`ai_secret`). Ses lignes restent en attente, jusqu’à un modèle secret.
pub fn index_pending_except(space: &Space, model: &dyn Embedder, limit: usize, excluded: &std::collections::BTreeSet<String>) -> AppResult<usize> {
    let db = crate::space_db::open(space)?;
    ensure_tables(&db)?;
    match_model(&db, model.model())?;
    let mut done = 0;
    while done < limit {
        let batch: Vec<(String, String, i64)> = {
            let excluded_json = serde_json::to_string(excluded)?;
            let mut statement = db.prepare(
                "SELECT module, idx, row_id FROM _alfred_vector_queue WHERE module NOT IN (SELECT value FROM json_each(?2)) LIMIT ?1",
            )?;
            let rows = statement
                .query_map(params![BATCH as i64, excluded_json], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
                .filter_map(Result::ok)
                .collect();
            rows
        };
        if batch.is_empty() {
            break;
        }
        let mut texts = Vec::new();
        let mut targets = Vec::new();
        for (module, idx, row_id) in &batch {
            let declaration = space.module(module).ok().and_then(|manifest| manifest.semantic.into_iter().find(|index| &index.id == idx));
            let text: Option<String> = declaration.and_then(|index| {
                let mut columns = index.columns.iter().map(|column| format!("COALESCE(CAST(t.{} AS TEXT), '')", quoted(column))).collect::<Vec<_>>();
                // Le texte des fichiers cités, une fois lu, suit celui des colonnes.
                if !index.files.is_empty() {
                    columns.push(crate::file_text::text_sql(module, &index.files, "t."));
                }
                let columns = columns.join(" || char(10) || ");
                db.query_row(&format!("SELECT {columns} FROM {} AS t WHERE t.rowid = ?1", quoted(&index.table)), [row_id], |row| row.get(0)).ok()
            });
            match text.map(|text: String| text.trim().chars().take(4_000).collect::<String>()).filter(|text| !text.is_empty()) {
                Some(text) => {
                    texts.push(text);
                    targets.push((module.clone(), idx.clone(), *row_id));
                }
                None => {
                    db.execute("DELETE FROM _alfred_vectors WHERE module = ?1 AND idx = ?2 AND row_id = ?3", params![module, idx, row_id])?;
                }
            }
        }
        let vectors = model.embed(&texts, false)?;
        db.execute_batch("BEGIN;")?;
        for ((module, idx, row_id), vector) in targets.iter().zip(vectors) {
            db.execute(
                "INSERT OR REPLACE INTO _alfred_vectors (module, idx, row_id, vector) VALUES (?1, ?2, ?3, ?4)",
                params![module, idx, row_id, to_blob(&vector)],
            )?;
        }
        for (module, idx, row_id) in &batch {
            db.execute("DELETE FROM _alfred_vector_queue WHERE module = ?1 AND idx = ?2 AND row_id = ?3", params![module, idx, row_id])?;
        }
        db.execute_batch("COMMIT;")?;
        done += batch.len();
    }
    Ok(done)
}

fn counts(db: &Connection, module: &str, index: &str) -> AppResult<(i64, i64)> {
    let indexed = db.query_row("SELECT count(*) FROM _alfred_vectors WHERE module = ?1 AND idx = ?2", params![module, index], |row| row.get(0))?;
    let pending = db.query_row("SELECT count(*) FROM _alfred_vector_queue WHERE module = ?1 AND idx = ?2", params![module, index], |row| row.get(0))?;
    Ok((indexed, pending))
}

fn declared(space: &Space, module: &str, index: &str) -> AppResult<IndexDecl> {
    let mut problems = Vec::new();
    sync(space, module, &mut problems)?;
    let manifest = space.module(module)?;
    let found = manifest.semantic.into_iter().find(|declared| declared.id == index).ok_or_else(|| {
        AppError::new(format!("L’index sémantique « {index} » n’est pas déclaré dans `semantic` du module."))
    })?;
    if let Some(problem) = problems.iter().find(|problem| problem.file.contains(&format!("« {index} »"))) {
        return Err(AppError::new(format!("Index sémantique inutilisable : {}", problem.message)));
    }
    Ok(found)
}

pub fn status(space: &Space, module: &str, index: &str) -> AppResult<Value> {
    let declaration = declared(space, module, index)?;
    let db = crate::space_db::open(space)?;
    let (indexed, pending) = counts(&db, module, index)?;
    let mut value = json!({ "indexed": indexed, "pending": pending });
    if !declaration.files.is_empty() {
        value["files"] = crate::file_text::counts(space, module)?;
    }
    Ok(value)
}

/// Les lignes les plus proches du sens de `text`, avec leur similarité (de -1 à 1, plus grand = plus proche).
pub fn search(space: &Space, module: &str, index: &str, text: &str, limit: usize, model: &dyn Embedder) -> AppResult<Value> {
    let declaration = declared(space, module, index)?;
    let db = crate::space_db::open(space)?;
    match_model(&db, model.model())?;
    let (_, pending) = counts(&db, module, index)?;
    if text.trim().is_empty() {
        return Ok(json!({ "pending": pending, "results": [] }));
    }
    let query = model.embed(&[text.trim().to_string()], true)?.into_iter().next().unwrap_or_default();
    let mut statement = db.prepare("SELECT row_id, vector FROM _alfred_vectors WHERE module = ?1 AND idx = ?2")?;
    let mut scored: Vec<(i64, f32)> = statement
        .query_map(params![module, index], |row| Ok((row.get::<_, i64>(0)?, similarity(row.get_ref(1)?.as_blob()?, &query))))?
        .filter_map(Result::ok)
        .collect();
    scored.sort_by(|a, b| b.1.total_cmp(&a.1));
    scored.truncate(limit.min(MAX_RESULTS));
    let key_sql = format!("SELECT {} FROM {} WHERE rowid = ?1", quoted(declaration.key()), quoted(&declaration.table));
    let mut results = Vec::new();
    for (row_id, score) in scored {
        let key = db.query_row(&key_sql, [row_id], |row| {
            Ok(match row.get_ref(0)? {
                rusqlite::types::ValueRef::Integer(number) => json!(number),
                rusqlite::types::ValueRef::Real(number) => json!(number),
                rusqlite::types::ValueRef::Text(text) => json!(String::from_utf8_lossy(text)),
                _ => Value::Null,
            })
        });
        if let Ok(key) = key {
            results.push(json!({ "key": key, "score": (f64::from(score) * 1000.0).round() / 1000.0 }));
        }
    }
    Ok(json!({ "pending": pending, "results": results }))
}

// ---------------------------------------------------------------------------------------------------------------
// Boucle de fond et commandes
// ---------------------------------------------------------------------------------------------------------------

fn wake() -> &'static tokio::sync::Notify {
    static WAKE: OnceLock<tokio::sync::Notify> = OnceLock::new();
    WAKE.get_or_init(tokio::sync::Notify::new)
}

pub fn kick() {
    wake().notify_one();
}

/// Le fournisseur des vecteurs a changé (`ai_providers`) : l’index se recalcule si le modèle n’est plus le même.
pub fn provider_changed() {
    kick();
}

/// Calcule en fond les vecteurs en attente, tant que le modèle est installé.
pub fn start(state: Arc<AppState>) {
    crate::blocking::spawn(async move {
        loop {
            let _ = tokio::time::timeout(Duration::from_secs(10), wake().notified()).await;
            let _ = tokio::task::spawn_blocking(rest).await;
            let Some(space) = state.try_space() else { continue };
            let worker = state.clone();
            let result = tokio::task::spawn_blocking(move || -> AppResult<usize> {
                match embedder(&worker)? {
                    Some(model) => index_pending_except(&space, model.as_ref(), 512, &excluded(&worker)?),
                    None => Ok(0),
                }
            })
            .await;
            match result {
                Ok(Ok(count)) if count > 0 => {
                    state.emit("semantic:changed", Value::Null);
                    kick();
                }
                Ok(Err(error)) => log::error!("recherche sémantique : {}", error.message),
                _ => {}
            }
        }
    });
}

/// Modules dont les lignes ne partent pas vers le fournisseur des vecteurs : les modules secrets, quand il est public.
pub(crate) fn excluded(state: &AppState) -> AppResult<std::collections::BTreeSet<String>> {
    let provider = crate::ai_providers::resolve_blocking(state, crate::ai_providers::Capability::Embeddings)?;
    if crate::ai_secret::provider_secret(state, &provider) {
        return Ok(Default::default());
    }
    Ok(crate::ai_secret::secret_modules(state))
}

pub(crate) fn missing_model() -> AppError {
    AppError::new(
        "La recherche par le sens n’est pas encore installée : l’utilisateur télécharge son modèle dans Réglages → Général.",
    )
}

pub async fn handle(state: &Arc<AppState>, command: &str, args: &Value) -> Option<AppResult<Value>> {
    match command {
        "semantic.model" => Some(Ok(model_status(state))),
        "semantic.download" => Some(download(state.clone()).map(|()| model_status(state))),
        "frame.semantic.search" | "frame.semantic.status" => {
            let state = state.clone();
            let command = command.to_string();
            let args = args.clone();
            let result = tokio::task::spawn_blocking(move || -> AppResult<Value> {
                let subject: Subject = arg(&args, "subject")?;
                let index: String = arg(&args, "index")?;
                let space = state.space()?;
                if command == "frame.semantic.status" {
                    let mut value = status(&space, &subject.module, &index)?;
                    let remote = crate::ai_providers::resolve_blocking(&state, crate::ai_providers::Capability::Embeddings)?.remote().is_some();
                    value["model"] = if remote { json!("ready") } else { model_status(&state)["status"].clone() };
                    return Ok(value);
                }
                let text: String = arg(&args, "text")?;
                if excluded(&state)?.contains(&subject.module) {
                    return Err(crate::ai_secret::refused(&subject.module, "la recherche par le sens passe par une API publique."));
                }
                let limit: Option<usize> = opt_arg(&args, "limit")?;
                let model = embedder(&state)?.ok_or_else(missing_model)?;
                search(&space, &subject.module, &index, &text, limit.unwrap_or(10), model.as_ref())
            })
            .await
            .unwrap_or_else(|_| Err(AppError::new("La recherche par le sens a échoué.")));
            kick();
            Some(result)
        }
        _ => None,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::space::ModuleManifest;
    use crate::space_db::{apply_migrations, run};

    #[test]
    fn a_stored_vector_is_compared_without_a_copy() {
        for size in [0, 5, 16, 37, 1024] {
            let a: Vec<f32> = (0..size).map(|i| (i as f32 * 0.37).sin()).collect();
            let b: Vec<f32> = (0..size).map(|i| (i as f32 * 0.11).cos()).collect();
            let plain: f32 = a.iter().zip(&b).map(|(a, b)| a * b).sum();
            assert!((similarity(&to_blob(&a), &b) - plain).abs() < 1e-3, "{size}");
        }
    }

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
        }));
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
        let broken = OnDemand::new("faux", Box::new(|| Err(AppError::new("Image illisible."))));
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
        let Ok(worker) = Worker::start(Path::new("python3"), &["-c", script], dir.path()) else { panic!("faux encodeur") };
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

    /// Le vrai modèle, pour les bancs (`ALFRED_E5_DIR`, et `ALFRED_EMBED_MODEL` si ce n’est pas bge-m3).
    #[cfg(any(target_os = "macos", all(windows, target_arch = "x86_64")))]
    pub(crate) fn real_model() -> Option<Box<dyn Embedder>> {
        let dir = std::env::var_os("ALFRED_E5_DIR")?;
        Some(Box::new(Ggml::load(Path::new(&dir), tested_model(), false).unwrap()))
    }

    /// Banc de pertinence (`docs/bancs/recherche.json`, données inventées) : part des questions dont le bon document est
    /// premier, dans les 3 et dans les 10 premiers. Ne descend pas sous la mesure du 2026-12-23 (75, 87, 94).
    /// `ALFRED_E5_DIR=… cargo test --lib banc_ -- --ignored --nocapture`.
    #[cfg(any(target_os = "macos", all(windows, target_arch = "x86_64")))]
    #[test]
    #[ignore]
    fn banc_de_la_recherche_par_le_sens() {
        let Some(model) = real_model() else { return };
        let bench: Value = serde_json::from_str(include_str!("../../docs/bancs/recherche.json")).unwrap();
        let documents: Vec<(&String, String)> = bench["documents"].as_object().unwrap().iter().map(|(id, text)| (id, text.as_str().unwrap().to_string())).collect();
        let vectors = model.embed(&documents.iter().map(|(_, text)| text.clone()).collect::<Vec<_>>(), false).unwrap();
        let (mut found, mut asked) = ([0; 3], 0);
        for question in bench["questions"].as_array().unwrap() {
            let expected: Vec<&str> = question["attendu"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
            if expected.is_empty() {
                continue;
            }
            asked += 1;
            let query = &model.embed(&[question["question"].as_str().unwrap().to_string()], true).unwrap()[0];
            let mut ranked: Vec<(f32, &str)> = vectors.iter().zip(&documents).map(|(vector, (id, _))| (similarity(&to_blob(vector), query), id.as_str())).collect();
            ranked.sort_by(|a, b| b.0.total_cmp(&a.0));
            let rank = ranked.iter().position(|(_, id)| expected.contains(id)).unwrap();
            for (slot, limit) in found.iter_mut().zip([1, 3, 10]) {
                *slot += usize::from(rank < limit);
            }
        }
        let shares = found.map(|count| (100.0 * count as f64 / asked as f64).round());
        println!("recherche par le sens, {} : premier {} %, 3 premiers {} %, 10 premiers {} %", model.model(), shares[0], shares[1], shares[2]);
        assert!(shares[0] >= 74.0 && shares[1] >= 86.0 && shares[2] >= 93.0, "{shares:?}");
    }

    /// Vecteurs de test : un sac de mots haché, assez pour vérifier que la ligne qui partage les mots de la question
    /// sort la première.
    struct Words;

    impl Embedder for Words {
        fn model(&self) -> &str {
            "mots"
        }

        fn embed(&self, texts: &[String], _query: bool) -> AppResult<Vec<Vec<f32>>> {
            Ok(texts
                .iter()
                .map(|text| {
                    let mut vector = vec![0.0f32; 64];
                    for word in text.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|word| word.len() > 2) {
                        let hash = word.bytes().fold(7u32, |acc, byte| acc.wrapping_mul(31).wrapping_add(u32::from(byte)));
                        vector[(hash % 64) as usize] += 1.0;
                    }
                    let norm = vector.iter().map(|value| value * value).sum::<f32>().sqrt().max(1e-6);
                    vector.iter().map(|value| value / norm).collect()
                })
                .collect())
        }
    }

    #[test]
    fn rows_are_queued_indexed_and_ranked_by_meaning() {
        let dir = tempfile::tempdir().unwrap();
        let space = Space::open_or_create(dir.path(), Some("Test")).unwrap();
        let manifest = ModuleManifest {
            id: "notes".into(),
            name: "Notes".into(),
            semantic: vec![IndexDecl { id: "sens".into(), table: "notes_n".into(), key: "uid".into(), columns: vec!["titre".into(), "corps".into()], files: vec![] }],
            ..Default::default()
        };
        space.write_module(&manifest).unwrap();
        let migrations = space.module_dir("notes").join("migrations");
        std::fs::create_dir_all(&migrations).unwrap();
        std::fs::write(migrations.join("0001.sql"), "CREATE TABLE notes_n (uid TEXT PRIMARY KEY, titre TEXT, corps TEXT);").unwrap();
        run(&space, "notes", "INSERT INTO notes_n VALUES ('a', 'Facture électricité', 'Montant de la facture électricité de mars')", &[], true).unwrap();
        assert!(apply_migrations(&space).unwrap().is_empty());
        run(&space, "notes", "INSERT INTO notes_n VALUES ('b', 'Vacances', 'Réserver hôtel montagne')", &[], true).unwrap();
        assert_eq!(status(&space, "notes", "sens").unwrap(), json!({ "indexed": 0, "pending": 2 }));

        assert_eq!(index_pending(&space, &Words, 100).unwrap(), 2);
        assert_eq!(status(&space, "notes", "sens").unwrap(), json!({ "indexed": 2, "pending": 0 }));
        let found = search(&space, "notes", "sens", "réserver un hôtel", 5, &Words).unwrap();
        assert_eq!(found["results"][0]["key"], "b", "{found}");

        // Une modification remet la ligne en file ; une suppression retire son vecteur.
        run(&space, "notes", "UPDATE notes_n SET corps = 'Réserver hôtel et facture' WHERE uid = 'b'", &[], true).unwrap();
        assert_eq!(status(&space, "notes", "sens").unwrap()["pending"], 1);
        run(&space, "notes", "DELETE FROM notes_n WHERE uid = 'a'", &[], true).unwrap();
        assert_eq!(status(&space, "notes", "sens").unwrap(), json!({ "indexed": 1, "pending": 1 }));

        // Un autre module ne cherche pas dans cet index et ne lit pas les vecteurs.
        assert!(search(&space, "autre", "sens", "x", 5, &Words).is_err());
        assert!(run(&space, "notes", "SELECT * FROM _alfred_vectors", &[], false).is_err());
    }

    /// Un autre modèle : les mêmes mots, sous un autre nom.
    struct OtherWords;

    impl Embedder for OtherWords {
        fn model(&self) -> &str {
            "autres-mots"
        }

        fn embed(&self, texts: &[String], query: bool) -> AppResult<Vec<Vec<f32>>> {
            Words.embed(texts, query)
        }
    }

    #[test]
    fn a_new_model_recomputes_the_whole_index() {
        let dir = tempfile::tempdir().unwrap();
        let space = Space::open_or_create(dir.path(), Some("Test")).unwrap();
        let manifest = ModuleManifest {
            id: "notes".into(),
            name: "Notes".into(),
            semantic: vec![IndexDecl { id: "sens".into(), table: "notes_n".into(), key: "uid".into(), columns: vec!["corps".into()], files: vec![] }],
            ..Default::default()
        };
        space.write_module(&manifest).unwrap();
        let migrations = space.module_dir("notes").join("migrations");
        std::fs::create_dir_all(&migrations).unwrap();
        std::fs::write(migrations.join("0001.sql"), "CREATE TABLE notes_n (uid TEXT PRIMARY KEY, corps TEXT);").unwrap();
        assert!(apply_migrations(&space).unwrap().is_empty());
        run(&space, "notes", "INSERT INTO notes_n VALUES ('a', 'Facture électricité'), ('b', 'Réserver hôtel montagne')", &[], true).unwrap();
        assert_eq!(index_pending(&space, &Words, 100).unwrap(), 2);
        // Les vecteurs d’un autre modèle ne servent pas : tout repart en file, la recherche attend le recalcul.
        let found = search(&space, "notes", "sens", "hôtel", 5, &OtherWords).unwrap();
        assert_eq!(found, json!({ "pending": 2, "results": [] }));
        assert_eq!(index_pending(&space, &OtherWords, 100).unwrap(), 2);
        assert_eq!(search(&space, "notes", "sens", "réserver hôtel", 5, &OtherWords).unwrap()["results"][0]["key"], "b");
        // Le même modèle ne recalcule rien.
        assert_eq!(index_pending(&space, &OtherWords, 100).unwrap(), 0);
    }

    /// Le modèle installé dans `ALFRED_E5_DIR` (dépôt dans `ALFRED_EMBED_MODEL`, bge-m3 par défaut) : le sens
    /// l’emporte sur les mots.
    #[test]
    #[ignore]
    fn the_local_model_ranks_by_meaning() {
        let Ok(dir) = std::env::var("ALFRED_E5_DIR") else { return };
        let model = Candle::load(Path::new(&dir), tested_model()).unwrap();
        let texts = vec!["Facture EDF du mois de mars".to_string(), "Recette de la tarte aux pommes".to_string()];
        let passages = model.embed(&texts, false).unwrap();
        let query = &model.embed(&["dépenses d’énergie".to_string()], true).unwrap()[0];
        let score = |vector: &Vec<f32>| vector.iter().zip(query).map(|(a, b)| a * b).sum::<f32>();
        assert!(score(&passages[0]) > score(&passages[1]));
        use_embedder(Arc::new(model));
    }

    fn tested_model() -> &'static Model {
        Model::of(&std::env::var("ALFRED_EMBED_MODEL").unwrap_or_else(|_| MODELS[0].spec.repo.into())).unwrap()
    }

    /// ggml rend les vecteurs de candle, seul ou par paquets, sur la carte en demi-précision comme sur le processeur
    /// (`ALFRED_E5_DIR` ; ignoré par défaut).
    #[cfg(any(target_os = "macos", all(windows, target_arch = "x86_64")))]
    #[test]
    #[ignore]
    fn ggml_gives_the_vectors_of_candle() {
        let Ok(dir) = std::env::var("ALFRED_E5_DIR") else { return };
        let dir = Path::new(&dir);
        let phrase = "facture du mois de mars pour la maison, réglée par virement le 12 avril ";
        let texts: Vec<String> = [1, 3, 8, 40, 80].iter().flat_map(|n| [phrase.repeat(*n), format!("{n} Recette de la tarte aux pommes 🍎 " ), format!("Meeting notes {n}")]).collect();
        let timed = |name: &str, model: &dyn Embedder| {
            for (count, words) in [(1usize, 1usize), (16, 8), (16, 40)] {
                let batch: Vec<String> = (0..count).map(|i| format!("{i} {}", phrase.repeat(words))).collect();
                model.embed(&batch, false).unwrap();
                let started = std::time::Instant::now();
                model.embed(&batch, false).unwrap();
                eprintln!("{name} : {count} textes × {words} : {:?}", started.elapsed());
            }
        };
        let reference = Candle::load(dir, tested_model()).unwrap();
        timed("candle", &reference);
        // Un par un et en lot : le remplissage de candle ne change rien.
        let expected = reference.embed(&texts, false).unwrap();
        for cpu_only in [false, true] {
            let model = Ggml::load(dir, tested_model(), cpu_only).unwrap();
            timed(&model.device(), &model);
            let alone: Vec<Vec<f32>> = texts.iter().flat_map(|text| model.embed(std::slice::from_ref(text), false).unwrap()).collect();
            for got in [model.embed(&texts, false).unwrap(), alone] {
                let worst = expected.iter().zip(&got).map(|(a, b)| 1.0 - a.iter().zip(b).map(|(x, y)| x * y).sum::<f32>()).fold(0.0, f32::max);
                eprintln!("{} : plus grand écart (1 − cosinus) {worst}", model.device());
                assert!(worst < 1e-3, "{worst}");
            }
        }
    }
}
