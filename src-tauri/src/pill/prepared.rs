//! L’action préparée (AP-111) : l’agent joint à sa proposition (`ask_user`) de quoi la faire, et Alfred la lance dès
//! l’accord, sans tour d’agent. Deux formes, à la place de rien de neuf : une commande, lancée comme `api.run` de Code Mode
//! (`code_mode_skills.rs`), ou un script gardé de l’agent (`scripts/<nom>.ts`, `agent_scripts.rs`).
//!
//! - **Droits** : ceux de l’agent, ni plus ni moins. Sa session ouverte, sinon sa fiche, relus au lancement.
//! - **Ce qui part est ce qui est montré** : `{{body}}`, `{{bodyFile}}` et `{{<champ>}}` sont remplacés par le contenu affiché ;
//!   un script le reçoit dans `input.shown`. Alfred compare la commande à ce qui est montré (`shown.rs`) : au moindre écart
//!   (corps, destinataire, copie, objet, pièce jointe, numéro), elle n’est pas gardée. La question est posée quand même, et
//!   l’agent agit après l’accord.
//! - **Une seule fois** : le lancement s’inscrit dans la base d’Alfred avant de partir. Un double accord, un rechargement ou
//!   une relance d’Alfred ne le refait jamais. Un lancement coupé reste « parti, sans réponse » : l’agent vérifie.
//! - **Échec** : dit en clair, jamais « envoyé » ; l’agent reçoit l’accord avec l’erreur et reprend la main.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::questions::{Answer, Question, Show};
use super::shown::{self, Seen};
use crate::agents::api::Sessions;
use crate::skills::api::SkillCommands;
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::state::AppState;

/// Lancements déjà faits, dans la base d’Alfred : `{ <question>: { state, at } }`.
const SETTING: &str = "pill.prepared";
/// Lancements gardés : une question répondue ne revient plus.
const KEPT: usize = 300;
/// Durée maximale d’une action. Au-delà, on ne sait pas si elle a eu lieu : l’agent vérifie.
const MAX_DURATION: Duration = Duration::from_secs(60);
/// Erreur gardée pour l’agent, en caractères.
const MAX_ERROR: usize = 1_500;

/// Une action prête à partir.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Prepared {
    /// Programme et arguments, sans shell.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub command: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stdin: Option<String>,
    /// Script gardé, « <agent>/scripts/<nom>.ts ».
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub script: Option<String>,
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub input: Value,
    /// Le script tel qu’il était à la proposition : c’est lui que l’accord lance.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
}

/// Les actions préparées d’une question, par réponse, et l’agent qui les a préparées.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    /// La conversation où elle a été posée : ses droits, tant que sa session est ouverte.
    pub conversation: String,
    pub agent: String,
    pub runs: BTreeMap<String, Prepared>,
}

/// La réponse qui lance l’action `key`.
fn key_of(answer: &Answer) -> Option<String> {
    match answer {
        Answer::Approve(id) => Some(format!("item:{id}")),
        Answer::Action { id, .. } => Some(format!("action:{id}")),
        Answer::Choice(id) => Some(format!("choice:{id}")),
        _ => None,
    }
}

/// L’action préparée pour cette réponse.
pub fn of(question: &Question, answer: &Answer) -> Option<Prepared> {
    question.plan.as_ref()?.runs.get(&key_of(answer)?).cloned()
}

fn problem(detail: impl Into<String>) -> AppError {
    AppError::new(detail.into())
}

/// `run` d’une action, d’un bouton ou d’un choix.
fn read(value: &Value) -> AppResult<Prepared> {
    let shape = "`run` est `{ command: [programme, argument…], stdin? }` ou `{ script: \"scripts/<nom>.ts\", input? }`.";
    let command = match &value["command"] {
        Value::Null => Vec::new(),
        Value::Array(words) => words.iter().map(|word| word.as_str().map(str::to_string)).collect::<Option<Vec<_>>>().ok_or_else(|| problem(shape))?,
        _ => return Err(problem(shape)),
    };
    let text = |key: &str| value[key].as_str().map(str::to_string);
    let prepared = Prepared { command, stdin: text("stdin"), script: text("script").map(|script| script.trim().to_string()), input: value["input"].clone(), code: None };
    match (prepared.command.first(), &prepared.script) {
        (Some(program), None) if !program.trim().is_empty() => Ok(prepared),
        (None, Some(script)) if !script.is_empty() => Ok(prepared),
        _ => Err(problem(shape)),
    }
}

/// Remplace les repères par ce qui est montré. `file` : le fichier du corps, s’il est demandé. Un repère inconnu est une
/// erreur : rien ne part avec des accolades.
fn filled(text: &str, show: Option<&Show>, file: &str) -> AppResult<String> {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        let Some(end) = rest[start..].find("}}").map(|end| start + end) else { break };
        let name = rest[start + 2..end].trim();
        let value = match (name, show) {
            ("body", Some(show)) => Some(show.body.as_str()),
            ("bodyFile", Some(_)) => Some(file),
            (_, Some(show)) => show.fields.iter().find(|field| field.label.trim_end_matches([' ', ':']).eq_ignore_ascii_case(name)).map(|field| field.value.as_str()),
            (_, None) => None,
        };
        let Some(value) = value else {
            return Err(problem(format!("Le repère « {{{{{name}}}}} » de `run` ne désigne rien de montré : `{{{{body}}}}`, `{{{{bodyFile}}}}` ou le libellé d’un champ de `show.fields`.")));
        };
        out.push_str(&rest[..start]);
        out.push_str(value);
        rest = &rest[end + 2..];
    }
    out.push_str(rest);
    Ok(out)
}

