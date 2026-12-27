//! CLI `alfred` des agents. Les harnais (Claude Code, Codex, OpenCode) la trouvent dans leur PATH : c’est un petit
//! script qui relance l’exécutable d’Alfred avec `--alfred-cli`. Elle passe par le pont du SDK du cœur
//! (`ALFRED_SDK_URL`, méthode `agent.cli`) avec le jeton de la conversation (`ALFRED_SDK_TOKEN`), placé par Alfred
//! dans l’environnement du harnais. Le cœur applique les mêmes règles qu’aux anciens outils : périmètre d’une
//! conversation lancée par un module, outils de la coordinatrice, validations.
//!
//! La CLI remplace les outils de construction du serveur MCP : leur définition (une quarantaine de Ko) n’entre plus
//! dans le contexte d’une conversation neuve. `alfred help` est court ; `alfred help <commande>` donne le détail.

use std::io::{IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{json, Map, Value};

use crate::error::{AppError, AppResult};
use crate::pill::files;
use crate::state::AppState;

/// Argument qui fait de l’exécutable d’Alfred la CLI des agents.
pub const CLI_FLAG: &str = "--alfred-cli";

/// Méthode du pont du SDK qui reçoit les commandes de la CLI.
pub const BRIDGE_METHOD: &str = "agent.cli";

/// Une commande attend au plus ce temps : `wait_for_event` rend la main tout de suite, une capture prend quelques
/// secondes, une délégation aussi.
const CLIENT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(20 * 60);

// --- Côté harnais : la CLI elle-même -----------------------------------------------------------------------------

/// Écrit sur la sortie d’erreur. `eprintln!` panique si plus personne ne la lit (`alfred … 2>&1 | head -1`) : la CLI
/// s’arrêtait par SIGABRT, et macOS annonçait qu’Alfred avait quitté inopinément (2026-12-22 à 03:04).
macro_rules! tell {
    ($($text:tt)*) => {
        let _ = writeln!(std::io::stderr(), $($text)*);
    };
}

/// Point d’entrée de la CLI : rend le code de sortie du processus.
pub fn main(argv: Vec<String>) -> i32 {
    let mut argv = argv;
    // `--out` est propre à la CLI : où écrire une capture d’écran.
    let out = take_option(&mut argv, "--out");
    let (Ok(url), Ok(token)) = (std::env::var("ALFRED_SDK_URL"), std::env::var("ALFRED_SDK_TOKEN")) else {
        tell!("alfred : ALFRED_SDK_URL absent. La commande `alfred` marche dans le shell d’une conversation d’Alfred. {IN_A_SCRIPT}");
        return 2;
    };
    let stdin = if wants_stdin(&argv) && !std::io::stdin().is_terminal() {
        let mut text = String::new();
        if std::io::stdin().read_to_string(&mut text).is_err() {
            tell!("alfred : entrée standard illisible.");
            return 2;
        }
        Some(text)
    } else {
        None
    };
    let cwd = std::env::current_dir().ok().map(|dir| dir.to_string_lossy().into_owned());
    let body = json!({ "argv": argv, "stdin": stdin, "cwd": cwd });
    let reply = match send(&url, &token, &body) {
        Ok(reply) => reply,
        Err(message) => {
            tell!("alfred : {message}");
            return 2;
        }
    };
    if let Some(error) = reply.get("error") {
        let message = error["message"].as_str().unwrap_or("Échec de la commande.");
        tell!("{message}");
        if let Some(detail) = error.get("detail").filter(|detail| !detail.is_null()) {
            tell!("{}", serde_json::to_string_pretty(detail).unwrap_or_default());
        }
        return 1;
    }
    let value = reply.get("ok").cloned().unwrap_or(Value::Null);
    match print_result(value, out.as_deref()) {
        Ok(()) => 0,
        Err(message) => {
            tell!("alfred : {message}");
            1
        }
    }
}

/// La commande lit-elle l’entrée standard ?
fn wants_stdin(argv: &[String]) -> bool {
    argv.iter().any(|value| value == "-") || (argv.first().map(String::as_str) == Some("run") && argv.len() == 1)
}

/// La ligne à écrire dans un script, où aucun shell n’est lancé (AP-113).
pub const IN_A_SCRIPT: &str = "Dans un script (`alfred run`, automatisation), écris `await api.alfred.ask_user({ … })`, ou `await api.run(\"alfred\", [\"ask_user\", …])`.";

/// Retire `--name valeur` (ou `--name=valeur`) des arguments et rend la valeur.
fn take_option(argv: &mut Vec<String>, name: &str) -> Option<String> {
    let index = argv.iter().position(|value| value == name || value.starts_with(&format!("{name}=")))?;
    let token = argv.remove(index);
    if let Some((_, value)) = token.split_once('=') {
        return Some(value.to_string());
    }
    (index < argv.len()).then(|| argv.remove(index))
}

/// Proxy du bac à sable de Claude Code (`HTTP_PROXY` dans son environnement) : la seule porte vers le cœur depuis
/// ce bac à sable, qui n’y laisse passer que l’adresse du cœur.
fn sandbox_proxy() -> Option<reqwest::Proxy> {
    let proxy = std::env::var("HTTP_PROXY").or_else(|_| std::env::var("http_proxy")).ok()?;
    let local = proxy.contains("@127.0.0.1:") || proxy.contains("//127.0.0.1:") || proxy.contains("localhost:");
    if !local {
        return None;
    }
    reqwest::Proxy::http(&proxy).ok()
}

fn send(url: &str, token: &str, body: &Value) -> Result<Value, String> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| format!("démarrage impossible : {error}"))?;
    runtime.block_on(async {
        // D’abord en direct : le cœur est sur ce poste. Si un bac à sable coupe la connexion, par son proxy local.
        let client = |proxy: Option<reqwest::Proxy>| {
            let builder = reqwest::Client::builder().no_proxy().timeout(CLIENT_TIMEOUT);
            match proxy {
                Some(proxy) => builder.proxy(proxy),
                None => builder,
            }
            .build()
            .map_err(|error| format!("client HTTP indisponible : {error}"))
        };
        let address = format!("{}/{BRIDGE_METHOD}", url.trim_end_matches('/'));
        let mut sent = client(None)?.post(&address).bearer_auth(token).json(body).send().await;
        if sent.as_ref().is_err_and(|error| error.is_connect()) {
            if let Some(proxy) = sandbox_proxy() {
                sent = client(Some(proxy))?.post(&address).bearer_auth(token).json(body).send().await;
            }
        }
        let response = sent
            .map_err(|error| {
                format!("Alfred ne répond pas ({error}). Alfred est-il ouvert ? Dans un bac à sable sans réseau, lancer `alfred` hors du bac à sable.")
            })?;
        let status = response.status();
        let text = response.text().await.map_err(|error| format!("réponse illisible : {error}"))?;
        serde_json::from_str::<Value>(&text).map_err(|_| format!("réponse inattendue ({status}) : {text}"))
    })
}

/// Affiche le résultat : un texte tel quel, le reste en JSON. Une image est écrite en PNG et la CLI rend son chemin.
fn print_result(value: Value, out: Option<&str>) -> Result<(), String> {
    let text = printed(&with_image_file(value, out.map(Path::new))?);
    writeln!(std::io::stdout(), "{text}").map_err(|error| error.to_string())
}

/// Un résultat tel qu’il s’affiche : un texte tel quel, le reste en JSON.
fn printed(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => serde_json::to_string_pretty(other).unwrap_or_default(),
    }
}

