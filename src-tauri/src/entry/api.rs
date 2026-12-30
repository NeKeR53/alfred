//! Ce qui appelle les domaines : fenêtre, serveur local, outils et ligne de commande des agents, démarrage, assemblage.
//!
//! Le contrat du domaine : ce que les autres peuvent lui demander, et les données échangées. Il ne cite que le noyau et
//! d’autres contrats. Un appelant passe par `state.port::<dyn entry::api::…>()` (`docs/domaines.md`).