/// La commande telle qu’elle partira.
struct Line {
    program: String,
    args: Vec<String>,
    stdin: Option<String>,
}

fn line(prepared: &Prepared, show: Option<&Show>, file: &str) -> AppResult<Line> {
    let mut words = prepared.command.iter().map(|word| filled(word, show, file)).collect::<AppResult<Vec<_>>>()?;
    if words.is_empty() {
        return Err(problem("La commande de `run` est vide."));
    }
    let program = words.remove(0);
    Ok(Line { program, args: words, stdin: prepared.stdin.as_deref().map(|text| filled(text, show, file)).transpose()? })
}

fn names_body_file(prepared: &Prepared) -> bool {
    prepared.command.iter().chain(&prepared.stdin).any(|word| word.replace(' ', "").contains("{{bodyFile}}"))
}

/// Le bouton ou le choix `key`, tel que l’utilisateur le lit.
fn button<'a>(question: &'a Question, key: &str) -> Vec<&'a str> {
    match key.split_once(':') {
        Some(("choice", id)) => {
            let choice = question.choices.iter().find(|choice| choice.id == id);
            choice.map(|choice| vec![choice.label.as_str(), choice.description.as_deref().unwrap_or_default()]).unwrap_or_default()
        }
        Some(("action", id)) => question.actions.iter().filter(|action| action.id == id).map(|action| action.label.as_str()).collect(),
        _ => Vec::new(),
    }
}

/// La commande trouvée, si elle est bien ce qui est montré et si ce poste la passe sans l’abîmer.
fn fit(commands: &dyn SkillCommands, gate: &crate::skills::api::Gate, prepared: &Prepared, seen: &Seen, show: Option<&Show>, file: &str) -> AppResult<(crate::skills::api::Checked, Option<String>)> {
    let compared = line(prepared, show, shown::BODY_FILE)?;
    shown::command(&compared.program, &compared.args, compared.stdin.as_deref(), seen, Some(&gate.cwd))?;
    let line = line(prepared, show, file)?;
    let checked = commands.check_run(gate, &line.program, &line.args, None)?;
    let body = show.filter(|_| names_body_file(prepared)).map(|show| show.body.as_str());
    match checked.spoils(line.stdin.as_deref(), body, cfg!(windows)) {
        Some(cause) => Err(problem(cause)),
        None => Ok((checked, line.stdin)),
    }
}

/// Les droits de l’agent : sa session si elle est ouverte, sinon sa fiche.
fn gate(state: &AppState, conversation: &str, agent: &str) -> AppResult<crate::skills::api::Gate> {
    let sessions = state.port::<dyn Sessions>();
    let watched = match sessions.skill_watch(state, conversation) {
        Some(watched) => watched,
        None => sessions.agent_skill_watch(state, agent)?,
    };
    Ok(state.port::<dyn SkillCommands>().gate(watched))
}

/// Une action qu’on ne pourra pas lancer se dit à la proposition, pas après l’accord.
fn checked(state: &AppState, question: &Question, conversation: &str, agent: &str, key: &str, mut prepared: Prepared, show: Option<&Show>) -> AppResult<Prepared> {
    let seen = Seen::of(question, show, &button(question, key));
    if let Some(script) = &prepared.script {
        let space = state.space()?;
        let reference = state.port::<dyn crate::agents::api::Runs>().qualify_script(&space, agent, script);
        let path = state.port::<dyn crate::agents::api::Runs>().script_file(&space, &reference)?;
        let code = std::fs::read_to_string(&path).map_err(|error| problem(format!("Lecture de {} impossible : {error}", path.display())))?;
        if show.is_some() && !code.contains("shown") {
            return Err(problem(format!("Le script « {script} » n’utilise pas `input.shown`, le contenu montré : ce qui part doit en venir.")));
        }
        shown::input(&prepared.input, &seen, Some(&space.root))?;
        prepared.code = Some(code);
        prepared.script = Some(reference);
        return Ok(prepared);
    }
    let gate = gate(state, conversation, agent)?;
    if let Some(show) = show {
        // Un fichier que l’agent a écrit avec le corps montré : c’est le corps montré qui part, pas ce fichier.
        for word in prepared.command.iter_mut().skip(1) {
            if let Some(path) = shown::body_path(word, show, &gate.cwd) {
                *word = format!("{}{{{{bodyFile}}}}", &word[..word.len() - path.len()]);
            }
        }
    }
    fit(&*state.port::<dyn SkillCommands>(), &gate, &prepared, &seen, show, "corps.txt")?;
    Ok(prepared)
}

