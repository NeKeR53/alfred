//! Le réseau de Laya calculé avec candle, dans Alfred : Metal sur Mac, le processeur ailleurs.

use std::path::Path;

use candle_core::{DType, Device, IndexOp, Tensor, D};
use candle_nn::{LayerNorm, Linear, Module};

use crate::ai::decisions::{AgentConfig, EncoderConfig, Network, NetworkFailure};

fn text(error: impl std::fmt::Display) -> String {
    error.to_string()
}

fn engine(error: impl std::fmt::Display) -> NetworkFailure {
    NetworkFailure::Engine(error.to_string())
}

/// Où calculer : la carte graphique sur macOS (Metal), sinon le processeur. Sur un Mac, le calcul sur Metal laisse
/// les cœurs libres pour la fenêtre et les autres pages.
fn compute_device() -> Device {
    #[cfg(target_os = "macos")]
    if let Ok(device) = Device::new_metal(0) {
        return device;
    }
    Device::Cpu
}

/// Une carte graphique calcule-t-elle ici ?
#[cfg(test)]
pub(in crate::ai) fn has_gpu() -> bool {
    !compute_device().is_cpu()
}

struct EncoderLayer {
    attn_norm: Option<LayerNorm>,
    wqkv: Linear,
    wo: Linear,
    mlp_norm: LayerNorm,
    wi: Linear,
    mlp_wo: Linear,
    sliding: bool,
}

struct HeadLayer {
    norm1: LayerNorm,
    in_proj: Linear,
    out_proj: Linear,
    norm2: LayerNorm,
    linear1: Linear,
    linear2: Linear,
}

/// mmBERT-base (ModernBERT) suivi de la tête de décision de Laya (`DecisionModel` du paquet), avec candle.
pub(in crate::ai) struct CandleNetwork {
    device: Device,
    /// Gardée en f16 : 256 000 lignes ; seules celles des jetons lus passent en f32.
    embeddings: Tensor,
    embedding_norm: LayerNorm,
    layers: Vec<EncoderLayer>,
    final_norm: LayerNorm,
    heads: usize,
    window: usize,
    rope: [(Tensor, Tensor); 2],
    type_emb: Tensor,
    head: Vec<HeadLayer>,
    scorer_norm: LayerNorm,
    scorer_in: Linear,
    scorer_out: Linear,
}

fn rope_tables(theta: f64, head_dim: usize, max_len: usize, device: &Device) -> candle_core::Result<(Tensor, Tensor)> {
    let inv_freq: Vec<f32> = (0..head_dim).step_by(2).map(|i| 1.0 / theta.powf(i as f64 / head_dim as f64) as f32).collect();
    let half = inv_freq.len();
    let inv_freq = Tensor::from_vec(inv_freq, (1, half), &Device::Cpu)?;
    let positions = Tensor::arange(0u32, max_len as u32, &Device::Cpu)?.to_dtype(DType::F32)?.reshape((max_len, 1))?;
    let freqs = positions.matmul(&inv_freq)?;
    Ok((freqs.cos()?.to_device(device)?, freqs.sin()?.to_device(device)?))
}

