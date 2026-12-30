//! Ce qu’un domaine garde dans une instance d’Alfred sans que l’état le connaisse : une valeur par type, créée à la
//! première demande (`AppState::part`).

use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, PoisonError};

use tokio::sync::Notify;

#[derive(Default)]
pub struct Parts(Mutex<HashMap<TypeId, Arc<dyn Any + Send + Sync>>>);

impl Parts {
    pub fn get<T: Any + Default + Send + Sync>(&self) -> Arc<T> {
        let mut parts = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let part = parts.entry(TypeId::of::<T>()).or_insert_with(|| Arc::new(T::default())).clone();
        part.downcast().expect("rangée sous son type")
    }
}

/// Les signaux des écoutes « En continu » (A-35), que l’ouverture d’un espace réveille ; les écoutes elles-mêmes sont
/// dans `automations/listening.rs`.
#[derive(Default)]
pub struct Listening {
    /// Une automatisation ou l’espace a changé.
    pub(crate) changed: Notify,
    pub(crate) closing: AtomicBool,
    pub(crate) held: Parts,
}

impl Listening {
    /// Une automatisation, ou l’espace ouvert, vient de changer : les écoutes suivent.
    pub fn changed(&self) {
        self.changed.notify_one();
    }
}