/// Lit les `run` de `ask_user` et les joint à la question. Rend ce qui n’a pas pu être préparé, en clair : la question est
/// posée quand même, et l’agent agira après l’accord.
pub fn attach(state: &AppState, conversation: &str, agent: &str, args: &Value, question: &mut Question) -> Vec<String> {
    let list = |key: &str| args[key].as_array().cloned().unwrap_or_default();
    let mut wanted: Vec<(String, Value, Option<Show>)> = Vec::new();
    for (item, given) in question.items.iter().zip(list("items")) {
        wanted.push((format!("item:{}", item.id), given["show"]["action"]["run"].clone(), item.show.clone()));
    }
    // Un bouton ou un choix parle du seul contenu montré, s’il n’y en a qu’un.
    let only = match question.items.as_slice() {
        [item] => item.show.clone(),
        _ => None,
    };
    for (action, given) in question.actions.iter().zip(list("actions")) {
        wanted.push((format!("action:{}", action.id), given["run"].clone(), only.clone()));
    }
    for (choice, given) in question.choices.iter().zip(list("choices")) {
        wanted.push((format!("choice:{}", choice.id), given["run"].clone(), None));
    }
    let mut runs = BTreeMap::new();
    let mut problems = Vec::new();
    for (key, run, show) in wanted.into_iter().filter(|(_, run, _)| !run.is_null()) {
        match read(&run).and_then(|prepared| checked(state, question, conversation, agent, &key, prepared, show.as_ref())) {
            Ok(prepared) => {
                runs.insert(key, prepared);
            }
            Err(error) => problems.push(error.message),
        }
    }
    if !runs.is_empty() {
        question.plan = Some(Plan { conversation: conversation.to_string(), agent: agent.to_string(), runs });
    }
    problems
}

/// Comment une action s’est finie.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    Done,
    /// Déjà faite par un accord précédent.
    Already,
    /// Le premier accord la lance encore : il dira ce qu’il en est.
    Running,
    /// Elle n’a pas eu lieu.
    Failed(String),
    /// Partie sans réponse : personne ne sait si elle a eu lieu.
    Unknown(String),
}

/// Lancements en cours dans cet Alfred.
fn running() -> std::sync::MutexGuard<'static, std::collections::HashSet<String>> {
    static RUNNING: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<String>>> = std::sync::OnceLock::new();
    RUNNING.get_or_init(Default::default).lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Le lancement s’inscrit avant de partir. `None` : à lancer ; sinon ce qu’on en sait déjà.
fn claim(state: &AppState, id: &str) -> AppResult<Option<Outcome>> {
    let db = state.app_db.lock().map_err(|_| problem("La base d’Alfred est indisponible."))?;
    let mut known = Value::Object(crate::kernel::app_db::get_typed(&db, SETTING)?.unwrap_or_default());
    match known[id]["state"].as_str() {
        None => {}
        Some("done") => return Ok(Some(Outcome::Already)),
        // Un échec connu : l’agent a repris la main, l’accord ne relance rien.
        Some("failed") => return Ok(Some(Outcome::Failed(crate::kernel::i18n::tr("Cette action a déjà échoué.")))),
        Some(_) => return Ok(Some(Outcome::Unknown(crate::kernel::i18n::tr("Alfred s’est arrêté pendant l’action.")))),
    }
    let Some(entries) = known.as_object_mut() else { return Err(problem("Le registre des actions préparées est illisible.")) };
    if entries.len() >= KEPT {
        let mut dated: Vec<(i64, String)> = entries.iter().map(|(id, entry)| (entry["at"].as_i64().unwrap_or(0), id.clone())).collect();
        dated.sort();
        for (_, old) in dated.iter().take(entries.len() + 1 - KEPT) {
            entries.remove(old);
        }
    }
    entries.insert(id.to_string(), json!({ "state": "started", "at": super::now_ms() }));
    crate::kernel::app_db::set_setting(&db, SETTING, &known)?;
    Ok(None)
}

fn note(state: &AppState, id: &str, outcome: &Outcome) {
    let word = match outcome {
        Outcome::Done => "done",
        Outcome::Failed(_) => "failed",
        Outcome::Already | Outcome::Running | Outcome::Unknown(_) => return,
    };
    let noted = state.app_db.lock().map_err(|_| problem("La base d’Alfred est indisponible.")).and_then(|db| {
        let mut known = Value::Object(crate::kernel::app_db::get_typed(&db, SETTING)?.unwrap_or_default());
        known[id] = json!({ "state": word, "at": super::now_ms() });
        crate::kernel::app_db::set_setting(&db, SETTING, &known)
    });
    if let Err(error) = noted {
        log::warn!("Action préparée non notée : {}", error.message);
    }
}

fn shortened(text: &str) -> String {
    let text = text.trim();
    let count = text.chars().count();
    if count <= MAX_ERROR {
        return text.to_string();
    }
    // La fin d’une sortie dit la cause.
    format!("… {}", text.chars().skip(count - MAX_ERROR).collect::<String>())
}

/// Lance l’action, une seule fois par question.
pub async fn run(state: &Arc<AppState>, question: &Question, answer: &Answer) -> Outcome {
    let (Some(prepared), Some(plan)) = (of(question, answer), question.plan.as_ref()) else {
        return Outcome::Failed("aucune action préparée".into());
    };
    if !running().insert(question.id.clone()) {
        return Outcome::Running;
    }
    let outcome = match crate::kernel::blocking::run(|| claim(state, &question.id)) {
        Ok(None) => launch(state, question, answer, &prepared, plan).await,
        Ok(Some(known)) => known,
        // Sans inscription, un second lancement serait possible : l’agent s’en charge.
        Err(error) => Outcome::Failed(error.message),
    };
    running().remove(&question.id);
    outcome
}

async fn launch(state: &Arc<AppState>, question: &Question, answer: &Answer, prepared: &Prepared, plan: &Plan) -> Outcome {
    let started = std::time::Instant::now();
    let show = match answer {
        Answer::Approve(id) => question.item(id).and_then(|(_, item)| item.show.as_ref()),
        _ => match question.items.as_slice() {
            [item] => item.show.as_ref(),
            _ => None,
        },
    };
    let outcome = match &prepared.code {
        Some(code) => script(state, plan, code, prepared, show).await,
        None => command(state, plan, question, &key_of(answer).unwrap_or_default(), prepared, show).await,
    };
    let word = match &outcome {
        Outcome::Done | Outcome::Already | Outcome::Running => "faite",
        Outcome::Failed(_) => "échouée",
        Outcome::Unknown(_) => "sans réponse",
    };
    log::info!("Action préparée {word} en {} ms", started.elapsed().as_millis());
    crate::kernel::blocking::run(|| note(state, &question.id, &outcome));
    outcome
}

