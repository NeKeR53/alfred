//! Les contrats des domaines (`docs/domaines.md`). Chaque domaine décrit ce qu’il offre par des traits dans son `api` et
//! les enregistre au démarrage (`provide.rs`, appelé par `assembly.rs`). Un autre domaine les demande à l’état, sans
//! connaître qui les tient : `state.port::<dyn pill::api::Attention>()`.

use std::any::{type_name, Any, TypeId};
use std::collections::HashMap;
use std::sync::{Arc, PoisonError, RwLock};

type Held = Box<dyn Any + Send + Sync>;

#[derive(Default)]
pub struct Ports {
    one: RwLock<HashMap<TypeId, Held>>,
    many: RwLock<HashMap<TypeId, Vec<Held>>>,
}

impl Ports {
    /// Qui tient le contrat `T`. Un essai le remplace en l’enregistrant de nouveau.
    pub fn provide<T: ?Sized + Send + Sync + 'static>(&self, port: Arc<T>) {
        self.one.write().unwrap_or_else(PoisonError::into_inner).insert(TypeId::of::<T>(), Box::new(port));
    }

    /// Un contrat jamais enregistré est une faute d’assemblage : l’essai `every_contract_is_registered` la refuse.
    pub fn get<T: ?Sized + Send + Sync + 'static>(&self) -> Arc<T> {
        let ports = self.one.read().unwrap_or_else(PoisonError::into_inner);
        ports.get(&TypeId::of::<T>()).and_then(|port| port.downcast_ref::<Arc<T>>()).cloned().unwrap_or_else(|| panic!("contrat sans domaine : {}", type_name::<T>()))
    }

    /// Un domaine de plus tient le contrat `T`, que plusieurs tiennent (« quels modèles te servent ? »).
    pub fn join<T: ?Sized + Send + Sync + 'static>(&self, port: Arc<T>) {
        self.many.write().unwrap_or_else(PoisonError::into_inner).entry(TypeId::of::<T>()).or_default().push(Box::new(port));
    }

    /// Tous ceux qui tiennent le contrat `T`, dans l’ordre de l’assemblage.
    pub fn all<T: ?Sized + Send + Sync + 'static>(&self) -> Vec<Arc<T>> {
        let ports = self.many.read().unwrap_or_else(PoisonError::into_inner);
        ports.get(&TypeId::of::<T>()).into_iter().flatten().filter_map(|port| port.downcast_ref::<Arc<T>>()).cloned().collect()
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

    #[test]
    fn several_domains_hold_the_same_contract() {
        let ports = Ports::default();
        assert!(ports.all::<dyn Greeting>().is_empty());
        ports.join::<dyn Greeting>(Arc::new(Plain));
        ports.join::<dyn Greeting>(Arc::new(Fake));
        assert_eq!(ports.all::<dyn Greeting>().iter().map(|port| port.say()).collect::<Vec<_>>(), ["bonjour", "essai"]);
    }
}