/// L’image d’un résultat devient un fichier PNG ; `file` donne son chemin.
fn with_image_file(value: Value, out: Option<&Path>) -> Result<Value, String> {
    let Some(image) = value.get(IMAGE_KEY).cloned() else { return Ok(value) };
    use base64::Engine;
    let data = image["data"].as_str().unwrap_or_default();
    let bytes = base64::engine::general_purpose::STANDARD.decode(data).map_err(|_| "image illisible".to_string())?;
    // Alfred garde déjà la capture pour la conversation (`capture`) : c’est ce fichier qui est rendu.
    let kept = value["details"]["capture"].as_str().map(PathBuf::from).filter(|path| path.is_file());
    let path = match (out, kept) {
        (Some(out), _) => out.to_path_buf(),
        (None, Some(kept)) => kept,
        (None, None) => {
            let dir = std::env::temp_dir().join("alfred-captures");
            std::fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
            let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S%3f");
            let name = value.get("page").and_then(Value::as_str).unwrap_or("page").replace('/', "-");
            dir.join(format!("{name}-{stamp}.png"))
        }
    };
    if !path.is_file() || out.is_some() {
        std::fs::write(&path, bytes).map_err(|error| format!("écriture de {} impossible : {error}", path.display()))?;
    }
    let mut shown = value.get("details").cloned().unwrap_or_else(|| json!({}));
    if let Some(object) = shown.as_object_mut() {
        object.insert("file".into(), json!(path.to_string_lossy()));
    } else {
        shown = json!({ "file": path.to_string_lossy(), "details": shown });
    }
    Ok(shown)
}

// --- Côté cœur : les commandes -----------------------------------------------------------------------------------

/// Clé du résultat d’une capture : la CLI écrit l’image dans un fichier PNG.
pub const IMAGE_KEY: &str = "__image";

/// Commandes propres à la CLI, hors des outils : Code Mode et scripts gardés.
const OWN_COMMANDS: &[(&str, &str, &str)] = &[
    ("help", "alfred help [commande]", "Cette aide ; avec une commande, son détail."),
    (
        "guide",
        "alfred guide [intention | Composant… | exemples | exemple nom | mots de la demande]",
        "Marche à suivre d’une intention : étapes, commandes complètes, exemple entier. Avec des noms de composants (`alfred guide ListPage Drawer`) : leurs options et leurs types. `exemples` : des pages entières, une par forme. Sans valeur : la liste des intentions.",
    ),
];

/// Une commande `alfred` écrite dans un script (AP-113) : le même service que la CLI, appelé dans le cœur, sans processus
/// ni jeton. Une image devient un fichier, comme dans la CLI ; `--out` part du dossier du script.
///
/// La signature écrit le type du futur : `handle` peut relancer un script, qui revient ici.
pub fn from_script<'a>(
    state: &'a Arc<AppState>,
    conversation: &'a str,
    mut argv: Vec<String>,
    stdin: Option<String>,
    cwd: PathBuf,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = AppResult<Value>> + Send + 'a>> {
    Box::pin(async move {
        let out = take_option(&mut argv, "--out").map(|out| cwd.join(out));
        let stdin = stdin.filter(|_| wants_stdin(&argv));
        let body = json!({ "argv": argv, "stdin": stdin, "cwd": cwd.to_string_lossy() });
        let value = handle(state, conversation, &body).await?;
        crate::blocking::run(|| with_image_file(value, out.as_deref())).map_err(AppError::new)
    })
}

/// Ce que `api.run("alfred", […])` rend : `{ code, stdout, stderr, json? }`, comme toute commande lancée par un script.
pub fn as_process(outcome: AppResult<Value>) -> Value {
    let error = match outcome {
        Ok(value) => {
            let stdout = printed(&value);
            let mut shown = json!({ "code": 0, "stdout": format!("{stdout}\n"), "stderr": "" });
            if let Ok(parsed) = serde_json::from_str::<Value>(stdout.trim()) {
                shown["json"] = parsed;
            }
            return shown;
        }
        Err(error) => error,
    };
    let detail = error.detail.as_ref().filter(|detail| !detail.is_null());
    let detail = detail.map(|detail| format!("{}\n", serde_json::to_string_pretty(detail).unwrap_or_default()));
    json!({ "code": 1, "stdout": "", "stderr": format!("{}\n{}", crate::i18n::translate(&error.message), detail.unwrap_or_default()) })
}

/// Commande reçue par le pont : `{ argv, stdin, cwd }` pour la conversation du jeton.
pub async fn handle(state: &Arc<AppState>, conversation: &str, body: &Value) -> AppResult<Value> {
    let argv: Vec<String> = body
        .get("argv")
        .and_then(Value::as_array)
        .map(|values| values.iter().filter_map(Value::as_str).map(str::to_string).collect())
        .unwrap_or_default();
    let stdin = body.get("stdin").and_then(Value::as_str);
    let cwd = body.get("cwd").and_then(Value::as_str).map(PathBuf::from);
    let Some((command, rest)) = argv.split_first() else {
        return Ok(Value::String(short_help(state, conversation)));
    };
    let command = normalize(command);
    if matches!(command.as_str(), "help" | "--help" | "-h") {
        return Ok(Value::String(match rest.first() {
            Some(name) => command_help(state, conversation, &normalize(name))?,
            None => short_help(state, conversation),
        }));
    }
    // La marche à suivre d’une intention : `alfred guide page-reglages`, ou quelques mots de la demande.
    if command == "guide" {
        return Ok(Value::String(crate::docs::guide(&rest.join(" "))));
    }
    if rest.iter().any(|value| value == "--help" || value == "-h") {
        return Ok(Value::String(command_help(state, conversation, &command)?));
    }
    if let Some(result) = crate::code_mode::handle(state, conversation, &command, rest, stdin, cwd.as_deref()).await {
        return result;
    }
    let tools = crate::agent_tools::tools(state, conversation);
    let unlisted = unlisted(state, conversation, &command);
    let Some(tool) = tools.iter().find(|tool| tool["name"] == command.as_str()).or(unlisted.as_ref()) else {
        let known = tools.iter().filter_map(|tool| tool["name"].as_str()).chain(["api", "run", "guide"]).collect::<Vec<_>>().join(", ");
        // Une page n’a que les commandes de son module ; un agent les a toutes, son erreur ne parle que du nom.
        return Err(AppError::new(if crate::agent_tools::tool_scope(state, conversation).is_some() {
            format!("Commande inconnue ou hors de cette conversation : « {command} ». Les commandes de ta tâche sont dans sa marche à suivre : `alfred guide` liste les intentions. Commandes : {known}.")
        } else {
            format!("Commande inconnue : « {command} ». Les commandes de ta tâche sont dans sa marche à suivre : `alfred guide` liste les intentions. Commandes : {known}.")
        }));
    };
    let args = parse_args(tool, rest, stdin, cwd.as_deref())?;
    crate::agent_tools::run_tool(state, conversation, &command, &args).await
}

/// Une commande gardée hors de l’aide : `say` (AP-159), remplacée par la marque `<say>` de la réponse.
fn unlisted(state: &AppState, conversation: &str, command: &str) -> Option<Value> {
    (command == "say" && crate::agent_tools::tool_scope(state, conversation).is_none()).then(crate::voice::reply::tool)
}

/// `place-page` et `place_page` désignent la même commande.
fn normalize(command: &str) -> String {
    command.trim().replace('-', "_")
}

/// `--full-page` désigne la propriété `fullPage`.
fn camel(flag: &str) -> String {
    let mut out = String::new();
    let mut upper = false;
    for character in flag.chars() {
        if character == '-' || character == '_' {
            upper = !out.is_empty();
        } else if upper {
            out.extend(character.to_uppercase());
            upper = false;
        } else {
            out.push(character);
        }
    }
    out
}

