//! `alfred api` : les fonctions et les états offerts à l’agent, en types TypeScript, en liste et par recherche.

use super::*;

// --- Types ---------------------------------------------------------------------------------------------------

/// `list-tickets` s’écrit `listTickets` dans `api`.
pub fn ident(id: &str) -> String {
    let mut out = String::new();
    let mut upper = false;
    for character in id.chars() {
        if character == '-' || character == '_' {
            upper = !out.is_empty();
        } else if upper {
            out.extend(character.to_uppercase());
            upper = false;
        } else {
            out.push(character);
        }
    }
    if out.chars().next().is_some_and(|first| first.is_ascii_digit()) {
        return format!("_{out}");
    }
    out
}

pub(super) fn property_name(name: &str) -> String {
    let plain = !name.is_empty()
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
        && !name.chars().next().is_some_and(|c| c.is_ascii_digit());
    if plain { name.to_string() } else { serde_json::to_string(name).unwrap_or_default() }
}

pub(super) fn doc(description: Option<&str>) -> String {
    match description.map(str::trim).filter(|text| !text.is_empty()) {
        Some(text) => format!("/** {} */ ", text.replace("*/", "*\\/").replace('\n', " ")),
        None => String::new(),
    }
}

/// Type TypeScript d’un schéma JSON. `docs` : garder les descriptions des propriétés.
pub fn ts_type(schema: &Value, docs: bool) -> String {
    if let Some(value) = schema.get("const") {
        return serde_json::to_string(value).unwrap_or_default();
    }
    if let Some(values) = schema.get("enum").and_then(Value::as_array) {
        return values.iter().map(|value| serde_json::to_string(value).unwrap_or_default()).collect::<Vec<_>>().join(" | ");
    }
    for key in ["oneOf", "anyOf"] {
        if let Some(variants) = schema.get(key).and_then(Value::as_array) {
            if !variants.is_empty() {
                return variants.iter().map(|variant| ts_type(variant, docs)).collect::<Vec<_>>().join(" | ");
            }
        }
    }
    let kinds: Vec<&str> = match schema.get("type") {
        Some(Value::String(kind)) => vec![kind.as_str()],
        Some(Value::Array(kinds)) => kinds.iter().filter_map(Value::as_str).collect(),
        _ if schema.get("properties").is_some() => vec!["object"],
        _ => Vec::new(),
    };
    if kinds.is_empty() {
        return "unknown".to_string();
    }
    kinds
        .iter()
        .map(|kind| match *kind {
            "string" => "string".to_string(),
            "integer" | "number" => "number".to_string(),
            "boolean" => "boolean".to_string(),
            "null" => "null".to_string(),
            "array" => {
                let item = schema.get("items").map(|items| ts_type(items, docs)).unwrap_or_else(|| "unknown".to_string());
                if item.contains(' ') { format!("({item})[]") } else { format!("{item}[]") }
            }
            "object" => {
                let Some(properties) = schema.get("properties").and_then(Value::as_object).filter(|properties| !properties.is_empty())
                else {
                    return "Record<string, unknown>".to_string();
                };
                let required: Vec<&str> =
                    schema.get("required").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
                let fields: Vec<String> = properties
                    .iter()
                    .map(|(name, property)| {
                        let optional = if required.contains(&name.as_str()) { "" } else { "?" };
                        let described = if docs { doc(property.get("description").and_then(Value::as_str)) } else { String::new() };
                        format!("{described}{}{optional}: {}", property_name(name), ts_type(property, docs))
                    })
                    .collect();
                format!("{{ {} }}", fields.join("; "))
            }
            other => other.to_string(),
        })
        .collect::<Vec<_>>()
        .join(" | ")
}

