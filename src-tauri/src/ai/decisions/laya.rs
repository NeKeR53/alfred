//! Laya : la séquence donnée au réseau, la température, et les réponses d’une demande.

use std::collections::HashMap;
use std::path::Path;

use serde_json::Value;

use super::answers::Answer;
use super::questions::{python_json, Kind, Question, Request};
use super::spec::model_error;
use crate::ai::adapters::decision_files;
use crate::ai::adapters::laya_candle::CandleNetwork;
#[cfg(any(target_os = "macos", all(windows, target_arch = "x86_64")))]
use crate::ai::adapters::laya_ggml::GgmlNetwork;
use crate::ai::adapters::laya_tokenizer::Tokenizer;
use crate::kernel::error::{AppError, AppResult};

struct Tokens {
    tokenizer: Tokenizer,
    cls: u32,
    sep: u32,
    mask: u32,
}

const MASK: &str = "<mask>";
/// Longueur d’une option, en jetons (comme `build_head`).
const OPTION_TOKENS: usize = 48;

impl Tokens {
    fn load(path: &Path) -> AppResult<Self> {
        let tokenizer = Tokenizer::load(path).map_err(model_error)?;
        let id = |token: &str| tokenizer.id(token).ok_or_else(|| model_error(format!("jeton {token} absent")));
        let (cls, sep, mask) = (id("<bos>")?, id("<eos>")?, id(MASK)?);
        Ok(Tokens { tokenizer, cls, sep, mask })
    }

    fn encode(&self, text: &str) -> AppResult<Vec<u32>> {
        self.tokenizer.encode(text).map_err(model_error)
    }
}

/// Une séquence prête : ses jetons, la position du `[MASK]` de chaque option, et si le texte a été coupé.
struct Sequence {
    ids: Vec<u32>,
    markers: Vec<usize>,
    truncated: bool,
}

/// `build_head` puis `build_sequence` du paquet (gabarit séquentiel, sans réordonner les options).
fn build_sequence(tokens: &Tokens, state: &[u32], truncate_left: bool, question: &Question, max_len: usize, head_max_len: usize) -> AppResult<Sequence> {
    let (kind, _) = question.kind.laya();
    let mut head = tokens.encode(&format!("{kind} question: {}", question.instructions.replace(MASK, " ")))?;
    let mut options = Vec::with_capacity(question.options.len());
    for option in &question.options {
        let mut ids = vec![tokens.mask];
        let encoded = tokens.encode(&format!(" {}", option.replace(MASK, " ")))?;
        ids.extend(encoded.into_iter().take(OPTION_TOKENS));
        options.push(ids);
    }
    let used = |options: &[Vec<u32>]| options.iter().map(Vec::len).sum::<usize>();
    let mut budget = head_max_len as isize - used(&options) as isize;
    if budget < 16 {
        let per = 4.max(head_max_len.saturating_sub(16) / options.len().max(1));
        for option in &mut options {
            option.truncate(per);
        }
        budget = head_max_len as isize - used(&options) as isize;
    }
    head.truncate(budget.max(8) as usize);
    let mut ids = vec![tokens.cls];
    ids.extend(head);
    ids.push(tokens.sep);
    let mut markers = Vec::with_capacity(options.len());
    for option in options {
        markers.push(ids.len());
        ids.extend(option);
    }
    ids.push(tokens.sep);
    let room = max_len.saturating_sub(ids.len() + 1);
    let kept = if truncate_left { &state[state.len().saturating_sub(room)..] } else { &state[..state.len().min(room)] };
    let truncated = kept.len() < state.len();
    ids.extend_from_slice(kept);
    ids.push(tokens.sep);
    ids.truncate(max_len);
    if markers.iter().any(|&marker| marker >= max_len) {
        return Err(AppError::new("La question et ses choix sont trop longs pour le modèle : raccourcissez-les ou réduisez le nombre de choix."));
    }
    Ok(Sequence { ids, markers, truncated })
}

#[derive(serde::Deserialize)]
pub(in crate::ai) struct EncoderConfig {
    pub(in crate::ai) hidden_size: usize,
    pub(in crate::ai) num_attention_heads: usize,
    pub(in crate::ai) norm_eps: f64,
    pub(in crate::ai) local_attention: usize,
    pub(in crate::ai) layer_types: Vec<String>,
    pub(in crate::ai) rope_parameters: HashMap<String, RopeParameters>,
}

#[derive(serde::Deserialize)]
pub(in crate::ai) struct RopeParameters {
    pub(in crate::ai) rope_theta: f64,
}

#[derive(serde::Deserialize)]
pub(in crate::ai) struct AgentConfig {
    #[serde(default = "default_head_layers")]
    pub(in crate::ai) head_layers: usize,
    #[serde(default = "default_max_len")]
    pub(in crate::ai) max_len: usize,
    #[serde(default = "default_head_max_len")]
    pub(in crate::ai) head_max_len: usize,
    #[serde(default = "default_temperature")]
    pub(in crate::ai) temperature: Vec<f64>,
    #[serde(default)]
    pub(in crate::ai) temperature_by_options: HashMap<String, f64>,
}

