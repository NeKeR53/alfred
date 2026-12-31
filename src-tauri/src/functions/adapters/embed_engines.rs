//! Les moteurs de la recherche par le sens : llama.cpp, ggml, candle, leur processus à part et les fichiers des
//! modèles. Le choix du modèle et du cran de repli est dans `semantic_models.rs`.

use std::path::Path;
#[cfg(any(target_os = "macos", all(windows, target_arch = "x86_64")))]
use std::sync::Mutex;

use serde_json::{json, Value};

use crate::functions::api::Embedder;
use crate::functions::semantic_models::{model_error, Kind, Model, FIRST_MODEL};
#[cfg(any(target_os = "macos", all(windows, target_arch = "x86_64")))]
use crate::functions::semantic_models::{missing_words, unsupported_activation};
#[cfg(not(any(target_os = "macos", all(windows, target_arch = "x86_64"))))]
use crate::functions::semantic_models::NO_ENGINE;
use crate::kernel::error::AppResult;
use crate::platform::compute_worker::{Failure, Worker};

const MAX_TOKENS: usize = 512;
/// Jetons d’un passage de calcul sur la carte : les textes courts y sont mis bout à bout. Au-delà, le masque
/// (longueur²) coûte plus que le lot ne fait gagner : mesuré sur bge-m3, 2 048 jetons donnent 20 passages/s contre
/// 33 un par un.
const PACK_TOKENS: usize = 512;
/// Jetons d’un calcul d’EmbeddingGemma : la longueur qu’il accepte. Les textes courts s’y mettent ensemble.
#[cfg(any(target_os = "macos", all(windows, target_arch = "x86_64")))]
const GGUF_TOKENS: i32 = 2_048;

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
            return Err(unsupported_activation(&config.hidden_act));
        }
        let tokenizer = tokenizer(dir)?;
        let mut weights = weights(dir)?;
        let words = weights
            .remove("embeddings.word_embeddings.weight")
            .ok_or_else(missing_words)?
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
        let network = qwentts_sys::E5::load(shape, cpu_only, crate::platform::compute_worker::threads(), |name| {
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
pub(in crate::functions) fn open(dir: &Path, info: &'static Model, cpu_only: bool) -> AppResult<(Box<dyn Embedder>, String)> {
    if matches!(info.kind, Kind::Bert { .. }) {
        let model = Ggml::load(dir, info, cpu_only)?;
        let device = model.device();
        return Ok((Box::new(model), device));
    }
    let options = llamavl_sys::ReaderOptions { cpu_only, threads: crate::platform::compute_worker::threads() as i32, context: GGUF_TOKENS };
    let encoder = llamavl_sys::Encoder::load(&dir.join(info.spec.files[0]), options).map_err(model_error)?;
    let device = encoder.device();
    Ok((Box::new(Gguf { encoder: Mutex::new(encoder), info }), device))
}

/// Le processus de la recherche par le sens, jusqu’à la fin de son entrée.
#[cfg(any(target_os = "macos", all(windows, target_arch = "x86_64")))]
pub(in crate::functions) fn worker_main(args: Vec<std::ffi::OsString>) -> i32 {
    let (mode, repo, dir) = match &args[..] {
        [mode, dir] => (mode, FIRST_MODEL.to_string(), dir),
        [mode, repo, dir] => (mode, repo.to_string_lossy().to_string(), dir),
        _ => return 2,
    };
    let Some(info) = Model::of(&repo) else { return 2 };
    crate::platform::compute_worker::serve(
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
pub(in crate::functions) fn worker_main(_args: Vec<std::ffi::OsString>) -> i32 {
    println!("{}", json!({ "error": NO_ENGINE }));
    1
}

/// llama.cpp est-il dans cette construction ?
pub(in crate::functions) fn gguf_available() -> bool {
    llamavl_sys::available()
}

/// Calcul dans Alfred, sans processus à part.
pub(in crate::functions) fn load_local(dir: &Path, info: &'static Model) -> AppResult<Box<dyn Embedder>> {
    Ok(Box::new(Candle::load(dir, info)?))
}

/// Le processus de calcul d’un modèle. Une panne se rend en une phrase.
pub(in crate::functions) struct Process(Worker);

impl Process {
    pub(in crate::functions) fn start(flag: &str, mode: &str, repo: &str, dir: &Path) -> Result<Self, String> {
        // Le dossier vient en dernier : `Worker::start` l’ajoute.
        std::env::current_exe()
            .map_err(|error| Failure::Crashed(error.to_string()))
            .and_then(|exe| Worker::start(&exe, &[flag, mode, repo], dir))
            .map(Self)
            .map_err(|failure| failure.into_error().message)
    }

    /// Un faux encodeur (tests).
    #[cfg(all(test, unix))]
    pub(in crate::functions) fn fake(program: &str, args: &[&str], dir: &Path) -> Option<Self> {
        Worker::start(Path::new(program), args, dir).ok().map(Self)
    }

    pub(in crate::functions) fn call(&self, texts: &[String], query: bool) -> Result<Value, String> {
        self.0.call(&json!({ "texts": texts, "query": query })).map_err(|failure| failure.into_error().message)
    }
}

/// Place que prennent les fichiers d’un modèle.
pub(in crate::functions) fn size_on_disk(dir: &Path, files: &[&str]) -> u64 {
    files.iter().filter_map(|file| std::fs::metadata(dir.join(file)).ok()).map(|meta| meta.len()).sum()
}

/// La copie des premières versions d’Alfred, dans ses données.
pub(in crate::functions) fn delete_legacy_copy(data_dir: &Path, folder: &str, files: &[&str]) -> std::io::Result<()> {
    for file in files {
        crate::kernel::adapters::best_effort::missing_ok(std::fs::remove_file(data_dir.join("models").join(folder).join(file)))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::functions::module_semantic::tests::tested_model;
    use crate::functions::semantic_models::use_embedder;

    /// Le modèle installé dans `ALFRED_E5_DIR` (dépôt dans `ALFRED_EMBED_MODEL`, bge-m3 par défaut), avec candle : le sens
    /// l’emporte sur les mots.
    #[test]
    #[ignore]
    fn the_local_model_ranks_by_meaning() {
        let Ok(dir) = std::env::var("ALFRED_E5_DIR") else { return };
        let model = load_local(Path::new(&dir), tested_model("BAAI/bge-m3")).unwrap();
        let texts = vec!["Facture EDF du mois de mars".to_string(), "Recette de la tarte aux pommes".to_string()];
        let passages = model.embed(&texts, false).unwrap();
        let query = &model.embed(&["dépenses d’énergie".to_string()], true).unwrap()[0];
        let score = |vector: &Vec<f32>| vector.iter().zip(query).map(|(a, b)| a * b).sum::<f32>();
        assert!(score(&passages[0]) > score(&passages[1]));
        use_embedder(std::sync::Arc::from(model));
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
