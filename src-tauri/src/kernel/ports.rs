//! Les contrats des domaines (`docs/domaines.md`). Chaque domaine décrit ce qu’il offre par des traits dans son `api` et
//! les enregistre au démarrage (`provide.rs`, appelé par `assembly.rs`). Un autre domaine les demande à l’état, sans
//! connaître qui les tient : `state.port::<dyn pill::api::Attention>()`.

use std::any::{type_name, Any, TypeId};
use std::collections::HashMap;
use std::sync::{Arc, PoisonError, RwLock};

#[derive(Default)]
pub struct Ports(RwLock<HashMap<TypeId, Box<dyn Any + Send + Sync>>>);

impl Ports {
    /// Qui tient le contrat `T`. Un essai le remplace en l’enregistrant de nouveau.
    pub fn provide<T: ?Sized + Send + Sync + 'static>(&self, port: Arc<T>) {
        self.0.write().unwrap_or_else(PoisonError::into_inner).insert(TypeId::of::<T>(), Box::new(port));
    }

    /// Un contrat jamais enregistré est une faute d’assemblage : l’essai `every_contract_is_registered` la refuse.
    pub fn get<T: ?Sized + Send + Sync + 'static>(&self) -> Arc<T> {
        let ports = self.0.read().unwrap_or_else(PoisonError::into_inner);
        ports.get(&TypeId::of::<T>()).and_then(|port| port.downcast_ref::<Arc<T>>()).cloned().unwrap_or_else(|| panic!("contrat sans domaine : {}", type_name::<T>()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    trait Greeting: Send + Sync {
        fn say(&self) -> &'static str;
    }
    struct Plain;
    struct Fake;
    impl Greeting for Plain {
        fn say(&self) -> &'static str {
            "bonjour"
        }
    }
    impl Greeting for Fake {
        fn say(&self) -> &'static str {
            "essai"
        }
    }

    #[test]
    fn a_contract_reaches_whoever_holds_it() {
        let ports = Ports::default();
        ports.provide::<dyn Greeting>(Arc::new(Plain));
        assert_eq!(ports.get::<dyn Greeting>().say(), "bonjour");
        ports.provide::<dyn Greeting>(Arc::new(Fake));
        assert_eq!(ports.get::<dyn Greeting>().say(), "essai");
    }
}
