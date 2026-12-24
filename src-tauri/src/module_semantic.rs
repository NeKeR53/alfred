//! Recherche sémantique : retrouver des lignes par le sens (« facture d’électricité » trouve « note EDF de mars »),
//! sans que les données quittent l’ordinateur. Le module déclare ses index dans `semantic` de `module.json` ;
//! Alfred calcule pour chaque ligne un ou plusieurs vecteurs avec un modèle local (EmbeddingGemma, français compris, lu
//! par llama.cpp sur la carte graphique ou le processeur), les range dans la base de l’espace, et compare la question à
//! toutes les lignes. Un long texte se coupe en passages : la ligne vaut son meilleur passage.
//!
//! Le modèle (318 Mo) se télécharge une fois, quand l’utilisateur l’accepte dans Réglages › Modèles ; un poste qui a
//! déjà un modèle plus ancien le reçoit en arrière-plan. Tant qu’il manque ou s’il ne se charge pas, bge-m3 ou
//! multilingual-e5-small sert s’il est installé. Des déclencheurs d’Alfred mettent chaque ligne écrite en file ; une
//! boucle de fond calcule les vecteurs en attente.
//!
//! **Changement de modèle.** Les vecteurs portent le nom de leur modèle. Un autre modèle prépare le nouvel index à côté :
//! l’ancien répond jusqu’à la fin, lignes modifiées entre-temps comprises, puis il est effacé ([`Stage`]).

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};

use crate::error::{arg, opt_arg, AppError, AppResult};
use crate::permissions::Subject;
use crate::space::{valid_id, IndexDecl, Space};
use crate::space_db::{owned_tables, table_prefix, MigrationProblem};
use crate::compute_worker::{Failure, Worker};
use crate::state::AppState;

