//! Ce qu’Alfred répond à qui demande un worker : c’est un sous-agent du harnais.

/// Un worker : un sous-agent natif, lancé dans la conversation (AP-87).
pub const WORKER_IS_NATIVE: &str = "Un worker est un sous-agent de ton harnais (Agent, spawn_agent, sous-agent) : lance-le ici, en arrière-plan, avec la mission complète. Il a tes droits, l’utilisateur le voit et l’arrête avec toi, et son résultat te revient dans cette conversation. Puis termine ton tour.";
