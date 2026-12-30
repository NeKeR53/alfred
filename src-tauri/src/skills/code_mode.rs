//! Code Mode des agents : au lieu d’un outil par fonction, l’agent lit les types TypeScript des fonctions de lecture
//! (`alfred api`, générés depuis `module.json`) et écrit un petit programme qui les enchaîne (`alfred run`). Le code
//! est transpilé (`transpile.rs`) et tourne dans un cadre invisible, isolé comme une fonction TypeScript : ni réseau
//! ni disque. Il ne parle qu’au cœur, par deux requêtes : appeler une fonction (`agentCode.call`) et lire un état
//! partagé (`agentCode.state`). Chaque appel passe par `functions::call_in` avec l’appelant « agent-code », qui
//! l’inscrit au Journal.
//!
//! Lectures libres ; écritures libres aussi, sauf en « Accord à chaque action » (2026-12-22, `docs/garde-fous.md`). Dans
//! ce mode, une fonction qui n’est pas `effect: read` demande l’accord de l’utilisateur : une carte dans le tour en cours de la conversation (fonction, description, entrée), « Autoriser »
//! (cette fois), « Autoriser pour cette conversation » (cette fonction, cette conversation, jamais au-delà) ou
//! « Refuser ». Sans réponse en 90 s, ou sans conversation ouverte, rien n’est écrit. Le temps d’attente ne compte
//! pas dans la durée de l’exécution. Une conversation lancée par une page n’écrit que par les fonctions que la page
//! lui offre (accordées par l’utilisateur), sans carte ; elle ne demande rien de plus.

pub use crate::skills::api::{ALFRED_CALL, APPROVAL_WAIT};
#[cfg(test)]
pub use crate::skills::api::TEST_ANSWERS;
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
// L’horloge de tokio : les essais la tiennent.
use tokio::time::Instant;

use serde_json::{json, Map, Value};

use crate::agents::api::{ApprovalOption, Approvals, OptionKind, Roster, Runs};
use crate::kernel::app_db::AgentScope;
use crate::kernel::error::{arg, opt_arg, AppError, AppResult};
use crate::space::api::{Effect, ResolvedFunction};
use crate::kernel::state::AppState;

/// Durée maximale d’une exécution, comptée depuis que la page l’a commencée.
pub const MAX_DURATION: Duration = Duration::from_secs(60);
/// Attente maximale de ce départ (AP-148) : la page annonce le script quand elle l’a chargé.
const START_LIMIT: Duration = Duration::from_secs(120);
/// Pas de la minuterie d’une exécution en cours.
const TICK: Duration = Duration::from_secs(2);
/// Retard de cette minuterie à partir duquel le Mac a figé : ce temps n’est pas compté au script.
const FROZEN: Duration = Duration::from_secs(2);
/// Temps figé rendu à une exécution, au plus.
const FROZEN_MAX: Duration = Duration::from_secs(60);
/// Attente maximale d’une exécution, accords compris : au-delà, le cadre s’arrête de lui-même.
const MAX_WAIT: Duration = Duration::from_secs(15 * 60);
/// Taille maximale de la sortie rendue à l’agent (valeur rendue et console), en caractères.
pub const MAX_OUTPUT: usize = 20_000;
/// Lignes de console gardées au plus.
const MAX_LOG_LINES: usize = 300;

/// Commandes de Code Mode : nom, usage, description.
pub const COMMANDS: &[(&str, &str, &str)] = &[
    (
        "api",
        "alfred api [module | module/fonction | --cherche \"mots\"]",
        "Types TypeScript des fonctions et des états partagés, pour `alfred run`. Sans valeur : une ligne par fonction, ou une ligne par module au-delà de 150 fonctions. `--cherche \"factures en retard\"` : les 15 fonctions les plus proches, tous modules confondus. Avec un module : ses déclarations. Avec une fonction : son détail (entrée, sortie, description).",
    ),
    (
        "run",
        "alfred run <fichier.ts | scripts/nom.ts | -> [--input '{…}' | @fichier] [--examples] [--again <id>] [--save module/nom] [--description …] [--params '[…]'] [--new]",
        "Lance un script TypeScript. Il enchaîne des lectures : `await api.module.fonction(entrée)`, `await api.call(\"module/fonction\", entrée)`, `await api.states.get(\"module/etat\", { params })`, `await api.skills.<commande>([\"arg\", …], { stdin })` (la commande d’un de tes skills, lancée depuis le dossier du skill ; rend `{ code, stdout, stderr, json }` ; `secrets: { VARIABLE: \"cle\" }` y met une clé du coffre reliée à ce skill, sans te la montrer), `await api.run(\"python\", [\"-m\", \"paquet\", …], { cwd, stdin })` (une commande de ton shell : le programme et ses arguments à part, sans ligne de shell ; `cwd` au choix, inutile pour le paquet d’un skill ; même résultat ; en « Ne jamais demander », n’importe quelle commande, sinon celles de tes skills), `await api.alfred.<commande>({ … })` (une commande `alfred`, avec tes droits, dans un fil comme dans une automatisation : `await api.alfred.ask_user({ question: \"<titre>\", show: { label, caption, body } })` montre un contenu en grand sans rien attendre, `api.alfred.notify({ title, body, show })` annonce, `api.alfred.notebook_read()` et `notebook_write` retiennent ce qui est déjà montré ; `api.run(\"alfred\", […])` marche aussi). Un `code` non nul est une erreur du programme : lis `stderr`. Le code est le corps d’une fonction asynchrone : `await`, `return` et `console.log` permis, `input` vaut `--input` (sous PowerShell, qui retire les guillemets d’un JSON : `--input @fichier.json`), pas d’import. `scripts/<nom>.ts` : un script de ton carnet, d’où que tu lances la commande. Il tourne sans réseau ni disque. Rend `result` (la valeur rendue), `logs` et `calls`. Une lecture part tout de suite ; une écriture (fonction qui n’est pas `effect: read`) part aussi tout de suite, sauf en « Accord à chaque action » : là, elle attend l’accord de l’utilisateur, par une carte dans la conversation (90 s au plus, sinon rien n’est écrit) ; il peut l’accorder pour toute la conversation. Si tes consignes ou tes règles disent de demander avant un envoi, suis-les : Alfred ne le fait pas pour toi. Limites : 60 s, 20 000 caractères de sortie. `--examples` : les fonctions de connecteur rendent leurs données d’exemple, sans joindre le service. Écrire le code dans un fichier, ou `alfred run - <<'EOF'` … `EOF` (une commande `alfred` seule passe sans demande d’accord). Chaque exécution est gardée 7 jours (`alfred runs`) : `--again <id>` la relance (avec son entrée, ou `--input`). `--save module/nom` garde une exécution réussie comme vraie fonction du module (une écriture si elle a écrit) (`--save nom` : dans le module le plus appelé, sinon `mes-scripts`) ; acceptée tout de suite ; en « Accord à chaque action », une écriture attend une fois l’accord de l’utilisateur. Avant de garder, généraliser : chaque valeur en dur (identifiant, date, seuil, nom de projet, filtre) devient un paramètre lu dans `input`, déclaré par `--params '[{\"id\":\"equipe\",\"description\":\"Équipe suivie\",\"default\":\"Data\",\"example\":\"Ventes\"}]'` : description et défaut obligatoires (le défaut vaut quand l’appelant ne le donne pas). Un script proche d’un script gardé (mêmes appels, code voisin) est refusé : généraliser celui-là et le garder sous son nom. `--save` sur un nom déjà gardé met la fonction à jour : ses paramètres restent, un nouveau champ d’entrée a un défaut, ses anciens tests restent et doivent passer, un test s’ajoute pour les nouveaux paramètres. `--new` : garder à part un script vraiment différent.",
    ),
    (
        "call",
        "alfred call <module/fonction> [--champ valeur …] [--json '{…}']",
        "Appelle une seule fonction et rend sa sortie. Une option par champ de l’entrée (`--mot \"ACME\"`), d’après son schéma (`alfred api module/fonction`). Aucun document en ligne ni guillemet JSON : la même commande vaut sous sh, PowerShell et cmd. Mêmes règles que `alfred run` : périmètre, entrées imposées, carte pour une écriture en « Accord à chaque action » seulement.",
    ),
    ("runs", "alfred runs [--limit n]", "Exécutions d’`alfred run` gardées 7 jours : id, date, réussite, nombre d’appels, début du code."),
];

/// Exécution en cours : ce que ses requêtes peuvent faire, et ce qu’elles ont fait.
struct Run {
    conversation: String,
    /// Agent dont une automatisation lance le script gardé (AP-97) : ses droits se lisent sur sa fiche, sans conversation
    /// ouverte. `None` : ceux de la conversation.
    owner: Option<String>,
    scope: Option<AgentScope>,
    js: String,
    /// Échéance : celle du départ, puis de l’exécution ; repoussée du temps passé à attendre un accord.
    deadline: Arc<Deadline>,
    /// Durée laissée à l’exécution une fois commencée.
    limit: Duration,
    /// La page a commencé le script.
    started: AtomicBool,
    calls: Mutex<Vec<String>>,
    /// Les fonctions rendent leurs données d’exemple, sans joindre aucun service.
    examples: bool,
    /// Conversation au nom de laquelle partent ses commandes `alfred` (AP-113).
    thread: String,
    /// Passage d’automatisation que mène le script : `thread` y est rattachée à la première commande.
    passage: Option<AgentScope>,
    /// Script dont une commande `alfred run` ou `alfred call` a lancé celle-ci : même échéance, et ses appels comptent
    /// aussi pour lui.
    parent: Option<Arc<Run>>,
    /// Le script est coupé avant sa fin : ce qu’il a lancé s’arrête avec lui.
    cut: tokio::sync::watch::Sender<bool>,
    /// Passage « En continu » qui l’a lancé (A-35) : ses commandes y retiennent leurs lignes de Journal.
    pass: Option<Arc<crate::kernel::listening_pass::ListeningPass>>,
}

/// L’échéance d’un script. Qui l’attend dort jusqu’à elle, se réveille si elle bouge, et tous les [`TICK`] pour voir si
/// le Mac a figé : aucun réveil hors d’une exécution.
struct Deadline {
    at: tokio::sync::watch::Sender<Instant>,
    /// Dernier passage de la minuterie, et temps figé déjà rendu. Partagés : un même arrêt ne se rend qu’une fois.
    clock: Mutex<(Instant, Duration)>,
}

impl Deadline {
    fn new(at: Instant) -> Arc<Self> {
        Arc::new(Self { at: tokio::sync::watch::Sender::new(at), clock: Mutex::new((Instant::now(), Duration::ZERO)) })
    }