fn default_head_layers() -> usize {
    2
}
fn default_max_len() -> usize {
    512
}
fn default_head_max_len() -> usize {
    192
}
fn default_temperature() -> Vec<f64> {
    vec![1.0; 3]
}

/// `clamp_temperature` du paquet : une température hors de [0,5 ; 5] est ramenée dans l’intervalle.
pub(super) fn clamp_temperature(value: f64) -> f64 {
    if value.is_finite() {
        value.clamp(0.5, 5.0)
    } else {
        1.0
    }
}

/// Pourquoi le réseau ne s’est pas chargé.
#[derive(Debug)]
pub(in crate::ai) enum NetworkFailure {
    /// Les plongements des jetons manquent.
    NoTokenWeights,
    MissingWeight(String),
    /// Le moteur de calcul dit pourquoi.
    Engine(String),
}

impl std::fmt::Display for NetworkFailure {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NetworkFailure::NoTokenWeights => out.write_str("poids des jetons absents"),
            NetworkFailure::MissingWeight(name) => write!(out, "poids {name} absent"),
            NetworkFailure::Engine(reason) => out.write_str(reason),
        }
    }
}

/// Laya : les jetons, les réglages, et le réseau qui calcule.
pub(super) struct Laya {
    tokens: Tokens,
    config: AgentConfig,
    pub(super) network: Box<dyn Network>,
}

/// Le réseau : les logits des options d’une séquence (avant température).
pub(in crate::ai) trait Network: Send + Sync {
    /// `ids` : la séquence ; `markers` : la position de chaque option ; `kind` : le type de la question.
    fn logits(&self, ids: &[u32], markers: &[usize], kind: usize) -> Result<Vec<f32>, String>;
    /// Ce qui calcule : `Vulkan0`, `MTL0`, `CPU`…
    fn device(&self) -> String;
}

impl Laya {
    /// `network` construit le réseau d’après les réglages de l’encodeur et de la tête.
    fn load_with(dir: &Path, network: impl FnOnce(&EncoderConfig, &AgentConfig) -> AppResult<Box<dyn Network>>) -> AppResult<Self> {
        let encoder: EncoderConfig = serde_json::from_str(&decision_files::config_text(dir, "encoder/config.json")?).map_err(model_error)?;
        let config: AgentConfig = serde_json::from_str(&decision_files::config_text(dir, "rl_agent_config.json")?).map_err(model_error)?;
        let tokens = Tokens::load(&dir.join("tokenizer/tokenizer.json"))?;
        let network = network(&encoder, &config)?;
        Ok(Laya { tokens, config, network })
    }

    pub(super) fn load(dir: &Path, cpu_only: bool) -> AppResult<Self> {
        Self::load_with(dir, |encoder, config| Ok(Box::new(CandleNetwork::load(dir, cpu_only, encoder, config).map_err(model_error)?)))
    }

    /// Avec ggml (`qwentts-sys`) : la carte graphique (Vulkan, Metal), ou le processeur seul.
    #[cfg(any(target_os = "macos", all(windows, target_arch = "x86_64")))]
    pub(super) fn load_ggml(dir: &Path, cpu_only: bool) -> AppResult<Self> {
        Self::load_with(dir, |encoder, config| Ok(Box::new(GgmlNetwork::load(dir, cpu_only, encoder, config).map_err(model_error)?)))
    }

    fn temperature(&self, kind: Kind, options: usize) -> f64 {
        let (name, index) = kind.laya();
        let size = match options {
            0..=2 => "2",
            3..=5 => "3-5",
            6..=10 => "6-10",
            _ => "11+",
        };
        let raw = self.config.temperature_by_options.get(&format!("{name}:{size}")).copied().or_else(|| self.config.temperature.get(index as usize).copied()).unwrap_or(1.0);
        clamp_temperature(raw)
    }

    pub(super) fn decide(&self, request: &Request) -> AppResult<Vec<(String, Answer)>> {
        let serialized = match &request.state {
            Value::String(text) => text.clone(),
            other => python_json(other),
        };
        let state = self.tokens.encode(&serialized.replace(MASK, " "))?;
        // Une conversation (liste) garde ses derniers messages quand elle est trop longue.
        let truncate_left = request.state.is_array();
        let mut answers = Vec::with_capacity(request.questions.len());
        for (id, question) in &request.questions {
            let sequence = build_sequence(&self.tokens, &state, truncate_left, question, self.config.max_len, self.config.head_max_len)?;
            let logits = self.network.logits(&sequence.ids, &sequence.markers, question.kind.laya().1 as usize).map_err(model_error)?;
            let temperature = self.temperature(question.kind, logits.len());
            answers.push((id.clone(), Answer::decode(question, &logits, temperature, sequence.truncated)));
        }
        Ok(answers)
    }
}