impl CandleNetwork {
    /// `cpu_only` : sans la carte graphique, même s’il y en a une.
    pub(in crate::ai) fn load(dir: &Path, cpu_only: bool, encoder: &EncoderConfig, config: &AgentConfig) -> Result<Self, NetworkFailure> {
        let device = if cpu_only { Device::Cpu } else { compute_device() };
        let mut weights = candle_core::safetensors::load(dir.join("model.safetensors"), &device).map_err(engine)?;
        let embeddings = weights
            .remove("encoder.embeddings.tok_embeddings.weight")
            .ok_or(NetworkFailure::NoTokenWeights)?
            .to_dtype(DType::F16)
            .map_err(engine)?;
        let mut take = |name: &str| -> Result<Tensor, NetworkFailure> {
            let tensor = weights.remove(name).ok_or_else(|| NetworkFailure::MissingWeight(name.to_string()))?;
            tensor.to_dtype(DType::F32).map_err(engine)
        };
        let eps = encoder.norm_eps;
        let linear = |take: &mut dyn FnMut(&str) -> Result<Tensor, NetworkFailure>, name: &str, bias: bool| -> Result<Linear, NetworkFailure> {
            let weight = take(&format!("{name}.weight"))?;
            let bias = if bias { Some(take(&format!("{name}.bias"))?) } else { None };
            Ok(Linear::new(weight, bias))
        };
        let norm = |take: &mut dyn FnMut(&str) -> Result<Tensor, NetworkFailure>, name: &str, bias: bool, eps: f64| -> Result<LayerNorm, NetworkFailure> {
            let weight = take(&format!("{name}.weight"))?;
            Ok(if bias { LayerNorm::new(weight, take(&format!("{name}.bias"))?, eps) } else { LayerNorm::new_no_bias(weight, eps) })
        };
        let mut layers = Vec::with_capacity(encoder.layer_types.len());
        for (index, layer_type) in encoder.layer_types.iter().enumerate() {
            let prefix = format!("encoder.layers.{index}");
            layers.push(EncoderLayer {
                // La première couche n’a pas de normalisation avant l’attention (celle des plongements en tient lieu).
                attn_norm: if index == 0 { None } else { Some(norm(&mut take, &format!("{prefix}.attn_norm"), false, eps)?) },
                wqkv: linear(&mut take, &format!("{prefix}.attn.Wqkv"), false)?,
                wo: linear(&mut take, &format!("{prefix}.attn.Wo"), false)?,
                mlp_norm: norm(&mut take, &format!("{prefix}.mlp_norm"), false, eps)?,
                wi: linear(&mut take, &format!("{prefix}.mlp.Wi"), false)?,
                mlp_wo: linear(&mut take, &format!("{prefix}.mlp.Wo"), false)?,
                sliding: layer_type == "sliding_attention",
            });
        }
        let mut head = Vec::with_capacity(config.head_layers);
        for index in 0..config.head_layers {
            let prefix = format!("head.layers.{index}");
            head.push(HeadLayer {
                norm1: norm(&mut take, &format!("{prefix}.norm1"), true, 1e-5)?,
                in_proj: Linear::new(take(&format!("{prefix}.self_attn.in_proj_weight"))?, Some(take(&format!("{prefix}.self_attn.in_proj_bias"))?)),
                out_proj: linear(&mut take, &format!("{prefix}.self_attn.out_proj"), true)?,
                norm2: norm(&mut take, &format!("{prefix}.norm2"), true, 1e-5)?,
                linear1: linear(&mut take, &format!("{prefix}.linear1"), true)?,
                linear2: linear(&mut take, &format!("{prefix}.linear2"), true)?,
            });
        }
        let embedding_norm = norm(&mut take, "encoder.embeddings.norm", false, eps)?;
        let final_norm = norm(&mut take, "encoder.final_norm", false, eps)?;
        let type_emb = take("type_emb.weight")?;
        let scorer_norm = norm(&mut take, "scorer.0", true, 1e-5)?;
        let scorer_in = linear(&mut take, "scorer.1", true)?;
        let scorer_out = linear(&mut take, "scorer.3", true)?;
        let head_dim = encoder.hidden_size / encoder.num_attention_heads;
        let theta = |kind: &str| encoder.rope_parameters.get(kind).map(|rope| rope.rope_theta).unwrap_or(160_000.0);
        let length = config.max_len.max(1);
        let rope = [rope_tables(theta("full_attention"), head_dim, length, &device).map_err(engine)?, rope_tables(theta("sliding_attention"), head_dim, length, &device).map_err(engine)?];
        Ok(CandleNetwork {
            device,
            embeddings,
            embedding_norm,
            layers,
            final_norm,
            heads: encoder.num_attention_heads,
            window: encoder.local_attention / 2,
            rope,
            type_emb,
            head,
            scorer_norm,
            scorer_in,
            scorer_out,
        })
    }