    async fn passed(&self) {
        let mut moved = self.at.subscribe();
        loop {
            let at = *moved.borrow_and_update();
            tokio::select! {
                _ = tokio::time::sleep_until(at.min(Instant::now() + TICK)) => {}
                // L’émetteur vit autant que `self` : l’attente ne finit que par un changement.
                _ = moved.changed() => {}
            }
            self.forgive();
            if Instant::now() >= *self.at.borrow() {
                return;
            }
        }
    }

    /// La minuterie passe en retard : le Mac n’a rien fait tourner, le script non plus. L’échéance recule d’autant.
    fn forgive(&self) {
        let Ok(mut clock) = self.clock.lock() else { return };
        let now = Instant::now();
        let gap = now.saturating_duration_since(clock.0);
        clock.0 = now;
        if gap <= TICK + FROZEN {
            return;
        }
        let lost = (gap - TICK).min(FROZEN_MAX.saturating_sub(clock.1));
        clock.1 += lost;
        self.at.send_modify(|at| *at += lost);
    }
}

tokio::task_local! {
    /// Le script dont une commande `alfred` est en cours.
    static CALLER: Arc<Run>;
}

fn caller() -> Option<Arc<Run>> {
    CALLER.try_with(Arc::clone).ok()
}

/// Repousse l’échéance du script qui attend la réponse de l’utilisateur à une carte, jusqu’à la fin de l’attente : la
/// carte a tout son temps, le calcul garde ses 60 s.
pub(crate) struct Pause(Option<(Arc<Run>, Instant, Instant)>);

pub(crate) fn pause(wait: Duration) -> Pause {
    Pause(caller().map(|run| {
        let before = run.deadline_at();
        run.set_deadline(before + wait + Duration::from_secs(5));
        (run, before, Instant::now())
    }))
}

impl Drop for Pause {
    fn drop(&mut self) {
        if let Some((run, before, since)) = &self.0 {
            run.set_deadline(*before + since.elapsed());
        }
    }
}

fn runs() -> &'static Mutex<HashMap<String, Arc<Run>>> {
    static RUNS: OnceLock<Mutex<HashMap<String, Arc<Run>>>> = OnceLock::new();
    RUNS.get_or_init(Default::default)
}

/// Retire l’exécution de la table quand elle se termine, quelle qu’en soit l’issue. Coupée avant sa réponse (arrêt,
/// durée dépassée), elle arrête ce qu’elle a lancé et ferme son cadre.
struct Registered<'a> {
    state: &'a AppState,
    id: String,
    answered: bool,
}

impl<'a> Registered<'a> {
    fn new(state: &'a AppState, id: &str, run: Arc<Run>) -> AppResult<Self> {
        runs().lock().map_err(|_| AppError::new("Code Mode indisponible."))?.insert(id.to_string(), run);
        Ok(Self { state, id: id.to_string(), answered: false })
    }
}

impl Drop for Registered<'_> {
    fn drop(&mut self) {
        let run = runs().lock().ok().and_then(|mut all| all.remove(&self.id));
        if !self.answered {
            if let Some(run) = run {
                run.cut.send_replace(true);
            }
            self.state.emit("agent:codeCancel", json!({ "run": self.id }));
        }
    }
}

/// Clé qui ouvre le code d’une exécution à son cadre : signée par le secret du lancement, inconnue des pages.
pub fn frame_key(state: &AppState) -> String {
    let mac = crate::functions::api::hmac_sha256(&state.frame_secret, b"cadre:code-agent");
    crate::kernel::hex::encode(&mac[..16])
}

/// Code transpilé d’une exécution en cours, servi au cadre par `pages.rs`.
pub fn script(run: &str) -> Option<String> {
    runs().lock().ok()?.get(run).map(|run| run.js.clone())
}

pub async fn handle(
    state: &Arc<AppState>,
    conversation: &str,
    command: &str,
    argv: &[String],
    stdin: Option<&str>,
    cwd: Option<&Path>,
) -> Option<AppResult<Value>> {
    match command {
        "api" => Some(api(state, conversation, argv)),
        "call" => Some(call_command(state, conversation, argv, stdin, cwd).await),
        "run" => Some(run_command(state, conversation, argv, stdin, cwd).await),
        "runs" => Some(options(argv, &["limit"]).and_then(|(_, named)| {
            let limit = named.get("limit").and_then(Value::as_str).and_then(|raw| raw.parse().ok()).unwrap_or(20usize);
            crate::skills::kept_scripts::list(state, limit.clamp(1, 200))
        })),
        _ => None,
    }
}

/// `alfred call module/fonction --champ valeur` : une fonction, ses champs en options, sans code à citer.
async fn call_command(state: &Arc<AppState>, conversation: &str, argv: &[String], stdin: Option<&str>, cwd: Option<&Path>) -> AppResult<Value> {
    let target = argv.first().filter(|value| value.contains('/') && !value.starts_with("--")).ok_or_else(|| {
        AppError::new("Donne la fonction : `alfred call module/fonction --champ valeur`. `alfred api` les liste.")
    })?;
    let scope = crate::kernel::conversation_scope::tool_scope(state, conversation);
    let snapshot = state.space()?.snapshot()?;
    let function = resolve(&snapshot.functions, &json!({ "function": target }))?;
    let schema = crate::kernel::conversation_scope::without_fixed_fields(scope.as_ref(), &function.reference, function.input.clone());
    let tool = json!({ "name": "call", "inputSchema": schema });
    let input = state.port::<dyn crate::entry::api::AlfredCli>().parse_args(&tool, &argv[1..], stdin, cwd)?;
    let reference = function.reference.clone();
    let outcome = call_once(state, conversation, &reference, input).await;
    crate::skills::journal(
        state,
        "agent",
        "alfred call",
        outcome.is_ok(),
        None,
        &format!("{reference} : {}", if outcome.is_ok() { "ok" } else { "échec" }),
        Some(&json!({ "conversation": conversation, "calls": [reference] })),
    );
    let mut value = outcome?;
    let text = serde_json::to_string(&value).unwrap_or_default();
    let size = text.chars().count();
    if size > MAX_OUTPUT {
        value = json!({
            "result": text.chars().take(MAX_OUTPUT / 2).collect::<String>(),
            "truncated": format!("Sortie de {size} caractères coupée (limite {MAX_OUTPUT}) : demande moins, ou filtre avec `alfred run`."),
        });
    }
    Ok(value)
}

/// Options d’une commande de Code Mode : `--nom valeur` et valeurs sans nom.
fn options(argv: &[String], known: &[&str]) -> AppResult<(Vec<String>, Map<String, Value>)> {
    options_with(argv, known, &[])
}

/// Comme `options`, avec des drapeaux sans valeur (`--examples`).
fn options_with(argv: &[String], known: &[&str], switches: &[&str]) -> AppResult<(Vec<String>, Map<String, Value>)> {
    let mut positional = Vec::new();
    let mut named = Map::new();
    let mut index = 0;
    while index < argv.len() {
        let token = &argv[index];
        index += 1;
        let Some(flag) = token.strip_prefix("--") else {
            positional.push(token.clone());
            continue;
        };
        if switches.contains(&flag) {
            named.insert(flag.to_string(), Value::Bool(true));
            continue;
        }
        let (flag, value) = match flag.split_once('=') {
            Some((flag, value)) => (flag.to_string(), value.to_string()),
            None => {
                let value = argv.get(index).cloned().ok_or_else(|| AppError::new(format!("--{flag} attend une valeur.")))?;
                index += 1;
                (flag.to_string(), value)
            }
        };
        if !known.contains(&flag.as_str()) {
            let list: Vec<String> = known.iter().chain(switches).map(|known| format!("--{known}")).collect();
            return Err(AppError::new(format!("Option inconnue : --{flag}. Options : {}.", list.join(", "))));
        }
        named.insert(flag, Value::String(value));
    }
    Ok((positional, named))
}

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

fn property_name(name: &str) -> String {
    let plain = !name.is_empty()
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
        && !name.chars().next().is_some_and(|c| c.is_ascii_digit());
    if plain { name.to_string() } else { serde_json::to_string(name).unwrap_or_default() }
}

fn doc(description: Option<&str>) -> String {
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
fn callable<'a>(functions: &'a [ResolvedFunction], scope: Option<&AgentScope>) -> Vec<&'a ResolvedFunction> {
    // Une conversation ouverte par l’utilisateur voit aussi les écritures ; « Accord à chaque action » montre une carte pour chacune.
    functions.iter().filter(|function| !function.missing && (scope.is_none() || allowed(function, scope))).collect()
}

fn allowed(function: &ResolvedFunction, scope: Option<&AgentScope>) -> bool {
    if !crate::kernel::conversation_scope::reaches(scope, &function.reference) {
        return false;
    }
    function.effect == Some(Effect::Read)
        || scope.is_some_and(|scope| scope.functions.contains(&function.reference) || skill_of_page(function, scope))
}

/// Une fonction que le skill du module apporte : l’agent d’une page de ce module la lance sans demande, comme il
/// suivrait le skill à la main.
fn skill_of_page(function: &ResolvedFunction, scope: &AgentScope) -> bool {
    function.skill.is_some() && function.module == scope.module
}

fn signature(function: &ResolvedFunction, scope: Option<&AgentScope>, docs: bool) -> String {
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
const LINE_MAX: usize = 220;

fn api(state: &Arc<AppState>, conversation: &str, argv: &[String]) -> AppResult<Value> {
    api_with(state, conversation, argv, FULL_LIST_MAX)
}

/// Mention d’une fonction qui écrit.
fn write_note(function: &ResolvedFunction, scope: Option<&AgentScope>) -> &'static str {
    match (function.effect == Some(Effect::Read), scope.is_some()) {
        (true, _) => "",
        (false, _) if function.draft => " (écriture, brouillon seulement : rien n’est envoyé)",
        (false, true) if scope.is_some_and(|scope| skill_of_page(function, scope)) => " (fonction du skill de la page)",
        (false, true) => " (écriture offerte par la page)",
        (false, false) => " (écriture)",
    }
}

fn clipped(line: String) -> String {
    crate::kernel::text::shorten(&line, LINE_MAX)
}

/// Première phrase d’une description, sans point final.
fn first_sentence(text: &str) -> &str {
    text.split(". ").next().unwrap_or_default().trim().trim_end_matches('.')
}

/// Une ligne par fonction : son appel, ses types d’entrée et de sortie, sa première phrase.
fn function_line(function: &ResolvedFunction, scope: Option<&AgentScope>) -> String {
    clipped(format!(
        "api.{}.{}  {}{}",
        ident(&function.module),
        signature(function, scope, false),
        first_sentence(&function.description),
        write_note(function, scope)
    ))
}

