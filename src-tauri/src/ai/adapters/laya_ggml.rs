//! Le réseau de Laya calculé par ggml (`qwentts-sys`) : la carte graphique (Vulkan, Metal), ou le processeur seul.

use std::path::Path;
use std::sync::Mutex;

use candle_core::{DType, Device, Tensor};

use crate::ai::decisions::{AgentConfig, EncoderConfig, Network, NetworkFailure};

fn text(error: impl std::fmt::Display) -> String {
    error.to_string()
}

fn engine(error: impl std::fmt::Display) -> NetworkFailure {
    NetworkFailure::Engine(error.to_string())
}

/// Le même réseau, calculé par ggml.
pub(in crate::ai) struct GgmlNetwork {
    network: Mutex<qwentts_sys::Laya>,
    /// En f16, sur le processeur : seules les lignes des jetons lus passent en f32.
    embeddings: Tensor,
}

impl GgmlNetwork {
    pub(in crate::ai) fn load(dir: &Path, cpu_only: bool, encoder: &EncoderConfig, config: &AgentConfig) -> Result<Self, NetworkFailure> {
        let mut weights = candle_core::safetensors::load(dir.join("model.safetensors"), &Device::Cpu).map_err(engine)?;
        let embeddings = weights
            .remove("encoder.embeddings.tok_embeddings.weight")
            .ok_or(NetworkFailure::NoTokenWeights)?
            .to_dtype(DType::F16)
            .map_err(engine)?;
        let rows = |name: &str| weights.get(name).and_then(|tensor| tensor.dim(0).ok()).ok_or_else(|| NetworkFailure::MissingWeight(name.to_string()));
        let theta = |kind: &str| encoder.rope_parameters.get(kind).map(|rope| rope.rope_theta).unwrap_or(160_000.0) as f32;
        let shape = qwentts_sys::LayaShape {
            width: encoder.hidden_size,
            heads: encoder.num_attention_heads,
            mlp: rows("encoder.layers.0.mlp.Wi.weight")? / 2,
            head_layers: config.head_layers,
            head_mlp: if config.head_layers > 0 { rows("head.layers.0.linear1.weight")? } else { 0 },
            window: encoder.local_attention / 2,
            eps: encoder.norm_eps as f32,
            theta_full: theta("full_attention"),
            theta_sliding: theta("sliding_attention"),
            sliding: encoder.layer_types.iter().map(|kind| kind == "sliding_attention").collect(),
        };
        let network = qwentts_sys::Laya::load(&shape, cpu_only, crate::platform::compute_worker::threads(), |name| {
            weights.get(name)?.to_dtype(DType::F32).ok()?.flatten_all().ok()?.to_vec1::<f32>().ok()
        })
        .map_err(engine)?;
        Ok(Self { network: Mutex::new(network), embeddings })
    }
}

impl Network for GgmlNetwork {
    fn logits(&self, ids: &[u32], markers: &[usize], kind: usize) -> Result<Vec<f32>, String> {
        let read = || -> candle_core::Result<Vec<f32>> {
            let ids = Tensor::new(ids, &Device::Cpu)?;
            self.embeddings.index_select(&ids, 0)?.to_dtype(DType::F32)?.flatten_all()?.to_vec1::<f32>()
        };
        let markers: Vec<i32> = markers.iter().map(|&marker| marker as i32).collect();
        let network = self.network.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        network.logits(&read().map_err(text)?, kind, &markers).map_err(text)
    }

    fn device(&self) -> String {
        self.network.lock().unwrap_or_else(std::sync::PoisonError::into_inner).device()
    }
}
