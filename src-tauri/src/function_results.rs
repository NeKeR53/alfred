//! Ce que la coquille et `check` savent des lectures d’un service. Le magasin des états (`states.rs`) est la seule
//! source de vérité des données : une fonction de lecture l’alimente par sa sortie, une page s’y abonne
//! (`useAlfredState`). Ici :
//!
//! - [`client_changed`] : une fonction a écrit chez un service (vu par `clients::frame_request`) ; les coquilles
//!   relisent les états affichés du module (`clients:changed`).
//! - Les contrôles de `check` qui font respecter la règle : une page s’abonne à un état, elle n’appelle pas une
//!   fonction pour afficher une donnée ; toute lecture d’un service alimente un état nommé ; un script passe par le
//!   client d’Alfred.

use serde_json::{json, Value};

use crate::state::AppState;

/// Événement d’une écriture chez un service, reçu par les coquilles.
pub const CLIENT_CHANGED: &str = "clients:changed";

/// Une fonction a écrit chez un service (méthode autre que `GET` ou `HEAD`) : les coquilles relisent les états
/// affichés du module (une lecture par état). Rien n’est émis pour une fonction déclarée `effect: "read"`
/// (une recherche en `POST`) : sinon la relecture qu’elle déclenche la relancerait sans fin. Le nom de la fonction
/// n’est connu que pour un script ; pour une fonction TypeScript (`module/*`), la coquille ignore l’événement tant
/// qu’une fonction de ce module tourne chez elle, et invalide elle-même à la fin d’une écriture.
pub fn client_changed(
    state: &AppState,
    space: &crate::space::types::Space,
    subject: &crate::accounts::api::Subject,
    client: &str,
    instance: &str,
) {
    written(state, space, &subject.module, &subject.reference, client, instance);
}

/// `client_changed` pour qui n’a que le module et la référence de la fonction.
pub fn written(state: &AppState, space: &crate::space::types::Space, module: &str, reference: &str, client: &str, instance: &str) {
    let function = reference.split_once('/').map(|(_, id)| id).filter(|id| *id != "*");
    if let Some(id) = function {
        let read = space.module(module).is_ok_and(|manifest| {
            manifest.functions.iter().any(|f| f.id == id && f.effect == Some(crate::space::api::Effect::Read))
        });
        if read {
            return;
        }
    }
    let mut payload = json!({ "module": module, "client": client, "instance": instance });
    if let Some(id) = function {
        payload["function"] = json!(format!("{module}/{id}"));
    }
    state.emit(CLIENT_CHANGED, payload);
}

// --- Contrôles de `check` : aucune lecture d’un service ne contourne le magasin partagé ---------------------------

/// Références des fonctions qu’un fichier de page appelle par `functions.call("…")`, avec une chaîne littérale.
fn called_functions(source: &str) -> Vec<String> {
    first_argument_literals(source, "functions.call")
}

/// Chaînes littérales du premier argument de chaque appel à `callee` (paramètre de type sauté) : `"x"`, et les deux
/// branches de `cond ? "x" : null`. Une chaîne construite (`${…}`) est ignorée.
fn first_argument_literals(source: &str, callee: &str) -> Vec<String> {
    first_arguments(source, callee).into_iter().flatten().collect()
}

/// Appels à `callee` dont le nom est calculé (aucune chaîne littérale dans le premier argument), plus les alias
/// (`(useAlfredState as …)(…)`) : `check` ne peut pas vérifier ce qu’ils lisent.
pub fn computed_calls(source: &str, callee: &str) -> usize {
    let aliased = source.matches(&format!("{callee} as ")).count();
    first_arguments(source, callee).iter().filter(|literals| literals.is_empty()).count() + aliased
}