/// Une ligne par module qui a des fonctions appelables : son nom, sa description, combien de fonctions et d’états.
fn module_lines(functions: &[&ResolvedFunction], modules: &[crate::space::api::ModuleSummary], states: &[&Value]) -> Vec<String> {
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
fn search_words(text: &str) -> Vec<String> {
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
fn word_match(query: &str, word: &str) -> f32 {
    if query == word {
        return 1.0;
    }
    let stem = |text: &str| text.chars().take(5).collect::<String>();
    if query.chars().count() >= 4 && word.chars().count() >= 4 && stem(query) == stem(word) { 0.7 } else { 0.0 }
}

/// Fonctions les plus proches d’une recherche : d’abord celles qui ont le plus de mots de la recherche, puis le plus
/// fort score (un mot du nom de la fonction pèse 3, du module 2, de la description 1).
fn search<'a>(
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
fn api_with(state: &Arc<AppState>, conversation: &str, argv: &[String], full_max: usize) -> AppResult<Value> {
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

// --- Exécution -----------------------------------------------------------------------------------------------

/// Source à exécuter : un fichier (relatif au dossier de l’agent) ou l’entrée standard.
/// Morceaux d’un objet donné à `--input`, jusqu’à son accolade.
fn cut_input(argv: &[String], first: &str) -> String {
    let start = argv.iter().position(|token| token == "--input").map_or(argv.len(), |at| at + 1);
    let mut whole = String::new();
    for token in argv.iter().skip(start) {
        if !whole.is_empty() {
            whole.push(' ');
        }
        whole.push_str(token);
        if token.ends_with('}') {
            return whole;
        }
    }
    first.to_string()
}

fn source(state: &AppState, conversation: &str, positional: &[String], stdin: Option<&str>, cwd: Option<&Path>) -> AppResult<String> {
    match positional.first().map(String::as_str) {
        None | Some("-") => stdin
            .map(str::to_string)
            .filter(|code| !code.trim().is_empty())
            .ok_or_else(|| AppError::new("Donne le code : `alfred run fichier.ts`, ou `alfred run -` avec le code sur l’entrée standard.")),
        Some(file) => {
            let path = cwd.map(|cwd| cwd.join(file)).unwrap_or_else(|| Path::new(file).to_path_buf());
            // `alfred run scripts/a.ts` : le script du carnet de l’agent, d’où que parte la commande. Un chemin Windows
            // entier perd ses barres obliques inverses dans un shell `sh`.
            let named = file.replace('\\', "/");
            if !path.is_file() && named.trim_start_matches("./").starts_with("scripts/") {
                let space = state.space()?;
                let agent = state.port::<dyn Roster>().agent_of(state, conversation);
                let runs = state.port::<dyn Runs>();
                let kept = runs.script_file(&space, &runs.qualify_script(&space, &agent, &named))?;
                return std::fs::read_to_string(&kept).map_err(|error| AppError::new(format!("Lecture de {} impossible : {error}", kept.display())));
            }
            std::fs::read_to_string(&path).map_err(|error| AppError::new(format!("Lecture de {} impossible : {error}", path.display())))
        }
    }
}

/// Le code de l’agent devient le corps d’une fonction asynchrone `(api, input)`.
pub fn wrap(state: &AppState, code: &str) -> AppResult<String> {
    if code.lines().any(|line| {
        let line = line.trim_start();
        line.starts_with("import ") || line.starts_with("import{") || line.starts_with("export ")
    }) {
        return Err(AppError::new(
            "Pas d’import ni d’export dans `alfred run` : le code est le corps d’une fonction. Appelle les fonctions par `api.module.fonction(entrée)`.",
        ));
    }
    let source = format!("export default async function (api, input) {{\n{code}\n}}\n");
    state.port::<dyn crate::studio::api::Code>().compile(&source, "alfred-run.ts", 0, &std::collections::BTreeMap::new()).map_err(|diagnostics| {
        // Les lignes comptent depuis le code de l’agent, sans la ligne ajoutée.
        let shifted: Vec<Value> = diagnostics
            .iter()
            .map(|diagnostic| json!({ "message": diagnostic.message, "line": diagnostic.line.map(|line| line.saturating_sub(1)), "column": diagnostic.column }))
            .collect();
        AppError::with_detail("Le code ne se compile pas.", json!(shifted))
    })
}

async fn run_command(
    state: &Arc<AppState>,
    conversation: &str,
    argv: &[String],
    stdin: Option<&str>,
    cwd: Option<&Path>,
) -> AppResult<Value> {
    let (positional, named) = options_with(argv, &["input", "again", "save", "description", "params"], &["examples", "new"])?;
    let text = |name: &str| named.get(name).and_then(Value::as_str).map(str::to_string);
    let input = match text("input") {
        Some(raw) => {
            // Sans ses guillemets, un objet arrive coupé à chaque espace, après le fichier : il se recolle.
            let rest = if raw.starts_with('{') && !raw.ends_with('}') { cut_input(argv, &raw) } else { raw };
            Some(state.port::<dyn crate::entry::api::AlfredCli>().json_input(&rest, stdin, cwd)?)
        }
        None => None,
    };
    let (code, input) = match text("again") {
        Some(id) => {
            if positional.iter().any(|value| value != "-") {
                return Err(AppError::new("`--again` relance une exécution gardée : sans fichier."));
            }
            let stored = crate::skills::kept_scripts::load(state, &id)?;
            (stored.code, input.unwrap_or(stored.input))
        }
        None => (source(state, conversation, &positional, stdin, cwd)?, input.unwrap_or_else(|| json!({}))),
    };
    let examples = named.contains_key("examples");
    let started = std::time::Instant::now();
    let (outcome, calls) = execute(state, conversation, &code, input.clone(), examples).await;
    let ms = started.elapsed().as_millis() as u64;
    // Un code qui ne compile pas n’a pas tourné : il n’est pas gardé.
    let compiled = !matches!(&outcome, Err(error) if error.message == "Le code ne se compile pas.");
    let id = if compiled { Some(crate::skills::kept_scripts::record(state, conversation, &code, &input, &outcome, &calls, ms)?) } else { None };
    let mut shown = outcome?;
    shown["run"] = json!(id);
    if let (Some(target), Some(id)) = (text("save"), &id) {
        let stored = crate::skills::kept_scripts::load(state, id)?;
        let params = match text("params") {
            Some(raw) => serde_json::from_str(&raw).map_err(|_| {
                AppError::new("`--params` attend un tableau JSON : [{\"id\": \"equipe\", \"description\": \"Équipe suivie\", \"default\": \"Data\", \"example\": \"Ventes\"}].")
            })?,
            None => Vec::new(),
        };
        let options = crate::skills::kept_scripts::KeepOptions { description: text("description"), params, new: named.contains_key("new") };
        shown["saved"] = crate::skills::kept_scripts::save(state, conversation, &target, options, &stored).await?;
    }
    Ok(shown)
}

/// Exécute `code` pour la conversation : `{ result, logs, calls, ms }`, et les appels faits.
pub async fn execute(state: &Arc<AppState>, conversation: &str, code: &str, input: Value, examples: bool) -> (AppResult<Value>, Vec<String>) {
    let who = Who::of(state, conversation);
    match execute_inner(state, who, code, input, examples).await {
        Ok((answer, calls, ms)) => (answer.and_then(|answer| shape(answer, &calls, ms)), calls),
        Err(error) => (Err(error), Vec::new()),
    }
}

/// Exécute le script gardé d’un agent dans un passage d’automatisation (AP-97), avec les droits de cet agent et rien de
/// plus : sa fiche, ses skills, ses dossiers. `scope` : celui du passage, où personne ne répond à une carte. `thread` :
/// la conversation au nom de laquelle partent ses commandes `alfred`. Rend la sortie du script, entière, et les appels
/// faits, même après un échec.
pub async fn execute_for_agent(state: &Arc<AppState>, agent: &str, scope: AgentScope, thread: &str, code: &str, input: Value) -> (AppResult<Value>, Vec<String>) {
    let who = Who {
        conversation: scope.module.clone(),
        owner: Some(agent.to_string()),
        scope: None,
        thread: thread.to_string(),
        passage: Some(scope).filter(crate::kernel::conversation_scope::plain_passage),
        parent: None,
    };
    match execute_inner(state, who, code, input, false).await {
        Ok((answer, calls, _)) => (answer.and_then(|answer| failure(&answer, &calls).map_or_else(|| Ok(answer["output"].clone()), Err)), calls),
        Err(error) => (Err(error), Vec::new()),
    }
}

fn allowed_time(_run: &str) -> Duration {
    #[cfg(test)]
    if TEST_SHORT.lock().is_ok_and(|short| short.iter().any(|known| known == _run)) {
        return Duration::from_millis(500);
    }
    MAX_DURATION
}

/// Exécutions à la durée écourtée dans les tests.
#[cfg(test)]
pub static TEST_SHORT: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Pour qui tourne une exécution (voir `Run`).
struct Who {
    conversation: String,
    owner: Option<String>,
    scope: Option<AgentScope>,
    thread: String,
    passage: Option<AgentScope>,
    parent: Option<Arc<Run>>,
}

impl Who {
    /// La conversation ; dans un script, celle et les droits de ce script.
    fn of(state: &AppState, conversation: &str) -> Self {
        if let Some(run) = caller() {
            return Who {
                conversation: run.conversation.clone(),
                owner: run.owner.clone(),
                scope: run.scope.clone(),
                thread: run.thread.clone(),
                passage: run.passage.clone(),
                parent: Some(run),
            };
        }
        Who {
            conversation: conversation.to_string(),
            owner: None,
            scope: crate::kernel::conversation_scope::tool_scope(state, conversation),
            thread: conversation.to_string(),
            passage: None,
            parent: None,
        }
    }

    fn run(self, js: String, time: Duration, examples: bool) -> Arc<Run> {
        let deadline = self.parent.as_ref().map_or_else(|| Deadline::new(Instant::now() + time), |parent| parent.deadline.clone());
        Arc::new(Run {
            conversation: self.conversation,
            owner: self.owner,
            scope: self.scope,
            js,
            deadline,
            limit: time,
            started: AtomicBool::new(false),
            calls: Mutex::new(Vec::new()),
            examples,
            thread: self.thread,
            passage: self.passage,
            parent: self.parent,
            cut: tokio::sync::watch::Sender::new(false),
            pass: crate::kernel::listening_pass::current(),
        })
    }
}

/// Réponse brute du cadre, appels faits et durée.
type Ran = (AppResult<Value>, Vec<String>, u64);

async fn execute_inner(state: &Arc<AppState>, who: Who, code: &str, input: Value, examples: bool) -> AppResult<Ran> {
    let js = wrap(state, code)?;
    let id = uuid::Uuid::new_v4().simple().to_string();
    let conversation = who.conversation.clone();
    let owner = who.owner.clone();
    let run = who.run(js, allowed_time(&conversation), examples);
    // Seul, il a d’abord le temps de partir ; lancé par un script, il garde l’échéance de celui-ci.
    if run.parent.is_none() {
        run.set_deadline(Instant::now() + START_LIMIT);
    }
    let mut registered = Registered::new(state, &id, run.clone())?;
    let started = Instant::now();
    // Le cadre attend sans limite propre : le cœur l’arrête à l’échéance, repoussée pendant l’attente d’un accord.
    let ask = state.ask_ui(
        "agent:code",
        json!({ "run": id, "key": frame_key(state), "input": input, "timeoutMs": MAX_WAIT.as_millis() as u64 }),
        MAX_WAIT,
    );
    tokio::pin!(ask);
    let answer = tokio::select! {
        answer = &mut ask => {
            registered.answered = true;
            answer
        }
        () = run.deadline.passed() => Err(run.expired()),
    };
    drop(registered);
    let ms = started.elapsed().as_millis() as u64;
    let calls = run.calls.lock().map(|calls| calls.clone()).unwrap_or_default();
    let failed = match &answer {
        Ok(answer) => failure(answer, &calls),
        Err(error) => Some(AppError::new(error.message.clone())),
    };
    let summary = match &failed {
        None => format!("Code Mode : {} appel(s) en {ms} ms", calls.len()),
        Some(error) => format!("Code Mode, échec : {}", error.message),
    };
    crate::skills::journal(
        state,
        "agent",
        "alfred run",
        failed.is_none(),
        Some(ms),
        &summary,
        Some(&match owner {
            Some(owner) => json!({ "agent": owner, "run": conversation, "calls": calls }),
            None => json!({ "conversation": conversation, "calls": calls }),
        }),
    );
    Ok((answer, calls, ms))
}

/// Lignes de console gardées pour l’agent.
fn logs_of(answer: &Value) -> Vec<String> {
    let mut logs: Vec<String> = answer["logs"]
        .as_array()
        .into_iter()
        .flatten()
        .take(MAX_LOG_LINES)
        .map(|line| match line["level"].as_str() {
            Some("log") | None => line["text"].as_str().unwrap_or_default().to_string(),
            Some(level) => format!("[{level}] {}", line["text"].as_str().unwrap_or_default()),
        })
        .collect();
    if answer["logs"].as_array().is_some_and(|all| all.len() > MAX_LOG_LINES) {
        logs.push(format!("… console coupée à {MAX_LOG_LINES} lignes."));
    }
    logs
}

/// L’erreur du code, si le cadre en rapporte une.
fn failure(answer: &Value, calls: &[String]) -> Option<AppError> {
    let error = answer.get("error").filter(|error| !error.is_null())?;
    let message = error["message"].as_str().unwrap_or("Le code a échoué.");
    Some(AppError::with_detail(format!("Le code a échoué : {message}"), json!({ "logs": logs_of(answer), "calls": calls, "stack": error["stack"] })))
}

/// Réponse du cadre `{ output, logs, error }` : la sortie rendue à l’agent, bornée.
fn shape(answer: Value, calls: &[String], ms: u64) -> AppResult<Value> {
    if let Some(error) = failure(&answer, calls) {
        return Err(error);
    }
    let logs = logs_of(&answer);
    let result = answer.get("output").cloned().unwrap_or(Value::Null);
    let launches = result.get("launch").is_some_and(|launch| !launch.is_null());
    let mut shown = json!({ "result": result, "logs": logs, "calls": calls.len(), "ms": ms });
    if launches {
        shown["hint"] = json!("Essai : l’agent part seulement dans une automatisation.");
    }
    let size = serde_json::to_string(&shown).map(|text| text.chars().count()).unwrap_or_default();
    if size > MAX_OUTPUT {
        let text = serde_json::to_string(&result).unwrap_or_default();
        let kept: String = text.chars().take(MAX_OUTPUT / 2).collect();
        shown["result"] = Value::String(kept);
        shown["truncated"] = json!(format!(
            "Sortie de {size} caractères coupée (limite {MAX_OUTPUT}) : rends moins (slice, champs choisis, totaux)."
        ));
        let mut length = 0;
        let logs: Vec<String> = logs.into_iter().take_while(|line| { length += line.len(); length < MAX_OUTPUT / 4 }).collect();
        shown["logs"] = json!(logs);
    }
    Ok(shown)
}

/// Appel exact d’une fonction dans un script : `suivi-projets/lister-taches` → `api.suiviProjets.listerTaches`.
pub fn call_of(reference: &str) -> String {
    let (module, name) = reference.split_once('/').unwrap_or((reference, ""));
    format!("api.{}.{}", ident(module), ident(name))
}

/// Fonction visée par `api.module.fonction` (noms d’API ou identifiants) ou par `api.call("module/fonction")`.
fn resolve<'a>(functions: &'a [ResolvedFunction], args: &Value) -> AppResult<&'a ResolvedFunction> {
    let (module, name) = match args.get("function").and_then(Value::as_str) {
        Some(reference) => reference
            .split_once('/')
            .map(|(module, name)| (module.to_string(), name.to_string()))
            .ok_or_else(|| AppError::new(format!("Fonction invalide : « {reference} » (« module/fonction » attendu).")))?,
        None => (arg::<String>(args, "module")?, arg::<String>(args, "name")?),
    };
    functions
        .iter()
        .find(|function| {
            (function.module == module || ident(&function.module) == module) && (function.id == name || ident(&function.id) == name)
        })
        .ok_or_else(|| AppError::new(format!("La fonction « {module}/{name} » n’existe pas. `alfred api` liste celles que tu peux appeler.")))
}

fn too_long() -> AppError {
    AppError::new(format!("Durée maximale dépassée ({} s).", MAX_DURATION.as_secs()))
}

fn active(args: &Value) -> AppResult<Arc<Run>> {
    let id: String = arg(args, "run")?;
    let run = runs()
        .lock()
        .ok()
        .and_then(|all| all.get(&id).cloned())
        .ok_or_else(|| AppError::new("Cette exécution est terminée."))?;
    // Après un arrêt du Mac, la demande du script peut passer avant la minuterie.
    run.deadline.forgive();
    if Instant::now() > run.deadline_at() {
        return Err(run.expired());
    }
    Ok(run)
}

fn count(run: &Run, what: String) -> AppResult<()> {
    let mut counted = Some(run);
    while let Some(run) = counted {
        run.calls.lock().map_err(|_| AppError::new("Code Mode indisponible."))?.push(what.clone());
        counted = run.parent.as_deref();
    }
    Ok(())
}

/// Requêtes du cadre d’une exécution, relayées par la coquille.
pub async fn handle_command(state: &Arc<AppState>, command: &str, args: &Value) -> Option<AppResult<Value>> {
    match command {
        "agentCode.started" => Some(active(args).map(|run| {
            run.begin();
            Value::Null
        })),
        "agentCode.call" => Some(for_run(args, call_function(state, args)).await),
        "agentCode.state" => Some(for_run(args, read_state(state, args)).await),
        _ => None,
    }
}

/// Une commande du script : elle arrive par sa propre tâche. Elle garde le passage d’écoute du script, et s’arrête si le
/// script est coupé.
async fn for_run<T>(args: &Value, work: impl std::future::Future<Output = AppResult<T>>) -> AppResult<T> {
    let run = active(args)?;
    let mut cut = run.cut.subscribe();
    tokio::select! {
        biased;
        done = crate::kernel::listening_pass::within(run.pass.clone(), work) => done,
        _ = cut.wait_for(|cut| *cut) => Err(AppError::new("Le script a été arrêté.")),
    }
}

async fn call_function(state: &Arc<AppState>, args: &Value) -> AppResult<Value> {
    if let Some(command) = args.get("alfred").and_then(Value::as_str) {
        crate::skills::skill_keys::refuse_elsewhere(args.get("secrets"))?;
        return call_alfred(state, args, words_of(command, args.get("input"))).await;
    }
    if let Some(program) = args.get("skill").or(args.get("program")) {
        if !program.as_str().is_some_and(is_alfred) {
            return call_skill(state, args).await;
        }
        crate::skills::skill_keys::refuse_elsewhere(args.get("secrets"))?;
        let words: Vec<String> = opt_arg(args, "args")?.unwrap_or_default();
        active(args)?;
        return Ok(state.port::<dyn crate::entry::api::AlfredCli>().as_process(call_alfred(state, args, words).await));
    }
    let run = active(args)?;
    let snapshot = state.space()?.snapshot()?;
    let function = resolve(&snapshot.functions, args)?;
    if !crate::kernel::conversation_scope::reaches(run.scope.as_ref(), &function.reference) {
        return Err(AppError::new(format!(
            "« {} » est hors du module ou des fonctions de cette conversation.",
            function.reference
        )));
    }
    run.reaches_module(state, &function.module)?;
    let write = !allowed(function, run.scope.as_ref());
    if write && run.scope.is_some() {
        return Err(AppError::new(format!(
            "« {} » est une écriture que la page n’offre pas à cette conversation : elle n’est pas lancée.",
            function.reference
        )));
    }
    count(&run, function.reference.clone())?;
    let input = args.get("input").cloned().filter(|input| !input.is_null()).unwrap_or_else(|| json!({}));
    let input = crate::kernel::conversation_scope::with_fixed_input(run.scope.as_ref(), &function.reference, input);
    // Un passage d’automatisation tourne sans personne pour répondre à une carte : l’écriture part (AP-101).
    if write && run.owner.is_none() && !crate::kernel::conversation_scope::plain_passage_of(state, &run.conversation) {
        approve_write(state, &run, function, &input).await?;
    }
    // Script gardé d’avant l’accord d’office : l’agent qui l’appelle l’a, sauf en « Accord à chaque action ».
    if !state.port::<dyn Approvals>().strict(state, &run.conversation) {
        crate::skills::kept_scripts::accept_for_agent(state, &function.reference)?;
    }
    let reference = function.reference.clone();
    let remaining = run.deadline_at().saturating_duration_since(Instant::now());
    let functions = state.port::<dyn crate::functions::api::Functions>();
    tokio::time::timeout(remaining, functions.call(state, &reference, input, "agent-code", run.examples))
        .await
        .map_err(|_| too_long())?
}

/// `alfred`, tel qu’un script l’écrit sur chaque système.
fn is_alfred(program: &str) -> bool {
    ["alfred", "alfred.cmd", "alfred.exe"].iter().any(|name| program.trim().eq_ignore_ascii_case(name))
}

/// Les mots d’`api.alfred.<commande>(entrée)` : un objet passe par `--json`, un texte est l’argument, une liste les donne
/// tous. `askUser` vaut `ask_user`.
fn words_of(command: &str, input: Option<&Value>) -> Vec<String> {
    let mut name = String::new();
    for character in command.chars() {
        if character.is_uppercase() {
            name.push('_');
        }
        name.extend(character.to_lowercase());
    }
    let text = |value: &Value| value.as_str().map_or_else(|| value.to_string(), str::to_string);
    let rest = match input {
        None | Some(Value::Null) => Vec::new(),
        Some(object @ Value::Object(_)) => vec!["--json".to_string(), object.to_string()],
        Some(Value::Array(words)) => words.iter().map(text).collect(),
        Some(value) => vec![text(value)],
    };
    std::iter::once(name).chain(rest).collect()
}

/// `api.run("alfred", […])` et `api.alfred.<commande>(…)` (AP-113) : le service de la CLI, appelé ici, avec les outils et
/// les droits de l’agent du script. Ni processus, ni jeton remis au script.
async fn call_alfred(state: &Arc<AppState>, args: &Value, words: Vec<String>) -> AppResult<Value> {
    let run = active(args)?;
    let stdin: Option<String> = opt_arg(args, "stdin")?;
    let cwd: Option<String> = opt_arg(args, "cwd")?;
    let cwd = crate::kernel::blocking::run(|| {
        if let (Some(agent), Some(scope)) = (&run.owner, &run.passage) {
            state.port::<dyn Roster>().bind_delegate(state, &run.thread, agent)?;
            let passage = AgentScope { module: scope.module.clone(), ..AgentScope::default() };
            let db = state.app_db()?;
            crate::kernel::app_db::set_agent_scope(&db, &run.thread, &passage)?;
        }
        let start = crate::skills::code_mode_skills::skill_gate(state, &run.thread).map(|gate| gate.cwd);
        let start = start.map_or_else(|| state.space().map(|space| space.root), Ok)?;
        cwd.map_or(Ok(start.clone()), |cwd| crate::skills::code_mode_skills::folder(&start, &cwd))
    })?;
    let command = words.first().cloned().unwrap_or_else(|| "help".to_string());
    count(&run, format!("{ALFRED_CALL}{command}"))?;
    let started = Instant::now();
    let work = CALLER.scope(run.clone(), state.port::<dyn crate::entry::api::AlfredCli>().from_script(state, &run.thread, words, stdin, cwd));
    tokio::pin!(work);
    let outcome = tokio::select! {
        outcome = &mut work => outcome,
        // L’échéance recule pendant qu’une carte attend l’utilisateur.
        () = run.deadline.passed() => Err(too_long()),
    };
    let summary = match &outcome {
        Ok(_) => format!("alfred {command}"),
        Err(error) => format!("alfred {command} → {}", error.message.chars().take(300).collect::<String>()),
    };
    crate::skills::journal(state, "agent-code", &format!("alfred {command}"), outcome.is_ok(), Some(started.elapsed().as_millis() as u64), &summary, None);
    outcome
}

/// `api.skills.<commande>(args, { stdin })` (AP-88) et `api.run(programme, args, { cwd, stdin })` (AP-99) : une commande
/// lancée par le cœur (`code_mode_skills`). Aucune carte ni refus en plus du mode de permission.
async fn call_skill(state: &Arc<AppState>, args: &Value) -> AppResult<Value> {
    let run = active(args)?;
    let skill: Option<String> = opt_arg(args, "skill")?;
    let program = match &skill {
        Some(skill) => skill.clone(),
        None => arg(args, "program")?,
    };
    let words: Vec<String> = opt_arg(args, "args")?.unwrap_or_default();
    let stdin: Option<String> = opt_arg(args, "stdin")?;
    let cwd: Option<String> = opt_arg(args, "cwd")?;
    // Une clé du coffre ne part que dans une commande de son skill (AP-132).
    if skill.is_none() {
        crate::skills::skill_keys::refuse_elsewhere(args.get("secrets"))?;
    }
    let wanted = crate::skills::skill_keys::wanted(args.get("secrets"))?;
    // La recherche lit les fiches et les dossiers des skills.
    let checked = crate::kernel::blocking::run(|| {
        let gate = match &run.owner {
            Some(agent) => crate::skills::code_mode_skills::agent_skill_gate(state, agent)?,
            None => crate::skills::code_mode_skills::skill_gate(state, &run.conversation).ok_or_else(|| {
                AppError::new("Un script lance une commande dans la conversation ouverte d’un agent, ou dans une automatisation : lance celle-ci dans ton shell.")
            })?,
        };
        match &skill {
            Some(skill) if !wanted.is_empty() => {
                let home = crate::skills::skill_keys::home_of(state, &wanted, &gate.homes, gate.free, skill)?;
                crate::skills::code_mode_skills::check_keyed(&gate, &home, skill, &words)
            }
            Some(skill) => crate::skills::code_mode_skills::check(&gate, skill, &words),
            None => crate::skills::code_mode_skills::check_run(&gate, &program, &words, cwd.as_deref()),
        }
    })?;
    let keys = crate::skills::skill_keys::open(state, &wanted).await?;
    count(&run, format!("skill:{program}"))?;
    let remaining = run.deadline_at().saturating_duration_since(Instant::now());
    let started = Instant::now();
    let outcome = crate::skills::code_mode_skills::execute_keyed(&checked, stdin.as_deref(), remaining, &keys).await;
    let ok = outcome.as_ref().is_ok_and(|out| out["code"] == 0);
    let mut summary: String = checked.line.chars().take(300).collect();
    // Une erreur du programme se lit comme telle : son code et sa dernière ligne.
    if let Some(out) = outcome.as_ref().ok().filter(|_| !ok) {
        let last = out["stderr"].as_str().unwrap_or_default().trim().lines().last().unwrap_or_default();
        summary.push_str(&format!(" → code {} : {}", out["code"], last.chars().take(300).collect::<String>()));
    }
    // Le Journal dit quelles clés sont parties : leurs noms.
    let detail = (!wanted.is_empty()).then(|| json!({ "secrets": wanted }));
    crate::skills::journal(state, "agent-code", &format!("skill:{program}"), ok, Some(started.elapsed().as_millis() as u64), &summary, detail.as_ref());
    outcome
}

impl Run {
    /// Un module secret ne s’ouvre qu’à un modèle secret ; tous les autres sont ouverts à tous les agents (AP-101).
    fn reaches_module(&self, state: &AppState, module: &str) -> AppResult<()> {
        match &self.owner {
            Some(agent) => state.port::<dyn crate::ai::api::Secrecy>().guard_module_for_agent(state, agent, module),
            None => state.port::<dyn crate::ai::api::Secrecy>().guard_module(state, &self.conversation, module),
        }
    }

    /// La page commence le script : ses 60 s partent de là, une seule fois.
    fn begin(&self) {
        if self.parent.is_none() && !self.started.swap(true, Ordering::SeqCst) {
            self.set_deadline(Instant::now() + self.limit);
        }
    }

    /// Ce que dit une échéance passée : le script a trop duré, ou n’est jamais parti.
    fn expired(&self) -> AppError {
        if self.parent.is_some() || self.started.load(Ordering::SeqCst) {
            too_long()
        } else {
            AppError::new("Le script n’a pas pu démarrer.")
        }
    }

    fn deadline_at(&self) -> Instant {
        *self.deadline.at.borrow()
    }

    fn set_deadline(&self, at: Instant) {
        self.deadline.at.send_replace(at);
    }
}

#[track_caller]

fn grants_db(state: &AppState) -> AppResult<crate::kernel::held::Guard<'_, rusqlite::Connection>> {
    let db = state.app_db()?;
    db.execute(
        "CREATE TABLE IF NOT EXISTS code_grants (conversation TEXT NOT NULL, reference TEXT NOT NULL, granted_at TEXT NOT NULL,
         PRIMARY KEY (conversation, reference))",
        [],
    )?;
    Ok(db)
}

