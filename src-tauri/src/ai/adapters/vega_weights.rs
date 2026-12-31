//! Les fichiers du moteur de décision : configuration, poids (safetensors) et statistiques (npz).

use std::collections::HashMap;
use std::path::Path;

pub(in crate::ai) fn config_text(path: &Path) -> std::io::Result<String> {
    std::fs::read_to_string(path)
}

/// Chaque tenseur d’un fichier safetensors : sa forme et ses valeurs.
pub(in crate::ai) fn tensors(path: &Path) -> Result<HashMap<String, (Vec<usize>, Vec<f32>)>, String> {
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
    Ok(out)
}

/// Un fichier npz ouvert : chaque tableau se convertit quand on le demande.
pub(in crate::ai) struct Arrays(Vec<(String, candle_core::Tensor)>);

impl Arrays {
    pub(in crate::ai) fn open(path: &Path) -> Result<Self, String> {
        candle_core::Tensor::read_npz(path).map(Self).map_err(|error| error.to_string())
    }

    pub(in crate::ai) fn values(&self, name: &str) -> Option<Result<Vec<f32>, String>> {
        let (_, tensor) = self.0.iter().find(|(key, _)| key == name)?;
        Some(tensor.to_dtype(candle_core::DType::F32).and_then(|t| t.flatten_all()).and_then(|t| t.to_vec1::<f32>()).map_err(|error| error.to_string()))
    }
}
