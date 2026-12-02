use std::ffi::{c_char, c_int, c_void, CStr};

use super::engine::{api_error, load, Api};

/// La forme du modèle.
pub struct LayaShape {
    pub width: usize,
    pub heads: usize,
    pub mlp: usize,
    pub head_layers: usize,
    pub head_mlp: usize,
    pub window: usize,
    pub eps: f32,
    pub theta_full: f32,
    pub theta_sliding: f32,
    /// Par couche de l'encodeur : attention à fenêtre glissante.
    pub sliding: Vec<bool>,
}

#[repr(C)]
pub(crate) struct LayaConfig {
    width: i32,
    heads: i32,
    mlp: i32,
    layers: i32,
    head_layers: i32,
    head_mlp: i32,
    window: i32,
    eps: f32,
    theta_full: f32,
    theta_sliding: f32,
    sliding: *const u8,
}

pub(crate) type WeightCb = extern "C" fn(*const c_char, *mut f32, i64, *mut c_void) -> bool;

/// Laya chargé : les jetons et leurs plongements restent à l'appelant.
pub struct Laya {
    api: Api,
    context: *mut c_void,
    width: usize,
}

// SAFETY : aucun état de fil ; `Laya` n'est pas `Sync`, donc un seul fil à la fois.
unsafe impl Send for Laya {}

impl Laya {
    /// Charge le modèle ; `weight` rend les valeurs d'un poids par son nom.
    pub fn load(shape: &LayaShape, cpu_only: bool, threads: usize, mut weight: impl FnMut(&str) -> Option<Vec<f32>>) -> Result<Self, String> {
        extern "C" fn on_weight(name: *const c_char, out: *mut f32, count: i64, data: *mut c_void) -> bool {
            // SAFETY : `data` est la fermeture de l'appel en cours, `out` a la place de `count` flottants.
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe {
                let weight = &mut *(data as *mut &mut dyn FnMut(&str) -> Option<Vec<f32>>);
                let Ok(name) = CStr::from_ptr(name).to_str() else { return false };
                match weight(name) {
                    Some(values) if values.len() as i64 == count => {
                        std::ptr::copy_nonoverlapping(values.as_ptr(), out, values.len());
                        true
                    }
                    _ => false,
                }
            }))
            .unwrap_or(false)
        }
        let api = load(cpu_only)?;
        let sliding: Vec<u8> = shape.sliding.iter().map(|slides| u8::from(*slides)).collect();
        let config = LayaConfig {
            width: shape.width as i32,
            heads: shape.heads as i32,
            mlp: shape.mlp as i32,
            layers: sliding.len() as i32,
            head_layers: shape.head_layers as i32,
            head_mlp: shape.head_mlp as i32,
            window: shape.window as i32,
            eps: shape.eps,
            theta_full: shape.theta_full,
            theta_sliding: shape.theta_sliding,
            sliding: sliding.as_ptr(),
        };
        let mut weight: &mut dyn FnMut(&str) -> Option<Vec<f32>> = &mut weight;
        // SAFETY : la configuration et la fermeture vivent pendant l'appel.
        let context = unsafe { (api.laya_init)(&config, cpu_only, threads as c_int, on_weight, &mut weight as *mut _ as *mut c_void) };
        if context.is_null() {
            return Err(api_error(api.laya_last_error));
        }
        Ok(Self { api, context, width: shape.width })
    }

    /// Le moteur qui calcule : `Vulkan0`, `MTL0`, `CPU`…
    pub fn device(&self) -> String {
        // SAFETY : chaîne de la bibliothèque, copiée tout de suite.
        unsafe { CStr::from_ptr((self.api.laya_device)(self.context)) }.to_string_lossy().into_owned()
    }

    /// Logits des options placées en `markers`, pour les plongements d'une séquence (longueur × largeur).
    pub fn logits(&self, embeddings: &[f32], kind: usize, markers: &[i32]) -> Result<Vec<f32>, String> {
        let length = embeddings.len() / self.width;
        if length == 0 || markers.is_empty() || embeddings.len() != length * self.width || markers.iter().any(|&m| m < 0 || m as usize >= length) || kind > 2 {
            return Err("séquence invalide".into());
        }
        let mut out = vec![0.0; markers.len()];
        // SAFETY : tailles vérifiées ci-dessus.
        let done = unsafe {
            (self.api.laya_run)(self.context, embeddings.as_ptr(), length as c_int, kind as c_int, markers.as_ptr(), markers.len() as c_int, out.as_mut_ptr())
        };
        if done { Ok(out) } else { Err(api_error(self.api.laya_last_error)) }
    }
}

impl Drop for Laya {
    fn drop(&mut self) {
        // SAFETY : contexte rendu par `laya_init`, libéré une fois.
        unsafe { (self.api.laya_free)(self.context) }
    }
}
