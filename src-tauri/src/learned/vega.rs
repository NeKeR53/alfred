//! Le moteur de Laya 0.5 (vegaml 0.20.8, point de contrôle universel `nandakishorm/vega-U`), porté en Rust, sans
//! Python : le gabarit de lecture, la mise en commun des états du lecteur, le moteur de décision de 14,3 M paramètres
//! (« physique » d’une particule qui se pose dans le puits d’une option), sa calibration thermique, l’ensemble conforme
//! et l’abstention du point de contrôle.
//!
//! Le lecteur lui-même (Qwen3.5-0.8B, figé) tourne par llama.cpp (`llamavl_sys::Reader`) : il rend la sortie des
//! couches 13 et 19 de chaque jeton. Tout le reste est ici, en calcul simple sur le processeur (une décision coûte
//! quelques millions d’opérations).
//!
//! Écarts connus avec le paquet Python : `max_len` est celui du contexte du lecteur (2 048 jetons) et non 73 728 ; les
//! adaptateurs (absents du point de contrôle publié) ne sont pas portés ; une seule lecture (`views = 1`).

use std::collections::HashMap;
use std::path::Path;

use serde_json::Value;

/// Types de question, dans l’ordre du plongement de type du moteur (`QTYPES`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Choice,
    Score,
    Boolean,
}

impl Kind {
    pub fn index(self) -> usize {
        match self {
            Kind::Choice => 0,
            Kind::Score => 1,
            Kind::Boolean => 2,
        }
    }

    /// Le nom lu par le lecteur dans le gabarit.
    pub fn name(self) -> &'static str {
        match self {
            Kind::Choice => "choice",
            Kind::Score => "score",
            Kind::Boolean => "boolean",
        }
    }
}

/// Une question typée : ses identifiants d’option (`labels`) et le texte de chaque option, dans le même ordre.
#[derive(Clone, Debug, PartialEq)]
pub struct Question {
    pub kind: Kind,
    pub instructions: String,
    pub labels: Vec<String>,
    /// Pour un choix : la description de chaque option (vide : l’identifiant seul). Pour une échelle : la description
    /// de chaque niveau. Pour un oui/non : `[non, oui]` (vides : les textes par défaut).
    pub criteria: Vec<String>,
}

impl Question {
    pub fn choice(instructions: &str, options: &[(String, String)]) -> Self {
        Self {
            kind: Kind::Choice,
            instructions: instructions.to_string(),
            labels: options.iter().map(|(label, _)| label.clone()).collect(),
            criteria: options.iter().map(|(_, text)| text.clone()).collect(),
        }
    }