/// Pour chaque appel à `callee` suivi de ses parenthèses : les chaînes littérales de son premier argument.
fn first_arguments(source: &str, callee: &str) -> Vec<Vec<String>> {
    let mut calls = Vec::new();
    let bytes = source.as_bytes();
    let mut from = 0;
    while let Some(at) = source[from..].find(callee) {
        let mut index = from + at + callee.len();
        from = index;
        let skip_spaces = |index: &mut usize| {
            while *index < bytes.len() && bytes[*index].is_ascii_whitespace() {
                *index += 1;
            }
        };
        skip_spaces(&mut index);
        // Paramètre de type : `<{ tickets: Array<Ticket> }>`, chevrons imbriqués compris.
        if bytes.get(index) == Some(&b'<') {
            let mut depth = 0usize;
            while index < bytes.len() {
                match bytes[index] {
                    b'<' => depth += 1,
                    b'>' => {
                        depth -= 1;
                        if depth == 0 {
                            index += 1;
                            break;
                        }
                    }
                    _ => {}
                }
                index += 1;
            }
            skip_spaces(&mut index);
        }
        if bytes.get(index) != Some(&b'(') {
            continue;
        }
        index += 1;
        // Le premier argument : jusqu’à la virgule ou la parenthèse fermante de même niveau.
        let mut found = Vec::new();
        let mut depth = 0usize;
        while index < bytes.len() {
            match bytes[index] {
                quote @ (b'"' | b'\'' | b'`') => {
                    let start = index + 1;
                    let Some(length) = source[start..].find(quote as char) else { break };
                    let name = &source[start..start + length];
                    if !name.is_empty() && !name.contains('$') {
                        found.push(name.to_string());
                    }
                    index = start + length;
                }
                b'(' | b'[' | b'{' => depth += 1,
                b')' | b']' | b'}' if depth == 0 => break,
                b')' | b']' | b'}' => depth -= 1,
                b',' if depth == 0 => break,
                _ => {}
            }
            index += 1;
        }
        calls.push(found);
    }
    calls
}

/// Remarques sur une page qui s’abonne (`useAlfredState`) à un état ou une entité que personne ne déclare : sans
/// déclaration, aucune lecture ne l’alimente et il n’est partagé avec rien. Un nom court vaut pour le module de la
/// page ; « module/nom » vise le module lui-même ou un module qu’il requiert (`requires`).
pub fn page_state_problems(source: &str, module: &str, space: &crate::space::types::Space) -> Vec<String> {
    let Ok(own) = space.module(module) else { return Vec::new() };
    let mut problems: Vec<String> = Vec::new();
    for name in first_argument_literals(source, "useAlfredState") {
        let (owner, id) = name.split_once('/').unwrap_or((module, name.as_str()));
        let problem = if owner != module && !own.requires.iter().any(|required| required.module == owner) {
            Some(format!(
                "La page s’abonne à « {name} », d’un module que « {module} » ne requiert pas : ajoute « {owner} » à \
                 `requires` du module.json (les états d’un autre module se lisent par sa dépendance)."
            ))
        } else {
            match space.module(owner) {
                Err(_) => Some(format!("La page s’abonne à « {name} » : le module « {owner} » n’est pas dans l’espace.")),
                Ok(manifest)
                    if !manifest.states.iter().any(|state| state.id == id)
                        && !manifest.entities.iter().any(|entity| entity.id == id) =>
                {
                    Some(format!(
                        "La page s’abonne à « {owner}/{id} », absent des `states` et des `entities` de « {owner} » : \
                         aucune lecture ne l’alimente, la page resterait vide et rien n’est partagé. Déclare l’état (ou \
                         l’entité) dans le module.json de « {owner} », avec la lecture qui l’alimente (`state` ou \
                         `entity` sur une fonction `effect: \"read\"`), ou abonne la page à un état déclaré."
                    ))
                }
                Ok(_) => None,
            }
        };
        if let Some(problem) = problem.filter(|problem| !problems.contains(problem)) {
            problems.push(problem);
        }
    }
    problems
}

/// Remarques sur une page (ou un panneau) qui lit une fonction de lecture par `functions.call` au lieu de s’abonner à
/// un état (`useAlfredState`) : la donnée ne suivrait pas les changements. `check` les refuse comme une erreur.
pub fn page_read_problems(source: &str, module: &str, functions: &[crate::space::api::ResolvedFunction]) -> Vec<String> {
    let mut problems: Vec<String> = Vec::new();
    for name in called_functions(source) {
        let reference = if name.contains('/') { name.clone() } else { format!("{module}/{name}") };
        let read = functions
            .iter()
            .any(|function| function.reference == reference && function.effect == Some(crate::space::api::Effect::Read));
        let problem = format!(
            "La page lit « {reference} » par `functions.call` : une page s’abonne à un état, elle n’appelle pas une \
             fonction pour afficher une donnée. Écris `useAlfredState(\"<module>/<état>\")` sur l’état que cette \
             lecture alimente (SDK.md, section 3, « États partagés ») : la page reçoit la valeur courante, puis chaque \
             changement. `functions.call` reste pour les écritures et les actions."
        );
        if read && !problems.contains(&problem) {
            problems.push(problem);
        }
    }
    problems
}

