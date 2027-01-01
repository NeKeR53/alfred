//! Automatisations : les créer, les lire, les supprimer.

use serde_json::{json, Value};
use crate::kernel::error::{opt_arg, AppResult};
use crate::kernel::conversation_scope::scope_of;
use super::family::{Call, Run, Shared, tool};

/// Déclaré avant `look_at_image` : l’ordre de la liste rendue aux agents.
pub(super) fn creation() -> Value {
    tool(
        "create_automation",
        "Crée (ou modifie, avec `id`) une automatisation de l’utilisateur. **Elle lance un script, jamais un agent** : le script cherche le cas avéré, et sa réponse dit s’il faut un agent : `return { why: \"Aucun nouveau mail.\" }` ou `return { why: \"3 nouveaux mails.\", launch: { agent, instruction, context: { mails }, maxMinutes } }` (`agent` omis : toi ; `context` : ce qu’il a trouvé, l’agent ne reçoit que cela ; `maxMinutes` 15 par défaut ; `conversation`, `page` au besoin ; lu dans la dernière étape lancée). Le script n’appelle jamais l’agent pour aller voir. Lis `alfred guide automatiser` avant d’écrire (exemples, éléments déjà traités). Déclencheur (`trigger`) : `{ kind: cron, cron }` (heure locale), `{ kind: state, state, params }`, `{ kind: webhook }`, `{ kind: script }` (SDK `automations.trigger`), `{ kind: continuous }` (service à attente longue), `{ kind: once, at: \"2027-01-05T09:50\" }` (une seule fois : un rappel ponctuel ; heure locale ou avec décalage), `{ kind: calendar, source: \"<agent>/scripts/agenda.ts\", minutes: -10 }` (avant ou après chaque rendez-vous, ou `on: \"change\"` quand l’agenda change ; `$event` porte le rendez-vous ; `alfred guide automatiser`). Une automatisation va à l’agent dont c’est le métier (`owner`). Action (`action`) : `script` (un script gardé `scripts/<nom>.ts`, ou `<agent>/scripts/<nom>.ts`, ou une fonction) ou `steps` (fonctions, capacités, questions ; `$prev`, `$steps.N`, `$event` ; `when`, `stopIf` : une comparaison ; `onError: \"continue\"`). Pas d’appel au modèle en première étape. Forme courte : `function` (+ `input`, `instance`). `owner` : l’agent qui en répond et reçoit les comptes rendus ; `supervision` : `exceptions`, `exceptionIf`, `review`, `notify`. Active tout de suite, sans validation. Tu ne vois jamais son secret. Rien ne tourne quand Alfred est fermé.",
        json!({
            "id": { "type": "string", "description": "Pour modifier une automatisation existante. Omis : tiré du nom." },
            "name": { "type": "string", "description": "Ce que fait l’automatisation, en quelques mots." },
            "action": {
                "type": "object",
                "description": "{ kind: script, function, input? } | { kind: steps, steps: [{ function | capability | ask, input?, instance?, when?, stopIf?, onError? }] }",
                "properties": {
                    "kind": { "enum": ["script", "steps"] },
                    "steps": { "type": "array", "maxItems": 20, "items": { "type": "object", "properties": {
                        "function": { "type": "string", "description": "« module/fonction », ou ton script gardé « scripts/<nom>.ts »." },
                        "capability": { "enum": ["ai.decide", "ai.oneShot", "shell.notify"], "description": "Capacité d’Alfred appelée à la place d’une fonction." },
                        "ask": {
                            "type": "object",
                            "description": "Demander à l’utilisateur : la carte de la pastille, puis l’attente de sa réponse. Une valeur qui est une référence (`$prev.brouillon`) est lue au passage.",
                            "properties": {
                                "question": { "type": "string", "description": "120 caractères au plus." },
                                "choices": { "type": "array", "items": { "type": "string" }, "minItems": 1, "maxItems": 4, "description": "Choix courts (« Créer », « Ignorer ») ; 2 au plus avec `show`." },
                                "show": { "type": "object", "description": "Contenu que « Montre-moi » ouvre en grand (un brouillon).", "properties": { "label": { "type": "string" }, "body": { "type": "string" } }, "required": ["label", "body"] },
                                "maxMinutes": { "type": "integer", "minimum": 1, "maximum": 1440, "description": "Attente de la réponse, 60 par défaut ; au-delà, le passage s’arrête." },
                            },
                            "required": ["question", "choices"],
                        },
                        "input": { "type": "object" }, "instance": { "type": "string" },
                        "when": { "type": "string" }, "stopIf": { "type": "string" }, "onError": { "enum": ["stop", "continue"] },
                    } } },
                    "function": { "type": "string", "description": "Script : « module/fonction », ou ton script gardé « scripts/<nom>.ts »." },
                    "input": { "type": "object" },
                },
                "required": ["kind"],
            },
            "owner": { "type": ["string", "null"], "description": "Agent responsable (`alfred agents`) : celui de la responsabilité (la décision, le service où il écrit). Omis : l’auteur du script gardé, sinon toi." },
            "supervision": {
                "type": "object",
                "description": "Supervision par le responsable, hors du chemin de chaque passage.",
                "properties": {
                    "exceptions": { "type": "boolean", "description": "Un échec, ou `exceptionIf` vraie, lance le responsable avec le compte rendu." },
                    "exceptionIf": { "type": "string", "description": "Comparaison lue après le passage, « $steps.1.confidence < 0.7 »." },
                    "review": { "enum": ["never", "daily", "weekly"], "description": "Revue des passages ; la correction s’applique tout de suite." },
                    "notify": { "type": "boolean", "description": "Prévenir l’utilisateur quand elle agit." },
                },
            },
            "reason": { "type": "string", "description": "Revue seulement : pourquoi la correction proposée, en une phrase." },
            "function": { "type": "string", "description": "Forme courte : « module/fonction », une seule étape." },
            "input": { "type": "object", "description": "Forme courte : entrée fixe ({} par défaut). La clé `event` est réservée." },
            "instance": { "type": ["string", "null"], "description": "Forme courte : compte du client que vise la fonction (`input.instance`)." },
            "trigger": {
                "type": "object",
                "properties": {
                    "kind": { "enum": ["cron", "once", "calendar", "webhook", "script", "state", "continuous"] },
                    "at": { "type": "string", "description": "`once` : « 2027-01-05T09:50 » (heure locale) ou avec un décalage explicite. Doit être à venir." },
                    "lateMinutes": { "type": "integer", "minimum": 0, "description": "`once`, `calendar` : retard au-delà duquel le départ est abandonné. Omis : `once` part toujours ; `calendar` part tant que le rendez-vous n’est pas fini." },
                    "source": { "type": "string", "description": "`calendar` : script gardé qui reçoit { from, to } et rend { events: [{ id, title, start, end, allDay?, cancelled?, guests?, place?, link? }] }. « scripts/agenda.ts » : le tien." },
                    "on": { "enum": ["time", "change"], "description": "`calendar` : `time` (défaut) ou `change` (ajouté, déplacé, modifié, annulé ; `$event` = { change, before, event })." },
                    "minutes": { "type": "integer", "description": "`calendar` : négatif avant, positif après." },
                    "anchor": { "enum": ["start", "end"], "description": "`calendar` : début (défaut) ou fin du rendez-vous." },
                    "event": { "type": "string", "description": "`calendar` : un seul rendez-vous, par son `id`." },
                    "title": { "type": "string", "description": "`calendar` : le titre contient ce texte." },
                    "withGuests": { "type": "boolean", "description": "`calendar` : avec invités seulement." },
                    "allDay": { "type": "boolean", "description": "`calendar` : aussi les journées entières." },
                    "cron": { "type": "string", "description": "Cinq champs : minute heure jour mois jour-de-semaine." },
                    "state": { "type": "string", "description": "`state` : « module/etat » d’un état partagé ; l’automatisation part quand il change, et compte comme abonnée (le fournisseur le rafraîchit sans page ouverte)." },
                    "params": { "type": "object", "description": "`state` : paramètres de l’état ({ \"jql\": \"…\" })." },
                    "instance": { "type": "string", "description": "`state` : compte suivi ; omis, tout compte." },
                },
                "required": ["kind"],
            },
        }),
        &[],
    )
}