    /// Attention à plusieurs têtes sur (1, L, d) ; `rope` pour l’encodeur, `mask` additif (L, L) facultatif.
    fn attention(&self, q: Tensor, k: Tensor, v: Tensor, rope: Option<&(Tensor, Tensor)>, mask: Option<&Tensor>) -> candle_core::Result<Tensor> {
        let (batch, length, width) = q.dims3()?;
        let head_dim = width / self.heads;
        let split = |t: Tensor| t.reshape((batch, length, self.heads, head_dim))?.transpose(1, 2)?.contiguous();
        let (mut q, mut k, v) = (split(q)?, split(k)?, split(v)?);
        if let Some((cos, sin)) = rope {
            let (cos, sin) = (cos.narrow(0, 0, length)?.contiguous()?, sin.narrow(0, 0, length)?.contiguous()?);
            q = candle_nn::rotary_emb::rope(&q, &cos, &sin)?;
            k = candle_nn::rotary_emb::rope(&k, &cos, &sin)?;
        }
        let mut scores = (q.matmul(&k.t()?)? * (head_dim as f64).powf(-0.5))?;
        if let Some(mask) = mask {
            scores = scores.broadcast_add(mask)?;
        }
        let weights = candle_nn::ops::softmax_last_dim(&scores)?;
        weights.matmul(&v)?.transpose(1, 2)?.reshape((batch, length, width))
    }

    /// Logits des options d’une séquence (avant température).
    fn compute(&self, ids: &[u32], markers: &[usize], kind: usize) -> candle_core::Result<Vec<f32>> {
        let length = ids.len();
        let ids = Tensor::new(ids, &self.device)?;
        let mut h = self.embeddings.index_select(&ids, 0)?.to_dtype(DType::F32)?.unsqueeze(0)?;
        h = self.embedding_norm.forward(&h)?;
        // Fenêtre glissante : un jeton ne voit que ceux à `window` positions au plus (|i − j| ≤ 64).
        let local = if length > self.window + 1 {
            let window = self.window as isize;
            let values: Vec<f32> = (0..length as isize)
                .flat_map(|i| (0..length as isize).map(move |j| if (i - j).abs() > window { f32::NEG_INFINITY } else { 0.0 }))
                .collect();
            Some(Tensor::from_vec(values, (length, length), &self.device)?)
        } else {
            None
        };
        for layer in &self.layers {
            let normed = match &layer.attn_norm {
                Some(norm) => norm.forward(&h)?,
                None => h.clone(),
            };
            let qkv = layer.wqkv.forward(&normed)?;
            let width = h.dim(D::Minus1)?;
            let (q, k, v) = (qkv.narrow(2, 0, width)?, qkv.narrow(2, width, width)?, qkv.narrow(2, 2 * width, width)?);
            let rope = if layer.sliding { &self.rope[1] } else { &self.rope[0] };
            let mask = if layer.sliding { local.as_ref() } else { None };
            let attended = self.attention(q, k, v, Some(rope), mask)?;
            h = (h + layer.wo.forward(&attended)?)?;
            let gated = layer.wi.forward(&layer.mlp_norm.forward(&h)?)?;
            let half = gated.dim(D::Minus1)? / 2;
            let mixed = (gated.narrow(2, 0, half)?.gelu_erf()? * gated.narrow(2, half, half)?)?;
            h = (h + layer.mlp_wo.forward(&mixed)?)?;
        }
        h = self.final_norm.forward(&h)?;
        h = h.broadcast_add(&self.type_emb.i(kind)?)?;
        for layer in &self.head {
            let normed = layer.norm1.forward(&h)?;
            let qkv = layer.in_proj.forward(&normed)?;
            let width = h.dim(D::Minus1)?;
            let (q, k, v) = (qkv.narrow(2, 0, width)?, qkv.narrow(2, width, width)?, qkv.narrow(2, 2 * width, width)?);
            let attended = self.attention(q, k, v, None, None)?;
            h = (h + layer.out_proj.forward(&attended)?)?;
            let hidden = layer.linear1.forward(&layer.norm2.forward(&h)?)?.relu()?;
            h = (h + layer.linear2.forward(&hidden)?)?;
        }
        let positions: Vec<u32> = markers.iter().map(|&marker| marker as u32).collect();
        let markers = h.i(0)?.index_select(&Tensor::new(positions.as_slice(), &self.device)?, 0)?;
        let scored = self.scorer_out.forward(&self.scorer_in.forward(&self.scorer_norm.forward(&markers)?)?.gelu_erf()?)?;
        scored.squeeze(1)?.to_vec1::<f32>()
    }
}

impl Network for CandleNetwork {
    fn logits(&self, ids: &[u32], markers: &[usize], kind: usize) -> Result<Vec<f32>, String> {
        self.compute(ids, markers, kind).map_err(text)
    }

    fn device(&self) -> String {
        if self.device.is_cpu() { "CPU".into() } else { "Metal".into() }
    }
}
