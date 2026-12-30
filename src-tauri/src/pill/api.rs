//! Ce qu’Alfred montre et demande hors de sa fenêtre.
//!
//! Le contrat du domaine : ce que les autres peuvent lui demander, et les données échangées. Il ne cite que le noyau et
//! d’autres contrats. Un appelant passe par `state.port::<dyn pill::api::…>()` (`docs/domaines.md`).