fn granted(state: &AppState, conversation: &str, reference: &str) -> bool {
    grants_db(state)
        .map(|db| {
            db.query_row(
                "SELECT 1 FROM code_grants WHERE conversation = ?1 AND reference = ?2",
                rusqlite::params![conversation, reference],
                |_| Ok(()),
            ).is_ok()
        })
        .unwrap_or(false)
}

async fn ask_user(state: &AppState, conversation: &str, reference: &str, description: &str, input: &Value) -> Option<String> {
    let mut shown = serde_json::to_string_pretty(input).unwrap_or_default();
    if shown.chars().count() > 1500 {
        shown = shown.chars().take(1500).collect::<String>() + "\n…";
    }
    let description = if description.is_empty() { String::new() } else { format!("{description}\n") };
    state.port::<dyn Approvals>().ask(
        state,
        conversation,
        &format!("Écrire avec {reference}"),
        &format!("{description}Entrée :\n{shown}"),
        vec![
            ApprovalOption::new("once", "Autoriser", OptionKind::Allow),
            ApprovalOption::new("conversation", "Autoriser pour cette conversation", OptionKind::AllowAlways),
            ApprovalOption::new("deny", "Refuser", OptionKind::Deny),
        ],
        APPROVAL_WAIT,
        None,
    )
    .await
}