/// Outils de réseau qu’un script n’utilise pas : il joint le service par `alfred.client` (ou `ALFRED_SDK_URL`).
const SCRIPT_NETWORK: [&str; 12] = [
    "curl ",
    "wget ",
    "Invoke-WebRequest",
    "Invoke-RestMethod",
    "iwr ",
    "irm ",
    "import requests",
    "import httpx",
    "import urllib",
    "from urllib",
    "from requests",
    "import aiohttp",
];

/// Remarque sur une fonction qui joint un service : `effect` absent (ses lectures ne seraient pas partagées), ou
/// script qui appelle le réseau lui-même au lieu du client d’Alfred.
pub fn function_problem(space: &crate::space::types::Space, function: &crate::space::api::ResolvedFunction) -> Option<String> {
    // Un script (bash, PowerShell, Python) peut joindre un service sans client d’Alfred (Outlook par COM, une CLI) :
    // une lecture qu’il déclare alimente un état, comme les autres. Sans `effect`, il compte comme une écriture.
    let script = function.runtime != crate::scripts::Runtime::Ts;
    let reaches_service = !function.uses.clients.is_empty()
        || space.module(&function.module).is_ok_and(|manifest| !manifest.clients.is_empty());
    if !reaches_service && !(script && function.effect == Some(crate::space::api::Effect::Read)) {
        return None;
    }
    if function.effect.is_none() {
        return Some(
            "La fonction joint un service sans déclarer `effect` : déclare `effect: \"read\"` pour une lecture (elle \
             alimente alors un état nommé, `state` ou `entity`), `\"write\"` pour une écriture (avec `touches`, les états qu’elle \
             change, ou `entity`). Redéclare-la avec `declare_function`."
                .to_string(),
        );
    }
    let manifest = space.module(&function.module).ok()?;
    // Seule une lecture qui joint un service (`uses.clients`, ou un script) alimente un état : un calcul sans service
    // n’en a pas.
    if function.effect == Some(crate::space::api::Effect::Read)
        && (!function.uses.clients.is_empty() || script)
        && function.state.is_none()
        && function.entity.is_none()
    {
        return Some(
            "Toute lecture d’un service alimente un état nommé : déclare l’état (`states` du module.json) ou le type \
             d’entité (`entities`) que la fonction alimente, puis redéclare-la avec `state` (une liste, une valeur) ou \
             `entity` (un objet lu seul, avec `param`, le champ de l’entrée qui porte son identifiant). Les pages s’y \
             abonnent avec `useAlfredState` (SDK.md, section 3)."
                .to_string(),
        );
    }
    if let Some(state) = &function.state {
        if !manifest.states.iter().any(|declared| &declared.id == state) {
            return Some(format!("La fonction alimente « {state} », absent de `states` du module.json : déclare-le."));
        }
    }
    if let Some(entity) = &function.entity {
        if !manifest.entities.iter().any(|declared| &declared.id == entity) {
            return Some(format!("La fonction met à jour « {entity} », absent de `entities` du module.json : déclare-le."));
        }
    }
    if function.runtime == crate::scripts::Runtime::Ts {
        return None;
    }
    let source = std::fs::read_to_string(space.function_file(&function.module, &function.id)).ok()?;
    let tool = SCRIPT_NETWORK.iter().find(|tool| source.contains(*tool))?;
    Some(format!(
        "Le script appelle le réseau lui-même (« {} ») : un service se joint par le client d’Alfred \
         (`alfred.client(\"…\")` en Python, le pont `ALFRED_SDK_URL` en bash ou PowerShell, SDK.md section 2). Ainsi \
         sa lecture passe par le magasin partagé et l’authentification reste chez Alfred.",
        tool.trim()
    ))
}

