//! Capacités d’IA et décisions locales : services, modèles téléchargés, apprentissage.
//!
//! Le contrat du domaine : ce que les autres peuvent lui demander, et les données échangées. Il ne cite que le noyau et
//! d’autres contrats. Un appelant passe par `state.port::<dyn ai::api::…>()` (`docs/domaines.md`).