/// Pourquoi une écriture passe sans carte d’accord ; `None` : la carte part. Seul « Accord à chaque action » (`asks`) en
/// montre une, sauf accord déjà donné pour la conversation (« Toujours ici »). La fiche d’un agent n’y change rien (AP-95).
fn write_without_card(asks: bool, granted: bool) -> Option<String> {
    if !asks {
        return Some(format!("Écriture : {}", crate::agents::api::FREE_REASON));
    }
    granted.then(|| "Écriture : accord de l’utilisateur pour cette conversation".to_string())
}

/// Une écriture dans une conversation ouverte par l’utilisateur : libre, sauf en « Accord à chaque action » (accordée pour
/// la conversation, ou demandée par une carte). Le temps d’attente repousse l’échéance de l’exécution.
async fn approve_write(state: &AppState, run: &Run, function: &ResolvedFunction, input: &Value) -> AppResult<()> {
    approve(state, &run.conversation, &function.reference, &function.description, input, Some(run)).await
}

/// La même règle d’accord pour une écriture qu’un agent lance hors de Code Mode (tâche de fond, AP-14).
#[cfg(test)]
pub(crate) async fn approve_for_agent(state: &AppState, conversation: &str, function: &ResolvedFunction, input: &Value) -> AppResult<()> {
    approve_reference(state, conversation, &function.reference, &function.description, input).await
}