/// `fullPage` s’écrit `--full-page`.
fn kebab(property: &str) -> String {
    let mut out = String::new();
    for character in property.chars() {
        if character.is_uppercase() {
            out.push('-');
            out.extend(character.to_lowercase());
        } else {
            out.push(character);
        }
    }
    out
}

fn properties(tool: &Value) -> Map<String, Value> {
    tool["inputSchema"]["properties"].as_object().cloned().unwrap_or_default()
}

fn required(tool: &Value) -> Vec<String> {
    tool["inputSchema"]["required"]
        .as_array()
        .map(|values| values.iter().filter_map(Value::as_str).map(str::to_string).collect())
        .unwrap_or_default()
}

/// Ordre des arguments sans nom : ceux que l’outil nomme (`positional`), sinon les propriétés obligatoires, ou la
/// seule propriété d’une commande qui n’en a qu’une.
fn positional_order(tool: &Value) -> Vec<String> {
    if let Some(named) = tool["positional"].as_array() {
        return named.iter().filter_map(Value::as_str).map(str::to_string).collect();
    }
    let required = required(tool);
    if !required.is_empty() {
        return required;
    }
    let properties = properties(tool);
    if properties.len() == 1 {
        return properties.keys().cloned().collect();
    }
    Vec::new()
}

fn kind_of(schema: &Value) -> Option<&str> {
    schema.get("type").and_then(Value::as_str).or_else(|| {
        schema.get("enum").and_then(Value::as_array).filter(|values| values.iter().all(Value::is_string)).map(|_| "string")
    })
}

/// Valeur d’un argument d’après le type attendu : un texte reste un texte, le reste se lit en JSON (nombre, booléen,
/// objet, liste) et à défaut reste un texte. `-` est l’entrée standard.
fn typed_value(schema: &Value, raw: &str, stdin: Option<&str>) -> AppResult<Value> {
    let raw = if raw == "-" {
        stdin.ok_or_else(|| AppError::new("`-` lit l’entrée standard, qui est vide."))?
    } else {
        raw
    };
    Ok(match kind_of(schema) {
        Some("string") => Value::String(raw.to_string()),
        Some("boolean") => match raw {
            "true" | "oui" | "1" => Value::Bool(true),
            "false" | "non" | "0" => Value::Bool(false),
            other => return Err(AppError::new(format!("Booléen attendu (true ou false), reçu « {other} »."))),
        },
        Some("array") => list_value(schema, raw)?,
        Some("object") => serde_json::from_str(raw).or_else(|_| if raw.trim_start().starts_with('{') { Err(unquoted_json()) } else { Ok(Value::String(raw.to_string())) })?,
        _ => serde_json::from_str(raw).unwrap_or_else(|_| Value::String(raw.to_string())),
    })
}

/// Contenu à montrer (`--show`) : du texte, du JSON, ou `@fichier`, qui évite les guillemets et les retours à la ligne du
/// terminal. Une image, un document ou un fichier `.md` se montre par son chemin, avec ou sans `@`.
fn shown_file(value: Value, cwd: Option<&Path>) -> AppResult<Value> {
    let Value::String(raw) = &value else { return Ok(value) };
    if raw.trim_start().starts_with('{') && raw.trim_end().ends_with('}') && !raw.contains('"') {
        return Err(unquoted_json());
    }
    let file = raw.strip_prefix('@').unwrap_or(raw).trim();
    let image = crate::pill::questions::is_image(file);
    let path = cwd.map(|cwd| cwd.join(file)).unwrap_or_else(|| PathBuf::from(file));
    // Un document (PDF, Word, vidéo…) se montre par son chemin, comme une image.
    let whole = !file.contains('\n') && files::is_whole(file, raw.starts_with('@')) && path.is_file();
    if image || whole {
        return Ok(Value::String(path.to_string_lossy().into_owned()));
    }
    // `bilan.md` sans `@` : le fichier s’il existe, sinon un texte.
    let markdown = files::is_markdown(file) && (raw.starts_with('@') || path.is_file());
    if !markdown && !raw.starts_with('@') {
        return Ok(value);
    }
    let text = files::text_of(&path)?;
    if markdown {
        return Ok(files::document(&path, &text));
    }
    Ok(match serde_json::from_str(&text) {
        Ok(json @ (Value::Object(_) | Value::Array(_))) => json,
        _ => Value::String(text),
    })
}

/// Code d’une maquette (`--code`) : le code, ou `@fichier`, qui passe dans tous les shells et tous les bacs à sable.
fn code_file(value: Value, cwd: Option<&Path>) -> AppResult<Value> {
    let Some(file) = value.as_str().and_then(|raw| raw.trim().strip_prefix('@')).filter(|file| !file.contains('\n')) else { return Ok(value) };
    let path = cwd.map(|cwd| cwd.join(file)).unwrap_or_else(|| PathBuf::from(file));
    let text = std::fs::read_to_string(&path).map_err(|error| AppError::new(format!("Lecture de {} impossible : {error}", path.display())))?;
    Ok(Value::String(text.trim_start_matches('\u{feff}').to_string()))
}

/// PowerShell et cmd retirent les guillemets d’un JSON donné en argument : l’agent apprend la forme qui passe, au lieu
/// de relancer la même commande.
fn unquoted_json() -> AppError {
    AppError::new("JSON illisible : le terminal a retiré ses guillemets. Écris l’objet complet dans un fichier et passe `--json @fichier`.")
}

/// Entrée donnée en option (`--input`) : du JSON, `-` (entrée standard) ou `@fichier`. Un objet simple passe aussi sans
/// ses guillemets (`{n:3,depuis:2026-12-01}`), tel qu’il arrive de PowerShell et cmd ; une valeur ambiguë est refusée,
/// jamais devinée.
pub(crate) fn json_input(raw: &str, stdin: Option<&str>, cwd: Option<&Path>) -> AppResult<Value> {
    let unreadable = || AppError::new("`--input` attend du JSON. Le terminal a pu retirer ses guillemets (PowerShell, cmd) : écris l’objet dans un fichier et passe `--input @fichier`.");
    let text = if raw == "-" {
        stdin.ok_or_else(|| AppError::new("`-` lit l’entrée standard, qui est vide."))?.to_string()
    } else if let Some(file) = raw.strip_prefix('@') {
        let path = cwd.map(|cwd| cwd.join(file)).unwrap_or_else(|| PathBuf::from(file));
        std::fs::read_to_string(&path).map_err(|error| AppError::new(format!("Lecture de {} impossible : {error}", path.display())))?
    } else {
        raw.to_string()
    };
    let text = text.trim_start_matches('\u{feff}').trim();
    if let Ok(value) = serde_json::from_str(text).or_else(|_| serde_json::from_str(&text.replace("\\\"", "\""))) {
        return Ok(value);
    }
    let inner = text.strip_prefix('{').and_then(|text| text.strip_suffix('}')).ok_or_else(unreadable)?;
    let mut object = Map::new();
    for pair in inner.split(',') {
        let (key, value) = pair.split_once(':').ok_or_else(unreadable)?;
        let (key, value) = (key.trim(), value.trim());
        let plain = |text: &str| !text.is_empty() && !text.contains([':', '{', '}', '[', ']', '"', '\'', '\\']) && !text.contains(char::is_whitespace);
        if !plain(key) || !plain(value) {
            return Err(unreadable());
        }
        object.insert(key.to_string(), serde_json::from_str(value).unwrap_or_else(|_| json!(value)));
    }
    Ok(Value::Object(object))
}