/// Fonctions qu’une conversation peut appeler en Code Mode : les lectures qu’elle atteint, et pour une conversation
/// lancée par une page, les fonctions que la page lui offre (écritures comprises, accordées par l’utilisateur).
pub(super) fn callable<'a>(functions: &'a [ResolvedFunction], scope: Option<&AgentScope>) -> Vec<&'a ResolvedFunction> {
    // Une conversation ouverte par l’utilisateur voit aussi les écritures ; « Accord à chaque action » montre une carte pour chacune.
    functions.iter().filter(|function| !function.missing && (scope.is_none() || allowed(function, scope))).collect()
}

pub(super) fn allowed(function: &ResolvedFunction, scope: Option<&AgentScope>) -> bool {
    if !crate::kernel::conversation_scope::reaches(scope, &function.reference) {
        return false;
    }
    function.effect == Some(Effect::Read)
        || scope.is_some_and(|scope| scope.functions.contains(&function.reference) || skill_of_page(function, scope))
}

/// Une fonction que le skill du module apporte : l’agent d’une page de ce module la lance sans demande, comme il
/// suivrait le skill à la main.
pub(super) fn skill_of_page(function: &ResolvedFunction, scope: &AgentScope) -> bool {
    function.skill.is_some() && function.module == scope.module
}

pub(super) fn signature(function: &ResolvedFunction, scope: Option<&AgentScope>, docs: bool) -> String {
    let schema = crate::kernel::conversation_scope::without_fixed_fields(scope, &function.reference, function.input.clone());
    let input = ts_type(&schema, docs);
    let input = if input == "Record<string, unknown>" || input == "unknown" { "input?: Record<string, unknown>".to_string() } else { format!("input: {input}") };
    format!("{}({input}): Promise<{}>", ident(&function.id), ts_type(&function.output, docs))
}

/// Au-delà de ce nombre de fonctions, `alfred api` sans valeur liste les modules, pas chaque fonction : une ligne par
/// fonction reste dans le contexte de toute la conversation (2 000 fonctions : environ 300 000 caractères).
pub const FULL_LIST_MAX: usize = 150;
/// Fonctions rendues au plus par `alfred api --cherche`.
pub const SEARCH_RESULTS: usize = 15;
/// Longueur maximale d’une ligne de liste.
pub(super) const LINE_MAX: usize = 220;

pub(super) fn api(state: &Arc<AppState>, conversation: &str, argv: &[String]) -> AppResult<Value> {
    api_with(state, conversation, argv, FULL_LIST_MAX)
}

/// Mention d’une fonction qui écrit.
pub(super) fn write_note(function: &ResolvedFunction, scope: Option<&AgentScope>) -> &'static str {
    match (function.effect == Some(Effect::Read), scope.is_some()) {
        (true, _) => "",
        (false, _) if function.draft => " (écriture, brouillon seulement : rien n’est envoyé)",
        (false, true) if scope.is_some_and(|scope| skill_of_page(function, scope)) => " (fonction du skill de la page)",
        (false, true) => " (écriture offerte par la page)",
        (false, false) => " (écriture)",
    }
}

pub(super) fn clipped(line: String) -> String {
    crate::kernel::text::shorten(&line, LINE_MAX)
}

/// Première phrase d’une description, sans point final.
pub(super) fn first_sentence(text: &str) -> &str {
    text.split(". ").next().unwrap_or_default().trim().trim_end_matches('.')
}

/// Une ligne par fonction : son appel, ses types d’entrée et de sortie, sa première phrase.
pub(super) fn function_line(function: &ResolvedFunction, scope: Option<&AgentScope>) -> String {
    clipped(format!(
        "api.{}.{}  {}{}",
        ident(&function.module),
        signature(function, scope, false),
        first_sentence(&function.description),
        write_note(function, scope)
    ))
}