/// Les modèles connus, du préféré au plus ancien. Le premier installé sert ; « Télécharger » prend le premier.
///
/// EmbeddingGemma 300M (Google, conditions d’utilisation de Gemma, usage commercial permis) : sur
/// `docs/bancs/recherche.json`, le bon document vient en tête 89 % des fois, contre 75 % avec bge-m3, et figure dans les
/// trois premiers 95 % des fois, contre 87 %. 334 Mo au lieu de 2,3 Go, et 0,9 Go de mémoire au lieu de 2,5.
///
/// bge-m3 (XLM-RoBERTa, 1024 dimensions) : sur un banc de 36 questions sur des documents réels en français, le bon
/// fichier vient en tête 72 % des fois, contre 61 % avec multilingual-e5-small, et figure dans les trois premiers
/// 86 % des fois, contre 72 %. Il pèse 2,3 Go au lieu de 470 Mo.
static MODELS: [Model; 3] = [
    Model {
        spec: crate::model_files::ModelSpec {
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
        spec: crate::model_files::ModelSpec {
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
        spec: crate::model_files::ModelSpec {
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
const FIRST_MODEL: &str = "intfloat/multilingual-e5-small";

/// Un modèle de la recherche par le sens.
pub struct Model {
    spec: crate::model_files::ModelSpec,
    /// Taille annoncée à l’utilisateur avant le téléchargement.
    size_mb: u64,
    /// Préfixes de la question et du passage ; aucun pour bge-m3.
    prefixes: Option<(&'static str, &'static str)>,
    kind: Kind,
}

/// Comment un modèle se lit.
#[derive(Clone, Copy)]
enum Kind {
    /// Un fichier GGUF, par llama.cpp (`llamavl-sys`).
    Gguf,
    /// Un encodeur BERT, par `qwentts-sys` ou candle. `cls` : le vecteur du premier jeton (bge-m3) ; sinon la moyenne
    /// des jetons (e5).
    Bert { cls: bool },
}

impl Model {
    fn prefix(&self, query: bool) -> &'static str {
        self.prefixes.map_or("", |(question, passage)| if query { question } else { passage })
    }

    /// Ce modèle se calcule-t-il sur cet ordinateur ?
    fn runs_here(&self) -> bool {
        matches!(self.kind, Kind::Bert { .. }) || llamavl_sys::available()
    }

    /// Le modèle que « Télécharger » prend.
    fn preferred() -> &'static Model {
        MODELS.iter().find(|model| model.runs_here()).expect("un modèle BERT se calcule partout")
    }

    fn cls(&self) -> bool {
        matches!(self.kind, Kind::Bert { cls: true })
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
/// Jetons d’un calcul d’EmbeddingGemma : la longueur qu’il accepte. Les textes courts s’y mettent ensemble.
#[cfg(any(target_os = "macos", all(windows, target_arch = "x86_64")))]
const GGUF_TOKENS: i32 = 2_048;
/// Un texte plus long se coupe en passages de cette longueur (caractères), avec un peu du passage d’avant. Mesuré : un
/// détail à la fin d’un long texte se retrouve 3 fois sur 3, contre 0 sans coupe ; de 400 à 1 800, même résultat.
const PASSAGE: usize = 1_200;
const PASSAGE_OVERLAP: usize = 150;
/// Passages au plus par ligne (environ cinq pages) : un livre entier dans une ligne n’occupe pas l’index à lui seul.
const MAX_PASSAGES: usize = 12;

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
    /// Le modèle `name`, celui d’un index d’avant, s’il peut encore répondre pendant que le nouvel index se prépare.
    fn former(&self, _name: &str) -> Option<Arc<dyn Embedder>> {
        None
    }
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
        let pooled = if self.info.cls() {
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
/// dépôt du modèle (`BAAI/bge-m3`… ; absent : multilingual-e5-small) et son dossier.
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
            cls: info.cls(),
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

/// Un modèle GGUF, lu par llama.cpp.
#[cfg(any(target_os = "macos", all(windows, target_arch = "x86_64")))]
struct Gguf {
    encoder: Mutex<llamavl_sys::Encoder>,
    info: &'static Model,
}

#[cfg(any(target_os = "macos", all(windows, target_arch = "x86_64")))]
impl Embedder for Gguf {
    fn embed(&self, texts: &[String], query: bool) -> AppResult<Vec<Vec<f32>>> {
        let prefix = self.info.prefix(query);
        let texts: Vec<String> = texts.iter().map(|text| format!("{prefix}{text}")).collect();
        self.encoder.lock().unwrap_or_else(std::sync::PoisonError::into_inner).embed(&texts).map_err(model_error)
    }

    fn model(&self) -> &str {
        self.info.spec.repo
    }
}

/// Le modèle chargé dans ce processus, et où il calcule.
#[cfg(any(target_os = "macos", all(windows, target_arch = "x86_64")))]
fn open(dir: &Path, info: &'static Model, cpu_only: bool) -> AppResult<(Box<dyn Embedder>, String)> {
    if matches!(info.kind, Kind::Bert { .. }) {
        let model = Ggml::load(dir, info, cpu_only)?;
        let device = model.device();
        return Ok((Box::new(model), device));
    }
    let options = llamavl_sys::ReaderOptions { cpu_only, threads: crate::compute_worker::threads() as i32, context: GGUF_TOKENS };
    let encoder = llamavl_sys::Encoder::load(&dir.join(info.spec.files[0]), options).map_err(model_error)?;
    let device = encoder.device();
    Ok((Box::new(Gguf { encoder: Mutex::new(encoder), info }), device))
}

/// Le processus de la recherche par le sens, jusqu’à la fin de son entrée.
#[cfg(any(target_os = "macos", all(windows, target_arch = "x86_64")))]
pub fn worker_main(args: Vec<std::ffi::OsString>) -> i32 {
    let (mode, repo, dir) = match &args[..] {
        [mode, dir] => (mode, FIRST_MODEL.to_string(), dir),
        [mode, repo, dir] => (mode, repo.to_string_lossy().to_string(), dir),
        _ => return 2,
    };
    let Some(info) = Model::of(&repo) else { return 2 };
    crate::compute_worker::serve(
        || {
            let (model, device) = open(Path::new(dir), info, mode == "cpu")?;
            // À blanc : la carte y prépare ses programmes, et un pilote qui ne va pas se voit.
            model.embed(&["Bonjour".to_string()], true)?;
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
    Worker(Worker),
    Local(Box<Candle>),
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
            // Le dossier vient en dernier : `Worker::start` l’ajoute.
            let launch = std::env::current_exe()
                .map_err(|error| Failure::Crashed(error.to_string()))
                .and_then(|exe| Worker::start(&exe, &[WORKER_FLAG, mode, info.spec.repo], dir));
            match launch {
                Ok(worker) => return Ok(RemoteEngine::Worker(worker)),
                Err(failure) => {
                    let reason = failure.into_error().message;
                    fall_back(info, &reason);
                    last = Some(reason);
                }
            }
        }
        if matches!(info.kind, Kind::Gguf) {
            return Err(model_error(last.unwrap_or_else(|| "le calcul s’est arrêté deux fois".into())));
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
            fall_back(self.info, &reason);
            *engine = Self::start(&self.dir, self.info)?;
        }
    }
}

/// Les vecteurs calculés par un service compatible OpenAI (`ai_providers`). Son modèle s’appelle
/// `remote:<hôte>/<modèle>` : passer d’un modèle à l’autre recalcule l’index.
struct ServiceEmbedder {
    remote: crate::ai_providers::RemoteProvider,
    id: String,
    former: Box<Former>,
}

impl ServiceEmbedder {
    fn new(remote: crate::ai_providers::RemoteProvider, former: Box<Former>) -> Self {
        Self { id: remote.id(), remote, former }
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
    module || crate::memory::has_vectors(state)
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
fn installed(state: &AppState) -> Option<(&'static Model, crate::model_files::Installed)> {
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
fn use_embedder(embedder: Arc<dyn Embedder>) {
    model_state().lock().unwrap().loaded = Some(embedder);
}

/// Le modèle, s’il est installé ; `None` sinon. Un modèle local se charge à son premier calcul ([`OnDemand`]). Un modèle qu’Alfred n’a pas su charger (une révision au
/// format changé) n’est pas rechargé à chaque passage : l’erreur reste jusqu’au prochain téléchargement.
pub(crate) fn embedder(state: &AppState) -> AppResult<Option<Arc<dyn Embedder>>> {
    // Un service (celui de l’utilisateur ou le service IA d’Alfred) : aucun modèle local à charger.
    if let Some(remote) = crate::ai_providers::resolve_blocking(state, crate::ai_providers::Capability::Embeddings)?.remote() {
        return Ok(Some(Arc::new(ServiceEmbedder::new(remote.clone(), former_models(state)))));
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
    installed: crate::model_files::Installed,
    events: tokio::sync::broadcast::Sender<crate::events::AppEvent>,
    former: Box<Former>,
) -> Arc<dyn Embedder> {
    let load = move || -> AppResult<Arc<dyn Embedder>> {
        Remote::load(&installed.dir, info).map(|model| Arc::new(model) as Arc<dyn Embedder>).map_err(|error| {
            let detail = error.message.trim_start_matches("Modèle de recherche sémantique : ").to_string();
            let error = model_error(crate::model_files::unsupported(&info.spec, &installed, &detail));
            if let Ok(mut current) = model_state().lock() {
                current.damaged = Some((info.spec.repo, error.message.clone()));
                // Le prochain usage prend un modèle plus ancien, s’il y en a un.
                current.loaded.take_if(|model| model.model() == info.spec.repo);
                current.former.take_if(|model| model.model() == info.spec.repo);
            }
            // Aucun abonné : l’événement est simplement perdu.
            let _ = events.send(crate::events::AppEvent { name: "semantic:changed".into(), payload: Value::Null });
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
        "revision": installed.as_ref().filter(|_| ready).map(|(_, installed)| crate::model_files::short_revision(&installed.revision)),
        "current": installed.as_ref().filter(|_| !ready).map(|(model, _)| model.spec.repo),
        "former": if ready { former_installed(state) } else { Vec::new() },
    })
}

/// Les modèles d’avant restés sur le disque, que plus aucun index ne lit : l’utilisateur peut en libérer la place.
/// Alfred ne les efface jamais seul, le cache de Hugging Face peut servir à d’autres programmes.
fn former_installed(state: &AppState) -> Vec<Value> {
    let preferred = Model::preferred();
    let kept: Vec<(&Model, crate::model_files::Installed)> = MODELS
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
                let bytes: u64 = model.spec.files.iter().filter_map(|file| std::fs::metadata(installed.dir.join(file)).ok()).map(|meta| meta.len()).sum();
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
fn models_in_use(state: &AppState) -> AppResult<Vec<String>> {
    let mut used = Vec::new();
    if let Some(space) = state.try_space() {
        let db = crate::space_db::open(&space)?;
        ensure_tables(&db)?;
        used.extend(noted_model(&db)?);
    }
    used.extend(crate::memory::vector_model(state)?);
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
    model.spec.remove_from_cache(&crate::model_files::hub_cache()).map_err(failed)?;
    // La copie des premières versions d’Alfred, dans ses données.
    for file in model.spec.files {
        crate::best_effort::missing_ok(std::fs::remove_file(state.data_dir.join("models").join(model.spec.legacy_dir).join(file))).map_err(failed)?;
    }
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
fn ensure_after_startup(state: &Arc<AppState>) {
    if cfg!(test) {
        return;
    }
    let state = Arc::downgrade(state);
    let _ = std::thread::Builder::new().name("semantic-download".into()).spawn(move || {
        std::thread::sleep(STARTUP_DELAY);
        let Some(state) = state.upgrade() else { return };
        let local = crate::ai_providers::resolve_blocking(&state, crate::ai_providers::Capability::Embeddings).is_ok_and(|provider| provider.remote().is_none());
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
    crate::blocking::spawn(async move {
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
            crate::memory::kick();
        }
    });
    Ok(())
}

async fn fetch_all(state: &Arc<AppState>) -> AppResult<String> {
    let notified = std::sync::atomic::AtomicU64::new(0);
    let notifier = state.clone();
    let preferred = Model::preferred();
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
         CREATE TABLE IF NOT EXISTS _alfred_vector_model (id INTEGER PRIMARY KEY CHECK (id = 1), model TEXT NOT NULL);
         -- Les vecteurs, un par passage. `_alfred_vectors` garde ceux d’avant les passages, un par ligne, au modèle noté.
         CREATE TABLE IF NOT EXISTS _alfred_passages (
           model TEXT NOT NULL, module TEXT NOT NULL, idx TEXT NOT NULL, row_id INTEGER NOT NULL, part INTEGER NOT NULL,
           vector BLOB NOT NULL, PRIMARY KEY (model, module, idx, row_id, part));
         -- L’index qui se prépare : son modèle, si celui d’avant répond encore, et les lignes à calculer.
         CREATE TABLE IF NOT EXISTS _alfred_vector_next_model (
           id INTEGER PRIMARY KEY CHECK (id = 1), model TEXT NOT NULL, former INTEGER NOT NULL);
         CREATE TABLE IF NOT EXISTS _alfred_vector_next (
           module TEXT NOT NULL, idx TEXT NOT NULL, row_id INTEGER NOT NULL, PRIMARY KEY (module, idx, row_id));",
    )?;
    Ok(())
}

/// `work` d’un seul tenant : tout, ou rien.
fn transaction<T>(db: &Connection, work: impl FnOnce() -> AppResult<T>) -> AppResult<T> {
    db.execute_batch("BEGIN IMMEDIATE;")?;
    match work() {
        Ok(value) => {
            db.execute_batch("COMMIT;")?;
            Ok(value)
        }
        Err(error) => {
            let _ = db.execute_batch("ROLLBACK;");
            Err(error)
        }
    }
}

/// Le modèle de l’index qui répond. Les vecteurs d’avant cette note sont ceux de multilingual-e5-small.
fn noted_model(db: &Connection) -> AppResult<Option<String>> {
    if let Some(noted) = db.query_row("SELECT model FROM _alfred_vector_model WHERE id = 1", [], |row| row.get(0)).optional()? {
        return Ok(Some(noted));
    }
    let any: bool = db.query_row("SELECT EXISTS (SELECT 1 FROM _alfred_vectors)", [], |row| row.get(0))?;
    Ok(any.then(|| FIRST_MODEL.to_string()))
}

/// L’index qui se prépare : son modèle, et si celui d’avant répond en attendant.
fn next_model(db: &Connection) -> AppResult<Option<(String, bool)>> {
    Ok(db.query_row("SELECT model, former FROM _alfred_vector_next_model WHERE id = 1", [], |row| Ok((row.get(0)?, row.get(1)?))).optional()?)
}

/// Où en est l’index de l’espace pour un modèle.
enum Stage {
    /// Ses vecteurs répondent.
    Serving,
    /// Ses vecteurs se calculent à côté. `noted` : le modèle de l’index d’avant ; `former` : ce modèle, s’il peut encore
    /// lire une question. Sans lui, les vecteurs déjà calculés répondent.
    Building { noted: String, former: Option<Arc<dyn Embedder>> },
}

/// Met l’index en accord avec `model`. Un autre modèle que celui noté : toutes les lignes partent dans la file du nouvel
/// index, et l’ancien reste en place jusqu’à [`finish`]. Le modèle noté revient (service coupé, modèle abîmé) : le nouvel
/// index est abandonné, l’ancien n’a rien perdu.
fn stage(db: &Connection, model: &dyn Embedder) -> AppResult<Stage> {
    let name = model.model();
    let set_noted = || db.execute("INSERT OR REPLACE INTO _alfred_vector_model (id, model) VALUES (1, ?1)", [name]);
    let Some(noted) = noted_model(db)? else {
        set_noted()?;
        return Ok(Stage::Serving);
    };
    let next = next_model(db)?;
    if noted == name {
        if next.is_some() {
            transaction(db, || abandon(db, &noted))?;
        }
        return Ok(Stage::Serving);
    }
    let former = model.former(&noted);
    if next.as_ref() != Some(&(name.to_string(), former.is_some())) {
        transaction(db, || {
            if next_model(db)?.is_none_or(|(next, _)| next != name) {
                prepare(db, &noted)?;
            }
            db.execute("INSERT OR REPLACE INTO _alfred_vector_next_model (id, model, former) VALUES (1, ?1, ?2)", params![name, former.is_some()])?;
            Ok(())
        })?;
    }
    Ok(Stage::Building { noted, former })
}

/// Toutes les lignes dans la file du nouvel index. Celles qui attendaient n’ont plus de vecteur juste : l’ancien index
/// les perd, pour savoir les refaire s’il revient ([`abandon`]).
fn prepare(db: &Connection, noted: &str) -> AppResult<()> {
    db.execute("DELETE FROM _alfred_passages WHERE model <> ?1", [noted])?;
    db.execute_batch(
        "DELETE FROM _alfred_vector_next;
         DELETE FROM _alfred_passages WHERE (module, idx, row_id) IN (SELECT module, idx, row_id FROM _alfred_vector_queue);
         DELETE FROM _alfred_vectors WHERE (module, idx, row_id) IN (SELECT module, idx, row_id FROM _alfred_vector_queue);
         DELETE FROM _alfred_vector_queue;",
    )?;
    enqueue_every_row(db, "_alfred_vector_next")
}

fn enqueue_every_row(db: &Connection, queue: &str) -> AppResult<()> {
    let mut statement = db.prepare("SELECT module, id, definition FROM _alfred_semantic")?;
    let indexes: Vec<(String, String, String)> =
        statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?.collect::<Result<_, _>>()?;
    for (module, id, definition) in indexes {
        let Ok(index) = serde_json::from_str::<IndexDecl>(&definition) else { continue };
        // Une table disparue (module en cours de migration) se remettra en file à la prochaine synchronisation.
        let _ = db.execute(&format!("INSERT OR IGNORE INTO {queue} SELECT ?1, ?2, rowid FROM {}", quoted(&index.table)), params![module, id]);
    }
    Ok(())
}

/// Le nouvel index est abandonné. Les lignes sans vecteur dans l’ancien se recalculent.
fn abandon(db: &Connection, noted: &str) -> AppResult<()> {
    db.execute("DELETE FROM _alfred_passages WHERE model <> ?1", [noted])?;
    db.execute_batch("DELETE FROM _alfred_vector_next; DELETE FROM _alfred_vector_next_model;")?;
    enqueue_every_row(db, "_alfred_vector_queue")?;
    db.execute_batch(
        "DELETE FROM _alfred_vector_queue WHERE (module, idx, row_id) IN (SELECT module, idx, row_id FROM _alfred_vectors)
           OR (module, idx, row_id) IN (SELECT module, idx, row_id FROM _alfred_passages);",
    )?;
    Ok(())
}

/// Le nouvel index est complet : il répond, l’ancien est effacé. Les lignes d’un module tenu à l’écart restent en file.
fn finish(db: &Connection, model: &str) -> AppResult<()> {
    transaction(db, || {
        db.execute("DELETE FROM _alfred_passages WHERE model <> ?1", [model])?;
        db.execute("INSERT OR REPLACE INTO _alfred_vector_model (id, model) VALUES (1, ?1)", [model])?;
        db.execute_batch(
            "DELETE FROM _alfred_vectors;
             INSERT OR IGNORE INTO _alfred_vector_queue SELECT module, idx, row_id FROM _alfred_vector_next;
             DELETE FROM _alfred_vector_next;
             DELETE FROM _alfred_vector_next_model;",
        )?;
        Ok(())
    })
}

/// Les tables qui portent les lignes d’un index.
const ROW_TABLES: [&str; 4] = ["_alfred_vectors", "_alfred_passages", "_alfred_vector_queue", "_alfred_vector_next"];

fn trigger_names(module: &str, index: &str) -> [String; 3] {
    let base = format!("_alfred_sem_{}{}", table_prefix(module), index.replace('-', "_"));
    ["ai", "au", "ad"].map(|suffix| format!("{base}_{suffix}"))
}

fn drop_index(db: &Connection, module: &str, id: &str) -> AppResult<()> {
    for name in trigger_names(module, id) {
        db.execute_batch(&format!("DROP TRIGGER IF EXISTS {};", quoted(&name)))?;
    }
    for table in ROW_TABLES {
        db.execute(&format!("DELETE FROM {table} WHERE module = ?1 AND idx = ?2"), params![module, id])?;
    }
    db.execute("DELETE FROM _alfred_semantic WHERE module = ?1 AND id = ?2", params![module, id])?;
    Ok(())
}

fn create_index(db: &Connection, module: &str, index: &IndexDecl) -> AppResult<()> {
    create_triggers(db, module, index)?;
    db.execute(
        &format!("INSERT OR IGNORE INTO _alfred_vector_queue SELECT ?1, ?2, rowid FROM {}", quoted(&index.table)),
        params![module, index.id],
    )?;
    crate::file_text::enqueue_existing(db, module, index)
}

/// Les déclencheurs de l’index, à la place de ceux qui y sont.
fn create_triggers(db: &Connection, module: &str, index: &IndexDecl) -> AppResult<()> {
    for name in trigger_names(module, &index.id) {
        db.execute_batch(&format!("DROP TRIGGER IF EXISTS {};", quoted(&name)))?;
    }
    let [ai, au, ad] = trigger_names(module, &index.id).map(|name| quoted(&name));
    let target = quoted(&index.table);
    let (module_literal, id_literal) = (literal(module), literal(&index.id));
    let watched = index.columns.iter().chain(&index.files).map(|column| quoted(column)).collect::<Vec<_>>().join(", ");
    // Les fichiers cités partent en file : leur texte s’ajoute à la ligne quand il est lu (`file_text.rs`).
    crate::file_text::ensure_table(db)?;
    let enqueue = crate::file_text::enqueue_sql(module, &index.files);
    let forget: String = ROW_TABLES
        .iter()
        .map(|table| format!("DELETE FROM {table} WHERE module = {module_literal} AND idx = {id_literal} AND row_id = old.rowid;\n           "))
        .collect();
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
           {forget}
         END;"
    ))?;
    Ok(())
}

/// Les déclencheurs d’un index dans la base.
#[derive(PartialEq)]
enum Triggers {
    Intact,
    /// Ceux d’une version d’Alfred d’avant les passages : rien n’est perdu, ils se remplacent.
    Older,
    /// Emportés avec leur table.
    Missing,
}

fn triggers(db: &Connection, module: &str, id: &str) -> AppResult<Triggers> {
    let (count, current): (i64, bool) = db.query_row(
        "SELECT count(*), COALESCE(max(instr(sql, '_alfred_vector_next') > 0), 0) FROM sqlite_master WHERE type = 'trigger' AND name IN (?1, ?2, ?3)",
        trigger_names(module, id),
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    Ok(if count != 3 { Triggers::Missing } else if current { Triggers::Intact } else { Triggers::Older })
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
        let found = if current == Some(definition.as_str()) { Some(triggers(&db, module, &index.id)?) } else { None };
        if found == Some(Triggers::Intact) {
            continue;
        }
        let result = transaction(&db, || {
            if found == Some(Triggers::Older) {
                return create_triggers(&db, module, index);
            }
            if found == Some(Triggers::Missing) {
                // Même déclaration, déclencheurs emportés (table recréée) : on les repose et on recalcule tout,
                // les numéros de ligne ayant pu changer.
                for table in ["_alfred_vectors", "_alfred_passages"] {
                    db.execute(&format!("DELETE FROM {table} WHERE module = ?1 AND idx = ?2"), params![module, index.id])?;
                }
            } else {
                drop_index(&db, module, &index.id)?;
            }
            create_index(&db, module, index)?;
            db.execute(
                "INSERT OR REPLACE INTO _alfred_semantic (module, id, definition) VALUES (?1, ?2, ?3)",
                params![module, index.id, definition],
            )?;
            Ok(())
        });
        if let Err(error) = result {
            problems.push(MigrationProblem { module: module.to_string(), file, message: error.message });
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
    let stage = stage(&db, model)?;
    let excluded = serde_json::to_string(excluded)?;
    let mut done = 0;
    while done < limit {
        // Les lignes qui viennent de changer d’abord.
        let changed = waiting(&db, "_alfred_vector_queue", &excluded)?;
        let batch = match &stage {
            Stage::Serving if changed.is_empty() => break,
            Stage::Serving => {
                compute(&db, space, model, &changed, "_alfred_vector_queue")?;
                changed
            }
            Stage::Building { former, .. } if !changed.is_empty() => {
                // L’ancien index les suit tant qu’il répond ; le nouveau les reprend.
                if let Some(Err(error)) = former.as_ref().map(|former| write_vectors(&db, former.model(), &read_rows(&db, space, &changed), former.as_ref())) {
                    log::warn!("Recherche par le sens : l’index d’avant ne suit plus les changements ({})", error.message);
                }
                transaction(&db, || {
                    for (module, idx, row_id) in &changed {
                        db.execute("INSERT OR IGNORE INTO _alfred_vector_next VALUES (?1, ?2, ?3)", params![module, idx, row_id])?;
                        db.execute("DELETE FROM _alfred_vector_queue WHERE module = ?1 AND idx = ?2 AND row_id = ?3", params![module, idx, row_id])?;
                    }
                    Ok(())
                })?;
                changed
            }
            Stage::Building { .. } => {
                let rows = waiting(&db, "_alfred_vector_next", &excluded)?;
                if rows.is_empty() {
                    finish(&db, model.model())?;
                    log::info!("Recherche par le sens : l’index de {} est complet et remplace celui d’avant", model.model());
                    break;
                }
                compute(&db, space, model, &rows, "_alfred_vector_next")?;
                rows
            }
        };
        done += batch.len();
    }
    Ok(done)
}

/// Une ligne d’un index : module, index, numéro de ligne.
type RowId = (String, String, i64);

/// Un lot de lignes d’une file, sans celles des modules `excluded` (liste JSON).
fn waiting(db: &Connection, queue: &str, excluded: &str) -> AppResult<Vec<RowId>> {
    let mut statement =
        db.prepare(&format!("SELECT module, idx, row_id FROM {queue} WHERE module NOT IN (SELECT value FROM json_each(?2)) LIMIT ?1"))?;
    let rows = statement.query_map(params![BATCH as i64, excluded], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?.collect::<Result<_, _>>()?;
    Ok(rows)
}

/// Le texte de chaque ligne ; vide si elle n’a rien à calculer.
fn read_rows<'a>(db: &Connection, space: &Space, rows: &'a [RowId]) -> Vec<(&'a RowId, String)> {
    let read = |(module, idx, row_id): &RowId| -> Option<String> {
        let index = space.module(module).ok()?.semantic.into_iter().find(|index| &index.id == idx)?;
        let mut columns = index.columns.iter().map(|column| format!("COALESCE(CAST(t.{} AS TEXT), '')", quoted(column))).collect::<Vec<_>>();
        // Le texte des fichiers cités, une fois lu, suit celui des colonnes.
        if !index.files.is_empty() {
            columns.push(crate::file_text::text_sql(module, &index.files, "t."));
        }
        let columns = columns.join(" || char(10) || ");
        let text: String = db.query_row(&format!("SELECT {columns} FROM {} AS t WHERE t.rowid = ?1", quoted(&index.table)), [row_id], |row| row.get(0)).ok()?;
        Some(text.trim().to_string())
    };
    rows.iter().map(|row| (row, read(row).unwrap_or_default())).collect()
}

/// Un texte en passages d’au plus [`PASSAGE`] caractères, coupés après une ligne, une phrase ou un mot ; chacun reprend
/// la fin du précédent. Un texte court reste entier.
fn passages(text: &str) -> Vec<String> {
    let letters: Vec<char> = text.chars().take((PASSAGE - PASSAGE_OVERLAP) * MAX_PASSAGES).collect();
    let mut out = Vec::new();
    let mut start = 0;
    while start < letters.len() {
        let mut end = (start + PASSAGE).min(letters.len());
        if end < letters.len() {
            // La coupe tombe dans la seconde moitié du passage.
            let half = start + PASSAGE / 2;
            let after = |found: &dyn Fn(usize) -> bool| (half..end).rev().find(|&at| found(at)).map(|at| at + 1);
            end = after(&|at| letters[at] == '\n')
                .or_else(|| after(&|at| letters[at].is_whitespace() && matches!(letters[at - 1], '.' | '!' | '?' | ';' | ':')))
                .or_else(|| after(&|at| letters[at].is_whitespace()))
                .unwrap_or(end);
        }
        let passage: String = letters[start..end].iter().collect();
        if !passage.trim().is_empty() {
            out.push(passage.trim().to_string());
        }
        if end == letters.len() {
            break;
        }
        // Le recouvrement commence au début d’un mot.
        let back = end - PASSAGE_OVERLAP;
        start = (back..end).find(|&at| letters[at].is_whitespace()).map_or(back, |at| at + 1);
    }
    out
}

/// Calcule et range les vecteurs de lignes pour un modèle ; une ligne sans texte n’en a plus.
fn write_vectors(db: &Connection, name: &str, rows: &[(&RowId, String)], model: &dyn Embedder) -> AppResult<()> {
    let texts: Vec<Vec<String>> = rows.iter().map(|(_, text)| passages(text)).collect();
    let mut vectors = model.embed(&texts.concat(), false)?.into_iter();
    let noted = noted_model(db)?;
    transaction(db, || {
        for (((module, idx, row_id), _), texts) in rows.iter().zip(&texts) {
            db.execute("DELETE FROM _alfred_passages WHERE model = ?1 AND module = ?2 AND idx = ?3 AND row_id = ?4", params![name, module, idx, row_id])?;
            if noted.as_deref() == Some(name) {
                db.execute("DELETE FROM _alfred_vectors WHERE module = ?1 AND idx = ?2 AND row_id = ?3", params![module, idx, row_id])?;
            }
            for (part, vector) in vectors.by_ref().take(texts.len()).enumerate() {
                db.execute(
                    "INSERT INTO _alfred_passages (model, module, idx, row_id, part, vector) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![name, module, idx, row_id, part as i64, to_blob(&vector)],
                )?;
            }
        }
        Ok(())
    })
}

/// Calcule un lot, puis le retire de sa file. Une ligne changée pendant le calcul y reste : elle se refait.
fn compute(db: &Connection, space: &Space, model: &dyn Embedder, batch: &[RowId], queue: &str) -> AppResult<()> {
    let rows = read_rows(db, space, batch);
    write_vectors(db, model.model(), &rows, model)?;
    transaction(db, || {
        for ((row, before), (_, after)) in rows.iter().zip(read_rows(db, space, batch)) {
            if *before == after {
                let (module, idx, row_id) = row;
                db.execute(&format!("DELETE FROM {queue} WHERE module = ?1 AND idx = ?2 AND row_id = ?3"), params![module, idx, row_id])?;
            }
        }
        Ok(())
    })
}

/// Lignes de l’index qui répond, et lignes qu’il attend.
fn counts(db: &Connection, module: &str, index: &str) -> AppResult<(i64, i64)> {
    let noted = noted_model(db)?.unwrap_or_default();
    // Le nouvel index répond déjà quand le modèle d’avant n’est plus là ; ses lignes manquantes attendent aussi.
    let building = next_model(db)?.filter(|(_, former)| !former).map(|(model, _)| model);
    let model = building.as_ref().unwrap_or(&noted);
    let indexed = db.query_row(
        "SELECT count(*) FROM (SELECT row_id FROM _alfred_passages WHERE model = ?3 AND module = ?1 AND idx = ?2
           UNION SELECT row_id FROM _alfred_vectors WHERE ?4 AND module = ?1 AND idx = ?2)",
        params![module, index, model, building.is_none()],
        |row| row.get(0),
    )?;
    let pending = db.query_row(
        "SELECT count(*) FROM (SELECT row_id FROM _alfred_vector_queue WHERE module = ?1 AND idx = ?2
           UNION SELECT row_id FROM _alfred_vector_next WHERE ?3 AND module = ?1 AND idx = ?2)",
        params![module, index, building.is_some()],
        |row| row.get(0),
    )?;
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
    let stage = stage(&db, model)?;
    let (_, pending) = counts(&db, module, index)?;
    if text.trim().is_empty() {
        return Ok(json!({ "pending": pending, "results": [] }));
    }
    let question = [text.trim().to_string()];
    let (serving, noted, vectors) = match &stage {
        // L’index d’avant répond pendant que le nouveau se prépare.
        Stage::Building { noted, former: Some(former) } => (noted.as_str(), true, former.embed(&question, true)?),
        Stage::Building { former: None, .. } => (model.model(), false, model.embed(&question, true)?),
        Stage::Serving => (model.model(), true, model.embed(&question, true)?),
    };
    let query = vectors.into_iter().next().unwrap_or_default();
    // Une ligne vaut son passage le plus proche.
    let mut best: std::collections::HashMap<i64, f32> = Default::default();
    let mut statement = db.prepare(
        "SELECT row_id, vector FROM _alfred_passages WHERE model = ?3 AND module = ?1 AND idx = ?2
         UNION ALL SELECT row_id, vector FROM _alfred_vectors WHERE ?4 AND module = ?1 AND idx = ?2",
    )?;
    let mut rows = statement.query(params![module, index, serving, noted])?;
    while let Some(row) = rows.next()? {
        let score = similarity(row.get_ref(1)?.as_blob().unwrap_or_default(), &query);
        let entry = best.entry(row.get(0)?).or_insert(score);
        *entry = entry.max(score);
    }
    let mut scored: Vec<(i64, f32)> = best.into_iter().collect();
    scored.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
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
    static QUIET: crate::quiet::Quiet = crate::quiet::Quiet::new();
    ensure_after_startup(&state);
    crate::blocking::spawn(async move {
        loop {
            let woken = tokio::time::timeout(Duration::from_secs(10), wake().notified()).await.is_ok();
            let _ = tokio::task::spawn_blocking(rest).await;
            let Some(space) = state.try_space() else { continue };
            let worker = state.clone();
            let result = tokio::task::spawn_blocking(move || -> AppResult<usize> {
                let Some(model) = embedder(&worker)? else { return Ok(0) };
                let excluded = excluded(&worker)?;
                let mut count = 0;
                // Un autre modèle ou un module qui n’est plus secret donnent du travail sans que la base change.
                QUIET.look(&space, &format!("{} {excluded:?}", model.model()), woken, || {
                    count = index_pending_except(&space, model.as_ref(), 512, &excluded)?;
                    AppResult::Ok(count == 0)
                })?;
                Ok(count)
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
        "La recherche par le sens n’est pas encore installée : l’utilisateur télécharge son modèle dans Réglages › Modèles › Voir, entendre, chercher.",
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
                    value["model"] = if remote || serving(&state) { json!("ready") } else { model_status(&state)["status"].clone() };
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

    /// Le vrai modèle, pour les bancs (`ALFRED_E5_DIR`, et `ALFRED_EMBED_MODEL` si ce n’est pas EmbeddingGemma ;
    /// `ALFRED_EMBED_CPU=1` : sans la carte graphique).
    #[cfg(any(target_os = "macos", all(windows, target_arch = "x86_64")))]
    pub(crate) fn real_model() -> Option<Box<dyn Embedder>> {
        let dir = std::env::var_os("ALFRED_E5_DIR")?;
        Some(open(Path::new(&dir), tested_model(MODELS[0].spec.repo), std::env::var_os("ALFRED_EMBED_CPU").is_some()).unwrap().0)
    }

    /// Banc de pertinence (`docs/bancs/recherche.json`, données inventées) : part des questions dont le bon document est
    /// premier, dans les 3 et dans les 10 premiers. Ne descend pas sous la mesure du 2026-12-23 (89, 95, 98 ;
    /// bge-m3 : 75, 87, 94).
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
        assert!(shares[0] >= 88.0 && shares[1] >= 94.0 && shares[2] >= 97.0, "{shares:?}");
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

    /// Un espace dont l’index `notes/sens` porte sur `corps`.
    fn notes_space(dir: &Path) -> Space {
        let space = Space::open_or_create(dir, Some("Test")).unwrap();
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
        space
    }

    /// Un nouveau modèle, sur un poste qui a encore l’ancien (« mots »).
    struct Upgrade;

    impl Embedder for Upgrade {
        fn model(&self) -> &str {
            "nouveau"
        }

        fn embed(&self, texts: &[String], query: bool) -> AppResult<Vec<Vec<f32>>> {
            // Une autre longueur : un mélange des deux index ne trouverait rien.
            Ok(Words.embed(texts, query)?.into_iter().map(|vector| [vec![0.0; 8], vector].concat()).collect())
        }

        fn former(&self, name: &str) -> Option<Arc<dyn Embedder>> {
            (name == "mots").then(|| Arc::new(Words) as _)
        }
    }

    fn first(space: &Space, question: &str, model: &dyn Embedder) -> Value {
        search(space, "notes", "sens", question, 5, model).unwrap()["results"][0]["key"].clone()
    }

    #[test]
    fn the_former_index_answers_until_the_new_one_is_complete() {
        let dir = tempfile::tempdir().unwrap();
        let space = notes_space(dir.path());
        for i in 0..40 {
            run(&space, "notes", &format!("INSERT INTO notes_n VALUES ('n{i}', 'Compte rendu numéro {i}')"), &[], true).unwrap();
        }
        run(&space, "notes", "INSERT INTO notes_n VALUES ('a', 'Facture électricité'), ('b', 'Réserver hôtel montagne')", &[], true).unwrap();
        assert_eq!(index_pending(&space, &Words, 100).unwrap(), 42);

        // Le nouvel index commence : l’ancien répond, complet.
        assert_eq!(index_pending(&space, &Upgrade, 1).unwrap(), BATCH);
        assert_eq!(status(&space, "notes", "sens").unwrap(), json!({ "indexed": 42, "pending": 0 }));
        assert_eq!(first(&space, "réserver hôtel", &Upgrade), "b");

        // Une ligne ajoutée, une modifiée, une effacée pendant ce temps : l’ancien index les suit.
        run(&space, "notes", "INSERT INTO notes_n VALUES ('c', 'Rendez-vous dentiste')", &[], true).unwrap();
        run(&space, "notes", "UPDATE notes_n SET corps = 'Plombier fuite cuisine' WHERE uid = 'a'", &[], true).unwrap();
        run(&space, "notes", "DELETE FROM notes_n WHERE uid = 'b'", &[], true).unwrap();
        assert_eq!(index_pending(&space, &Upgrade, 1).unwrap(), 2);
        assert_eq!(first(&space, "dentiste", &Upgrade), "c");
        assert_eq!(first(&space, "plombier cuisine", &Upgrade), "a");
        assert_ne!(first(&space, "réserver hôtel", &Upgrade), "b");
        assert_eq!(noted_model(&crate::space_db::open(&space).unwrap()).unwrap().as_deref(), Some("mots"));

        // La fin : le nouveau modèle répond seul, l’ancien index est effacé, rien ne se recalcule.
        index_pending(&space, &Upgrade, 1_000).unwrap();
        let db = crate::space_db::open(&space).unwrap();
        assert_eq!(noted_model(&db).unwrap().as_deref(), Some("nouveau"));
        let others: i64 = db.query_row("SELECT (SELECT count(*) FROM _alfred_vectors) + (SELECT count(*) FROM _alfred_passages WHERE model <> 'nouveau')", [], |row| row.get(0)).unwrap();
        assert_eq!(others, 0);
        assert_eq!(status(&space, "notes", "sens").unwrap(), json!({ "indexed": 42, "pending": 0 }));
        assert_eq!(first(&space, "dentiste", &Upgrade), "c");
        assert_eq!(first(&space, "plombier cuisine", &Upgrade), "a");
        assert_eq!(index_pending(&space, &Upgrade, 100).unwrap(), 0);
    }

    /// Le nouveau modèle s’en va avant la fin (abîmé, service coupé) : l’ancien index n’a rien perdu.
    #[test]
    fn an_abandoned_index_leaves_the_former_one_whole() {
        let dir = tempfile::tempdir().unwrap();
        let space = notes_space(dir.path());
        run(&space, "notes", "INSERT INTO notes_n VALUES ('a', 'Facture électricité'), ('b', 'Réserver hôtel montagne')", &[], true).unwrap();
        index_pending(&space, &Words, 100).unwrap();
        // Une ligne change juste avant le changement de modèle : son ancien vecteur n’est plus juste.
        run(&space, "notes", "UPDATE notes_n SET corps = 'Plombier fuite cuisine' WHERE uid = 'a'", &[], true).unwrap();
        search(&space, "notes", "sens", "hôtel", 5, &Upgrade).unwrap();
        assert_eq!(first(&space, "réserver hôtel", &Words), "b");
        assert_eq!(index_pending(&space, &Words, 100).unwrap(), 1, "seule la ligne changée se recalcule");
        assert_eq!(first(&space, "plombier cuisine", &Words), "a");
    }

    /// L’espace d’une version d’avant les passages : ses vecteurs servent, ses déclencheurs se remplacent sans recalcul.
    #[test]
    fn an_index_from_before_the_passages_keeps_its_vectors() {
        let dir = tempfile::tempdir().unwrap();
        let space = notes_space(dir.path());
        run(&space, "notes", "INSERT INTO notes_n VALUES ('a', 'Facture électricité'), ('b', 'Réserver hôtel montagne')", &[], true).unwrap();
        index_pending(&space, &Words, 100).unwrap();
        {
            let db = crate::space_db::open(&space).unwrap();
            db.execute_batch("INSERT INTO _alfred_vectors (module, idx, row_id, vector) SELECT module, idx, row_id, vector FROM _alfred_passages; DELETE FROM _alfred_passages;").unwrap();
            let name = &trigger_names("notes", "sens")[2];
            db.execute_batch(&format!("DROP TRIGGER {0}; CREATE TRIGGER {0} AFTER DELETE ON notes_n BEGIN DELETE FROM _alfred_vectors WHERE row_id = old.rowid; END;", quoted(name))).unwrap();
            for name in &trigger_names("notes", "sens")[..2] {
                let sql: String = db.query_row("SELECT sql FROM sqlite_master WHERE name = ?1", [name], |row| row.get(0)).unwrap();
                assert!(!sql.contains("_alfred_vector_next"), "{sql}");
            }
            assert!(triggers(&db, "notes", "sens").unwrap() == Triggers::Older);
        }
        assert!(apply_migrations(&space).unwrap().is_empty());
        assert!(triggers(&crate::space_db::open(&space).unwrap(), "notes", "sens").unwrap() == Triggers::Intact);
        assert_eq!(status(&space, "notes", "sens").unwrap(), json!({ "indexed": 2, "pending": 0 }));
        assert_eq!(first(&space, "réserver hôtel", &Words), "b");
        run(&space, "notes", "DELETE FROM notes_n WHERE uid = 'b'", &[], true).unwrap();
        assert_eq!(status(&space, "notes", "sens").unwrap()["indexed"], 1);
        // Une ligne modifiée quitte l’ancienne table : pas de vecteur périmé à côté du nouveau.
        run(&space, "notes", "UPDATE notes_n SET corps = 'Plombier fuite cuisine' WHERE uid = 'a'", &[], true).unwrap();
        index_pending(&space, &Words, 100).unwrap();
        assert_eq!(status(&space, "notes", "sens").unwrap(), json!({ "indexed": 1, "pending": 0 }));
        let score = |question| search(&space, "notes", "sens", question, 5, &Words).unwrap()["results"][0]["score"].as_f64().unwrap();
        assert!(score("plombier cuisine") > score("facture électricité") + 0.3);
    }

    /// Le modèle d’avant ne se libère que lorsque ni l’espace ni la mémoire ne le lisent.
    #[test]
    fn a_former_model_is_free_only_when_no_index_reads_it() {
        let (state, _dir) = crate::clients::testing::test_state();
        let space = state.space().unwrap();
        let db = crate::space_db::open(&space).unwrap();
        ensure_tables(&db).unwrap();
        db.execute("INSERT INTO _alfred_vector_model (id, model) VALUES (1, 'BAAI/bge-m3')", []).unwrap();
        db.execute("INSERT INTO _alfred_vector_next_model (id, model, former) VALUES (1, 'nouveau', 1)", []).unwrap();
        assert_eq!(models_in_use(&state).unwrap(), ["BAAI/bge-m3"]);
        finish(&db, "nouveau").unwrap();
        assert_eq!(models_in_use(&state).unwrap(), ["nouveau"]);
        // Un modèle absent ou encore lu ne s’efface pas.
        assert!(remove_former(&state, "org/inconnu").is_err());
    }

    #[test]
    fn a_long_text_is_found_by_its_end() {
        let filler = "Compte rendu ordinaire sans rien de spécial. ".repeat(200);
        let parts = passages(&format!("{filler}Réserver hôtel montagne."));
        assert!(parts.len() > 5 && parts.iter().all(|part| part.chars().count() <= PASSAGE), "{}", parts.len());
        assert!(parts.iter().all(|part| part.starts_with(|c: char| c.is_alphabetic()) && part.ends_with('.')), "{parts:#?}");
        assert!(parts.last().unwrap().ends_with("Réserver hôtel montagne."));
        assert_eq!(passages("court"), ["court"]);
        assert!(passages(" \n ").is_empty());
        assert_eq!(passages(&"é".repeat(100_000)).len(), MAX_PASSAGES);

        let dir = tempfile::tempdir().unwrap();
        let space = notes_space(dir.path());
        run(&space, "notes", &format!("INSERT INTO notes_n VALUES ('long', '{filler}Réserver hôtel montagne.'), ('court', 'Réserver une table')"), &[], true).unwrap();
        index_pending(&space, &Words, 100).unwrap();
        let found = search(&space, "notes", "sens", "hôtel montagne", 5, &Words).unwrap();
        assert_eq!(found["results"][0]["key"], "long", "{found}");
        assert_eq!(found["results"].as_array().unwrap().len(), 2, "une ligne ne sort qu’une fois");
        // Raccourci, il ne garde aucun passage d’avant.
        run(&space, "notes", "UPDATE notes_n SET corps = 'Rien' WHERE uid = 'long'", &[], true).unwrap();
        index_pending(&space, &Words, 100).unwrap();
        let left: i64 = crate::space_db::open(&space).unwrap().query_row("SELECT count(*) FROM _alfred_passages", [], |row| row.get(0)).unwrap();
        assert_eq!(left, 2);
    }

    /// Le modèle installé dans `ALFRED_E5_DIR` (dépôt dans `ALFRED_EMBED_MODEL`, bge-m3 par défaut), avec candle : le sens
    /// l’emporte sur les mots.
    #[test]
    #[ignore]
    fn the_local_model_ranks_by_meaning() {
        let Ok(dir) = std::env::var("ALFRED_E5_DIR") else { return };
        let model = Candle::load(Path::new(&dir), tested_model("BAAI/bge-m3")).unwrap();
        let texts = vec!["Facture EDF du mois de mars".to_string(), "Recette de la tarte aux pommes".to_string()];
        let passages = model.embed(&texts, false).unwrap();
        let query = &model.embed(&["dépenses d’énergie".to_string()], true).unwrap()[0];
        let score = |vector: &Vec<f32>| vector.iter().zip(query).map(|(a, b)| a * b).sum::<f32>();
        assert!(score(&passages[0]) > score(&passages[1]));
        use_embedder(Arc::new(model));
    }

    fn tested_model(default: &str) -> &'static Model {
        Model::of(&std::env::var("ALFRED_EMBED_MODEL").unwrap_or_else(|_| default.into())).unwrap()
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
        let reference = Candle::load(dir, tested_model("BAAI/bge-m3")).unwrap();
        timed("candle", &reference);
        // Un par un et en lot : le remplissage de candle ne change rien.
        let expected = reference.embed(&texts, false).unwrap();
        for cpu_only in [false, true] {
            let model = Ggml::load(dir, tested_model("BAAI/bge-m3"), cpu_only).unwrap();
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
