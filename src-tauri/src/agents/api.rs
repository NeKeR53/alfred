//! Les agents : harnais, fiches, conversations, missions, délégués.
//!
//! Le contrat du domaine : ce que les autres peuvent lui demander, et les données échangées. Il ne cite que le noyau et
//! d’autres contrats. Un appelant passe par `state.port::<dyn agents::api::…>()` (`docs/domaines.md`).