    /// Les textes des options, dans l’ordre des identifiants (`option_texts`).
    pub fn option_texts(&self) -> Vec<String> {
        match self.kind {
            Kind::Choice => self
                .labels
                .iter()
                .zip(&self.criteria)
                .map(|(label, text)| if text.is_empty() { label.clone() } else { format!("{label} - {text}") })
                .collect(),
            Kind::Score => self.criteria.iter().enumerate().map(|(level, text)| format!("level {level} - {text}")).collect(),
            Kind::Boolean => {
                let no = self.criteria.first().filter(|text| !text.is_empty()).cloned().unwrap_or_else(|| "the statement does not hold".into());
                let yes = self.criteria.get(1).filter(|text| !text.is_empty()).cloned().unwrap_or_else(|| "the statement holds".into());
                vec![format!("no - {no}"), format!("yes - {yes}")]
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Configuration du point de contrôle
// ---------------------------------------------------------------------------------------------------------------

/// `vega_config.json`, réduit à ce que le moteur lit.
#[derive(Clone, Debug)]
pub struct Config {
    pub latent: usize,
    pub steps: usize,
    pub dt_max: f32,
    pub settle_eps: f32,
    pub force_max: f32,
    pub opt_max_tokens: usize,
    pub memory_chunks: usize,
    pub memory_min_tokens: usize,
    pub memory_chunk_tokens: usize,
    pub query_first_max_state: usize,
    pub feature_layers: Vec<usize>,
    pub option_layers: Vec<usize>,
    pub d_model: usize,
    pub d_shared: usize,
    /// Calibration thermique : par type, log τ = b + w · (énergie cinétique, distance au puits, pas, log k).
    pub theta: [[f64; 5]; 3],
    /// Seuils conformes par type puis par α (« 0.1 »).
    pub conformal: HashMap<Kind, HashMap<String, f64>>,
    /// Seuil d’abstention par risque (« 0.1 »).
    pub abstain: HashMap<String, f64>,
    pub default_risk: String,
    pub unbound: f64,
}

fn number(value: &Value, key: &str) -> Result<f64, String> {
    value[key].as_f64().ok_or_else(|| format!("vega_config.json : « {key} » manque"))
}

fn layers(value: &Value, key: &str, n_layers: usize) -> Result<Vec<usize>, String> {
    let list = value[key].as_array().ok_or_else(|| format!("vega_config.json : « {key} » manque"))?;
    // `resolve_layers` : une fraction de la profondeur (0 < f ≤ 1, écrite avec un point) ou un indice.
    let mut out: Vec<usize> = list
        .iter()
        .map(|item| match (item.as_u64(), item.as_f64()) {
            (Some(index), _) => index as usize,
            (None, Some(fraction)) if fraction <= 1.0 => ((fraction * n_layers as f64).round() as usize).saturating_sub(1),
            (None, Some(index)) => index as usize,
            _ => 0,
        })
        .map(|index| index.min(n_layers.saturating_sub(1)))
        .collect();
    out.sort_unstable();
    out.dedup();
    Ok(out)
}

impl Config {
    pub fn parse(text: &str) -> Result<Self, String> {
        let value: Value = serde_json::from_str(text).map_err(|error| format!("vega_config.json illisible : {error}"))?;
        let n_layers = number(&value, "n_layers")? as usize;
        let cal = &value["calibration"];
        let mut theta = [[0f64; 5]; 3];
        if let Some(rows) = cal["theta"].as_array() {
            for (row, values) in theta.iter_mut().zip(rows) {
                for (cell, number) in row.iter_mut().zip(values.as_array().into_iter().flatten()) {
                    *cell = number.as_f64().unwrap_or(0.0);
                }
            }
        }
        // `normalise_conformal` : l’ancien nom du oui/non (« noul ») est celui de « boolean ».
        let mut conformal = HashMap::new();
        for (name, table) in cal["conformal"].as_object().into_iter().flatten() {
            let kind = match name.as_str() {
                "choice" => Kind::Choice,
                "score" => Kind::Score,
                "boolean" | "noul" => Kind::Boolean,
                _ => continue,
            };
            let alphas = table.as_object().into_iter().flatten().filter_map(|(alpha, value)| Some((alpha.clone(), value.as_f64()?))).collect();
            conformal.insert(kind, alphas);
        }
        let abstain = cal["abstain_threshold"].as_object().into_iter().flatten().filter_map(|(risk, value)| Some((risk.clone(), value.as_f64()?))).collect();
        Ok(Self {
            latent: number(&value, "latent_dim")? as usize,
            steps: number(&value, "n_steps")? as usize,
            dt_max: number(&value, "dt_max")? as f32,
            settle_eps: number(&value, "settle_eps")? as f32,
            force_max: value["force_max"].as_f64().unwrap_or(20.0) as f32,
            opt_max_tokens: value["opt_max_tokens"].as_u64().unwrap_or(32) as usize,
            memory_chunks: value["memory_chunks"].as_u64().unwrap_or(0) as usize,
            memory_min_tokens: value["memory_min_tokens"].as_u64().unwrap_or(2048) as usize,
            memory_chunk_tokens: value["memory_chunk_tokens"].as_u64().unwrap_or(128) as usize,
            query_first_max_state: value["query_first_max_state"].as_u64().unwrap_or(0) as usize,
            feature_layers: layers(&value, "feature_layers", n_layers)?,
            option_layers: layers(&value, "option_layers", n_layers)?,
            d_model: number(&value, "d_model")? as usize,
            d_shared: value["d_shared"].as_u64().map_or(number(&value, "d_model")? as usize, |width| width as usize),
            theta,
            conformal,
            abstain,
            default_risk: cal["default_risk"].as_str().unwrap_or("0.1").to_string(),
            unbound: cal["unbound_threshold"].as_f64().unwrap_or(f64::INFINITY),
        })
    }

    /// Les couches à lire : celles des traits et celles des options, sans doublon.
    pub fn read_layers(&self) -> Vec<usize> {
        let mut all: Vec<usize> = self.feature_layers.iter().chain(&self.option_layers).copied().collect();
        all.sort_unstable();
        all.dedup();
        all
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Gabarit de lecture (`build_prompt`, gabarit 0)
// ---------------------------------------------------------------------------------------------------------------

const HEAD: &str = "Observation:\n";
const QUERY_FIRST_MAX_INSTRUCTION_TOKENS: usize = 128;
const INSTRUCTION_MAX_TOKENS: usize = 256;

/// Un texte prêt pour le lecteur, et où se trouve chaque partie (positions de jetons, fin exclue).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prompt {
    pub ids: Vec<i32>,
    pub state: (usize, usize),
    pub question: (usize, usize),
    pub options: Vec<(usize, usize)>,
}

/// Le texte lu pour une décision : la question d’abord si la situation est courte, l’observation, la question, les
/// options, puis « Outcome: ». Chaque morceau est découpé à part, comme le fait le paquet.
pub fn build_prompt(
    tokenize: &dyn Fn(&str) -> Result<Vec<i32>, String>,
    state: &str,
    question: &Question,
    config: &Config,
    max_len: usize,
) -> Result<Prompt, String> {
    let kind = question.kind.name();
    let head = tokenize(HEAD)?;
    let mut qids = tokenize(&format!("\n\nMeasurement ({kind}): {}\nPossible outcomes:", question.instructions))?;
    qids.truncate(INSTRUCTION_MAX_TOKENS);
    let mut oids: Vec<Vec<i32>> = question
        .option_texts()
        .iter()
        .map(|text| tokenize(&format!("\n* {text}")).map(|mut ids| {
            ids.truncate(config.opt_max_tokens);
            ids
        }))
        .collect::<Result<_, _>>()?;
    let end = tokenize("\nOutcome:")?;
    let total = |qids: &[i32], oids: &[Vec<i32>]| head.len() + qids.len() + oids.iter().map(Vec::len).sum::<usize>() + end.len();
    let mut fixed = total(&qids, &oids);
    if fixed + 16 > max_len {
        // Trop d’options, ou trop longues : chacune raccourcie d’autant, puis la consigne.
        let budget = max_len.saturating_sub(16 + head.len() + end.len() + qids.len().min(64));
        let per = (budget / oids.len().max(1)).max(3);
        for ids in &mut oids {
            ids.truncate(per);
        }
        let room = max_len.saturating_sub(16 + head.len() + end.len() + oids.iter().map(Vec::len).sum::<usize>()).max(8);
        qids.truncate(room);
        fixed = total(&qids, &oids);
    }
    let mut st = tokenize(state)?;
    let mut pre = Vec::new();
    if config.query_first_max_state > 0 && st.len() < config.query_first_max_state {
        pre = tokenize(&format!("Question to keep in mind while reading ({kind}): {}\n\n", question.instructions))?;
        pre.truncate(QUERY_FIRST_MAX_INSTRUCTION_TOKENS.min(INSTRUCTION_MAX_TOKENS));
        fixed += pre.len();
    }
    st.truncate(max_len.saturating_sub(fixed));
    let mut ids = pre;
    ids.extend(&head);
    let s0 = ids.len();
    ids.extend(&st);
    // Une situation vide garde une étendue : l’en-tête.
    let state_span = if st.is_empty() { (0, s0) } else { (s0, ids.len()) };
    let q0 = ids.len();
    ids.extend(&qids);
    let question_span = (q0, ids.len());
    let mut options = Vec::with_capacity(oids.len());
    for option in &oids {
        let start = ids.len();
        ids.extend(option);
        options.push((start, ids.len()));
    }
    ids.extend(&end);
    Ok(Prompt { ids, state: state_span, question: question_span, options })
}

// ---------------------------------------------------------------------------------------------------------------
// Mise en commun des états du lecteur (`Perception.pooled`)
// ---------------------------------------------------------------------------------------------------------------

/// Ce que le moteur lit d’un texte : par couche de traits, la moyenne de la situation, celle de la question et le
/// dernier jeton ; par option, sa moyenne aux couches d’options ; et, pour une longue situation, ses morceaux.
#[derive(Clone, Debug)]
pub struct Reading {
    /// `[couches de traits][3][d]`, à plat.
    pub item: Vec<f32>,
    /// `[options][couches d’options][d]`, à plat.
    pub options: Vec<f32>,
    pub n_options: usize,
    /// Moyennes des morceaux de la situation, à la couche de traits la plus profonde : `[morceaux][d]`, et lesquels
    /// sont remplis. Vide pour une situation courte.
    pub chunks: Vec<f32>,
    pub chunk_mask: Vec<bool>,
}

impl Reading {
    /// Les traits figés que lit une tête apprise : `item`, tel quel.
    pub fn features(&self) -> &[f32] {
        &self.item
    }
}

/// Moyenne des jetons `a..b` d’une couche (`hidden` : `[jetons][d]`).
fn mean_rows(hidden: &[f32], d: usize, a: usize, b: usize, out: &mut [f32]) {
    out.fill(0.0);
    let n = b.saturating_sub(a).max(1);
    for row in a..b {
        for (sum, value) in out.iter_mut().zip(&hidden[row * d..(row + 1) * d]) {
            *sum += value;
        }
    }
    for value in out.iter_mut() {
        *value /= n as f32;
    }
}

/// Met en commun les sorties des couches lues (`hidden` : `[couches lues][jetons][d]`, dans l’ordre de `read_layers`).
pub fn pool(hidden: &[f32], read_layers: &[usize], prompt: &Prompt, config: &Config, d: usize) -> Result<Reading, String> {
    let n = prompt.ids.len();
    if hidden.len() != read_layers.len() * n * d {
        return Err("sorties du lecteur de taille inattendue".into());
    }
    let layer = |index: usize| -> Result<&[f32], String> {
        let position = read_layers.iter().position(|layer| *layer == index).ok_or("couche non lue")?;
        Ok(&hidden[position * n * d..(position + 1) * n * d])
    };
    let mut item = vec![0f32; config.feature_layers.len() * 3 * d];
    for (l, index) in config.feature_layers.iter().enumerate() {
        let h = layer(*index)?;
        let base = l * 3 * d;
        mean_rows(h, d, prompt.state.0, prompt.state.1, &mut item[base..base + d]);
        mean_rows(h, d, prompt.question.0, prompt.question.1, &mut item[base + d..base + 2 * d]);
        item[base + 2 * d..base + 3 * d].copy_from_slice(&h[(n - 1) * d..n * d]);
    }
    let lo = config.option_layers.len();
    let mut options = vec![0f32; prompt.options.len() * lo * d];
    for (k, (a, b)) in prompt.options.iter().enumerate() {
        for (l, index) in config.option_layers.iter().enumerate() {
            let base = (k * lo + l) * d;
            mean_rows(layer(*index)?, d, *a, *b, &mut options[base..base + d]);
        }
    }
    let (mut chunks, mut chunk_mask) = (Vec::new(), Vec::new());
    let (s0, s1) = prompt.state;
    let span = s1 - s0;
    if config.memory_chunks > 0 && span >= config.memory_min_tokens.max(2) {
        // `_chunk_pool` : k morceaux égaux, un par `memory_chunk_tokens` jetons, de 2 à `memory_chunks`.
        let count = (span / config.memory_chunk_tokens.max(1)).clamp(2, config.memory_chunks);
        let h = layer(*config.feature_layers.last().ok_or("aucune couche de traits")?)?;
        chunks = vec![0f32; config.memory_chunks * d];
        chunk_mask = vec![false; config.memory_chunks];
        let mut counts = vec![0usize; count];
        for i in 0..span {
            let chunk = i * count / span;
            counts[chunk] += 1;
            for (sum, value) in chunks[chunk * d..(chunk + 1) * d].iter_mut().zip(&h[(s0 + i) * d..(s0 + i + 1) * d]) {
                *sum += value;
            }
        }
        for (chunk, total) in counts.iter().enumerate() {
            for value in &mut chunks[chunk * d..(chunk + 1) * d] {
                *value /= (*total).max(1) as f32;
            }
            chunk_mask[chunk] = true;
        }
    }
    Ok(Reading { item, options, n_options: prompt.options.len(), chunks, chunk_mask })
}

// ---------------------------------------------------------------------------------------------------------------
// Calcul
// ---------------------------------------------------------------------------------------------------------------

/// Une couche linéaire : poids `[sortie][entrée]` (comme PyTorch), biais.
#[derive(Clone, Debug)]
struct Linear {
    weight: Vec<f32>,
    bias: Vec<f32>,
    inputs: usize,
}

impl Linear {
    fn outputs(&self) -> usize {
        self.bias.len()
    }

    fn apply(&self, x: &[f32]) -> Vec<f32> {
        debug_assert_eq!(x.len(), self.inputs);
        self.weight
            .chunks_exact(self.inputs)
            .zip(&self.bias)
            .map(|(row, bias)| row.iter().zip(x).map(|(w, v)| w * v).sum::<f32>() + bias)
            .collect()
    }
}

#[derive(Clone, Debug)]
struct LayerNorm {
    weight: Vec<f32>,
    bias: Vec<f32>,
}

impl LayerNorm {
    fn apply(&self, x: &[f32]) -> Vec<f32> {
        let n = x.len() as f32;
        let mean = x.iter().sum::<f32>() / n;
        let var = x.iter().map(|v| (v - mean) * (v - mean)).sum::<f32>() / n;
        let inv = 1.0 / (var + 1e-5).sqrt();
        x.iter().zip(&self.weight).zip(&self.bias).map(|((v, w), b)| (v - mean) * inv * w + b).collect()
    }
}

/// `erf` : la série de Taylor près de zéro, sinon erfc par Tchebychev (Numerical Recipes, erreur relative < 1,2e-7),
/// largement assez pour une GELU en simple précision.
fn erf(x: f64) -> f64 {
    if x.abs() < 0.5 {
        let x2 = x * x;
        let mut term = x;
        let mut sum = x;
        for n in 1..30 {
            term *= -x2 / n as f64;
            let next = term / (2 * n + 1) as f64;
            sum += next;
            if next.abs() < 1e-17 {
                break;
            }
        }
        return sum * 2.0 / std::f64::consts::PI.sqrt();
    }
    let z = x.abs();
    let t = 1.0 / (1.0 + 0.5 * z);
    let poly = -z * z - 1.265_512_23
        + t * (1.000_023_68
            + t * (0.374_091_96
                + t * (0.096_784_18
                    + t * (-0.186_288_06 + t * (0.278_868_07 + t * (-1.135_203_98 + t * (1.488_515_87 + t * (-0.822_152_23 + t * 0.170_872_77))))))));
    let erfc = t * poly.exp();
    if x >= 0.0 {
        1.0 - erfc
    } else {
        erfc - 1.0
    }
}

/// GELU exacte (`nn.GELU()` : par erf).
fn gelu(x: f32) -> f32 {
    let x64 = f64::from(x);
    (0.5 * x64 * (1.0 + erf(x64 / std::f64::consts::SQRT_2))) as f32
}

fn sigmoid(x: f32) -> f32 {
    1.0 / (1.0 + (-x).exp())
}

/// `F.softplus` (seuil 20, comme PyTorch).
fn softplus(x: f32) -> f32 {
    if x > 20.0 {
        x
    } else {
        x.exp().ln_1p()
    }
}

fn softmax32(values: &[f32]) -> Vec<f32> {
    let max = values.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let exp: Vec<f32> = values.iter().map(|v| (v - max).exp()).collect();
    let sum: f32 = exp.iter().sum();
    exp.iter().map(|v| v / sum).collect()
}

/// `MLP` du moteur : normalisation, linéaire, GELU, linéaire.
#[derive(Clone, Debug)]
struct Mlp {
    norm: LayerNorm,
    first: Linear,
    second: Linear,
}

impl Mlp {
    fn apply(&self, x: &[f32]) -> Vec<f32> {
        let hidden: Vec<f32> = self.first.apply(&self.norm.apply(x)).into_iter().map(gelu).collect();
        self.second.apply(&hidden)
    }
}

/// Les poids, lus dans un fichier safetensors.
struct Weights(HashMap<String, (Vec<usize>, Vec<f32>)>);

impl Weights {
    fn load(path: &Path) -> Result<Self, String> {
        let tensors = candle_core::safetensors::load(path, &candle_core::Device::Cpu).map_err(|error| format!("{} : {error}", path.display()))?;
        let mut out = HashMap::new();
        for (name, tensor) in tensors {
            let shape = tensor.dims().to_vec();
            let values = tensor
                .to_dtype(candle_core::DType::F32)
                .and_then(|tensor| tensor.flatten_all())
                .and_then(|tensor| tensor.to_vec1::<f32>())
                .map_err(|error| format!("{name} : {error}"))?;
            out.insert(name, (shape, values));
        }
        Ok(Self(out))
    }

    fn get(&self, name: &str) -> Result<&(Vec<usize>, Vec<f32>), String> {
        self.0.get(name).ok_or_else(|| format!("poids « {name} » absent du moteur"))
    }

    fn vector(&self, name: &str) -> Result<Vec<f32>, String> {
        Ok(self.get(name)?.1.clone())
    }

    fn scalar(&self, name: &str) -> Result<f32, String> {
        self.get(name)?.1.first().copied().ok_or_else(|| format!("poids « {name} » vide"))
    }

    fn linear(&self, prefix: &str) -> Result<Linear, String> {
        let (shape, weight) = self.get(&format!("{prefix}.weight"))?;
        let bias = self.vector(&format!("{prefix}.bias"))?;
        let inputs = *shape.get(1).ok_or_else(|| format!("{prefix} : poids sans entrée"))?;
        if shape[0] != bias.len() {
            return Err(format!("{prefix} : poids et biais de tailles différentes"));
        }
        Ok(Linear { weight: weight.clone(), bias, inputs })
    }

    fn norm(&self, prefix: &str) -> Result<LayerNorm, String> {
        Ok(LayerNorm { weight: self.vector(&format!("{prefix}.weight"))?, bias: self.vector(&format!("{prefix}.bias"))? })
    }

    fn mlp(&self, prefix: &str) -> Result<Mlp, String> {
        Ok(Mlp { norm: self.norm(&format!("{prefix}.net.0"))?, first: self.linear(&format!("{prefix}.net.1"))?, second: self.linear(&format!("{prefix}.net.4"))? })
    }
}

/// Le lecteur de la mémoire longue (`MemoryReader`) : la question regarde les morceaux de la situation.
struct Memory {
    q: Mlp,
    kv_norm: LayerNorm,
    kv: Linear,
    pos: Vec<f32>,
    positions: usize,
    out: Linear,
    heads: usize,
}

impl Memory {
    fn apply(&self, query: &[f32], chunks: &[f32], mask: &[bool], d: usize) -> Vec<f32> {
        let s = self.out.outputs();
        let dh = s / self.heads;
        let q = self.q.apply(query);
        let count = mask.len();
        let filled = mask.iter().filter(|filled| **filled).count().max(1) as f32;
        let mut keys = Vec::with_capacity(count);
        for c in 0..count {
            let mut kv = self.kv.apply(&self.kv_norm.apply(&chunks[c * d..(c + 1) * d]));
            let index = ((((c as f32) + 0.5) / filled * self.positions as f32) as usize).min(self.positions - 1);
            for (value, add) in kv.iter_mut().zip(&self.pos[index * 2 * s..(index + 1) * 2 * s]) {
                *value += add;
            }
            keys.push(kv);
        }
        let mut read = vec![0f32; s];
        for head in 0..self.heads {
            let qh = &q[head * dh..(head + 1) * dh];
            let scores: Vec<f32> = (0..count)
                .map(|c| {
                    let k = &keys[c][head * dh..(head + 1) * dh];
                    let score = qh.iter().zip(k).map(|(a, b)| a * b).sum::<f32>() / (dh as f32).sqrt();
                    if mask[c] {
                        score
                    } else {
                        -1e4
                    }
                })
                .collect();
            let att = softmax32(&scores);
            for (c, weight) in att.iter().enumerate() {
                let v = &keys[c][s + head * dh..s + (head + 1) * dh];
                for (out, value) in read[head * dh..(head + 1) * dh].iter_mut().zip(v) {
                    *out += weight * value;
                }
            }
        }
        if mask.iter().any(|filled| *filled) {
            self.out.apply(&read)
        } else {
            vec![0.0; s]
        }
    }
}

/// Le moteur de décision et son port depuis le lecteur.
pub struct Engine {
    pub config: Config,
    // Port universel : standardisation des traits bruts, puis une linéaire par couche de traits.
    mu: Vec<f32>,
    sd: Vec<f32>,
    omu: Vec<f32>,
    osd: Vec<f32>,
    port: Vec<Linear>,
    // Moteur.
    mix: Vec<f32>,
    opt_mix: Vec<f32>,
    world: Mlp,
    foresight_norm: LayerNorm,
    foresight_in: Linear,
    foresight_out: Linear,
    probe: Mlp,
    impulse: Mlp,
    qtype: Vec<f32>,
    to_z0: Mlp,
    to_p0: Mlp,
    well: Mlp,
    rail_dir: Mlp,
    log_kappa: f32,
    ssm_in: Linear,
    a_log: Vec<f32>,
    ssm_out: Linear,
    force_scale: f32,
    memory: Option<Memory>,
}

/// La réponse du moteur, calibrée par le point de contrôle (`Vega.decide`).
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, PartialEq)]
pub struct EngineAnswer {
    /// Probabilités, dans l’ordre des identifiants de la question.
    pub probs: Vec<f64>,
    pub confidence: f64,
    /// L’ensemble conforme (indices), au α du point de contrôle ; `None` sans seuil pour ce type.
    pub set: Option<Vec<usize>>,
    pub abstain: bool,
    pub unbound: bool,
    pub steps: usize,
    pub energy: f64,
}

pub fn argmax(values: &[f64]) -> usize {
    let mut best = 0;
    for (index, value) in values.iter().enumerate() {
        if *value > values[best] {
            best = index;
        }
    }
    best
}

impl Engine {
    /// Charge le moteur d’un dossier de point de contrôle universel (`vega_config.json`, `engine.safetensors`,
    /// `port.safetensors`, `stats.npz`).
    pub fn load(dir: &Path) -> Result<Self, String> {
        let config = Config::parse(&std::fs::read_to_string(dir.join("vega_config.json")).map_err(|error| format!("vega_config.json : {error}"))?)?;
        let engine = Weights::load(&dir.join("engine.safetensors"))?;
        let port = Weights::load(&dir.join("port.safetensors"))?;
        let stats = candle_core::Tensor::read_npz(dir.join("stats.npz")).map_err(|error| format!("stats.npz : {error}"))?;
        let stat = |name: &str| -> Result<Vec<f32>, String> {
            let (_, tensor) = stats.iter().find(|(key, _)| key == name).ok_or_else(|| format!("stats.npz : « {name} » manque"))?;
            tensor.to_dtype(candle_core::DType::F32).and_then(|t| t.flatten_all()).and_then(|t| t.to_vec1::<f32>()).map_err(|error| error.to_string())
        };
        let lf = config.feature_layers.len();
        let memory = match engine.get("memory.pos") {
            Ok((shape, pos)) => Some(Memory {
                q: engine.mlp("memory.q")?,
                kv_norm: engine.norm("memory.kv.0")?,
                kv: engine.linear("memory.kv.1")?,
                pos: pos.clone(),
                positions: shape[0],
                out: engine.linear("memory.out")?,
                heads: 4,
            }),
            Err(_) => None,
        };
        let out = Self {
            mu: stat("mu")?,
            sd: stat("sd")?,
            omu: stat("omu")?,
            osd: stat("osd")?,
            port: (0..lf).map(|layer| port.linear(&format!("lin.{layer}"))).collect::<Result<_, _>>()?,
            mix: engine.vector("mix")?,
            opt_mix: engine.vector("opt_mix")?,
            world: engine.mlp("world")?,
            foresight_norm: engine.norm("foresight.norm")?,
            foresight_in: engine.linear("foresight.inp")?,
            foresight_out: engine.linear("foresight.out")?,
            probe: engine.mlp("probe")?,
            impulse: engine.mlp("impulse")?,
            qtype: engine.vector("qtype_emb.weight")?,
            to_z0: engine.mlp("to_z0")?,
            to_p0: engine.mlp("to_p0")?,
            well: engine.mlp("well")?,
            rail_dir: engine.mlp("rail_dir")?,
            log_kappa: engine.scalar("log_kappa")?,
            ssm_in: engine.linear("ssm_in")?,
            a_log: engine.vector("A_log")?,
            ssm_out: engine.linear("ssm_out")?,
            force_scale: engine.scalar("force_scale")?,
            memory,
            config,
        };
        if out.mu.len() != lf * 3 * out.config.d_model || out.port.iter().any(|lin| lin.inputs != out.config.d_model) {
            return Err("le port ne correspond pas à la largeur du lecteur".into());
        }
        Ok(out)
    }

    /// Le port : standardisation par les statistiques d’extraction, puis la linéaire de la couche.
    fn ported(&self, raw: &[f32], mu: &[f32], sd: &[f32], lin: &Linear) -> Vec<f32> {
        let standard: Vec<f32> = raw.iter().zip(mu).zip(sd).map(|((v, m), s)| (v - m) / s).collect();
        lin.apply(&standard)
    }

    /// Une décision : le moteur sur une lecture, puis la calibration thermique et les drapeaux du point de contrôle.
    pub fn decide(&self, reading: &Reading, kind: Kind) -> EngineAnswer {
        let c = &self.config;
        let (d, ds, dl) = (c.d_model, c.d_shared, c.latent);
        let lf = c.feature_layers.len();
        let lo = c.option_layers.len();
        let k = reading.n_options;
        // Traits portés : [lf][3][ds].
        let mut f = vec![0f32; lf * 3 * ds];
        for l in 0..lf {
            for s in 0..3 {
                let at = (l * 3 + s) * d;
                let ported = self.ported(&reading.item[at..at + d], &self.mu[at..at + d], &self.sd[at..at + d], &self.port[l]);
                f[(l * 3 + s) * ds..(l * 3 + s + 1) * ds].copy_from_slice(&ported);
            }
        }
        let last = self.port.last().expect("port");
        // Mélange des couches, par emplacement (situation, question, dernier jeton).
        let mut slots = vec![vec![0f32; ds]; 3];
        for (s, slot) in slots.iter_mut().enumerate() {
            let weights = softmax32(&self.mix[s * lf..(s + 1) * lf]);
            for (l, weight) in weights.iter().enumerate() {
                for (out, value) in slot.iter_mut().zip(&f[(l * 3 + s) * ds..(l * 3 + s + 1) * ds]) {
                    *out += weight * value;
                }
            }
        }
        let opt_weights = softmax32(&self.opt_mix);
        let options: Vec<Vec<f32>> = (0..k)
            .map(|option| {
                let mut mixed = vec![0f32; ds];
                for (l, weight) in opt_weights.iter().enumerate() {
                    let at = (option * lo + l) * d;
                    let ported = self.ported(&reading.options[at..at + d], &self.omu[l * d..(l + 1) * d], &self.osd[l * d..(l + 1) * d], last);
                    for (out, value) in mixed.iter_mut().zip(&ported) {
                        *out += weight * value;
                    }
                }
                mixed
            })
            .collect();
        // Monde, et sa mémoire longue.
        let mut world = self.world.apply(&slots[0]);
        if let Some(memory) = &self.memory {
            if reading.chunk_mask.iter().any(|filled| *filled) {
                let deepest = (lf - 1) * 3 * d;
                let chunks: Vec<f32> = reading
                    .chunks
                    .chunks_exact(d)
                    .flat_map(|chunk| self.ported(chunk, &self.mu[deepest..deepest + d], &self.sd[deepest..deepest + d], last))
                    .collect();
                let query: Vec<f32> = slots[1].iter().chain(&slots[2]).copied().collect();
                for (value, add) in world.iter_mut().zip(memory.apply(&query, &chunks, &reading.chunk_mask, ds)) {
                    *value += add;
                }
            }
        }
        let next = {
            let inner = self.foresight_in.apply(&self.foresight_norm.apply(&world));
            let half = inner.len() / 2;
            let gated: Vec<f32> = (0..half).map(|i| gelu(inner[i]) * sigmoid(inner[half + i])).collect();
            world.iter().zip(self.foresight_out.apply(&gated)).map(|(a, b)| a + b).collect::<Vec<f32>>()
        };
        let qemb = &self.qtype[kind.index() * dl..(kind.index() + 1) * dl];
        let probe: Vec<f32> = self.probe.apply(&slots[1]).iter().zip(qemb).map(|(a, b)| a + b).collect();
        let impulse = self.impulse.apply(&slots[2]);
        let context: Vec<f32> = world.iter().chain(&next).chain(&probe).chain(&impulse).copied().collect();
        let mut z = self.to_z0.apply(&context);
        let mut p = self.to_p0.apply(&context);
        // Paysage : un puits gaussien par option.
        let mut centres = vec![vec![0f32; dl]; k];
        let mut log_a = vec![0f32; k];
        let mut sigma = vec![0f32; k];
        let mut gaps = vec![0f32; k];
        for option in 0..k {
            let input: Vec<f32> = options[option].iter().chain(&probe).copied().collect();
            let e = self.well.apply(&input);
            for (i, centre) in centres[option].iter_mut().enumerate() {
                *centre = e[i] + qemb[i];
            }
            log_a[option] = e[dl].clamp(-4.0, 4.0);
            sigma[option] = 0.3 + softplus(e[dl + 1]);
            gaps[option] = softplus(e[dl + 2]);
        }
        if kind == Kind::Score && k > 0 {
            // Les niveaux d’une échelle sur un rail : voisins de rang, voisins dans l’espace.
            let mut r0 = vec![0f32; dl];
            for centre in &centres {
                for (sum, value) in r0.iter_mut().zip(centre) {
                    *sum += value / k as f32;
                }
            }
            let u = self.rail_dir.apply(&probe);
            let norm = u.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-12);
            let mut t = vec![0f32; k];
            let mut acc = 0f32;
            for option in 0..k {
                acc += gaps[option];
                t[option] = acc;
            }
            let mean = t.iter().sum::<f32>() / k as f32;
            for option in 0..k {
                for i in 0..dl {
                    centres[option][i] = r0[i] + (t[option] - mean) * u[i] / norm;
                }
            }
        }
        let kappa = self.log_kappa.exp();
        let potential = |z: &[f32]| -> (Vec<f32>, Vec<f32>) {
            // Gradient de U(z) = κ/2 |z|² − Σ a_k exp(−q_k), et les exposants q_k.
            let mut grad: Vec<f32> = z.iter().map(|v| kappa * v).collect();
            let mut q = vec![0f32; k];
            for option in 0..k {
                let diff: Vec<f32> = z.iter().zip(&centres[option]).map(|(a, b)| a - b).collect();
                let d2: f32 = diff.iter().map(|v| v * v).sum();
                let s2 = sigma[option] * sigma[option];
                q[option] = d2 / (2.0 * s2);
                let g = (log_a[option] - q[option]).exp();
                for (out, value) in grad.iter_mut().zip(&diff) {
                    *out += g * value / s2;
                }
            }
            (grad, q)
        };
        let norm = |v: &[f32]| v.iter().map(|x| x * x).sum::<f32>().sqrt();
        let a: Vec<f32> = self.a_log.iter().map(|v| v.exp()).collect();
        let mut h = vec![0f32; a.len()];
        let (mut grad, mut q) = potential(&z);
        let mut gn = norm(&grad);
        let mut settled = false;
        let mut steps = c.steps;
        for t in 0..c.steps {
            let x: Vec<f32> = z.iter().chain(&p).chain(&grad).copied().chain([gn]).collect();
            let u = self.ssm_in.apply(&x);
            let m = a.len();
            let dt = c.dt_max * sigmoid(u[m]);
            let gamma = softplus(u[m + 1]);
            for i in 0..m {
                h[i] = (-a[i] * dt).exp() * h[i] + dt * u[i];
            }
            let force: Vec<f32> = self.ssm_out.apply(&h).into_iter().map(|v| self.force_scale * v.tanh()).collect();
            if !settled {
                let cap = 1.0 + gn / c.force_max;
                let damping = (-gamma * dt).exp();
                for i in 0..dl {
                    p[i] = p[i] * damping - dt * grad[i] / cap + dt * force[i];
                    z[i] += dt * p[i];
                }
            }
            (grad, q) = potential(&z);
            gn = norm(&grad);
            let kinetic = 0.5 * p.iter().map(|v| v * v).sum::<f32>();
            if !settled && kinetic < c.settle_eps && gn < 10.0 * c.settle_eps {
                steps = t + 1;
                settled = true;
            }
        }
        let logits: Vec<f32> = (0..k).map(|option| -(q[option] - log_a[option])).collect();
        let nearest = q.iter().copied().fold(f32::INFINITY, f32::min);
        let kinetic = 0.5 * p.iter().map(|v| v * v).sum::<f32>();
        // Calibration thermique du point de contrôle.
        let phys = [f64::from(kinetic).ln_1p(), f64::from(nearest).ln_1p(), steps as f64 / c.steps.max(1) as f64, (k.max(2) as f64).ln()];
        let theta = &c.theta[kind.index()];
        let log_tau = theta[0] + (0..4).map(|i| theta[i + 1] * phys[i]).sum::<f64>();
        let tau = log_tau.clamp(0.2f64.ln(), 20f64.ln()).exp();
        let probs = softmax64(&logits.iter().map(|v| f64::from(*v)).collect::<Vec<_>>(), tau);
        let best = argmax(&probs);
        let confidence = probs[best];
        let threshold = c.conformal.get(&kind).and_then(|alphas| alphas.get("0.1")).copied();
        let set = threshold.map(|th| (0..k).filter(|i| probs[*i] >= (1.0 - th).max(1e-12) || *i == best).collect());
        let abstain = confidence < c.abstain.get(&c.default_risk).copied().unwrap_or(0.0);
        let energy = -f64::from(logits.iter().copied().fold(f32::NEG_INFINITY, f32::max));
        EngineAnswer { probs, confidence, set, abstain, unbound: f64::from(nearest) > c.unbound, steps, energy }
    }
}

/// `softmax(z / τ)` en double précision.
pub fn softmax64(values: &[f64], tau: f64) -> Vec<f64> {
    let scaled: Vec<f64> = values.iter().map(|v| v / tau).collect();
    let max = scaled.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let exp: Vec<f64> = scaled.iter().map(|v| (v - max).exp()).collect();
    let sum: f64 = exp.iter().sum();
    exp.iter().map(|v| v / sum).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn erf_matches_known_values() {
        for (x, want) in [(0.0, 0.0), (0.1, 0.112_462_916_018_284_9), (0.5, 0.520_499_877_813_046_5), (1.0, 0.842_700_792_949_714_9), (-2.0, -0.995_322_265_018_952_7), (3.0, 0.999_977_909_503_001_4)] {
            assert!((erf(x) - want).abs() < 2e-7, "erf({x}) = {} au lieu de {want}", erf(x));
        }
    }

    #[test]
    fn option_texts_follow_the_package() {
        let question = Question::choice("Qui ?", &[("mails".into(), "Mails : lit les mails.".into()), ("alfred".into(), String::new())]);
        assert_eq!(question.option_texts(), vec!["mails - Mails : lit les mails.".to_string(), "alfred".to_string()]);
        let yes_no = Question { kind: Kind::Boolean, instructions: "?".into(), labels: vec!["false".into(), "true".into()], criteria: vec![] };
        assert_eq!(yes_no.option_texts(), vec!["no - the statement does not hold".to_string(), "yes - the statement holds".to_string()]);
    }
}