/// Une ligne par module qui a des fonctions appelables : son nom, sa description, combien de fonctions et d’états.
pub(super) fn module_lines(functions: &[&ResolvedFunction], modules: &[crate::space::api::ModuleSummary], states: &[&Value]) -> Vec<String> {
    let mut counts: std::collections::BTreeMap<&str, (usize, usize)> = std::collections::BTreeMap::new();
    for function in functions {
        let entry = counts.entry(function.module.as_str()).or_default();
        entry.0 += 1;
        if function.effect != Some(Effect::Read) {
            entry.1 += 1;
        }
    }
    let plural = |count: usize| if count > 1 { "s" } else { "" };
    counts
        .into_iter()
        .map(|(module, (total, writes))| {
            let summary = modules.iter().find(|known| known.id == module);
            let name = summary.map(|known| known.name.as_str()).filter(|name| !name.is_empty()).unwrap_or(module);
            let description = summary.map(|known| first_sentence(&known.description)).unwrap_or_default();
            let own_states = states.iter().filter(|declared| declared["provider"] == module).count();
            let mut detail = format!("{total} fonction{}", plural(total));
            if writes > 0 {
                detail.push_str(&format!(", dont {writes} écriture{}", plural(writes)));
            }
            if own_states > 0 {
                detail.push_str(&format!(" ; {own_states} état{} partagé{}", plural(own_states), plural(own_states)));
            }
            let text = if description.is_empty() { format!("{name} ({detail})") } else { format!("{name} : {description} ({detail})") };
            clipped(format!("api.{}  {text}", ident(module)))
        })
        .collect()
}

/// Mots d’un texte pour la recherche : en minuscules, sans accents, coupés aux tirets, à la ponctuation et aux
/// majuscules d’un nom (`listerJobs`), sans les petits mots.
pub(super) fn search_words(text: &str) -> Vec<String> {
    const STOP: &[&str] = &[
        "le", "la", "les", "un", "une", "des", "du", "de", "et", "ou", "en", "au", "aux", "pour", "par", "sur", "dans",
        "avec", "qui", "que", "est", "son", "sa", "ses", "ce", "cet", "cette", "the", "of", "to", "and", "for", "in",
        "on", "with", "an",
    ];
    let mut folded = String::new();
    let mut previous_lower = false;
    for character in text.chars() {
        if character.is_uppercase() && previous_lower {
            folded.push(' ');
        }
        previous_lower = character.is_lowercase();
        for lower in character.to_lowercase() {
            let plain = match lower {
                'à' | 'â' | 'ä' | 'á' | 'ã' | 'å' => "a",
                'ç' => "c",
                'é' | 'è' | 'ê' | 'ë' => "e",
                'î' | 'ï' | 'í' | 'ì' => "i",
                'ô' | 'ö' | 'ó' | 'ò' | 'õ' => "o",
                'ù' | 'û' | 'ü' | 'ú' => "u",
                'ÿ' => "y",
                'œ' => "oe",
                'æ' => "ae",
                other if other.is_alphanumeric() => {
                    folded.push(other);
                    continue;
                }
                _ => " ",
            };
            folded.push_str(plain);
        }
    }
    folded.split_whitespace().filter(|word| word.chars().count() > 1 && !STOP.contains(word)).map(str::to_string).collect()
}

/// Deux mots se valent s’ils sont égaux, ou s’ils ont les cinq mêmes premières lettres (« factures » et « facture »,
/// « retards » et « retard »).
pub(super) fn word_match(query: &str, word: &str) -> f32 {
    if query == word {
        return 1.0;
    }
    let stem = |text: &str| text.chars().take(5).collect::<String>();
    if query.chars().count() >= 4 && word.chars().count() >= 4 && stem(query) == stem(word) { 0.7 } else { 0.0 }
}