pub(super) fn tools() -> Vec<Value> {
    vec![
        tool("list_automations", "Tes automatisations (un agent à fiche ou Alfred voit celles dont il répond ; `all: true` : toutes), avec leur état (`active`, `paused`, `invalid`, `done` : faite), leur agent responsable (`owner`), leur prochain départ (`nextRunAt`, `nextEvent`), `doneAt`, leur supervision et leur dernier passage.", json!({ "all": { "type": "boolean", "description": "Toutes les automatisations de l’espace, pas seulement les tiennes." } }), &[]),
        tool(
            "automation_reports",
            "Comptes rendus des passages des automatisations dont tu es responsable (toutes pour Alfred), du plus récent au plus ancien : déclencheur, étapes, décision et certitude, ce qui a été créé, liens. Aucun passage n’est lancé. Sert à répondre à « pourquoi ce ticket ? » ou à juger une automatisation.",
            json!({
                "automation": { "type": "string", "description": "Identifiant d’une automatisation ; omis : toutes celles dont tu es responsable." },
                "limit": { "type": "integer", "minimum": 1, "maximum": 50, "description": "Nombre de comptes rendus (10 par défaut)." },
            }),
            &[],
        ),
        tool(
            "remove_automation",
            "Supprime une automatisation. Celle de l’utilisateur : seulement s’il le demande pour celle-là, sinon `ask_user`.",
            json!({ "id": { "type": "string" } }),
            &["id"],
        ),
    ]
}

pub(super) fn call(call: Call<'_>) -> Option<Run<'_>> {
    let Call { state, conversation, args, .. } = call;
    Some(match call.name {
        "create_automation" => Box::pin(async move { crate::automations::save_from(state, &crate::agents::agent_roster::agent_of(state, conversation), args) }),
        "list_automations" => Box::pin(async move { crate::automations::agent_list_of(state, conversation, args) }),
        "automation_reports" => Box::pin(async move { crate::automations::reports_for_agent(state, conversation, args) }),
        "remove_automation" => Box::pin(async move { crate::automations::agent_remove(state, args) }),
        _ => return None,
    })
}

/// La correction qu’une revue apporte à son automatisation, ou `None` pour tout autre appel.
pub(super) fn reviewed_correction(state: &Shared, conversation: &str, name: &str, args: &Value) -> Option<AppResult<Value>> {
    // A-29 : la revue d’une automatisation corrige celle-ci tout de suite ; toute autre se crée comme ailleurs.
    if name == "create_automation" {
        let run = scope_of(state, conversation);
        if let Some(reviewed) = run.as_ref().and_then(|scope| crate::automations::reviewed(&scope.module)) {
            let id = match opt_arg::<String>(args, "id") {
                Ok(id) => id,
                Err(error) => return Some(Err(error)),
            };
            if id.is_none_or(|id| id == reviewed) {
                return Some(crate::automations::apply_correction(state, &crate::agents::agent_roster::agent_of(state, conversation), reviewed, args));
            }
        }
    }
    None
}