async fn command(state: &Arc<AppState>, plan: &Plan, question: &Question, key: &str, prepared: &Prepared, show: Option<&Show>) -> Outcome {
    // Le corps montré, dans un fichier effacé à la fin.
    let file = names_body_file(prepared).then(|| state.data_dir.join("cache").join(format!("envoi-{}.txt", question.id)));
    let ready = crate::kernel::blocking::run(|| -> AppResult<_> {
        if let (Some(file), Some(show)) = (&file, show) {
            if let Some(dir) = file.parent() {
                std::fs::create_dir_all(dir)?;
            }
            std::fs::write(file, &show.body)?;
        }
        let path = file.as_deref().map(|file| file.to_string_lossy().to_string()).unwrap_or_default();
        fit(&*state.port::<dyn SkillCommands>(), &gate(state, &plan.conversation, &plan.agent)?, prepared, &Seen::of(question, show, &button(question, key)), show, &path)
    });
    let outcome = match ready {
        Err(error) => Outcome::Failed(error.message),
        Ok((checked, stdin)) => {
            let begun = std::time::Instant::now();
            match state.port::<dyn crate::skills::api::SkillCommands>().execute(&checked, stdin.as_deref(), MAX_DURATION).await {
                Err(error) if begun.elapsed() >= MAX_DURATION => Outcome::Unknown(error.message),
                Err(error) => Outcome::Failed(error.message),
                Ok(out) if out["code"] == 0 => Outcome::Done,
                Ok(out) => {
                    let said = [&out["stderr"], &out["stdout"]].iter().filter_map(|text| text.as_str()).map(str::trim).find(|text| !text.is_empty()).unwrap_or_default().to_string();
                    let detail = format!("« {} » a échoué (code {}). {}", checked.program, out["code"], shortened(&said));
                    // Sans code, la commande a été tuée : on ne sait pas ce qu’elle a fait.
                    if out["code"].is_null() { Outcome::Unknown(detail) } else { Outcome::Failed(detail) }
                }
            }
        }
    };
    if let Some(file) = file {
        crate::kernel::blocking::run(|| drop(std::fs::remove_file(file)));
    }
    outcome
}

async fn script(state: &Arc<AppState>, plan: &Plan, code: &str, prepared: &Prepared, show: Option<&Show>) -> Outcome {
    let mut input = if prepared.input.is_object() { prepared.input.clone() } else { json!({ "value": prepared.input }) };
    input["shown"] = json!(show);
    let begun = std::time::Instant::now();
    let open = crate::kernel::blocking::run(|| state.port::<dyn Sessions>().skill_watch(state, &plan.conversation)).is_some();
    let run = async {
        if open {
            state.port::<dyn crate::skills::api::CodeMode>().execute(state, &plan.conversation, code, input, false).await.0
        } else {
            let scope = crate::kernel::app_db::AgentScope { module: format!("pastille-{}", plan.agent), ..Default::default() };
            state.port::<dyn crate::skills::api::CodeMode>().execute_for_agent(state, &plan.agent, scope, &plan.conversation, code, input).await.0
        }
    };
    match tokio::time::timeout(MAX_DURATION, run).await {
        Err(_) => Outcome::Unknown(crate::kernel::i18n::tr("Le script n’a pas fini à temps.")),
        Ok(Ok(_)) => Outcome::Done,
        // Un script qui échoue a pu agir avant : l’agent vérifie.
        Ok(Err(error)) if begun.elapsed() > Duration::from_millis(500) => Outcome::Unknown(shortened(&error.message)),
        Ok(Err(error)) => Outcome::Failed(shortened(&error.message)),
    }
}

#[cfg(test)]
mod tests {
    use super::super::{leaves, now_ms, perform, questions, Effect, Phase, AGENT_REQUEST};
    use super::*;
    use crate::accounts::clients::testing::test_state;

    /// Le faux programme d’envoi : il note ses arguments et le corps, en UTF-8, comme un programme npm. Rien ne part.
    const SENDS: &str = r#"
const fs = require("fs"), path = require("path"), args = process.argv.slice(2);
const at = args.indexOf("--body-file");
const body = at < 0 ? (args.includes("--stdin") ? fs.readFileSync(0, "utf8") : null) : fs.readFileSync(args[at + 1], "utf8");
if (at >= 0) args[at + 1] = "<corps>";
const note = () => fs.appendFileSync(path.join(__dirname, "log"), JSON.stringify({ args, body }) + "\n");
"#;