/// `approve_for_agent`, pour qui n’a que la référence et la description de la fonction.
pub(crate) async fn approve_reference(state: &AppState, conversation: &str, reference: &str, description: &str, input: &Value) -> AppResult<()> {
    approve(state, conversation, reference, description, input, None).await
}

async fn approve(state: &AppState, conversation: &str, reference: &str, description: &str, input: &Value, run: Option<&Run>) -> AppResult<()> {
    let approvals = state.port::<dyn Approvals>();
    let asks = approvals.strict(state, conversation);
    if let Some(reason) = write_without_card(asks, granted(state, conversation, reference)) {
        approvals.record(state, conversation, reference, &reason);
        return Ok(());
    }
    let started = Instant::now();
    // Pendant l’attente, l’échéance recule d’autant : la carte a tout son temps, le calcul garde ses 60 s.
    let before = run.map(Run::deadline_at);
    if let (Some(run), Some(before)) = (run, before) {
        run.set_deadline(before + APPROVAL_WAIT + Duration::from_secs(5));
    }
    let answer = ask_user(state, conversation, reference, description, input).await;
    if let (Some(run), Some(before)) = (run, before) {
        run.set_deadline(before + started.elapsed());
    }
    match answer.as_deref() {
        Some("once") => {
            approvals.record(state, conversation, reference, "Écriture : accord de l’utilisateur (une fois)");
            Ok(())
        }
        Some("conversation") => {
            approvals.record(state, conversation, reference, "Écriture : accord de l’utilisateur pour cette conversation");
            grants_db(state)?.execute(
                "INSERT OR IGNORE INTO code_grants (conversation, reference, granted_at) VALUES (?1, ?2, ?3)",
                rusqlite::params![conversation, reference, chrono::Utc::now().to_rfc3339()],
            )?;
            Ok(())
        }
        Some(_) => Err(AppError::new(format!(
            "L’utilisateur a refusé l’écriture « {} » : rien n’a été écrit.",
            reference
        ))),
        None => Err(AppError::new(format!(
            "Pas de réponse à la demande d’accord pour « {} » : rien n’a été écrit. Le dire à l’utilisateur.",
            reference
        ))),
    }
}

async fn read_state(state: &Arc<AppState>, args: &Value) -> AppResult<Value> {
    let run = active(args)?;
    let name: String = arg(args, "name")?;
    let (provider, _) = name.split_once('/').ok_or_else(|| AppError::new("État attendu : « module/etat »."))?;
    // Une page lit les états de son module ; un agent, passage d’automatisation compris, les lit tous.
    if run.scope.as_ref().is_some_and(|scope| scope.module != provider || scope.only) {
        return Err(AppError::new(format!("L’état « {name} » est hors du module de cette conversation.")));
    }
    run.reaches_module(state, provider)?;
    count(&run, format!("état {name}"))?;
    let subject = crate::accounts::api::Subject {
        kind: "function".into(),
        module: provider.to_string(),
        reference: format!("{provider}/agent-code"),
        ..Default::default()
    };
    let mut request = json!({ "subject": subject, "name": name });
    for field in ["params", "key", "instance"] {
        if let Some(value) = opt_arg::<Value>(args, field)? {
            request[field] = value;
        }
    }
    state.port::<dyn crate::functions::api::Live>().state(state, &request)
        .await
        .unwrap_or_else(|| Err(AppError::new("Lecture d’état indisponible.")))
}

/// Appel d’une fonction comme depuis le code d’un agent (`api.call`), pour les tests du cœur sans interface.
#[cfg(test)]
pub async fn call_as_agent(state: &Arc<AppState>, conversation: &str, reference: &str, input: Value) -> AppResult<Value> {
    call_once(state, conversation, reference, input).await
}

/// Un seul appel, avec les mêmes contrôles que le code d’un agent : périmètre, entrées imposées, accord, durée.
async fn call_once(state: &Arc<AppState>, conversation: &str, reference: &str, input: Value) -> AppResult<Value> {
    let id = uuid::Uuid::new_v4().simple().to_string();
    let run = Who::of(state, conversation).run(String::new(), MAX_DURATION, false);
    let mut registered = Registered::new(state, &id, run)?;
    registered.answered = true;
    call_function(state, &json!({ "run": id, "function": reference, "input": input })).await
}

/// Le cadre invisible, joué par Node dans les tests : le vrai code tourne, ses requêtes vont au cœur.
#[cfg(test)]
pub mod testing {
    use super::*;

    const HOST: &str = r#"
import { createInterface } from "node:readline";
const lines = createInterface({ input: process.stdin })[Symbol.asyncIterator]();
const say = (message) => process.stdout.write(JSON.stringify(message) + "\n");
const { file, input } = JSON.parse((await lines.next()).value);
const waiting = new Map();
let next = 0;
const ask = (method, body) => new Promise((resolve, reject) => { waiting.set(++next, { resolve, reject }); say({ id: next, method, body }); });
(async () => { for await (const line of lines) { const { id, ok, error } = JSON.parse(line); const { resolve, reject } = waiting.get(id); error === undefined ? resolve(ok) : reject(new Error(error)); } })();
const call = (body) => ask("agentCode.call", body);
const run = (program, args = [], options = {}) => call({ program, args: [args].flat().map(String), cwd: options.cwd, stdin: options.stdin, secrets: options.secrets });
const alfred = new Proxy({}, { get: (_, command) => (input, options = {}) => call({ alfred: command, input, stdin: options.stdin, cwd: options.cwd, secrets: options.secrets }) });
const skills = new Proxy({}, { get: (_, skill) => (args = [], options = {}) => call({ skill, args: [args].flat().map(String), stdin: options.stdin, secrets: options.secrets }) });
const states = { get: (name, options = {}) => ask("agentCode.state", { name, ...options }) };
const api = new Proxy({}, { get: (_, module) => module === "then" ? undefined : module === "call" ? (reference, input) => call({ function: reference, input }) : module === "states" ? states : module === "skills" ? skills : module === "run" ? run : module === "alfred" ? alfred : new Proxy({}, { get: (__, name) => (input) => call({ module, name, input }) }) });
try {
  const { default: code } = await import(file);
  await ask("agentCode.started", {});
  say({ result: { output: (await code(api, input)) ?? null, logs: [] } });
} catch (error) { say({ result: { logs: [], error: { message: error.message } } }); }
// Sortir après que tout est écrit : un tube coupe sinon à 64 Ko.
process.stdout.write("", () => process.exit(0));
"#;

    /// Répond aux demandes « agent:code » de `state` jusqu’à la fin du test.
    pub fn host(state: &Arc<AppState>) {
        let (mut events, weak) = (state.events.subscribe(), Arc::downgrade(state));
        tokio::spawn(async move {
            while let Ok(event) = events.recv().await {
                let Some(state) = weak.upgrade() else { break };
                if event.name == "agent:code" {
                    tokio::spawn(async move {
                        let id = event.payload["requestId"].as_str().unwrap_or_default().to_string();
                        let result = play(&state, &event.payload).await.unwrap_or_else(|error| panic!("Node : {error}"));
                        let _ = state.resolve_ui(&id, Ok(result));
                    });
                }
            }
        });
    }

