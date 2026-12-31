//! Ce que Claude Code dit avoir : ses modèles et ses serveurs MCP.

use super::*;

/// Identifiant exact d’un modèle déclaré par le CLI, sans l’option de contexte (`claude-opus-5-5[1m]`) que seul le message
/// `init` porte. `None` pour un message fabriqué par le CLI (`<synthetic>`).
pub(super) fn exact_model(model: &str) -> Option<&str> {
    let model = model.split('[').next().unwrap_or(model).trim();
    (!model.is_empty() && !model.starts_with('<')).then_some(model)
}

/// Délai de lecture du catalogue : le CLI répond en une seconde, plus lentement sous Windows.
pub(super) const CATALOG_WAIT: std::time::Duration = std::time::Duration::from_secs(20);

/// Réponse de Claude Code à la demande `subtype`, dans un processus de service : aucun modèle n’est appelé, et une lecture ne
/// lance pas les hooks de l’utilisateur. `None` : il s’est arrêté sans répondre ; le texte dit sa raison.
pub(super) async fn control(program: &Path, cwd: &str, mut options: ClaudeOptions, subtype: &str) -> AppResult<(Option<Value>, Option<String>)> {
    options.settings.insert("disableAllHooks".into(), json!(true));
    let args = claude_arguments(&options, None, None)?;
    let mut command = command(program, Some(cwd));
    command.args(args);
    let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
    let process = LineProcess::spawn(
        &mut command,
        move |line| {
            if let Ok(message) = serde_json::from_str::<Value>(line) {
                if message["type"] == "control_response" && message["response"]["request_id"] == "alfred" {
                    let _ = sender.send(message["response"]["response"].clone());
                }
            }
        },
        |_| {},
    )
        .map_err(|error| super::super::not_launched("claude", error))?;
    let ask = |id: &str, subtype: &str| process.write(&json!({ "type": "control_request", "request_id": id, "request": { "subtype": subtype } }));
    // Toute demande vient après `initialize`.
    let asked = if subtype == "initialize" { Ok(()) } else { ask("alfred-debut", "initialize") }.and_then(|()| ask("alfred", subtype));
    let answer = match asked {
        Ok(()) => tokio::time::timeout(CATALOG_WAIT, receiver.recv()).await,
        Err(_) => Ok(None),
    };
    let reason = process.stderr_reason();
    process.terminate();
    match answer {
        Ok(answer) => Ok((answer, reason)),
        Err(_) => Err(AppError::new("Claude Code n’a pas répondu à temps.")),
    }
}

/// Catalogue des modèles du compte, donné par Claude Code en réponse à `initialize` (celui de son menu `/model`) : chaque
/// alias avec la version qu’il lance aujourd’hui.
pub async fn models(program: &Path, cwd: &str) -> AppResult<Vec<Model>> {
    let (answer, reason) = control(program, cwd, ClaudeOptions { one_shot: true, ..ClaudeOptions::default() }, "initialize").await?;
    let Some(answer) = answer else {
        return Err(AppError::new(with_reason("Claude Code n’a pas donné la liste de ses modèles", reason.as_deref())));
    };
    let models = catalog(&answer["models"]);
    if models.is_empty() {
        return Err(AppError::new("Cette version de Claude Code ne donne pas la liste de ses modèles."));
    }
    Ok(models)
}

/// Serveurs MCP de Claude Code dans ce dossier, sans ceux des plugins : un agent à fiche ne les a pas.
pub async fn servers(program: &Path, cwd: &str) -> AppResult<Vec<String>> {
    let settings = crate::kernel::blocking::run(|| crate::agents::agent_native_skills::claude_settings(Path::new(cwd), &crate::kernel::layout::home_dir()));
    // Les plugins seuls : les réglages de centaines de skills ne tiendraient pas sur la ligne de commande de Windows.
    let plugins = [("enabledPlugins".to_string(), settings["enabledPlugins"].clone())].into_iter().filter(|(_, value)| value.is_object());
    let options = ClaudeOptions { settings: plugins.collect(), ..ClaudeOptions::default() };
    let (answer, reason) = control(program, cwd, options, "mcp_status").await?;
    let listed = answer.as_ref().and_then(|answer| answer["mcpServers"].as_array());
    let Some(listed) = listed else {
        return Err(AppError::new(with_reason("Claude Code n’a pas donné la liste de ses serveurs MCP", reason.as_deref())));
    };
    let given = listed.iter().filter(|server| server["status"] != "disabled");
    Ok(given.filter_map(|server| server["name"].as_str().map(str::to_owned)).collect())
}

/// Nom avec sa version, tel que le CLI l’écrit : `displayName` (« Opus 5.6 »), ou le début de la description quand le nom
/// n’a pas de version (« Opus », « Opus 5.6 · For complex work »). Sans version écrite : le nom seul.
pub(super) fn versioned_name(item: &Value) -> String {
    let versioned = |name: &&str| name.contains(|c: char| c.is_ascii_digit());
    let name = item["displayName"].as_str().unwrap_or_default().trim();
    let described = item["description"].as_str().and_then(|text| text.split_once(" · ")).map(|(start, _)| start.trim());
    Some(name).filter(versioned).or(described.filter(versioned)).unwrap_or(name).to_owned()
}

/// Modèles proposés : chaque alias, puis la version exacte qu’il lance, pour pouvoir la garder quand l’alias avance.
pub(super) fn catalog(listed: &Value) -> Vec<Model> {
    let items = listed.as_array().map(Vec::as_slice).unwrap_or_default();
    let mut models: Vec<Model> = Vec::new();
    for item in items {
        let Some(id) = item["value"].as_str().filter(|id| !id.is_empty()) else { continue };
        let resolved = item["resolvedModel"].as_str().and_then(exact_model).map(str::to_owned);
        let model = Model {
            id: id.to_owned(),
            name: versioned_name(item),
            efforts: item["supportedEffortLevels"].as_array().into_iter().flatten().filter_map(|level| level.as_str().map(str::to_owned)).collect(),
            alias: resolved.as_deref().map_or(!id.contains(|c: char| c.is_ascii_digit()), |resolved| exact_model(id) != Some(resolved)),
            resolved,
            older: item["overflow"] == true,
        };
        let exact = model.resolved.clone().filter(|exact| {
            model.alias && id != "default" && !items.iter().any(|other| other["value"] == **exact) && !models.iter().any(|other| other.id == *exact)
        });
        models.push(model.clone());
        if let Some(exact) = exact {
            models.push(Model { id: exact, alias: false, ..model });
        }
    }
    models
}
