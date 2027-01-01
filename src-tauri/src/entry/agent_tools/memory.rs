//! Mémoire de l’utilisateur.

use serde_json::{json, Value};
use super::family::{Call, Run, tool};

pub(super) fn tools() -> Vec<Value> {
    vec![
        tool(
            "memory_search",
            "Cherche dans la mémoire de l’utilisateur. Elle garde ce qu’il a fait dans l’application (réunions, comptes rendus, documents lus, notes), si la mémoire est activée. Mots-clés et sens à la fois. Sans `query`, liste les fichiers filtrés, du plus récent au plus ancien. Commence par `memory_read` sans chemin (l’index `MEMOIRE.md`) pour une vue d’ensemble.",
            json!({
                "query": { "type": "string", "description": "La question, en mots simples (« budget Q1 », « réunion avec Marie »)." },
                "from": { "type": "string", "description": "Date de début incluse, AAAA-MM-JJ." },
                "to": { "type": "string", "description": "Date de fin incluse, AAAA-MM-JJ." },
                "module": { "type": "string", "description": "Seulement ce qu’a noté ce module." },
                "person": { "type": "string", "description": "Seulement ce qui concerne cette personne." },
                "project": { "type": "string" },
                "kind": { "type": "string", "description": "Type : `journal`, `synthese`, `personne`, `projet`, `note`, `echange` (ancien fil d’un agent), `fichier` (envoyé par un module), ou le type d’un événement." },
                "limit": { "type": "integer", "minimum": 1, "maximum": 100 },
            }),
            &[],
        ),
        tool(
            "memory_read",
            "Lit un fichier de la mémoire par son chemin (rendu par `memory_search`). Sans chemin : `MEMOIRE.md`, l’index court (dernières synthèses, personnes, projets).",
            json!({ "path": { "type": "string", "description": "Chemin relatif au dossier de la mémoire." }, "offset": { "type": "integer", "minimum": 0, "description": "Suite d’un long fichier : le `next` de la lecture précédente." } }),
            &[],
        ),
        tool(
            "memory_note",
            "Note un événement ou une décision dans la mémoire. Seulement quand l’utilisateur le demande (« note que… ») ; un fait durable sur lui va dans `memory_fact`. Rien n’est gardé si la mémoire n’est pas activée pour l’agent : dis-le-lui.",
            json!({
                "title": { "type": "string", "description": "Titre court." },
                "text": { "type": "string", "description": "Le contenu, en Markdown ; une décision en `- [decision] …`, une action en `- [action] …`, un fait en `- [fait] …`." },
                "people": { "type": "array", "items": { "type": "string" }, "description": "Les personnes concernées." },
                "project": { "type": "string" },
            }),
            &["text"],
        ),
        tool(
            "memory_fact",
            "Retient un fait durable sur l’utilisateur. Seulement ce qu’il te dit lui-même en conversation (« je travaille à Lyon ») : `alfred memory_fact \"Je travaille à Lyon\"`, une phrase courte. `--replaces \"<l’ancien, recopié>\"` s’il en contredit un : l’ancien est gardé, marqué ancien. `--forget \"<le souvenir, recopié>\"` seul, quand il demande d’oublier. Il voit et supprime ces souvenirs dans Réglages › Mémoire. Rien n’est retenu si la mémoire n’est pas activée (`saved: false`).",
            json!({
                "text": { "type": "string", "description": "Le fait, en une phrase courte." },
                "replaces": { "type": "string", "description": "Le souvenir qu’il contredit." },
                "forget": { "type": "string", "description": "Le souvenir à oublier, sans `text`." },
            }),
            &[],
        ),
    ]
}

pub(super) fn call(call: Call<'_>) -> Option<Run<'_>> {
    let Call { state, conversation, args, .. } = call;
    Some(match call.name {
        "memory_search" => Box::pin(async move { crate::memory::search(state, args) }),
        "memory_read" => Box::pin(async move { crate::memory::read(state, args) }),
        "memory_fact" => Box::pin(async move { crate::agents::session::memory_fact(state, conversation, args) }),
        // La note porte le nom de l’agent de la conversation (AP-9) : `agent` pour Alfred, `agent:<id>` sinon.
        "memory_note" => Box::pin(async move {
            crate::memory::note(
            state,
            &crate::agents::agent_roster::memory_source(&crate::agents::agent_roster::agent_of(state, conversation)),
            "agent",
            args,
        )
        }),
        _ => return None,
    })
}