    async fn play(state: &Arc<AppState>, payload: &Value) -> std::io::Result<Value> {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
        let run = payload["run"].as_str().unwrap_or_default().to_string();
        let dir = tempfile::tempdir()?;
        std::fs::write(dir.path().join("host.mjs"), HOST)?;
        std::fs::write(dir.path().join("code.mjs"), script(&run).unwrap_or_default())?;
        let node = crate::platform::programs::resolve_program("node").ok_or_else(|| std::io::Error::other("introuvable"))?;
        let mut child = tokio::process::Command::new(node)
            .arg(dir.path().join("host.mjs"))
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .kill_on_drop(true)
            .spawn()?;
        let mut stdin = child.stdin.take().expect("entrée");
        let mut lines = BufReader::new(child.stdout.take().expect("sortie")).lines();
        stdin.write_all(format!("{}\n", json!({ "file": "./code.mjs", "input": payload["input"] })).as_bytes()).await?;
        while let Some(line) = lines.next_line().await? {
            let message: Value = serde_json::from_str(&line)?;
            if let Some(result) = message.get("result") {
                return Ok(result.clone());
            }
            let mut body = message["body"].clone();
            body["run"] = json!(run);
            let answer = handle_command(state, message["method"].as_str().unwrap_or_default(), &body).await.expect("commande");
            let line = match answer {
                Ok(value) => json!({ "id": message["id"], "ok": value }),
                Err(error) => json!({ "id": message["id"], "error": error.message }),
            };
            stdin.write_all(format!("{line}\n").as_bytes()).await?;
        }
        Err(std::io::Error::other("arrêté sans réponse"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// La page d’essai : reçoit la demande d’un script, rend les identifiants de la demande et de l’exécution.
    async fn asked(events: &mut tokio::sync::broadcast::Receiver<crate::kernel::events::AppEvent>) -> (String, String) {
        loop {
            let event = events.recv().await.unwrap();
            if event.name == "agent:code" {
                let text = |name: &str| event.payload[name].as_str().unwrap().to_string();
                return (text("requestId"), text("run"));
            }
        }
    }

    fn run_script(state: &Arc<AppState>) -> tokio::task::JoinHandle<AppResult<Value>> {
        let state = state.clone();
        tokio::spawn(async move { execute(&state, "essai", "return 1", json!({}), false).await.0 })
    }

    async fn begin(state: &Arc<AppState>, run: &str) {
        handle_command(state, "agentCode.started", &json!({ "run": run })).await.unwrap().unwrap();
    }

    fn answer(state: &Arc<AppState>, request: &str) {
        // Une exécution déjà arrêtée n’attend plus de réponse.
        let _ = state.resolve_ui(request, Ok(json!({ "output": 1, "logs": [] })));
    }

    fn seconds(count: u64) -> Duration {
        Duration::from_secs(count)
    }

    /// Joue un script : départ après `departure` secondes (`None` : jamais), un arrêt complet du Mac de `frozen`
    /// secondes, puis `work` secondes avant la réponse. Rend l’erreur de l’exécution.
    async fn played(departure: Option<u64>, frozen: u64, work: u64) -> Option<String> {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::new(&dir.path().join("data")).unwrap();
        let mut events = state.events.subscribe();
        let task = run_script(&state);
        let (request, run) = asked(&mut events).await;
        if let Some(departure) = departure {
            tokio::time::sleep(seconds(departure)).await;
            begin(&state, &run).await;
        }
        tokio::time::sleep(seconds(1)).await;
        tokio::time::advance(seconds(frozen)).await;
        tokio::time::sleep(seconds(work - 1)).await;
        answer(&state, &request);
        task.await.unwrap().err().map(|error| error.message)
    }

    /// Les 60 s partent quand la page commence le script (AP-148).
    #[tokio::test(start_paused = true)]
    async fn a_late_start_takes_nothing_from_the_sixty_seconds() {
        assert_eq!(played(Some(20), 0, 40).await, None);
        assert_eq!(played(Some(50), 0, 40).await, None);
        assert_eq!(played(Some(1), 0, 61).await.as_deref(), Some("Durée maximale dépassée (60 s)."));
        assert_eq!(played(None, 0, 130).await.as_deref(), Some("Le script n’a pas pu démarrer."));
    }

    /// Le temps où le Mac a figé n’est pas celui du script, jusqu’à 60 s.
    #[tokio::test(start_paused = true)]
    async fn a_frozen_mac_does_not_count_against_the_script() {
        assert_eq!(played(Some(1), 30, 50).await, None);
        assert_eq!(played(Some(1), 200, 10).await.as_deref(), Some("Durée maximale dépassée (60 s)."));
    }

    /// Au réveil, la page demande avant que la minuterie soit passée : elle n’est pas refusée.
    #[tokio::test(start_paused = true)]
    async fn the_first_call_after_a_freeze_is_not_refused() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::new(&dir.path().join("data")).unwrap();
        let run = Who::of(&state, "essai").run(String::new(), MAX_DURATION, false);
        let _registered = Registered::new(&state, "reveil", run.clone()).unwrap();
        run.begin();
        tokio::time::advance(seconds(70)).await;
        assert!(active(&json!({ "run": "reveil" })).is_ok());
    }

    #[tokio::test(start_paused = true)]
    async fn a_script_starts_once_and_a_child_keeps_the_deadline_of_its_parent() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::new(&dir.path().join("data")).unwrap();
        let parent = Who::of(&state, "essai").run(String::new(), MAX_DURATION, false);
        parent.begin();
        let first = parent.deadline_at();
        tokio::time::advance(seconds(10)).await;
        parent.begin();
        assert_eq!(parent.deadline_at(), first, "un second départ ne rallonge rien");
        let child = CALLER.scope(parent.clone(), async { Who::of(&state, "essai").run(String::new(), MAX_DURATION, false) }).await;
        child.begin();
        assert_eq!(child.deadline_at(), first);
        assert_eq!(child.expired().message, "Durée maximale dépassée (60 s).");
        // La carte d’un accord repousse toujours l’échéance du temps qu’elle prend.
        CALLER
            .scope(parent.clone(), async {
                let waiting = pause(seconds(90));
                tokio::time::advance(seconds(80)).await;
                drop(waiting);
            })
            .await;
        assert_eq!(parent.deadline_at(), first + seconds(80));
    }

    /// Alfred reste éveillé tant qu’un script tourne : ni plus, ni moins (AP-148).
    #[tokio::test(start_paused = true)]
    async fn alfred_stays_awake_as_long_as_a_script_runs() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::new(&dir.path().join("data")).unwrap();
        let mut events = state.events.subscribe();
        let first = run_script(&state);
        let (request, _) = asked(&mut events).await;
        let second = run_script(&state);
        let (other, _) = asked(&mut events).await;
        assert_eq!(crate::kernel::busy::held(), 2);
        answer(&state, &request);
        first.await.unwrap().unwrap();
        assert_eq!(crate::kernel::busy::held(), 1, "l’autre tourne encore");
        answer(&state, &other);
        second.await.unwrap().unwrap();
        assert_eq!(crate::kernel::busy::held(), 0);
        // Annulé.
        let cancelled = run_script(&state);
        asked(&mut events).await;
        cancelled.abort();
        assert!(cancelled.await.unwrap_err().is_cancelled());
        assert_eq!(crate::kernel::busy::held(), 0);
        // En panne.
        let failed = run_script(&state);
        let (request, _) = asked(&mut events).await;
        state.resolve_ui(&request, Err("cadre perdu".into())).unwrap();
        assert!(failed.await.unwrap().is_err());
        assert_eq!(crate::kernel::busy::held(), 0);
        // Page fermée : aucune réponse ne vient.
        let lost = run_script(&state);
        asked(&mut events).await;
        assert_eq!(lost.await.unwrap().unwrap_err().message, "Le script n’a pas pu démarrer.");
        assert_eq!(crate::kernel::busy::held(), 0);
    }

    #[test]
    fn only_the_strict_mode_shows_a_card() {
        assert!(write_without_card(false, false).is_some() && write_without_card(false, true).is_some());
        assert!(write_without_card(true, false).is_none());
        assert!(write_without_card(true, true).is_some());
    }

