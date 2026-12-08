use std::ffi::{c_int, c_void, CStr};

use super::engine::{api_error, load, Api};
use super::laya::on_weight;

/// La forme du modèle.
#[derive(Clone, Copy)]
pub struct E5Shape {
    pub width: usize,
    pub heads: usize,
    pub mlp: usize,
    pub layers: usize,
    pub positions: usize,
    pub eps: f32,
    /// Types de segment (2 pour BERT, 1 pour XLM-RoBERTa).
    pub token_types: usize,
    /// Position du premier jeton : 0 pour BERT, `pad_token_id + 1` pour XLM-RoBERTa.
    pub position_offset: usize,
    /// Vecteur du premier jeton (bge-m3) ; sinon moyenne des jetons (e5).
    pub cls: bool,
    /// Matrices en demi-précision sur la carte.
    pub half: bool,
}

#[repr(C)]
pub(crate) struct E5Config {
    width: i32,
    heads: i32,
    mlp: i32,
    layers: i32,
    positions: i32,
    eps: f32,
    token_types: i32,
    position_offset: i32,
    cls: i32,
    half: i32,
}

/// L'encodeur de la recherche par le sens chargé : les jetons et leurs plongements restent à l'appelant.
pub struct E5 {
    api: Api,
    context: *mut c_void,
    shape: E5Shape,
}

// SAFETY : aucun état de fil ; `E5` n'est pas `Sync`, donc un seul fil à la fois.
unsafe impl Send for E5 {}

impl E5 {
    /// Charge le modèle ; `weight` rend les valeurs d'un poids par son nom.
    pub fn load(shape: E5Shape, cpu_only: bool, threads: usize, mut weight: impl FnMut(&str) -> Option<Vec<f32>>) -> Result<Self, String> {
        let api = load(cpu_only)?;
        let config = E5Config {
            width: shape.width as i32,
            heads: shape.heads as i32,
            mlp: shape.mlp as i32,
            layers: shape.layers as i32,
            positions: shape.positions as i32,
            eps: shape.eps,
            token_types: shape.token_types as i32,
            position_offset: shape.position_offset as i32,
            cls: i32::from(shape.cls),
            half: i32::from(shape.half),
        };
        let mut weight: &mut dyn FnMut(&str) -> Option<Vec<f32>> = &mut weight;
        // SAFETY : la configuration et la fermeture vivent pendant l'appel.
        let context = unsafe { (api.e5_init)(&config, cpu_only, threads as c_int, on_weight, &mut weight as *mut _ as *mut c_void) };
        if context.is_null() {
            return Err(api_error(api.e5_last_error));
        }
        Ok(Self { api, context, shape })
    }

    /// Le moteur qui calcule : `Vulkan0`, `MTL0`, `CPU`…
    pub fn device(&self) -> String {
        // SAFETY : chaîne de la bibliothèque, copiée tout de suite.
        unsafe { CStr::from_ptr((self.api.e5_device)(self.context)) }.to_string_lossy().into_owned()
    }

    /// Les vecteurs normalisés d'un lot de textes, d'après les plongements de leurs jetons, bout à bout
    /// (somme des `lengths` × largeur). Un vecteur par texte.
    pub fn embed(&self, embeddings: &[f32], lengths: &[usize]) -> Result<Vec<Vec<f32>>, String> {
        let width = self.shape.width;
        let total: usize = lengths.iter().sum();
        let fits = |length: &usize| *length > 0 && length + self.shape.position_offset <= self.shape.positions;
        if lengths.is_empty() || !lengths.iter().all(fits) || embeddings.len() != total * width {
            return Err("texte invalide".into());
        }
        let sizes: Vec<i32> = lengths.iter().map(|length| *length as i32).collect();
        let mut out = vec![0.0; lengths.len() * width];
        // SAFETY : tailles vérifiées ci-dessus.
        let done = unsafe {
            (self.api.e5_run)(self.context, embeddings.as_ptr(), sizes.as_ptr(), sizes.len() as c_int, out.as_mut_ptr())
        };
        if done { Ok(out.chunks(width).map(<[f32]>::to_vec).collect()) } else { Err(api_error(self.api.e5_last_error)) }
    }
}

impl Drop for E5 {
    fn drop(&mut self) {
        // SAFETY : contexte rendu par `e5_init`, libéré une fois.
        unsafe { (self.api.e5_free)(self.context) }
    }
}