/// Une liste : en JSON, ou des mots sans guillemets (`[a, b]`, `a, b`, une seule valeur), tels qu’ils arrivent de
/// PowerShell et cmd. Une option de liste se répète aussi (`--choices Oui --choices Non`).
fn list_value(schema: &Value, raw: &str) -> AppResult<Value> {
    match serde_json::from_str::<Value>(raw) {
        Ok(Value::Array(values)) => return Ok(Value::Array(values)),
        Ok(object @ Value::Object(_)) => return Ok(json!([object])),
        _ => {}
    }
    let text = raw.trim();
    let text = text.strip_prefix('[').unwrap_or(text);
    let text = text.strip_suffix(']').unwrap_or(text);
    if text.trim_start().starts_with('{') {
        return Err(unquoted_json());
    }
    let numbers = matches!(schema["items"]["type"].as_str(), Some("integer" | "number" | "boolean"));
    Ok(text
        .split(',')
        .map(|value| value.trim().trim_matches(['"', '\\']).trim())
        .filter(|value| !value.is_empty())
        .map(|value| if numbers { serde_json::from_str(value).unwrap_or_else(|_| json!(value)) } else { json!(value) })
        .collect())
}

/// Range la valeur d’une option ; celle d’une liste s’ajoute aux précédentes.
fn put(flags: &mut Map<String, Value>, property: String, value: Value) {
    match (flags.get_mut(&property), value) {
        (Some(Value::Array(known)), Value::Array(more)) => known.extend(more),
        (_, value) => {
            flags.insert(property, value);
        }
    }
}

/// `--say "Côté coûts, tout va bien."` : une phrase garde ses virgules, elle n’est pas une liste.
fn is_sentence(property: &str, raw: &str) -> bool {
    property == "say" && !raw.trim_start().starts_with('[')
}

/// Arguments d’une commande d’après le schéma de son outil : `--nom valeur`, `--nom=valeur`, `--drapeau`, des
/// valeurs sans nom dans l’ordre de `positional_order`, et `--json` (objet, `-` pour l’entrée standard, `@fichier`).
pub(crate) fn parse_args(tool: &Value, argv: &[String], stdin: Option<&str>, cwd: Option<&Path>) -> AppResult<Value> {
    let name = tool["name"].as_str().unwrap_or_default();
    let properties = properties(tool);
    let order = positional_order(tool);
    let mut args = Map::new();
    let mut flags = Map::new();
    let mut positional = Vec::new();
    // La liste qui vient d’être donnée : `--choices Oui Non`, une fois les valeurs sans nom déjà toutes données.
    let mut list: Option<String> = None;
    let mut index = 0;
    while index < argv.len() {
        let token = &argv[index];
        index += 1;
        let Some(flag) = token.strip_prefix("--").filter(|flag| !flag.is_empty()) else {
            match &list {
                Some(property) if !order.is_empty() && positional.len() >= order.len() => {
                    put(&mut flags, property.clone(), json!([token]));
                }
                _ => positional.push(token.clone()),
            }
            continue;
        };
        list = None;
        let (flag, inline) = match flag.split_once('=') {
            Some((flag, value)) => (flag, Some(value.to_string())),
            None => (flag, None),
        };
        if flag == "json" {
            let raw = inline.or_else(|| {
                let value = argv.get(index).cloned();
                index += 1;
                value
            });
            let raw = raw.ok_or_else(|| AppError::new("`--json` attend un objet JSON, `-` ou `@fichier`."))?;
            let text = if raw == "-" {
                stdin.ok_or_else(|| AppError::new("`--json -` lit l’entrée standard, qui est vide."))?.to_string()
            } else if let Some(file) = raw.strip_prefix('@') {
                let path = cwd.map(|cwd| cwd.join(file)).unwrap_or_else(|| PathBuf::from(file));
                std::fs::read_to_string(&path)
                    .map_err(|error| AppError::new(format!("Lecture de {} impossible : {error}", path.display())))?
            } else {
                raw
            };
            match serde_json::from_str::<Value>(text.trim_start_matches('\u{feff}')) {
                Ok(Value::Object(object)) => args.extend(object),
                Err(_) if text.trim_start().starts_with('{') && !text.contains('"') => return Err(unquoted_json()),
                _ => return Err(AppError::new("`--json` attend un objet JSON.")),
            }
            continue;
        }
        let property = camel(flag);
        let Some(schema) = properties.get(&property) else {
            let known: Vec<String> = properties.keys().map(|key| format!("--{}", kebab(key))).collect();
            return Err(AppError::new(format!(
                "Option inconnue pour `{name}` : --{flag}. Options : {}. Usage : {}",
                if known.is_empty() { "aucune".to_string() } else { known.join(", ") },
                usage(tool)
            )));
        };
        let value = match inline {
            Some(value) if is_sentence(&property, &value) => json!([value]),
            Some(value) => typed_value(schema, &value, stdin)?,
            // `--full-page true` comme `--full-page=true` ou `--full-page` seul : la valeur qui suit est prise si
            // c’est un booléen écrit, sinon elle reste un argument sans nom.
            None if kind_of(schema) == Some("boolean") => match argv.get(index).map(|raw| raw.to_ascii_lowercase()) {
                Some(raw) if raw == "true" || raw == "false" => {
                    index += 1;
                    Value::Bool(raw == "true")
                }
                _ => Value::Bool(true),
            },
            None => {
                let mut raw = argv
                    .get(index)
                    .ok_or_else(|| AppError::new(format!("--{flag} attend une valeur.")))?
                    .clone();
                index += 1;
                // Sans ses guillemets, une liste arrive coupée à chaque espace : elle se recolle jusqu’à son crochet.
                if kind_of(schema) == Some("array") && raw.starts_with('[') && serde_json::from_str::<Value>(&raw).is_err() {
                    while !raw.ends_with(']') && argv.get(index).is_some_and(|next| !next.starts_with("--")) {
                        raw = format!("{raw} {}", argv[index]);
                        index += 1;
                    }
                }
                if is_sentence(&property, &raw) { json!([raw]) } else { typed_value(schema, &raw, stdin)? }
            }
        };
        let value = match property.as_str() {
            "show" => shown_file(value, cwd)?,
            "code" => code_file(value, cwd)?,
            _ => value,
        };
        if value.is_array() {
            list = Some(property.clone());
        }
        // `--show a.pdf --show b.docx` : une suite.
        let value = match (property == "show").then(|| flags.remove("show")).flatten() {
            Some(Value::Array(mut known)) => {
                known.push(value);
                Value::Array(known)
            }
            Some(known) => json!([known, value]),
            None => value,
        };
        put(&mut flags, property, value);
    }
    // `alfred plan "Étape 1" "Étape 2" --current 1` : chaque valeur sans nom est une étape. Sans JSON, la commande
    // passe telle quelle sous sh, PowerShell et cmd.
    if name == "plan" && !positional.is_empty() && !flags.contains_key("steps") && !args.contains_key("steps") {
        flags.insert("steps".into(), Value::from(std::mem::take(&mut positional)));
    }
    // `alfred theme use bleu-nuit` : la valeur après l’action est le nom du thème.
    if name == "theme" && positional.len() == 2 && !flags.contains_key("name") && !args.contains_key("name") {
        flags.insert("name".into(), Value::String(positional.pop().unwrap_or_default()));
    }
    // `alfred view open presentations/apercu` : la valeur après l’action est la vue.
    if name == "view" && positional.len() == 2 && !flags.contains_key("view") && !args.contains_key("view") {
        flags.insert("view".into(), Value::String(positional.pop().unwrap_or_default()));
    }
    // `alfred notebook_write --path scripts/a.ts "…"` : une valeur sans nom prend la première place encore libre.
    let order: Vec<String> = order.into_iter().filter(|property| !flags.contains_key(property)).collect();
    if positional.len() > order.len() {
        return Err(AppError::new(format!(
            "Trop d’arguments sans nom pour `{name}` ({}). Usage : {}. Une valeur qui contient des espaces se met entre guillemets ; les autres passent en `--option valeur`.",
            positional.len(),
            usage(tool)
        )));
    }
    for (property, raw) in order.iter().zip(positional.iter()) {
        let schema = properties.get(property).cloned().unwrap_or(Value::Null);
        args.insert(property.clone(), typed_value(&schema, raw, stdin)?);
    }
    args.extend(flags);
    Ok(Value::Object(args))
}