/// Fonctions les plus proches d’une recherche : d’abord celles qui ont le plus de mots de la recherche, puis le plus
/// fort score (un mot du nom de la fonction pèse 3, du module 2, de la description 1).
pub(super) fn search<'a>(
    functions: &[&'a ResolvedFunction],
    modules: &[crate::space::api::ModuleSummary],
    query: &str,
    limit: usize,
) -> Vec<&'a ResolvedFunction> {
    let wanted = search_words(query);
    let mut scored: Vec<(usize, f32, &'a ResolvedFunction)> = functions
        .iter()
        .filter_map(|function| {
            let module_name = modules.iter().find(|known| known.id == function.module).map(|known| known.name.as_str()).unwrap_or_default();
            let fields: [(Vec<String>, f32); 3] = [
                (search_words(&function.id), 3.0),
                (search_words(&format!("{} {module_name}", function.module)), 2.0),
                (search_words(&function.description), 1.0),
            ];
            let mut found = 0;
            let mut score = 0.0;
            for query_word in &wanted {
                let best = fields
                    .iter()
                    .map(|(words, weight)| words.iter().map(|word| word_match(query_word, word)).fold(0.0, f32::max) * weight)
                    .fold(0.0, f32::max);
                if best > 0.0 {
                    found += 1;
                    score += best;
                }
            }
            (found > 0).then_some((found, score, *function))
        })
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.total_cmp(&a.1)).then_with(|| a.2.reference.cmp(&b.2.reference)));
    scored.into_iter().take(limit).map(|(_, _, function)| function).collect()
}