/// Remarques sur les états et entités d’un module : un état qu’aucune lecture n’alimente, une liste d’un type
/// d’entité non déclaré, un identifiant d’entité vide.
pub fn state_problems(space: &crate::space::types::Space, module: &str) -> Vec<Value> {
    let Ok(manifest) = space.module(module) else { return Vec::new() };
    let mut problems = Vec::new();
    for state in &manifest.states {
        let read = |id: &str| {
            manifest.functions.iter().find(|function| function.id == id && function.effect == Some(crate::space::api::Effect::Read))
        };
        let fed = manifest.functions.iter().any(|function| {
            function.state.as_deref() == Some(state.id.as_str()) && function.effect == Some(crate::space::api::Effect::Read)
        });
        match &state.refresh {
            // Un état à rafraîchissement a sa fonction : une lecture du module, appelée avec les paramètres.
            Some(refresh) => {
                if refresh.function.is_empty() || read(&refresh.function).is_none() {
                    problems.push(json!({ "module": module, "state": state.id, "problem": format!("`refresh.function` vaut « {} » : il faut une fonction de lecture du module (`effect: \"read\"`) qui rafraîchit l’état.", refresh.function) }));
                }
                if refresh.every < 10 {
                    problems.push(json!({ "module": module, "state": state.id, "problem": "`refresh.every` vaut 10 secondes au moins : choisis la période la plus longue qui suffit (30 à 300 s pour un service)." }));
                }
                if refresh.mode == crate::space::api::RefreshMode::Always && !state.params.is_empty() {
                    problems.push(json!({ "module": module, "state": state.id, "problem": "`mode: \"always\"` vaut pour un état sans paramètres : un état à paramètres se rafraîchit tant qu’il a un abonné." }));
                }
            }
            None if !fed => {
                problems.push(json!({ "module": module, "state": state.id, "problem": "Aucune fonction de lecture n’alimente cet état (`state` sur une fonction `effect: \"read\"`, ou `refresh.function`) : il resterait vide." }));
            }
            None => {}
        }
        // Ordre de priorité, point 2 : l’âge maximal d’une donnée se choisit selon le métier, jamais par défaut.
        // Un module importé (lecture seule) garde le sien : il se corrige dans son marketplace.
        if state.max_age.is_none() && !manifest.read_only() {
            problems.push(json!({ "module": module, "state": state.id, "problem": "Donne à l’état son âge maximal, `maxAge` (en secondes, d’après le métier : 900 pour des tickets, 60 pour un job CI qui tourne). La valeur gardée s’affiche tout de suite et ne se relit chez le service que si elle est plus vieille (AGENTS.md, ordre de priorité ; SDK.md, section 3, « La fraîcheur »)." }));
        }
        if state.max_age.is_some_and(|seconds| seconds < 10) {
            problems.push(json!({ "module": module, "state": state.id, "problem": "`maxAge` vaut 10 secondes au moins : choisis l’âge le plus long que le métier permet (des tickets : 10 à 30 minutes ; un job CI : 30 s à 2 minutes)." }));
        }
        // Un paramètre se décrit : c’est ce que lit un module consommateur pour savoir quoi passer.
        for param in &state.params {
            if param.description().trim().is_empty() {
                problems.push(json!({ "module": module, "state": state.id, "problem": format!("Décris le paramètre « {} » : {{ \"id\": \"{}\", \"description\": \"…\", \"example\": … }}. Un module qui s’abonne lit cette description dans `space_overview`.", param.id(), param.id()) }));
            }
        }
        if let Some(entity) = &state.entity {
            if !manifest.entities.iter().any(|declared| &declared.id == entity) {
                problems.push(json!({ "module": module, "state": state.id, "problem": format!("L’état liste des « {entity} », type absent de `entities`.") }));
            }
        }
    }
    // AP-31 : un brouillon est une écriture. Déclaré sans `effect: write`, il ne compte pas, et `check` le dit.
    for function in manifest.functions.iter().filter(|function| function.draft && !function.makes_draft()) {
        problems.push(json!({ "module": module, "function": function.id, "problem": crate::functions::draft_needs_write().message }));
    }
    // Une écriture dit ce qu’elle change : sans cela, chaque appel ferait relire tous les états du module.
    if !manifest.states.is_empty() {
        for function in manifest.functions.iter().filter(|function| function.effect != Some(crate::space::api::Effect::Read)) {
            match &function.touches {
                None if function.entity.is_none() => problems.push(json!({ "module": module, "function": function.id, "problem": format!("L’écriture « {} » ne dit pas ce qu’elle change : sans `touches` ni `entity`, chaque appel fait relire tous les états du module. Déclare `touches: [\"<état>\"]` (les états qu’elle change, eux seuls se relisent), `touches: []` (aucun), ou `entity` si elle rend l’objet modifié.", function.id) })),
                Some(touched) => {
                    for id in touched.iter().filter(|id| !manifest.states.iter().any(|state| &state.id == *id)) {
                        problems.push(json!({ "module": module, "function": function.id, "problem": format!("`touches` cite « {id} », état absent de `states` du module.") }));
                    }
                }
                None => {}
            }
        }
    }
    for entity in &manifest.entities {
        if entity.version == 0 {
            problems.push(json!({ "module": module, "entity": entity.id, "problem": "Donne une `version` au contrat de l’entité (1 pour commencer) : d’autres modules s’y fient." }));
        }
    }
    problems
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_that_reads_a_connector_by_functions_call_is_refused() {
        let source = r#"
            const a = useAsync(() => functions.call<{ tickets: Array<{ cle: string }> }>("jira/lister-tickets", { jql }), []);
            const b = useAsync(() => functions.call('etat', {}), []);
            const ok = () => functions.call("jira/commenter-ticket", { cle });
            const dynamic = functions.call(`${nom}`, {});
            const hook = useAlfredState("jira/mes-tickets");
        "#;
        assert_eq!(
            called_functions(source),
            vec!["jira/lister-tickets", "etat", "jira/commenter-ticket"],
            "une référence calculée est ignorée"
        );
        let declared = |reference: &str, effect| crate::space::ResolvedFunction {
            reference: reference.to_string(),
            module: reference.split('/').next().unwrap().to_string(),
            id: reference.split('/').nth(1).unwrap().to_string(),
            description: String::new(),
            input: Value::Null,
            output: Value::Null,
            tool: false,
            missing: false,
            errors: Vec::new(),
            uses: Default::default(),
            runtime: Default::default(),
            effect,
            draft: false,
            state: None,
            entity: None,
            param: None,
            tests: Vec::new(),
            examples: 0,
            kept: None,
            skill: None,
        };
        let functions = [
            declared("jira/lister-tickets", Some(crate::space::Effect::Read)),
            declared("jira/commenter-ticket", Some(crate::space::Effect::Write)),
            declared("ci/etat", Some(crate::space::Effect::Read)),
        ];
        let problems = page_read_problems(source, "ci", &functions);
        assert_eq!(problems.len(), 2, "{problems:?}");
        assert!(problems[0].contains("« jira/lister-tickets »") && problems[0].contains("useAlfredState"));
        assert!(problems[1].contains("« ci/etat »"));
    }

    /// Un calcul (lecture sans service, `ai.oneShot` par exemple) d’un module qui a des clients n’alimente pas d’état :
    /// `check` ne le refuse pas. Une lecture qui joint un service sans état reste refusée.
    #[test]
    fn only_a_read_that_reaches_a_service_must_feed_a_state() {
        let dir = tempfile::tempdir().unwrap();
        let space = crate::space::Space::open_or_create(&dir.path().join("espace"), Some("Test")).unwrap();
        let module = space.root.join("modules").join("histoires");
        std::fs::create_dir_all(module.join("functions")).unwrap();
        let read = |id: &str, uses: Value| json!({ "id": id, "description": id, "effect": "read", "uses": uses,
            "input": { "type": "object", "properties": {} }, "output": { "type": "object", "properties": {} } });
        let manifest = json!({ "id": "histoires", "name": "Histoires", "version": "0.1.0",
            "clients": [{ "id": "wikisource", "label": "Wikisource" }],
            "functions": [read("decouper-histoire", json!({})), read("lister-contes", json!({ "clients": ["wikisource"] }))] });
        std::fs::write(module.join("module.json"), manifest.to_string()).unwrap();
        for id in ["decouper-histoire", "lister-contes"] {
            std::fs::write(module.join("functions").join(format!("{id}.ts")), "export default async function () { return {}; }\n").unwrap();
        }
        let snapshot = space.snapshot().unwrap();
        let problem = |id: &str| {
            let function = snapshot.functions.iter().find(|function| function.id == id).unwrap();
            function_problem(&space, function)
        };
        assert_eq!(problem("decouper-histoire"), None, "un calcul sans service n’a pas d’état");
        assert!(problem("lister-contes").is_some_and(|problem| problem.contains("état nommé")));
    }

    /// Un module sans client qui joint son service par un script (Outlook par PowerShell) partage ses lectures comme
    /// les autres : une lecture alimente un état.
    #[test]
    fn a_script_read_feeds_a_state_even_without_a_client() {
        let dir = tempfile::tempdir().unwrap();
        let space = crate::space::Space::open_or_create(&dir.path().join("espace"), Some("Test")).unwrap();
        let module = space.root.join("modules").join("courrier");
        std::fs::create_dir_all(module.join("functions")).unwrap();
        let function = |id: &str, effect: Option<&str>, runtime: &str| {
            let mut function = json!({ "id": id, "description": id, "runtime": runtime,
                "input": { "type": "object", "properties": {} }, "output": { "type": "object", "properties": {} } });
            if let Some(effect) = effect {
                function["effect"] = json!(effect);
            }
            function
        };
        let manifest = json!({ "id": "courrier", "name": "Courrier", "version": "0.1.0", "functions": [
            function("lire-boite", Some("read"), "pwsh"),
            function("compter", None, "pwsh"),
            function("trier", Some("read"), "ts"),
        ] });
        std::fs::write(module.join("module.json"), manifest.to_string()).unwrap();
        std::fs::write(module.join("functions/lire-boite.ps1"), "'{}'\n").unwrap();
        std::fs::write(module.join("functions/compter.ps1"), "'{}'\n").unwrap();
        std::fs::write(module.join("functions/trier.ts"), "export default async function () { return {}; }\n").unwrap();
        let snapshot = space.snapshot().unwrap();
        let problem = |id: &str| {
            let function = snapshot.functions.iter().find(|function| function.id == id).unwrap();
            function_problem(&space, function)
        };
        assert!(problem("lire-boite").is_some_and(|problem| problem.contains("état nommé")), "{:?}", problem("lire-boite"));
        assert_eq!(problem("compter"), None, "sans `effect`, un script sans client compte comme une écriture");
        assert_eq!(problem("trier"), None, "un calcul TypeScript sans service n’a pas d’état");
    }

    /// Une page ne s’abonne qu’à un état ou une entité déclarés : du module, ou d’un module qu’il requiert.
    #[test]
    fn a_page_subscribes_only_to_a_declared_state() {
        let dir = tempfile::tempdir().unwrap();
        let space = crate::space::Space::open_or_create(&dir.path().join("espace"), Some("Test")).unwrap();
        let write = |id: &str, manifest: Value| {
            let module = space.root.join("modules").join(id);
            std::fs::create_dir_all(&module).unwrap();
            std::fs::write(module.join("module.json"), manifest.to_string()).unwrap();
        };
        write("jira", json!({ "id": "jira", "name": "Jira", "version": "0.1.0",
            "states": [{ "id": "tickets", "maxAge": 900 }], "entities": [{ "id": "ticket", "version": 1 }] }));
        write("suivi", json!({ "id": "suivi", "name": "Suivi", "version": "0.1.0", "requires": [{ "module": "jira" }],
            "states": [{ "id": "resume", "maxAge": 60 }] }));
        write("autre", json!({ "id": "autre", "name": "Autre", "version": "0.1.0" }));
        let source = r#"
            const a = useAlfredState("resume");
            const b = useAlfredState<Ticket[]>("jira/tickets", { params });
            const c = useAlfredState(id ? "jira/ticket" : null, { key: id });
            const d = useAlfredState(pret ? "message" : null);
            const e = useAlfredState("jira/inconnu");
            const f = useAlfredState(cible.nom);
        "#;
        assert_eq!(
            first_argument_literals(source, "useAlfredState"),
            vec!["resume", "jira/tickets", "jira/ticket", "message", "jira/inconnu"]
        );
        let problems = page_state_problems(source, "suivi", &space);
        assert_eq!(problems.len(), 2, "{problems:?}");
        assert!(problems[0].contains("« suivi/message »"));
        assert!(problems[1].contains("« jira/inconnu »"));
        let problems = page_state_problems(r#"useAlfredState("jira/tickets")"#, "autre", &space);
        assert!(problems.len() == 1 && problems[0].contains("`requires`"), "{problems:?}");
    }

    /// Un nom calculé (variable, gabarit, alias) échappe à `check` : il est compté pour un avertissement.
    #[test]
    fn computed_names_are_counted() {
        let source = r#"
            useAlfredState(id ? "message" : null);
            useAlfredState(demande.nom, { params });
            (useAlfredState as unknown as Abonnement)(`atlassian/${entite}`);
            functions.call(`comptes-${service}`);
            functions.call("lire", {});
            functions.call(ok ? "a" : "b", {});
        "#;
        assert_eq!(computed_calls(source, "useAlfredState"), 2);
        assert_eq!(computed_calls(source, "functions.call"), 1);
    }
}