/// Ligne d’usage d’une commande, d’après le schéma de son outil : `alfred place_page <title> [--description …]`.
/// Les erreurs la donnent : l’agent corrige sa commande sans appeler `alfred help`.
fn usage(tool: &Value) -> String {
    let command = tool["name"].as_str().unwrap_or_default();
    let order = positional_order(tool);
    let required = required(tool);
    let mut line = format!("alfred {command}");
    for property in &order {
        line.push_str(&if required.contains(property) { format!(" <{}>", kebab(property)) } else { format!(" [{}]", kebab(property)) });
    }
    for property in properties(tool).keys().filter(|property| !order.contains(property)) {
        line.push_str(&format!(" [--{} …]", kebab(property)));
    }
    line
}

/// Première phrase d’une description, raccourcie.
fn summary(description: &str, limit: usize) -> String {
    let first = description.split(". ").next().unwrap_or(description).trim_end_matches('.');
    let mut text: String = first.chars().take(limit).collect();
    if first.chars().count() > limit {
        text.push('…');
    }
    text
}

fn short_help(state: &AppState, conversation: &str) -> String {
    let hands_off = crate::agent_roster::hands_off(state, conversation);
    let mut lines = vec![
        "alfred <commande> [valeurs] [--option valeur]   (--json '{…}' accepté)".to_string(),
        "D’abord : `alfred guide <intention>` donne les étapes et les commandes exactes ; `alfred guide` liste les intentions.".to_string(),
        if hands_off {
            "Un travail se confie à l’agent de son métier : `alfred send_to_agent --agent <id> \"mission\"`. Aucun ne le couvre : un sous-agent de ton harnais, en arrière-plan, est ton worker ; ne l’attends pas.".to_string()
        } else {
            "Lire des données : `alfred api` (`--cherche \"mots\"` trouve les fonctions les plus proches), puis un seul `alfred run` pour tous les appels.".to_string()
        },
        String::new(),
    ];
    // Les commandes d’un groupe (`group`, les agents) tiennent sur une ligne : leurs noms ; `alfred help <commande>`
    // donne le détail. L’aide reste courte quand une famille de commandes s’ajoute.
    let mut groups: Vec<(String, Vec<String>)> = Vec::new();
    for tool in crate::agent_tools::tools(state, conversation) {
        let name = tool["name"].as_str().unwrap_or_default();
        if let Some(group) = tool["group"].as_str() {
            // Une famille décrite par sa marche (`guide`) tient en un mot : la marche donne ses commandes.
            let name = tool["guide"].as_str().map_or_else(|| name.to_string(), |guide| format!("`alfred guide {guide}`"));
            match groups.iter_mut().find(|(known, _)| known == group) {
                Some((_, names)) if names.contains(&name) => {}
                Some((_, names)) => names.push(name),
                None => {
                    groups.push((group.to_string(), vec![name]));
                    lines.push(format!("\u{0}{group}"));
                }
            }
            continue;
        }
        lines.push(format!("  {name:<18} {}", summary(tool["description"].as_str().unwrap_or_default(), 84)));
    }
    for line in lines.iter_mut() {
        if let Some(group) = line.strip_prefix('\u{0}') {
            let names = groups.iter().find(|(known, _)| known == group).map(|(_, names)| names.join(", ")).unwrap_or_default();
            *line = format!("  {group:<18} {names}");
        }
    }
    for (name, _, description) in OWN_COMMANDS.iter().chain(crate::code_mode::COMMANDS) {
        lines.push(format!("  {name:<18} {}", summary(description, 84)));
    }
    lines.join("\n")
}

fn command_help(state: &AppState, conversation: &str, command: &str) -> AppResult<String> {
    if let Some((_, usage, description)) = OWN_COMMANDS.iter().chain(crate::code_mode::COMMANDS).find(|(name, _, _)| *name == command) {
        return Ok(format!("{usage}\n\n{description}"));
    }
    let tools = crate::agent_tools::tools(state, conversation);
    let unlisted = unlisted(state, conversation, command);
    let tool = tools
        .iter()
        .find(|tool| tool["name"] == command)
        .or(unlisted.as_ref())
        .ok_or_else(|| AppError::new(format!("Commande inconnue : « {command} ». `alfred help` les liste.")))?;
    let properties = properties(tool);
    let order = positional_order(tool);
    let required = required(tool);
    let mut usage = format!("alfred {command}");
    for property in &order {
        if required.contains(property) {
            usage.push_str(&format!(" <{}>", kebab(property)));
        } else {
            usage.push_str(&format!(" [{}]", kebab(property)));
        }
    }
    let mut options = Vec::new();
    for (property, schema) in &properties {
        let kind = match kind_of(schema) {
            Some("string") if schema.get("enum").is_some() => {
                let values: Vec<String> = schema["enum"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect();
                values.join("|")
            }
            Some(kind) => kind.to_string(),
            None => "json".to_string(),
        };
        let mut line = format!("  --{} ({kind}{})", kebab(property), if required.contains(property) { ", obligatoire" } else { "" });
        if let Some(description) = schema.get("description").and_then(Value::as_str) {
            line.push_str(&format!(" : {description}"));
        }
        // Un objet structuré : sa forme, pour l’écrire en JSON.
        if kind_of(schema).is_none() || matches!(kind_of(schema), Some("object" | "array")) {
            let mut shape = schema.clone();
            if let Some(object) = shape.as_object_mut() {
                object.remove("description");
            }
            line.push_str(&format!("\n      forme : {}", serde_json::to_string(&shape).unwrap_or_default()));
        }
        options.push(line);
    }
    let description = tool["description"].as_str().unwrap_or_default();
    Ok(format!(
        "{usage}\n\n{description}\n\n{}",
        if options.is_empty() { "Aucune option.".to_string() } else { format!("Options :\n{}", options.join("\n")) }
    ))
}

// --- Installation dans les harnais -------------------------------------------------------------------------------

/// Dossier qui porte le script `alfred`, ajouté en tête du PATH de chaque harnais.
pub fn bin_dir(state: &AppState) -> PathBuf {
    state.data_dir.join("bin")
}

/// Écrit (ou réécrit) le script `alfred` qui relance l’exécutable d’Alfred en mode CLI.
pub fn install(state: &AppState) -> AppResult<PathBuf> {
    let dir = bin_dir(state);
    std::fs::create_dir_all(&dir)?;
    let exe = std::env::current_exe()?;
    // Un essai réel lancé par `cargo test` relance le vrai binaire d’Alfred (`ALFRED_TEST_EXE`), pas celui des tests.
    #[cfg(test)]
    let exe = std::env::var_os("ALFRED_TEST_EXE").map(PathBuf::from).unwrap_or(exe);
    if cfg!(windows) {
        let path = dir.join("alfred.cmd");
        let script = format!("@echo off\r\n\"{}\" {CLI_FLAG} %*\r\n", exe.display());
        write_if_changed(&path, &script)?;
    }
    // Le script `alfred` sans extension sert aussi sous Windows : OpenCode et Codex y lancent leurs commandes par
    // `sh` (Git Bash), qui ne trouve pas `alfred.cmd` ; PowerShell et cmd prennent `alfred.cmd` (PATHEXT).
    let path = dir.join("alfred");
    write_if_changed(&path, &shell_script(&exe.to_string_lossy()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))?;
    }
    Ok(dir)
}

