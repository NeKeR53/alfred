//! Faire tourner un module : fonctions, scripts, états, tâches, événements, fichiers, recherche.
//!
//! Le contrat du domaine : ce que les autres peuvent lui demander, et les données échangées. Il ne cite que le noyau et
//! d’autres contrats. Un appelant passe par `state.port::<dyn functions::api::…>()` (`docs/domaines.md`).