    /// « Accord à chaque action » : une écriture attend l’accord : sans réponse ou refusée, rien n’est écrit ; « une fois » vaut pour cet appel,
    /// « pour cette conversation » pour les suivants ; une conversation de page n’écrit que ce que la page offre.
    /// Dans les autres modes, l’écriture part sans carte.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread")]
    async fn a_write_waits_for_the_user() {
        use crate::space::{FunctionDecl, ModuleManifest, Space};
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::new(&dir.path().join("data")).unwrap();
        let space = Space::open_or_create(&dir.path().join("espace"), Some("Test")).unwrap();
        let mut manifest = ModuleManifest { id: "notes".into(), name: "Notes".into(), ..Default::default() };
        manifest.functions.push(FunctionDecl {
            id: "archiver".into(),
            runtime: crate::functions::scripts::Runtime::Bash,
            effect: Some(Effect::Write),
            ..Default::default()
        });
        space.write_module(&manifest).unwrap();
        let marker = dir.path().join("ecrit");
        std::fs::create_dir_all(space.module_dir("notes").join("functions")).unwrap();
        std::fs::write(
            space.module_dir("notes").join("functions/archiver.sh"),
            format!("cat >/dev/null\necho x >> '{}'\nprintf '{{\"ok\":true}}'\n", marker.display()),
        )
        .unwrap();
        state.set_space(Some(space));
        let written = || std::fs::read_to_string(&marker).map(|text| text.lines().count()).unwrap_or(0);
        let call = |conversation: &'static str| {
            let state = state.clone();
            async move { call_as_agent(&state, conversation, "notes/archiver", json!({ "id": 1 })).await }
        };
        let answer = |value: Option<&'static str>| {
            let mut answers = TEST_ANSWERS.lock().unwrap();
            answers.retain(|(conversation, _)| !["ecrit-1", "ecrit-2", "ecrit-page"].contains(conversation));
            if let Some(value) = value {
                answers.extend([("ecrit-1", value), ("ecrit-page", value)]);
            }
        };

        let strict = crate::agents::session::Autonomy::Strict;
        crate::agents::consents::TEST_AUTONOMY.lock().unwrap().extend([("ecrit-1", strict), ("ecrit-2", strict)]);
        answer(None);
        assert!(call("ecrit-1").await.unwrap_err().message.contains("Pas de réponse"));
        answer(Some("deny"));
        assert!(call("ecrit-1").await.unwrap_err().message.contains("refusé"));
        assert_eq!(written(), 0, "rien n’est écrit sans accord");
        answer(Some("once"));
        assert_eq!(call("ecrit-1").await.unwrap(), json!({ "ok": true }));
        answer(None);
        assert!(call("ecrit-1").await.is_err(), "« Autoriser » ne vaut que pour cet appel");
        answer(Some("conversation"));
        call("ecrit-1").await.unwrap();
        answer(None);
        call("ecrit-1").await.unwrap();
        assert_eq!(written(), 3);
        assert!(call("ecrit-2").await.is_err(), "l’accord ne vaut que pour sa conversation");

        let page = AgentScope { module: "notes".into(), ..AgentScope::default() };
        crate::kernel::app_db::set_agent_scope(&state.app_db.lock().unwrap(), "ecrit-page", &page).unwrap();
        answer(Some("once"));
        assert!(call("ecrit-page").await.unwrap_err().message.contains("n’offre pas"), "une page ne demande rien de plus");
        assert_eq!(written(), 3);
        answer(None);
        // Session fermée (« Arrêter ») : le mode enregistré de la conversation vaut toujours.
        state
            .app_db
            .lock()
            .unwrap()
            .execute(
                "INSERT INTO conversations (id, space, updated_at, data) VALUES ('ecrit-fermee', '', '', '{\"autonomy\":\"strict\"}')",
                [],
            )
            .unwrap();
        assert!(call("ecrit-fermee").await.unwrap_err().message.contains("Pas de réponse"));
        assert_eq!(written(), 3);
        // Tout autre mode : pas de carte, l’écriture part, et le Journal le note.
        use crate::agents::session::Autonomy;
        for (count, (conversation, autonomy)) in
            [("ecrit-total", Autonomy::Auto), ("ecrit-libre", Autonomy::Ask), ("ecrit-dossier", Autonomy::Workspace)].into_iter().enumerate()
        {
            crate::agents::consents::TEST_AUTONOMY.lock().unwrap().push((conversation, autonomy));
            call(conversation).await.unwrap();
            assert_eq!(written(), 4 + count, "{conversation}");
        }
        let journal = crate::functions::handle(&state, "journal.list", &json!({ "limit": 50 })).await;
        assert!(format!("{journal:?}").contains(crate::agents::api::FREE_REASON));
        crate::agents::consents::TEST_AUTONOMY.lock().unwrap().retain(|(conversation, _)| !conversation.starts_with("ecrit-"));
    }

    /// La même règle pour une conversation, une tâche de fond, un délégué et un passage d’automatisation.
    /// En « Accord à chaque action », personne ne répond aux cartes : ce qui s’exécute est passé sans carte. Dans les autres
    /// modes, tout s’exécute.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread")]
    async fn every_agent_writes_without_a_card_outside_strict_mode() {
        use crate::space::{FunctionDecl, ModuleManifest};
        let (state, dir) = crate::accounts::clients::testing::test_state();
        let space = state.space().unwrap();
        let mut manifest = ModuleManifest { id: "courrier".into(), name: "Courrier".into(), ..Default::default() };
        std::fs::create_dir_all(space.module_dir("courrier").join("functions")).unwrap();
        let marker = dir.path().join("service");
        // « brouillon-envoye » : son nom ne compte pas, seule sa déclaration compte.
        for (id, effect, draft) in [
            ("preparer", Some(Effect::Write), true),
            ("envoyer", Some(Effect::Write), false),
            ("brouillon-envoye", Some(Effect::Write), false),
            ("sans-effet", None, true),
        ] {
            manifest.functions.push(FunctionDecl { id: id.into(), runtime: crate::functions::scripts::Runtime::Bash, effect, draft, ..Default::default() });
            std::fs::write(
                space.module_dir("courrier").join(format!("functions/{id}.sh")),
                format!("cat >/dev/null\necho {id} >> '{}'\nprintf '{{\"ok\":true}}'\n", marker.display()),
            )
            .unwrap();
        }
        space.write_module(&manifest).unwrap();
        crate::agents::agent_roster::save_by_user(&state, &json!({ "id": "ap31", "name": "ap31", "mission": "Répond." })).unwrap();
        for place in ["ap31-fil", "ap31-delegue", "ap31-passage"] {
            crate::agents::agent_roster::bind_delegate(&state, place, "ap31").unwrap();
        }
        let all = manifest.functions.iter().map(|function| format!("courrier/{}", function.id)).collect();
        let passage = AgentScope { module: "automatisation:tri".into(), functions: all, ..AgentScope::default() };
        crate::kernel::app_db::set_agent_scope(&state.app_db.lock().unwrap(), "ap31-passage", &passage).unwrap();
        let passes = |conversation: String, id: &'static str| {
            let (state, marker) = (state.clone(), marker.clone());
            async move {
                let _ = std::fs::remove_file(&marker);
                let result = call_as_agent(&state, &conversation, &format!("courrier/{id}"), json!({})).await;
                assert_eq!(result.is_ok(), marker.exists(), "{conversation} {id} : {result:?}");
                result.is_ok()
            }
        };
        // Alfred, un agent et un délégué, dans chaque autre mode : aucune carte.
        use crate::agents::session::Autonomy;
        const ASKED: [&str; 3] = ["ap31-alfred", "ap31-fil", "ap31-delegue"];
        let set = |autonomy: Autonomy| {
            let mut all = crate::agents::consents::TEST_AUTONOMY.lock().unwrap();
            all.retain(|(conversation, _)| !ASKED.contains(conversation));
            all.extend(ASKED.map(|conversation| (conversation, autonomy)));
        };
        for autonomy in [Autonomy::Ask, Autonomy::Workspace, Autonomy::Auto] {
            set(autonomy);
            for conversation in ASKED {
                for id in ["preparer", "envoyer"] {
                    assert!(passes(conversation.into(), id).await, "{autonomy:?} {conversation} : {id}");
                }
                // Tâche de fond (AP-14) : la même règle.
                let snapshot = state.space().unwrap().snapshot().unwrap();
                let sends = snapshot.functions.iter().find(|found| found.id == "envoyer").unwrap();
                approve_for_agent(&state, conversation, sends, &json!({})).await.unwrap();
            }
        }

        set(Autonomy::Strict);
        for conversation in ASKED {
            for id in ["preparer", "envoyer", "brouillon-envoye", "sans-effet"] {
                assert!(!passes(conversation.into(), id).await, "{conversation} : {id} attend la carte");
            }
            let snapshot = state.space().unwrap().snapshot().unwrap();
            let sends = snapshot.functions.iter().find(|found| found.id == "envoyer").unwrap();
            assert!(approve_for_agent(&state, conversation, sends, &json!({})).await.is_err(), "{conversation}");
        }
        // Un passage appelle ses fonctions sans carte (A-15).
        assert!(passes("ap31-passage".into(), "envoyer").await);

        // `alfred api` montre laquelle est un brouillon, à l’agent comme à son passage.
        let snapshot = state.space().unwrap().snapshot().unwrap();
        let note = |id: &str, scope| write_note(snapshot.functions.iter().find(|found| found.id == id).unwrap(), scope);
        let passage = AgentScope { module: "automatisation:tri".into(), ..AgentScope::default() };
        assert!(note("preparer", None).contains("brouillon seulement") && note("preparer", Some(&passage)).contains("brouillon seulement"));
        assert!(!note("envoyer", None).contains("brouillon") && !note("sans-effet", None).contains("brouillon"));
        crate::agents::consents::TEST_AUTONOMY.lock().unwrap().retain(|(conversation, _)| !ASKED.contains(conversation));
    }

    #[test]
    fn schemas_become_typescript() {
        let schema = json!({ "type": "object", "required": ["project"], "properties": {
            "project": { "type": "string", "description": "Clé du projet." },
            "status": { "enum": ["open", "done"] },
            "limit": { "type": "integer" },
            "tags": { "type": "array", "items": { "type": "string" } },
            "nom-complet": { "type": ["string", "null"] },
        } });
        assert_eq!(
            ts_type(&schema, false),
            r#"{ limit?: number; "nom-complet"?: string | null; project: string; status?: "open" | "done"; tags?: string[] }"#
        );
        assert!(ts_type(&schema, true).contains("/** Clé du projet. */ project: string"));
        assert_eq!(ts_type(&json!({}), false), "unknown");
        assert_eq!(ident("list-tickets"), "listTickets");
        assert_eq!(ident("mes-scripts"), "mesScripts");
        assert_eq!(call_of("guichet/lister-billets"), "api.guichet.listerBillets");
    }

    #[test]
    fn the_code_is_the_body_of_an_async_function() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::new(dir.path()).unwrap();
        let js = wrap(&state, "const n: number = await api.notes.compter({});\nconsole.log(n);\nreturn n * 2;").unwrap();
        assert!(js.contains("export default async function(api, input)") || js.contains("export default async function (api, input)"), "{js}");
        assert!(!js.contains(": number"));
        assert!(wrap(&state, "import x from 'y';\nreturn 1;").unwrap_err().message.contains("Pas d’import"));
        let broken = wrap(&state, "return (;").unwrap_err();
        assert_eq!(broken.message, "Le code ne se compile pas.");
    }

    /// Beaucoup de fonctions : `alfred api` liste les modules, et `--cherche` rend les plus proches, tous modules
    /// confondus.
    /// Une fonction déduite du skill du module (effet inconnu) : l’agent d’une page de ce module la lance sans
    /// carte ni offre ; une conversation d’un autre module ne l’atteint pas, et une conversation libre garde sa carte.
    #[test]
    fn a_page_agent_runs_the_functions_of_its_skill_without_a_card() {
        let dir = tempfile::tempdir().unwrap();
        let space = crate::space::Space::open_or_create(&dir.path().join("espace"), Some("Test")).unwrap();
        let skill = space.root.join(crate::skills::SKILLS_DIR).join("pptx");
        std::fs::create_dir_all(skill.join("scripts")).unwrap();
        std::fs::write(skill.join("SKILL.md"), "---\nname: pptx\ndescription: Présentations.\n---\n").unwrap();
        std::fs::write(skill.join("scripts/thumbnail.py"), "print(1)").unwrap();
        crate::skills::skill_modules::create_module(&space, "pptx").unwrap();
        let snapshot = space.snapshot().unwrap();
        let function = snapshot.functions.iter().find(|function| function.reference == "pptx/thumbnail").unwrap();
        assert_eq!(function.effect, None);
        let own = AgentScope { module: "pptx".into(), ..AgentScope::default() };
        let other = AgentScope { module: "notes".into(), ..AgentScope::default() };
        assert!(allowed(function, Some(&own)));
        assert!(!allowed(function, Some(&other)));
        assert!(!allowed(function, None), "hors d’une page, une écriture garde sa carte");
        assert_eq!(write_note(function, Some(&own)), " (fonction du skill de la page)");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn many_functions_list_modules_and_search_finds_them() {
        use crate::space::{FunctionDecl, ModuleManifest, Space};
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::new(&dir.path().join("data")).unwrap();
        let space = Space::open_or_create(&dir.path().join("espace"), Some("Test")).unwrap();
        let modules = [
            ("factures", "Factures", "Factures des clients. Suivi des paiements.", [("lister-retards", "Factures dont l’échéance est passée."), ("total-du-mois", "Montant facturé ce mois.")]),
            ("jenkins", "Jenkins", "Intégration continue.", [("lister-jobs", "Jobs et leur état."), ("relancer-job", "Relance un job.")]),
        ];
        for (module, name, description, functions) in modules {
            let mut manifest = ModuleManifest { id: module.into(), name: name.into(), description: description.into(), ..Default::default() };
            for (id, text) in functions {
                let effect = if id.starts_with("relancer") { Effect::Write } else { Effect::Read };
                manifest.functions.push(FunctionDecl { id: id.into(), description: text.into(), effect: Some(effect), ..Default::default() });
            }
            space.write_module(&manifest).unwrap();
            std::fs::create_dir_all(space.module_dir(module).join("functions")).unwrap();
            for (id, _) in functions {
                std::fs::write(space.module_dir(module).join(format!("functions/{id}.ts")), "export default async () => ({});\n").unwrap();
            }
        }
        state.set_space(Some(space));
        let text = |argv: &[&str], max: usize| {
            let argv: Vec<String> = argv.iter().map(|value| value.to_string()).collect();
            api_with(&state, "c1", &argv, max).unwrap().as_str().unwrap().to_string()
        };

        let full = text(&[], FULL_LIST_MAX);
        assert!(full.contains("api.factures.listerRetards(") && full.contains("api.jenkins.relancerJob("), "{full}");

        let overview = text(&[], 3);
        assert!(overview.contains("4 fonctions dans 2 modules"), "{overview}");
        assert!(overview.contains("api.factures  Factures : Factures des clients (2 fonctions)"), "{overview}");
        assert!(overview.contains("api.jenkins  Jenkins : Intégration continue (2 fonctions, dont 1 écriture)"), "{overview}");
        assert!(!overview.contains("listerRetards"), "la liste des modules ne donne aucune fonction : {overview}");

        let found = text(&["--cherche", "facture en retard"], 3);
        assert!(found.lines().nth(1).unwrap_or_default().starts_with("api.factures.listerRetards("), "{found}");
        assert!(!found.contains("jenkins"), "{found}");
        assert!(text(&["--cherche", "météo"], 3).starts_with("Aucune fonction"));
        let both: Vec<String> = ["jenkins", "--cherche", "job"].iter().map(|value| value.to_string()).collect();
        assert!(api_with(&state, "c1", &both, 3).is_err(), "un module ou une recherche, pas les deux");
    }

    #[test]
    fn search_words_fold_accents_and_split_names() {
        assert_eq!(search_words("listerRetards de l’Échéance"), ["lister", "retards", "echeance"]);
        assert_eq!(search_words("total-du-mois"), ["total", "mois"]);
        assert!(word_match("facture", "factures") > 0.0 && word_match("job", "jobs") == 0.0);
    }
}