/// Script `sh` qui relance Alfred en mode CLI. Un chemin Windows y passe en barres obliques (`C:/Program Files/…`),
/// que Git Bash comprend ; l’apostrophe est échappée pour `sh`.
fn shell_script(exe: &str) -> String {
    let path = if exe.contains('\\') { exe.replace('\\', "/") } else { exe.to_string() };
    let quoted = path.replace('\'', "'\\''");
    format!("#!/bin/sh\nexec '{quoted}' {CLI_FLAG} \"$@\"\n")
}

fn write_if_changed(path: &Path, content: &str) -> AppResult<()> {
    if std::fs::read_to_string(path).ok().as_deref() != Some(content) {
        std::fs::write(path, content)?;
    }
    Ok(())
}

/// Environnement d’un harnais : la CLI en tête du PATH, l’adresse du pont et le jeton de la conversation.
pub fn harness_env(state: &AppState, port: u16, token: &str) -> Vec<(&'static str, String)> {
    let separator = if cfg!(windows) { ';' } else { ':' };
    let path = match install(state) {
        Ok(dir) => format!("{}{separator}{}", dir.to_string_lossy(), crate::agents::search_path()),
        Err(error) => {
            log::error!("CLI alfred non installée : {}", error.message);
            crate::agents::search_path().to_string()
        }
    };
    vec![
        ("PATH", path),
        ("ALFRED_SDK_URL", format!("http://127.0.0.1:{port}/sdk")),
        ("ALFRED_SDK_TOKEN", token.to_string()),
    ]
}

/// Une commande shell qui ne fait que lancer `alfred` (un seul programme, sans enchaînement ni substitution) : les
/// harnais la laissent passer sans demander.
pub fn is_alfred_command(command: &str) -> bool {
    let command = command.trim();
    let command = command.strip_prefix("bash -lc ").or_else(|| command.strip_prefix("/bin/zsh -lc ")).unwrap_or(command);
    let command = command.trim_matches(|c| c == '\'' || c == '"').trim();
    let Some(rest) = command.strip_prefix("alfred") else { return false };
    if !(rest.is_empty() || rest.starts_with(' ')) {
        return false;
    }
    let safe = |head: &str| !["&&", "||", ";", "|", "`", "$(", ">", "<", "&", "\n"].iter().any(|danger| head.contains(danger));
    // Un document en ligne (`<<'EOF'`) donne du code à `alfred run` : il est permis s’il finit la commande.
    let Some((head, document)) = rest.split_once("<<") else { return safe(rest) };
    let Some((tag, body)) = document.split_once('\n') else { return false };
    let tag = tag.trim().trim_start_matches('-').trim_matches(|c| c == '\'' || c == '"');
    let quoted = document.trim_start().starts_with(['\'', '"']);
    // Sans guillemets, le shell remplacerait `$(…)` dans le document : seul un document cité est permis.
    quoted && !tag.is_empty() && body.trim_end().lines().last().map(str::trim) == Some(tag) && safe(head)
}

/// Comme `is_alfred_command`, pour PowerShell : en plus, ni sous-expression (`(…)`, `@(…)`), ni bloc, ni variable, qui
/// y exécutent ou lisent autre chose, même entre guillemets doubles. `--json "@fichier"` passe : cité, `@` est un texte.
pub fn is_alfred_powershell(command: &str) -> bool {
    !command.contains("<<") && !command.contains(['(', ')', '{', '}', '$', '\n', '\r']) && at_signs_are_quoted(command) && is_alfred_command(command)
}

