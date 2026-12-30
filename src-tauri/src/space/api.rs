//! L’espace de travail : ses modules, ses pages, son menu, sa base, ses photos et ses copies.
//!
//! Le contrat du domaine : ce que les autres peuvent lui demander, et les données échangées. Il ne cite que le noyau et
//! d’autres contrats. Un appelant passe par `state.port::<dyn space::api::…>()` (`docs/domaines.md`).