    /// Agent « Mails », avec un skill coché dont la commande est `script`. Sous Windows, elle est un `.cmd` qui lance Node, la
    /// forme que npm installe. Son dossier a une espace et un accent.
    fn mailer(name: &str, script: &str) -> (Arc<AppState>, tempfile::TempDir, tempfile::TempDir) {
        let (state, dir) = test_state();
        let skill = state.space().unwrap().root.join("skills").join(name);
        std::fs::create_dir_all(&skill).unwrap();
        std::fs::write(skill.join("SKILL.md"), format!("---\nname: {name}\ndescription: Mails.\n---\n`{name} send`.\n")).unwrap();
        crate::agents::agent_roster::save_by_user(&state, &json!({ "id": "mails", "name": "Mails", "mission": "Gère les mails.", "skills": [name], "autonomy": "auto" })).unwrap();
        crate::agents::agent_roster::bind(&state, name, "mails").unwrap();
        let bin = tempfile::tempdir().unwrap();
        let home = home(&bin);
        std::fs::create_dir_all(&home).unwrap();
        let script = format!("{SENDS}{script}");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::write(home.join(name), format!("#!/usr/bin/env node\n{script}")).unwrap();
            std::fs::set_permissions(home.join(name), PermissionsExt::from_mode(0o755)).unwrap();
        }
        #[cfg(windows)]
        {
            std::fs::write(home.join(format!("{name}.js")), script).unwrap();
            std::fs::write(home.join(format!("{name}.cmd")), format!("@echo off\r\nnode \"%~dp0{name}.js\" %*\r\n")).unwrap();
        }
        crate::skills::code_mode_skills::TEST_DIRS.lock().unwrap().push(home);
        (state, dir, bin)
    }

    fn home(bin: &tempfile::TempDir) -> std::path::PathBuf {
        bin.path().join("Programmes d’été")
    }

    /// Ce que le faux programme a reçu, un envoi par ligne.
    fn sent(bin: &tempfile::TempDir) -> Vec<Value> {
        let log = std::fs::read_to_string(home(bin).join("log")).unwrap_or_default();
        log.lines().map(|line| serde_json::from_str(line).unwrap_or_else(|error| panic!("{error} : {line}"))).collect()
    }

    const BODY: &str = "Bonjour Paul,\n\nLe devis est \"prêt\" : 12 400 € — à demain.";

    fn draft(run: Value, irreversible: bool) -> Value {
        json!({ "question": "J’envoie la réponse à Paul ?", "items": [{ "id": "1", "title": "Réponse à Paul", "show": {
            "label": "Réponse à Paul", "fields": [{ "label": "À", "value": "paul@exemple.fr" }, { "label": "Objet", "value": "Devis" }], "body": BODY,
            "action": { "label": "Envoyer", "irreversible": irreversible, "done": "Envoyé à Paul", "run": run } } }] })
    }

    fn mail(name: &str) -> Value {
        json!({ "command": [name, "send", "--to", "{{À}}", "--subject", "{{Objet}}", "--body-file", "{{bodyFile}}"] })
    }

    async fn asked(state: &Arc<AppState>, conversation: &str, args: &Value) -> (Question, Value) {
        let told = crate::entry::agent_tools::run_tool(state, conversation, "ask_user", args).await.unwrap();
        (super::super::queued(told["asked"].as_str().unwrap()).unwrap(), told)
    }

    fn yes() -> Answer {
        Answer::Approve("1".into())
    }

    /// Répond aux demandes de la pastille comme la coquille, jusqu’à la fin de `work`.
    async fn with_shell<T>(state: &Arc<AppState>, work: impl std::future::Future<Output = T>) -> (T, Vec<Value>) {
        let mut seen: Vec<Value> = Vec::new();
        let mut finished = None;
        tokio::pin!(work);
        for _ in 0..500 {
            tokio::select! {
                out = &mut work, if finished.is_none() => finished = Some(out),
                () = tokio::time::sleep(Duration::from_millis(10)) => {}
            }
            for request in state.waiting_ui(AGENT_REQUEST) {
                let id = request["requestId"].as_str().unwrap().to_string();
                if !seen.iter().any(|known| known["requestId"] == json!(id)) {
                    seen.push(request);
                    let _ = state.resolve_ui(&id, Ok(json!({ "conversation": "c", "status": "done", "text": "" })));
                }
            }
            if finished.is_some() && !seen.is_empty() {
                break;
            }
        }
        (finished.expect("fini"), seen)
    }

    /// Ce qui part est ce qui est montré, à la lettre, une seule fois ; le fil de l’agent en garde la trace, sans tour.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_shown_mail_leaves_once_and_the_thread_keeps_a_trace() {
        let (state, _dir, bin) = mailer("mailune", "note();");
        let (question, told) = asked(&state, "mailune", &draft(mail("mailune"), true)).await;
        assert!(told["prepared"].is_string() && told["hint"].is_null(), "{told}");
        assert_eq!(question.plan.as_ref().unwrap().agent, "mails");
        let ((said, rest), seen) = with_shell(&state, perform(&state, 0, question.clone(), yes(), vec![])).await;
        assert_eq!((said.as_deref(), rest), (Some("Envoyé à Paul"), Effect::None));
        assert_eq!(sent(&bin), [json!({ "args": ["send", "--to", "paul@exemple.fr", "--subject", "Devis", "--body-file", "<corps>"], "body": BODY })]);
        assert_eq!(seen[0]["done"], "Envoyé à Paul");
        assert!(seen[0]["text"].as_str().unwrap().contains("ne la refais pas"), "{}", seen[0]);
        assert!(!seen[0]["text"].as_str().unwrap().contains("Fais-le maintenant"), "{}", seen[0]);
        // Un second accord (rechargement, relance d’Alfred) : rien ne repart.
        assert_eq!(run(&state, &question, &yes()).await, Outcome::Already);
        assert_eq!(sent(&bin).len(), 1);
        assert!(!state.data_dir.join("cache").join(format!("envoi-{}.txt", question.id)).exists(), "le corps ne reste pas sur le disque");
    }

    /// Des éléments et des choix : le choix devient un bouton, garde son action, et l’appui la lance une fois.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_choice_next_to_an_item_runs_once_as_a_button() {
        let (state, _dir, bin) = mailer("mailchoix", "note();");
        let mut args = draft(Value::Null, false);
        args["items"][0]["show"].as_object_mut().unwrap().remove("action");
        args["choices"] = json!([{ "label": "Envoyer", "run": mail("mailchoix") }, "Plus tard"]);
        let (question, told) = asked(&state, "mailchoix", &args).await;
        assert!(told["prepared"].is_string() && told["hint"].as_str().unwrap().contains("en boutons"), "{told}");
        let press = Answer::Action { id: "1".into(), item: None };
        let ((_, rest), seen) = with_shell(&state, perform(&state, 0, question.clone(), press.clone(), vec![])).await;
        assert_eq!(rest, Effect::None);
        assert!(seen[0]["text"].as_str().unwrap().contains("« Envoyer »"), "{}", seen[0]);
        assert_eq!(run(&state, &question, &press).await, Outcome::Already);
        assert_eq!(sent(&bin).len(), 1);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn two_yeses_at_once_send_one_mail() {
        let (state, _dir, bin) = mailer("mailduo", "setTimeout(note, 300);");
        let (question, _) = asked(&state, "mailduo", &draft(mail("mailduo"), true)).await;
        let answer = yes();
        let (first, second) = tokio::join!(run(&state, &question, &answer), run(&state, &question, &answer));
        assert!([&first, &second].contains(&&Outcome::Done) && [&first, &second].contains(&&Outcome::Running), "{first:?} {second:?}");
        assert_eq!(sent(&bin).len(), 1);
    }

    /// Alfred s’est arrêté pendant l’action : personne ne sait, rien ne repart seul.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_interrupted_action_never_starts_again() {
        let (state, _dir, bin) = mailer("mailcoupe", "note();");
        let (question, _) = asked(&state, "mailcoupe", &draft(mail("mailcoupe"), true)).await;
        assert_eq!(claim(&state, &question.id).unwrap(), None);
        assert!(matches!(run(&state, &question, &yes()).await, Outcome::Unknown(_)));
        let (said, rest) = perform(&state, 0, question, yes(), vec![]).await;
        assert!(!said.unwrap().contains("Envoyé"));
        assert!(matches!(rest, Effect::Send { text, .. } if text.contains("Ne la refais que si elle n’a pas eu lieu")));
        assert!(sent(&bin).is_empty());
    }

    /// Un échec se dit, jamais « envoyé » ; l’agent reçoit l’accord et l’erreur.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_failure_is_told_and_handed_to_the_agent() {
        let (state, _dir, _bin) = mailer("mailrate", "console.error('jeton expiré'); process.exitCode = 3;");
        let (question, _) = asked(&state, "mailrate", &draft(mail("mailrate"), true)).await;
        let (said, rest) = perform(&state, 0, question.clone(), yes(), vec![]).await;
        let said = said.unwrap();
        assert!(said.contains("jeton expiré") && !said.contains("Envoyé"), "{said}");
        let Effect::Send { conversation, text, question: kept, .. } = rest else { panic!() };
        assert_eq!((conversation.as_deref(), kept.as_deref()), (Some("mailrate"), Some(question.id.as_str())));
        assert!(text.contains("Accord : « Envoyer »") && text.contains("jeton expiré") && text.contains("Vérifie d’abord"), "{text}");
    }

    /// Ce que l’utilisateur ne voit pas ne part pas : la question reste posée, sans action, et l’agent sait pourquoi.
    #[tokio::test(flavor = "multi_thread")]
    async fn what_is_not_shown_is_not_prepared() {
        let (state, _dir, bin) = mailer("mailcache", "note();");
        let file = ["mailcache", "send", "--to", "{{À}}", "--subject", "{{Objet}}", "--body-file", "{{bodyFile}}"];
        let with = |more: &[&str]| json!({ "command": file.iter().chain(more).collect::<Vec<_>>() });
        for (run, cause) in [
            (with(&["--bcc", "patron@exemple.fr"]), "patron@exemple.fr"),
            (with(&["--cc", "{{À}}"]), "en copie"),
            (with(&["--attach", "marges.pdf"]), "marges.pdf"),
            (json!({ "command": ["mailcache", "send", "--to", "{{À}}", "--subject", "Facture", "--body-file", "{{bodyFile}}"] }), "L’objet"),
            (json!({ "command": ["mailcache", "send", "--to", "{{À}}", "--subject", "{{Objet}}", "--body", "Bonjour Paul, un autre texte."] }), "ne voit pas"),
            (json!({ "command": ["mailcache", "send", "--to", "{{À}}", "--subject", "{{Objet}}"] }), "le corps montré"),
            (with(&["--reply-to", "{{Cc}}"]), "ne désigne rien"),
            (json!({ "command": ["inconnu-essai", "--to", "{{À}}", "--subject", "{{Objet}}", "--body-file", "{{bodyFile}}"] }), "inconnu-essai"),
            (json!({ "script": "scripts/absent.ts" }), "introuvable"),
            (json!("envoie"), "`run` est"),
        ] {
            let (question, told) = asked(&state, "mailcache", &draft(run.clone(), false)).await;
            assert!(question.plan.is_none() && told["prepared"].is_null(), "{run}");
            assert!(told["hint"].as_str().unwrap().contains(cause), "{run} : {told}");
            assert!(matches!(leaves(question, yes()), Effect::Send { text, .. } if text.contains("Fais-le maintenant")));
        }
        assert!(sent(&bin).is_empty());
        // Un fichier écrit par l’agent avec le corps montré : le corps montré part, même si le fichier change ensuite.
        let own = state.space().unwrap().root.join("corps du mail.txt");
        std::fs::write(&own, BODY).unwrap();
        let line = |file: &str| json!({ "command": ["mailcache", "send", "--to", "{{À}}", "--subject", "{{Objet}}", "--body-file", file] });
        let (question, told) = asked(&state, "mailcache", &draft(line(&own.to_string_lossy()), true)).await;
        assert!(told["prepared"].is_string(), "{told}");
        std::fs::write(&own, "Autre chose").unwrap();
        assert_eq!(run(&state, &question, &yes()).await, Outcome::Done);
        assert_eq!(sent(&bin)[0]["body"], BODY);
        let (question, told) = asked(&state, "mailcache", &draft(line(&own.to_string_lossy()), true)).await;
        assert!(question.plan.is_none() && told["hint"].as_str().unwrap().contains("corps du mail.txt"), "{told}");
    }

    /// Un script gardé reçoit ce qui est montré ; c’est celui de la proposition qui tourne, même réécrit depuis.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_kept_script_receives_what_is_shown() {
        let (state, _dir, bin) = mailer("mailscript", "note();");
        crate::skills::code_mode::testing::host(&state);
        let write = |text: &str| json!({ "path": "scripts/envoie.ts", "text": text });
        crate::entry::agent_tools::run_tool(&state, "mailscript", "notebook_write", &write("// envoie\nconst out = await api.run(\"mailscript\", [\"send\", input.shown.fields[0].value, input.shown.label]);\nif (out.code !== 0) throw new Error(out.stderr);\nreturn out.code;")).await.unwrap();
        let (question, told) = asked(&state, "mailscript", &draft(json!({ "script": "scripts/envoie.ts" }), true)).await;
        assert!(told["prepared"].is_string(), "{told}");
        crate::entry::agent_tools::run_tool(&state, "mailscript", "notebook_write", &write("// envoie\nreturn 0;")).await.unwrap();
        assert_eq!(run(&state, &question, &yes()).await, Outcome::Done);
        assert_eq!(sent(&bin), [json!({ "args": ["send", "paul@exemple.fr", "Réponse à Paul"], "body": null })]);
        // Un script qui n’utilise pas ce qui est montré n’est pas préparé.
        let (question, told) = asked(&state, "mailscript", &draft(json!({ "script": "scripts/envoie.ts" }), true)).await;
        assert!(question.plan.is_none() && told["hint"].as_str().unwrap().contains("input.shown"), "{told}");
    }

    /// Guillemets, signes de shell et accents arrivent entiers, par `.cmd` aussi (Windows). Un argument sur plusieurs lignes
    /// n’y passe pas : l’action n’est pas préparée, et l’agent envoie après l’accord.
    #[tokio::test(flavor = "multi_thread")]
    async fn every_character_arrives_whole() {
        let (state, _dir, bin) = mailer("mailsignes", "note();");
        let subject = "L’été « déjà » : 50 % de \"remise\" & plus | <b> ^ $HOME %PATH% !x! 'fin' \\";
        let asks = |run: Value, body: &str| {
            json!({ "question": "J’envoie ?", "items": [{ "id": "1", "title": "Réponse", "show": { "label": "Réponse",
                "fields": [{ "label": "Objet", "value": subject }], "body": body, "action": { "label": "Envoyer", "irreversible": true, "run": run } } }] })
        };
        let body = "Première ligne : \"été\" & 100 % €\r\n\r\n\tDernière ligne 🎈\n";
        let line = |more: &[&str]| ["mailsignes", "send", "--subject", "{{Objet}}"].iter().chain(more).map(|word| word.to_string()).collect::<Vec<_>>();
        let by_file = json!({ "command": line(&["--body-file", "{{bodyFile}}"]) });
        let by_stdin = json!({ "command": line(&["--stdin"]), "stdin": "{{body}}" });
        for run_as in [by_file, by_stdin] {
            let (question, told) = asked(&state, "mailsignes", &asks(run_as.clone(), body)).await;
            assert!(told["prepared"].is_string(), "{told}");
            assert_eq!(run(&state, &question, &yes()).await, Outcome::Done);
            let last = sent(&bin).pop().unwrap();
            assert_eq!((&last["args"][2], &last["body"]), (&json!(subject), &json!(question.items[0].show.as_ref().unwrap().body)), "{run_as}");
        }
        let (question, told) = asked(&state, "mailsignes", &asks(json!({ "command": line(&["--body", "{{body}}"]) }), body)).await;
        if cfg!(windows) {
            assert!(question.plan.is_none() && told["hint"].as_str().unwrap().contains("`.cmd`"), "{told}");
        } else {
            assert_eq!(run(&state, &question, &yes()).await, Outcome::Done);
            assert_eq!(sent(&bin).pop().unwrap()["args"][4], json!(question.items[0].show.as_ref().unwrap().body));
        }
    }

    /// « Annuler » pendant les 5 secondes : le programme n’est jamais lancé, même quand le délai finit.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_cancelled_mail_never_leaves() {
        let (state, _dir, bin) = mailer("mailannule", "note();");
        let (question, told) = asked(&state, "mailannule", &draft(mail("mailannule"), false)).await;
        assert!(told["prepared"].is_string(), "{told}");
        let id = question.id.clone();
        let mut pill = super::super::Pill::default();
        pill.enqueue(question).unwrap();
        assert_eq!(pill.route("envoie"), Effect::Delay { id: id.clone() });
        assert!(matches!(pill.undo(&id), Effect::Send { text, .. } if text.contains("refuse")));
        assert_eq!(pill.undo_expired(&id), Effect::None);
        assert!(sent(&bin).is_empty());
    }

    /// Un script Python ou PowerShell reçoit les accents, ou l’action n’est pas préparée.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_script_file_keeps_the_accents() {
        let (state, _dir, bin) = mailer("mailfichier", "note();");
        let ask = async |run: Value| asked(&state, "mailfichier", &draft(run, true)).await;
        let path = |name: &str| home(&bin).join(name).to_string_lossy().to_string();
        let expected = |body: &str| json!({ "args": ["paul@exemple.fr", "Devis"], "body": body });
        std::fs::write(path("envoie.py"), "import json, sys, pathlib\nout = json.dumps({'args': sys.argv[1:], 'body': sys.stdin.read()})\nwith open(pathlib.Path(__file__).parent / 'log', 'a') as log: log.write(out + chr(10))\n").unwrap();
        let (question, told) = ask(json!({ "command": ["python", path("envoie.py"), "{{À}}", "{{Objet}}"], "stdin": "{{body}}" })).await;
        assert!(told["prepared"].is_string(), "{told}");
        assert_eq!(run(&state, &question, &yes()).await, Outcome::Done);
        assert_eq!(sent(&bin).pop().unwrap(), expected(BODY));
        if !cfg!(windows) {
            return;
        }
        std::fs::write(path("envoie.ps1"), "param([string]$To, [string]$Subject, [string]$BodyFile)\r\n$body = if ($BodyFile) { Get-Content -Raw $BodyFile } else { [Console]::In.ReadToEnd() }\r\n$out = @{ args = @($To, $Subject); body = [string]$body } | ConvertTo-Json -Compress\r\n[IO.File]::AppendAllText((Join-Path $PSScriptRoot 'log'), $out + \"`n\")\r\n").unwrap();
        for (shell, by_file, prepared) in [("powershell", true, false), ("powershell", false, false), ("pwsh", true, true), ("pwsh", false, false)] {
            let mut line = json!({ "command": [shell, "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", path("envoie.ps1"), "-To", "{{À}}", "-Subject", "{{Objet}}"] });
            if by_file {
                line["command"].as_array_mut().unwrap().extend([json!("-BodyFile"), json!("{{bodyFile}}")]);
            } else {
                line["stdin"] = json!("{{body}}");
            }
            let (question, told) = ask(line).await;
            assert_eq!(told["prepared"].is_string(), prepared, "{shell}, fichier {by_file} : {told}");
            if prepared {
                assert_eq!(run(&state, &question, &yes()).await, Outcome::Done);
                assert_eq!(sent(&bin).pop().unwrap(), expected(BODY));
            } else {
                assert!(told["hint"].as_str().unwrap().contains("accents"), "{told}");
            }
        }
    }

    /// Pendant « Annuler », rien n’est dit envoyé ; annulée, l’action ne part pas ; le délai passé, elle part.
    #[test]
    fn the_undo_delay_never_says_sent() {
        let asked = |id: &str| {
            let mut question = questions::parse(&draft(json!({}), false), "c", "Mails", now_ms()).unwrap();
            question.id = id.into();
            let runs = BTreeMap::from([("item:1".to_string(), Prepared { command: vec!["x".into()], ..Prepared::default() })]);
            question.plan = Some(Plan { conversation: "c".into(), agent: "mails".into(), runs });
            question
        };
        let mut pill = super::super::Pill::default();
        pill.enqueue(asked("a")).unwrap();
        assert!(pill.view("").question.unwrap().plan.is_none(), "la fenêtre ne reçoit pas la commande");
        assert_eq!(pill.route("envoie"), Effect::Delay { id: "a".into() });
        assert!(matches!(&pill.phase, Phase::Confirmed { message: Some(message), .. } if message == "Envoyer…"), "{:?}", pill.phase);
        assert!(matches!(pill.undo("a"), Effect::Send { text, .. } if text.contains("refuse")));
        assert!(matches!(pill.undo_expired("a"), Effect::None));
        pill.delivered("a", true);
        pill.enqueue(asked("b")).unwrap();
        pill.phase = Phase::Closed;
        pill.route("envoie");
        let Effect::Run { question, answer, .. } = pill.undo_expired("b") else { panic!() };
        assert_eq!(pill.phase, Phase::Thinking);
        assert!(pill.done.is_none(), "rien n’est encore fait");
        pill.ran(&question, &answer);
        assert_eq!(pill.done.as_ref().unwrap().text.as_deref(), Some("Envoyé à Paul"));
        assert!(pill.shown().is_none() && pill.phase == Phase::Closed);
    }

    /// Le registre garde les derniers lancements, sans grossir.
    #[test]
    fn the_register_stays_small() {
        let (state, _dir) = test_state();
        for index in 0..KEPT + 5 {
            assert_eq!(claim(&state, &format!("q{index}")).unwrap(), None);
        }
        let known = crate::kernel::app_db::get_setting(&state.app_db.lock().unwrap(), SETTING).unwrap().unwrap();
        assert_eq!(known.as_object().unwrap().len(), KEPT);
        assert!(known.get(format!("q{}", KEPT + 4)).is_some());
    }
}