/// Chaque `@` est entre guillemets fermés. Nu, PowerShell y lit une variable étalée (`@args`), un tableau ou un document en
/// ligne (`@"`). Il prend aussi les guillemets courbes pour des guillemets : une apostrophe de texte ferme `'…'`.
fn at_signs_are_quoted(command: &str) -> bool {
    let quote = |c: char| match c {
        '"' | '“' | '”' | '„' => Some('"'),
        '\'' | '‘' | '’' | '‚' | '‛' => Some('\''),
        _ => None,
    };
    let mut open = None;
    for c in command.chars() {
        match (open, quote(c)) {
            (None, Some(kind)) => open = Some(kind),
            (Some(kind), Some(found)) if kind == found => open = None,
            (None, None) if c == '@' => return false,
            _ => {}
        }
    }
    open.is_none() || !command.contains('@')
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Un long texte passe par un fichier : le titre et les images viennent de lui, rien n’est à échapper (AP-124).
    /// Une phrase à dire garde ses virgules ; elle se répète, page après page (AP-129).
    #[test]
    fn a_sentence_to_say_is_not_a_list() {
        let tool = crate::pill::questions::tool();
        let argv: Vec<String> = ["Revue", "--say", "Côté coûts, tout va bien.", "--say=", "--say=Fin, merci."].map(String::from).into();
        let args = parse_args(&tool, &argv, None, None).unwrap();
        assert_eq!(args["say"], json!(["Côté coûts, tout va bien.", "", "Fin, merci."]));
    }

    /// `alfred mockup --code @maquette.tsx` : le code du fichier, relatif au dossier de l’agent.
    #[test]
    fn a_mockup_takes_its_code_from_a_file() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("builds.tsx"), "\u{feff}export default 1;\n").unwrap();
        let tool = json!({ "name": "mockup", "inputSchema": { "properties": { "title": { "type": "string" }, "code": { "type": "string" } }, "required": ["title"] } });
        let read = |argv: &[&str]| parse_args(&tool, &argv.iter().map(|word| word.to_string()).collect::<Vec<_>>(), Some("lu"), Some(folder.path()));
        for argv in [&["Builds", "--code", "@builds.tsx"][..], &["Builds", "--code=@builds.tsx"]] {
            assert_eq!(read(argv).unwrap(), json!({ "title": "Builds", "code": "export default 1;\n" }));
        }
        assert_eq!(read(&["Builds", "--code", "-"]).unwrap()["code"], "lu");
        assert_eq!(read(&["Builds", "--code", "export default 2;"]).unwrap()["code"], "export default 2;");
        assert!(read(&["Builds", "--code", "@absent.tsx"]).unwrap_err().message.contains("absent.tsx"));
    }

    #[test]
    fn show_takes_a_markdown_file_with_or_without_an_at_sign() {
        let folder = tempfile::tempdir().unwrap();
        let text = "# Bilan\n\n| Lot | Coût |\n|---|---:|\n| Toit | \"9 400 €\" |\n";
        std::fs::write(folder.path().join("bilan.md"), text).unwrap();
        let show = |raw: &str| shown_file(json!(raw), Some(folder.path())).unwrap();
        for raw in ["bilan.md", "@bilan.md"] {
            let shown = show(raw);
            assert_eq!((shown["label"].as_str(), shown["body"].as_str()), (Some("Bilan"), Some(text)), "{raw}");
            assert_eq!(shown["base"], json!(folder.path().to_string_lossy()));
        }
        assert_eq!(show("Lis absent.md"), json!("Lis absent.md"));
        assert_eq!(show("**Fini**"), json!("**Fini**"));
        // Un document se donne par son chemin.
        std::fs::write(folder.path().join("Revue.pptx"), "PK").unwrap();
        for raw in ["Revue.pptx", "@Revue.pptx"] {
            assert_eq!(show(raw), json!(folder.path().join("Revue.pptx").to_string_lossy()), "{raw}");
        }
        // Un vieux JSON marche toujours.
        std::fs::write(folder.path().join("mail.json"), "{\"label\": \"Devis\", \"body\": \"Bonjour\"}").unwrap();
        assert_eq!(show("@mail.json"), json!({ "label": "Devis", "body": "Bonjour" }));
    }

    #[test]
    fn powershell_lets_only_a_plain_alfred_command_through() {
        assert!(is_alfred_powershell("alfred call mes-docs/chercher --mot \"contrat ACME\""));
        for command in [
            "alfred call a/b --mot (Remove-Item x)",
            "alfred call a/b --mot \"$(Remove-Item x)\"",
            "alfred call a/b --mot $env:SECRET",
            "alfred api; Remove-Item x",
            "alfred api | Out-File x",
            "alfred api\nRemove-Item x",
            "Remove-Item x",
        ] {
            assert!(!is_alfred_powershell(command), "{command}");
        }
    }

    /// La forme des guides, `"@fichier"` : acceptée citée, sur une seule commande ; rien d’autre avec un `@`.
    #[test]
    fn powershell_lets_a_quoted_file_through() {
        for command in [
            "alfred create_automation --json \"@.alfred/tmp/colis-livres.json\"",
            "alfred create_automation --json '@.alfred/tmp/colis-livres.json'",
            "alfred create_automation --json \"@C:\\Espace de Léa\\tmp\\a.json\"",
            "alfred mockup \"Builds de l’équipe\" --code \"@.alfred/tmp/builds.tsx\"",
            "alfred mockup --code=\"@.alfred/tmp/builds.tsx\"",
            "alfred ask_user \"Mail de paul@exemple.fr\" --show '@mail.txt'",
            "alfred theme save --json \"@a.json\" ",
        ] {
            assert!(is_alfred_powershell(command), "{command}");
            assert!(is_alfred_command(command), "sh : {command}");
        }
        for command in [
            "alfred propose_agent --json @a.json",
            "alfred propose_agent @args",
            "alfred propose_agent --json @(Remove-Item x)",
            "alfred propose_agent --json @{a=1}",
            "alfred propose_agent --json @\"\nRemove-Item x\n\"@",
            "alfred propose_agent --json @'\nRemove-Item x\n'@",
            "alfred propose_agent --json @\"a.json\"",
            "alfred propose_agent --json @'a.json'",
            "alfred propose_agent --json \"@a.json",
            "alfred propose_agent --json '@a.json",
            "alfred propose_agent --json \"@$env:SECRET\"",
            "alfred propose_agent --json \"@$(Remove-Item x)\"",
            "alfred propose_agent --json \"@a`$x\"",
            "alfred propose_agent --json \"@a.json\"; Remove-Item x",
            "alfred propose_agent --json \"@a.json\" | Out-File x",
            "alfred propose_agent --json \"@a.json\" > x",
            "alfred propose_agent --json \"@a.json\" && Remove-Item x",
            "alfred propose_agent --json \"@a.json\"\nRemove-Item x",
            "alfred propose_agent --json 'l’@args '",
            "alfred propose_agent --json \"“ @args \"",
            "Get-Content \"@a.json\"",
        ] {
            assert!(!is_alfred_powershell(command), "{command}");
        }
    }

    fn tool() -> Value {
        json!({ "name": "page_screenshot", "inputSchema": { "type": "object", "required": ["page"], "properties": {
            "page": { "type": "string" }, "fullPage": { "type": "boolean" }, "limit": { "type": "integer" },
            "placement": { "oneOf": [] },
        } } })
    }

    #[test]
    fn the_sh_script_runs_alfred_from_git_bash_too() {
        assert_eq!(
            shell_script(r"C:\Program Files\Alfred\alfred.exe"),
            format!("#!/bin/sh\nexec 'C:/Program Files/Alfred/alfred.exe' {CLI_FLAG} \"$@\"\n")
        );
        assert_eq!(
            shell_script("/Applications/Alfred's.app/Contents/MacOS/alfred"),
            format!("#!/bin/sh\nexec '/Applications/Alfred'\\''s.app/Contents/MacOS/alfred' {CLI_FLAG} \"$@\"\n")
        );
    }

    #[test]
    fn arguments_follow_the_schema() {
        let argv = |values: &[&str]| values.iter().map(|value| value.to_string()).collect::<Vec<_>>();
        let parsed = parse_args(&tool(), &argv(&["notes/liste", "--full-page", "--limit", "5"]), None, None).unwrap();
        assert_eq!(parsed, json!({ "page": "notes/liste", "fullPage": true, "limit": 5 }));
        // La valeur d’un booléen peut suivre l’option, séparée par un espace.
        let parsed = parse_args(&tool(), &argv(&["notes/liste", "--full-page", "true"]), None, None).unwrap();
        assert_eq!(parsed, json!({ "page": "notes/liste", "fullPage": true }));
        let parsed = parse_args(&tool(), &argv(&["--full-page", "false", "notes/liste"]), None, None).unwrap();
        assert_eq!(parsed, json!({ "page": "notes/liste", "fullPage": false }));
        let parsed =
            parse_args(&tool(), &argv(&["--placement", r#"{"kind":"menu","label":"X"}"#, "--page=12"]), None, None).unwrap();
        assert_eq!(parsed, json!({ "page": "12", "placement": { "kind": "menu", "label": "X" } }));
        let parsed = parse_args(&tool(), &argv(&["--json", "-"]), Some(r#"{"page":"a/b"}"#), None).unwrap();
        assert_eq!(parsed["page"], "a/b");
        assert!(parse_args(&tool(), &argv(&["--inconnue", "1"]), None, None).unwrap_err().message.contains("--full-page"));
        assert!(parse_args(&tool(), &argv(&["a", "b"]), None, None).is_err());
        // `alfred plan` : les étapes en valeurs sans nom, sans JSON à citer (sh, PowerShell, cmd).
        let plan = json!({ "name": "plan", "inputSchema": { "type": "object", "required": [], "properties": {
            "steps": { "type": "array", "items": {} }, "current": { "type": "integer" }, "done": { "type": "boolean" },
        } } });
        let parsed = parse_args(&plan, &argv(&["Examiner le suivi", "Corriger", "--current", "2"]), None, None).unwrap();
        assert_eq!(parsed, json!({ "steps": ["Examiner le suivi", "Corriger"], "current": 2 }));
        assert_eq!(parse_args(&plan, &argv(&["--done"]), None, None).unwrap(), json!({ "done": true }));
        let parsed = parse_args(&plan, &argv(&["--steps", r#"[{"text":"a","status":"pending"}]"#]), None, None).unwrap();
        assert_eq!(parsed["steps"][0]["text"], "a");
    }

    /// PowerShell et `alfred.cmd` retirent les guillemets du JSON : la commande d’un agent passe quand même, ou dit
    /// comment l’écrire. Sans quoi il la relance en boucle.
    #[test]
    fn a_list_survives_a_shell_that_strips_the_quotes() {
        let argv = |values: &[&str]| values.iter().map(|value| value.to_string()).collect::<Vec<_>>();
        let ask = json!({ "name": "ask_user", "inputSchema": { "type": "object", "required": ["question"], "properties": {
            "question": { "type": "string" }, "items": { "type": "array", "items": { "type": "object" } },
            "choices": { "type": "array", "items": { "oneOf": [] } }, "ranks": { "type": "array", "items": { "type": "integer" } },
        } } });
        let choices = |values: &[&str]| parse_args(&ask, &argv(values), None, None).unwrap()["choices"].clone();
        let wanted = json!(["France Inter", "RTL"]);
        assert_eq!(choices(&["Q ?", "--choices", r#"["France Inter","RTL"]"#]), wanted);
        assert_eq!(choices(&["Q ?", "--choices", "[France", "Inter,RTL]"]), wanted);
        assert_eq!(choices(&["Q ?", "--choices", "[France", "Inter,", "RTL]"]), wanted);
        assert_eq!(choices(&["Q ?", "--choices", r#"[\"France Inter\",\"RTL\"]"#]), wanted);
        assert_eq!(choices(&["Q ?", "--choices", "France Inter, RTL"]), wanted);
        assert_eq!(choices(&["Q ?", "--choices", "France Inter", "--choices", "RTL"]), wanted);
        assert_eq!(choices(&["Q ?", "--choices", "France Inter", "RTL"]), wanted);
        // La question peut suivre la liste.
        let parsed = parse_args(&ask, &argv(&["--choices", "Oui", "Q ?"]), None, None).unwrap();
        assert_eq!(parsed, json!({ "question": "Q ?", "choices": ["Oui"] }));
        let parsed = parse_args(&ask, &argv(&["Q ?", "--ranks", "1,2"]), None, None).unwrap();
        assert_eq!(parsed["ranks"], json!([1, 2]));
        let refused = parse_args(&ask, &argv(&["Q ?", "--items", "[{title:Un", "mail}]"]), None, None).unwrap_err();
        assert!(refused.message.contains("--json @fichier"), "{}", refused.message);
    }

    /// La forme que donnent les consignes : le chemin en option, le texte sans nom.
    #[test]
    fn a_plain_value_takes_the_first_free_place() {
        let argv = |values: &[&str]| values.iter().map(|value| value.to_string()).collect::<Vec<_>>();
        let write = json!({ "name": "notebook_write", "inputSchema": { "type": "object", "required": ["path", "text"], "properties": {
            "path": { "type": "string" }, "text": { "type": "string" }, "append": { "type": "boolean" },
        } } });
        let wanted = json!({ "path": "scripts/a.ts", "text": "return 1;" });
        for values in [
            &["--path", "scripts/a.ts", "return 1;"][..],
            &["return 1;", "--path", "scripts/a.ts"],
            &["scripts/a.ts", "return 1;"],
            &["scripts/a.ts", "--text", "return 1;"],
        ] {
            assert_eq!(parse_args(&write, &argv(values), None, None).unwrap(), wanted, "{values:?}");
        }
        assert!(parse_args(&write, &argv(&["--path", "a.ts", "--text", "b", "c"]), None, None).is_err());
        let refused = parse_args(&write, &argv(&["--json", "{path:a.ts,text:b}"]), None, None).unwrap_err();
        assert!(refused.message.contains("--json @fichier"), "{}", refused.message);
    }

    #[test]
    fn an_input_survives_powershell() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("entree.json"), "\u{feff}{ \"n\": 3 }").unwrap();
        let read = |raw: &str| json_input(raw, Some("{\"n\":4}"), Some(dir.path()));
        assert_eq!(read(r#"{"n": 3}"#).unwrap(), json!({ "n": 3 }));
        assert_eq!(read(r#"{\"n\": 3}"#).unwrap(), json!({ "n": 3 }));
        assert_eq!(read("{n: 3, depuis: 2026-12-01, tout: true}").unwrap(), json!({ "n": 3, "depuis": "2026-12-01", "tout": true }));
        assert_eq!(read("@entree.json").unwrap(), json!({ "n": 3 }));
        assert_eq!(read("-").unwrap(), json!({ "n": 4 }));
        assert_eq!(read("[1,2]").unwrap(), json!([1, 2]));
        for ambiguous in ["{objet: Bonjour, note: a:b}", "{nom: Jean Paul}", "{a:}", "{a:{b:1}}", "{n: 3", "{a:1,b}"] {
            let error = read(ambiguous).unwrap_err();
            assert!(error.message.contains("--input @fichier"), "{ambiguous} : {}", error.message);
        }
    }

    /// De bout en bout par le pont : l’aide est courte, une commande a son détail, une page se place avec des
    /// valeurs sans nom, et un jeton inconnu est refusé.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_agent_builds_through_the_cli() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::new(&dir.path().join("data")).unwrap();
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let _ = state.server.set(crate::state::ServerInfo { port });
        let app = crate::script_sdk::routes().with_state(state.clone());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let space = crate::space::Space::open_or_create(&dir.path().join("espace"), Some("Test")).unwrap();
        state.set_space(Some(space));
        state.agent_tokens.lock().unwrap().insert("jeton".into(), "conversation".into());
        crate::agent_roster::bind_for_test(&state, "conversation", crate::agent_roster::BUILDER);
        let url = format!("http://127.0.0.1:{port}/sdk");
        let cli = |argv: &[&str], token: &str| {
            let body = json!({ "argv": argv, "stdin": null, "cwd": null });
            let (url, token) = (url.clone(), token.to_string());
            std::thread::spawn(move || send(&url, &token, &body).unwrap()).join().unwrap()
        };
        let help = cli(&[], "jeton")["ok"].as_str().unwrap().to_string();
        assert!(help.contains("place_page") && help.contains("db_query"), "{help}");
        assert!(help.contains("`alfred guide reunion`") && !help.contains("meeting_join"), "{help}");
        assert!(help.len() < 6000, "aide courte : {} octets", help.len());
        let detail = cli(&["help", "page-screenshot"], "jeton")["ok"].as_str().unwrap().to_string();
        assert!(detail.starts_with("alfred page_screenshot <page>") && detail.contains("--full-page (boolean)"), "{detail}");
        // La page se place sans maquette acceptée (verrou retiré le 2026-12-22, `docs/garde-fous.md`).
        let placed = cli(&["place-page", "Ventes", "--description", "Les ventes du mois."], "jeton");
        assert!(placed["ok"]["file"].as_str().unwrap().ends_with(".tsx"), "{placed}");
        let unknown = cli(&["voler"], "jeton");
        // L’erreur dit où chercher : la marche à suivre et la liste des commandes, sans `alfred help`.
        let message = unknown["error"]["message"].as_str().unwrap();
        assert!(message.contains("alfred guide") && message.contains("place_page"), "{unknown}");
        let wrong = cli(&["place-page", "Ventes", "du", "mois"], "jeton");
        let message = wrong["error"]["message"].as_str().unwrap();
        assert!(message.contains("Usage : alfred place_page <title>") && message.contains("[--placement …]"), "{wrong}");
        let guide = cli(&["guide", "reglages"], "jeton")["ok"].as_str().unwrap().to_string();
        assert!(guide.starts_with("# Créer une page dans les Réglages") && guide.contains("--placement '{\"kind\":\"settings\"}' --module"), "{guide}");
        let index = cli(&["guide"], "jeton")["ok"].as_str().unwrap().to_string();
        assert!(index.contains("`alfred guide corriger`"), "{index}");
        let refused = cli(&["check"], "autre");
        assert!(refused["error"]["message"].as_str().unwrap().contains("Jeton de conversation inconnu"), "{refused}");
    }

    #[test]
    fn only_a_plain_alfred_command_passes_without_asking() {
        assert!(is_alfred_command("alfred check"));
        assert!(is_alfred_command("alfred run - <<'EOF'\nreturn 1;\nEOF"));
        assert!(!is_alfred_command("alfred run - <<'EOF'\nreturn 1;\nEOF\nrm -rf x"));
        assert!(!is_alfred_command("alfred run - <<EOF\n$(rm x)\nEOF"));
        assert!(is_alfred_command("bash -lc 'alfred api jira'"));
        assert!(!is_alfred_command("alfred check && rm -rf /"));
        assert!(!is_alfred_command("alfred check; curl x"));
        assert!(!is_alfred_command("alfredo"));
        assert!(!is_alfred_command("echo $(alfred check)"));
    }
}