/// `alfred api`, avec le seuil au-delà duquel la liste sans valeur donne les modules (paramètre pour les tests).
pub(super) fn api_with(state: &Arc<AppState>, conversation: &str, argv: &[String], full_max: usize) -> AppResult<Value> {
    let (positional, named) = options(argv, &["cherche", "search"])?;
    let query = named.get("cherche").or(named.get("search")).and_then(Value::as_str).map(|text| text.trim().to_string());
    let space = state.space()?;
    let snapshot = space.snapshot()?;
    let scope = crate::kernel::conversation_scope::tool_scope(state, conversation);
    // Un agent sur un modèle public ne voit rien des modules secrets (`ai_secret`).
    let hidden = state.port::<dyn crate::ai::api::Secrecy>().hidden_modules(state, conversation);
    let mut functions = callable(&snapshot.functions, scope.as_ref());
    functions.retain(|function| !hidden.contains(&function.module));
    let shared = state.port::<dyn crate::functions::api::Live>().overview(&space);
    let states: Vec<&Value> = shared["states"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|declared| {
            let provider = declared["provider"].as_str().unwrap_or_default();
            !hidden.contains(provider) && scope.as_ref().is_none_or(|scope| scope.module == provider && !scope.only)
        })
        .collect();
    if let Some(query) = query {
        if !positional.is_empty() {
            return Err(AppError::new("Donne soit un module, soit `--cherche \"…\"`, pas les deux."));
        }
        if search_words(&query).is_empty() {
            return Err(AppError::new("Dis ce que tu cherches : `alfred api --cherche \"factures en retard\"`."));
        }
        let found = search(&functions, &snapshot.modules, &query, SEARCH_RESULTS);
        if found.is_empty() {
            return Ok(Value::String(format!(
                "Aucune fonction ne correspond à « {query} ». Essaie d’autres mots, ou `alfred api` pour la liste des modules."
            )));
        }
        let mut lines = vec![format!("Fonctions proches de « {query} » ({} sur {}), les plus proches d’abord :", found.len(), functions.len())];
        lines.extend(found.iter().map(|function| function_line(function, scope.as_ref())));
        lines.push(String::new());
        lines.push("Types exacts : `alfred api <module>` ou `alfred api <module>/<fonction>`. Puis un seul `alfred run` qui enchaîne les appels.".to_string());
        return Ok(Value::String(lines.join("\n")));
    }
    match positional.first() {
        None if functions.len() > full_max => {
            let module_count = functions.iter().map(|function| function.module.as_str()).collect::<std::collections::BTreeSet<_>>().len();
            let mut lines = vec![
                format!("{} fonctions dans {module_count} modules : trop pour les lister. Trouve celles qu’il te faut :", functions.len()),
                "  alfred api --cherche \"factures en retard\"   les fonctions les plus proches, tous modules confondus".to_string(),
                "  alfred api <module>                         les types de ses fonctions et de ses états".to_string(),
                "Puis un seul `alfred run` qui enchaîne les appels (`alfred guide lire`).".to_string(),
                String::new(),
            ];
            lines.extend(module_lines(&functions, &snapshot.modules, &states));
            lines.extend(crate::skills::skill_keys::lines(state, conversation));
            Ok(Value::String(lines.join("\n")))
        }
        None => {
            let mut lines = vec![
                "Enchaîne toutes les lectures dans un seul script, `.alfred/tmp/lecture.ts`, puis `alfred run .alfred/tmp/lecture.ts` :".to_string(),
                "  const a = await api.module.fonction({ … });".to_string(),
                "  const b = await api.module.autre({ champ: a[0].champ });".to_string(),
                "  return b;".to_string(),
                "Types détaillés d’un module : `alfred api <module>`. Puis un seul `alfred run` qui enchaîne les appels (`alfred guide lire`).".to_string(),
                String::new(),
            ];
            lines.extend(functions.iter().map(|function| function_line(function, scope.as_ref())));
            if functions.is_empty() {
                lines.push("Aucune fonction dans cet espace.".to_string());
            }
            lines.extend(crate::skills::skill_keys::lines(state, conversation));
            for declared in &states {
                lines.push(format!(
                    "api.states.get({}{})  {}",
                    serde_json::to_string(&declared["state"]).unwrap_or_default(),
                    if declared["params"].as_array().is_some_and(|params| !params.is_empty()) { ", { params }" } else { "" },
                    declared["description"].as_str().unwrap_or_default()
                ));
            }
            Ok(Value::String(lines.join("\n")))
        }
        Some(target) => {
            let (module, function) = match target.split_once('/') {
                Some((module, function)) => (module.to_string(), Some(function.to_string())),
                None => (target.clone(), None),
            };
            let chosen: Vec<&&ResolvedFunction> = functions
                .iter()
                .filter(|candidate| candidate.module == module || ident(&candidate.module) == module)
                .filter(|candidate| function.as_ref().is_none_or(|wanted| &candidate.id == wanted || &ident(&candidate.id) == wanted))
                .collect();
            if chosen.is_empty() {
                return Err(AppError::new(format!(
                    "Aucune fonction pour « {target} ». `alfred api` les liste."
                )));
            }
            let module_ident = ident(&chosen[0].module);
            let mut lines = vec![format!("declare const api: {{\n  {module_ident}: {{")];
            for candidate in &chosen {
                lines.push(format!(
                    "    {}{};{}",
                    doc(Some(&candidate.description)),
                    signature(candidate, scope.as_ref(), true),
                    write_note(candidate, scope.as_ref())
                ));
            }
            lines.push("  };".to_string());
            let own_states: Vec<&&Value> = states.iter().filter(|declared| declared["provider"] == chosen[0].module.as_str()).collect();
            if !own_states.is_empty() {
                lines.push("  states: {".to_string());
                for declared in own_states {
                    let params: Vec<String> = declared["params"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|param| format!("{}{}?: unknown", doc(param["description"].as_str()), property_name(param["id"].as_str().unwrap_or_default())))
                        .collect();
                    lines.push(format!(
                        "    {}get(name: {}, options?: {{ params?: {{ {} }}; key?: string }}): Promise<{{ value: unknown; empty: boolean; updatedAt?: number }}>;",
                        doc(declared["description"].as_str()),
                        serde_json::to_string(&declared["state"]).unwrap_or_default(),
                        params.join("; ")
                    ));
                }
                lines.push("  };".to_string());
            }
            lines.push("};".to_string());
            if function.is_some() {
                // Le détail d’une fonction : un exemple d’appel tiré de son premier test.
                if let Some(test) = chosen[0].tests.first() {
                    lines.push(format!(
                        "// Exemple ({}) : await api.{}.{}({})",
                        test.name,
                        module_ident,
                        ident(&chosen[0].id),
                        serde_json::to_string(&test.input).unwrap_or_default()
                    ));
                }
            }
            Ok(Value::String(lines.join("\n")))
        }
    }
}
