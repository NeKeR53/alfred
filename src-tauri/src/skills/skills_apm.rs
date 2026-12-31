//! Skills APM : Alfred télécharge des skills par APM (Agent Package Manager de Microsoft, `apm-cli`), depuis un
//! marketplace de skills APM ou l’adresse d’un dépôt.
//!
//! - APM est installé par uv dans les données d’Alfred (`<données>/apm/`), jamais pour tout le poste : seul l’outil
//!   est partagé entre les espaces. Sa maison (`APM_HOME` : marketplaces branchés, leurs catalogues, caches) est à
//!   chaque espace, dans `.alfred/apm-home/` : chaque espace a ses marketplaces de skills (APM n’en déclare pas dans
//!   `apm.yml` côté consommateur ; son bloc `marketplace:` sert à publier).
//! - Chaque espace a son projet APM dans `.alfred/apm/` (`apm.yml`, `apm.lock.yaml`, cible `agent-skills`) : les
//!   skills arrivent dans `.alfred/apm/.agents/skills/<nom>/`, et Alfred les lit là, sans copie. Un skill APM suit les
//!   règles des skills de l’espace : inactif à l’arrivée, module au-dessus, noyau. Un skill de `skills/` du même nom
//!   passe avant lui.
//! - Un dépôt privé : le jeton (GitHub, GitLab, Azure DevOps) est rangé dans le coffre, testé à l’enregistrement, et
//!   donné à APM par sa variable d’environnement (`GITHUB_APM_PAT`, `GITLAB_APM_PAT`, `ADO_APM_PAT`), jamais écrit.
//! - Mises à jour, vérifiées à l’ouverture de l’espace puis chaque jour : APM résout les nouvelles versions dans un
//!   projet à part (`.alfred/apm-stage/`), et Alfred compare chaque skill, ancien et nouveau. Une fonction ajoutée ou
//!   changée (`alfred.skill.json`, ou un script) attend l’accord de l’utilisateur ; le reste (SKILL.md, références)
//!   passe seul, noté au journal. Un skill modifié sur place n’est jamais écrasé. La version d’avant reste dans
//!   `.alfred/apm-previous/` : « Revenir à la version d’avant » la remet.
//!
//! APM ne donne pas de sortie lisible par une machine pour ses marketplaces ni ses mises à jour : Alfred lit ses
//! fichiers (`marketplaces.json`, le cache des catalogues, le verrou), et ne garde de sa sortie que le texte d’une erreur.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use serde::Serialize;
use serde_json::{json, Value};

use crate::kernel::error::{arg, opt_arg, AppError, AppResult};
use crate::kernel::space::{valid_id, Space};
use crate::kernel::state::AppState;
use crate::skills::adapters::apm_receipts::{pack_receipt, unpack_receipt, valid_receipt};
use crate::skills::adapters::{apm_files, apm_hosts, apm_process, programs, skill_dirs};
use crate::skills::adapters::apm_process::{cancel, cancels};
#[cfg(test)]
use crate::skills::adapters::apm_process::RUNNING;
use crate::skills::api::{Policy, UpdatePolicies};

/// Version d’apm-cli installée par Alfred : celle qu’il connaît.
pub const APM_VERSION: &str = "0.40.1";
/// Dossiers de `.alfred/` : le projet APM, le projet où se prépare une mise à jour, la version d’avant.
const PROJECT: &str = "apm";
const STAGE: &str = "apm-stage";
const PREVIOUS: &str = "apm-previous";
/// Le projet remplacé par une installation, le temps de l’échange : ce n’est pas une version d’avant.
const REPLACED: &str = "apm-replaced";
/// Mises à jour en attente d’accord, et date de la dernière vérification.
const UPDATES_FILE: &str = "apm-updates.json";
/// Une commande d’APM qui ne finit pas (réseau bloqué) est arrêtée.
const TIMEOUT: Duration = Duration::from_secs(600);
/// L’installation d’APM par uv (téléchargement de Python et d’apm-cli) : arrêtée passé ce délai.
const SETUP_TIMEOUT: Duration = Duration::from_secs(300);
/// Vérification des mises à jour : une fois par jour au plus.
const DAILY: Duration = Duration::from_secs(86_400);

/// Hébergeurs dont Alfred garde un jeton pour APM : identifiant, variable d’APM, libellé, page de création.
pub const HOSTS: [(&str, &str, &str, &str); 3] = [
    ("github", "GITHUB_APM_PAT", "GitHub", "https://github.com/settings/personal-access-tokens/new"),
    ("gitlab", "GITLAB_APM_PAT", "GitLab", "https://gitlab.com/-/user_settings/personal_access_tokens"),
    ("ado", "ADO_APM_PAT", "Azure DevOps", "https://dev.azure.com/_usersSettings/tokens"),
];

fn secret_id(host: &str) -> String {
    format!("apm-{host}")
}

mod marketplaces;
mod program;
mod project;
mod updates;

use marketplaces::*;
pub use program::*;
pub use project::*;
pub use updates::*;

// ---------------------------------------------------------------------------------------------------------------
// Commandes
// ---------------------------------------------------------------------------------------------------------------

/// Un seul travail d’APM à la fois sur le projet : installation, retrait, vérification, mise à jour, retour.
fn exclusive() -> std::sync::MutexGuard<'static, ()> {
    static WORK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    WORK.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub async fn handle(state: &Arc<AppState>, command: &str, args: &Value) -> Option<AppResult<Value>> {
    if !command.starts_with("skillsApm.") {
        return None;
    }
    let result = async {
        if command == "skillsApm.setToken" {
            return set_token(state, &arg::<String>(args, "host")?, &arg::<String>(args, "token")?).await;
        }
        // « Annuler » ne passe ni par l’espace ni par la file d’APM : il répond tout de suite.
        if command == "skillsApm.cancel" {
            let data_dir = state.data_dir.clone();
            let stopped = tokio::task::spawn_blocking(move || cancel(&data_dir)).await.unwrap_or(0);
            return Ok(json!({ "stopped": stopped }));
        }
        let space = state.space()?;
        let (state2, args, command) = (state.clone(), args.clone(), command.to_string());
        let asked_at = cancels(&state.data_dir);
        let (value, changed) = tokio::task::spawn_blocking(move || -> AppResult<(Value, bool)> {
            let _asked = apm_process::asked(asked_at);
            let state = state2.as_ref();
            let _work = matches!(
                command.as_str(),
                "skillsApm.install" | "skillsApm.checkUpdates" | "skillsApm.acceptUpdate" | "skillsApm.rollback"
            )
            .then(exclusive);
            match command.as_str() {
                "skillsApm.status" => Ok((status(state, &space), false)),
                "skillsApm.setup" => Ok((setup(state)?, false)),
                "skillsApm.setPath" => Ok((set_path(state, &arg::<String>(&args, "path")?)?, false)),
                "skillsApm.marketplaces" => {
                    Ok((marketplaces(state, &space, opt_arg::<bool>(&args, "refresh")?.unwrap_or(false))?, false))
                }
                "skillsApm.addMarketplace" => Ok((add_marketplace(state, &space, &arg::<String>(&args, "source")?)?, false)),
                "skillsApm.removeMarketplace" => Ok((remove_marketplace(state, &space, &arg::<String>(&args, "name")?)?, false)),
                "skillsApm.install" => {
                    let skills = opt_arg::<Vec<String>>(&args, "skills")?.unwrap_or_default();
                    Ok((install(state, &space, &arg::<String>(&args, "source")?, &skills)?, true))
                }
                "skillsApm.deleteToken" => {
                    let (host, ..) = host_entry(&arg::<String>(&args, "host")?)?;
                    state.port::<dyn crate::accounts::api::Secrets>().delete(&secret_id(host))?;
                    Ok((json!({ "saved": false }), false))
                }
                "skillsApm.checkUpdates" => Ok((check(state, &space)?, true)),
                "skillsApm.acceptUpdate" => Ok((accept(state, &space, &arg::<String>(&args, "package")?, args["major"].as_bool().unwrap_or(false))?, true)),
                "skillsApm.rollback" => {
                    rollback(state, &space)?;
                    Ok((Value::Null, true))
                }
                _ => Err(AppError::new(format!("Commande inconnue : {command}"))),
            }
        })
        .await
        .map_err(|_| AppError::new("La commande d’APM a été interrompue."))??;
        if changed {
            state.emit(crate::skills::CHANGED, Value::Null);
        }
        Ok(value)
    }
    .await;
    Some(result)
}

#[cfg(test)]
pub mod testing {
    //! Faux APM pour les tests : un script Python qui imite les commandes dont Alfred se sert, à partir de dépôts
    //! locaux (`<remote>/<owner>/<repo>/`, dont chaque dossier `skills/<nom>/` est un skill).
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;

    /// Faux APM par dossier de données : le programme et ses arguments.
    type Fakes = HashMap<PathBuf, (PathBuf, Vec<String>)>;
    static FAKES: Mutex<Option<Fakes>> = Mutex::new(None);
    static TOKEN: Mutex<Option<String>> = Mutex::new(None);

    pub fn fake_for(data_dir: &Path) -> Option<(PathBuf, Vec<String>)> {
        FAKES.lock().ok()?.as_ref()?.get(data_dir).cloned()
    }

    pub fn token_check() -> Option<String> {
        TOKEN.lock().ok()?.clone()
    }

    pub fn accept_token(token: &str) {
        *TOKEN.lock().unwrap() = Some(token.to_string());
    }

    /// Branche le faux APM pour ces données d’Alfred ; `remote` tient les dépôts.
    pub fn fake(data_dir: &Path, remote: &Path) -> bool {
        let Some(python) = crate::functions::scripts::interpreter(crate::functions::scripts::Runtime::Python) else { return false };
        let script = data_dir.join("fake_apm.py");
        std::fs::create_dir_all(data_dir).unwrap();
        std::fs::write(&script, FAKE.replace("@REMOTE@", &remote.to_string_lossy().replace('\\', "/"))).unwrap();
        let mut args = python.args.clone();
        args.push(script.to_string_lossy().to_string());
        FAKES.lock().unwrap().get_or_insert_with(HashMap::new).insert(data_dir.to_path_buf(), (python.program, args));
        true
    }

    /// Un APM qui ne répond jamais : il lance un descendant qui garde ses sorties ouvertes, puis attend.
    pub fn fake_silent(data_dir: &Path) -> bool {
        let Some(python) = crate::functions::scripts::interpreter(crate::functions::scripts::Runtime::Python) else { return false };
        let mut args = python.args.clone();
        args.extend([
            "-c".to_string(),
            "import subprocess, sys, time\nsubprocess.Popen([sys.executable, '-c', 'import time; time.sleep(120)'])\ntime.sleep(120)".to_string(),
        ]);
        FAKES.lock().unwrap().get_or_insert_with(HashMap::new).insert(data_dir.to_path_buf(), (python.program, args));
        true
    }

    /// Le verrou est écrit en JSON : c’est aussi du YAML.
    const FAKE: &str = r#"
import hashlib, json, os, pathlib, shutil, sys, uuid
REMOTE = "@REMOTE@"
args = sys.argv[1:]
home = os.environ["APM_HOME"]
def load(path, default):
    return json.load(open(path, encoding="utf-8")) if os.path.exists(path) else default
def head(repo):
    return open(os.path.join(REMOTE, repo, "HEAD"), encoding="utf-8").read().strip()
def sha(path):
    return "sha256:" + hashlib.sha256(open(path, "rb").read()).hexdigest()
def tags(repo):
    return load(os.path.join(REMOTE, repo, "tags.json"), {})
def ver(tag):
    return tuple(int(p) for p in tag.lstrip("v").split("."))
def resolve(entry):
    # Comme APM 0.40.1 : une plage (^, >=) prend le plus haut tag qui la tient ; un tag exact, ce tag ; sinon HEAD.
    repo, ref = entry["git"], entry.get("ref") or ""
    known = tags(repo)
    if ref.startswith("^") or ref.startswith(">="):
        low = ver(ref.lstrip("^>="))
        fits = [t for t in known if ver(t) >= low and (ref.startswith(">=") or (ver(t)[0], ver(t)[1] if low[0] == 0 else 0) == (low[0], low[1] if low[0] == 0 else 0))]
        if not fits:
            print("[x] No tags on " + repo + " satisfy '" + ref + "'"); sys.exit(1)
        best = max(fits, key=ver)
        return known[best], {"resolved_ref": best, "constraint": ref, "resolved_tag": best, "version": best.lstrip("v")}
    if ref in known:
        return known[ref], {"resolved_ref": ref, "version": "9.9.9"}
    return head(repo), {"version": "9.9.9"}
def differs(src, target):
    for root, _, found in os.walk(src):
        for file in found:
            there = os.path.join(target, os.path.relpath(os.path.join(root, file), src))
            if os.path.exists(there) and sha(there) != sha(os.path.join(root, file)):
                return True
    return False
def plan(entry, was, managed):
    repo, skills = entry["git"], entry.get("skills") or []
    if was:
        commit, extra = was["resolved_commit"], {k: was[k] for k in ("resolved_ref", "constraint", "resolved_tag", "version") if k in was}
    else:
        commit, extra = resolve(entry)
    source = os.path.join(REMOTE, repo, "versions", commit, "skills")
    names = skills or sorted(os.listdir(source))
    for name in names:
        for root, _, found in os.walk(os.path.join(source, name)):
            for file in found:
                text = open(os.path.join(root, file), encoding="utf-8", errors="ignore").read()
                if "\u202e" in text:
                    print("[!] 1 critical security finding(s) -- hidden characters detected")
                    print("[x] Installation failed. No install transaction changes were committed.")
                    sys.exit(1)
    # Comme APM 0.40.1 : un fichier absent du verrou et différent n’est jamais écrasé. Le skill est laissé de côté ;
    # si aucun skill du paquet ne passe, l’installation échoue.
    refused = [n for n in names if n not in managed and differs(os.path.join(source, n), os.path.join(".agents", "skills", n))]
    if refused and len(refused) == len(names):
        print("[x] Installation refused: skill '" + refused[0] + "' conflicts with unmanaged file"); sys.exit(1)
    return entry, commit, extra, source, [n for n in names if n not in refused]
def deploy(entry, commit, extra, source, names):
    files, hashes = [], {}
    for name in names:
        target = os.path.join(".agents", "skills", name)
        if os.path.exists(target):
            shutil.rmtree(target)
        shutil.copytree(os.path.join(source, name), target)
        for root, _, found in os.walk(target):
            for file in found:
                rel = os.path.join(root, file).replace(os.sep, "/")
                files.append(rel); hashes[rel] = sha(os.path.join(root, file))
    row = {"repo_url": entry["git"], "resolved_commit": commit, "deployed_files": [".agents/skills/" + n for n in names] + files,
           "deployed_file_hashes": hashes, "discovered_via": entry.get("marketplace"), "marketplace_plugin_name": entry.get("plugin")}
    row.update(extra)
    return row
def read_manifest():
    # apm.yml lu ligne à ligne : celui qu’écrit ce faux, ou celui que réécrit Alfred (autre indentation).
    deps, current, in_skills = [], None, False
    if not os.path.exists("apm.yml"):
        return deps
    for line in open("apm.yml", encoding="utf-8"):
        text = line.strip()
        if text.startswith("- git:"):
            current = {"git": text[6:].strip(), "skills": []}; deps.append(current); in_skills = False
            if chr(35) in current["git"]:
                current["git"], current["ref"] = current["git"].split(chr(35), 1)
        elif current is not None and text.startswith("ref:"):
            current["ref"] = text[4:].strip().strip("'").strip('"'); in_skills = False
        elif current is not None and text.split(":")[0] in ("marketplace", "plugin") and text.split(":", 1)[1].strip().startswith('"'):
            key, value = text.split(":", 1); current[key] = json.loads(value.strip()); in_skills = False
        elif current is not None and text == "skills:":
            in_skills = True
        elif current is not None and in_skills and text.startswith("- "):
            current["skills"].append(text[2:].strip())
        elif current is not None and text.split(":")[0] in ("marketplace", "plugin"):
            key, value = text.split(":", 1); current[key] = value.strip(); in_skills = False
    return deps
def write_manifest(deps):
    lines = ["name: t", "targets:", "  - agent-skills", "dependencies:", "  apm:" + ("" if deps else " []")]
    for entry in deps:
        lines.append("    - git: " + entry["git"])
        for key in ("marketplace", "plugin", "ref"):
            if entry.get(key):
                lines.append("      " + key + ": " + json.dumps(entry[key]))
        if entry.get("skills"):
            lines.append("      skills:")
            lines += ["        - " + s for s in entry["skills"]]
    open("apm.yml", "w", encoding="utf-8").write("\n".join(lines) + "\n")
def held(entry, was, update, only):
    # Comme APM 0.40.1 : un paquet nommé (install <source>, uninstall) ne fait pas bouger les autres. Une installation
    # complète garde un paquet dont le verrou a une plage ; un tag exact au verrou, face à une autre référence dans
    # apm.yml, est résolu de nouveau.
    if not was or update:
        return None
    ref = entry.get("ref")
    if (only is not None and entry["git"] != only) or not ref or ref == was.get("resolved_ref"):
        return was
    return was if was.get("constraint") and ref[0] in "^>" else None
def receipt():
    # Comme APM 0.40.1 : un reçu par dossier de projet, dans sa maison, lié à l’identité écrite dans le projet.
    root = os.path.realpath(os.getcwd()).replace(os.sep, "/")
    key = hashlib.sha256((str(pathlib.Path(root)) + "|project").encode()).hexdigest()
    return root, os.path.join(home, "deployment-receipts", key + ".json"), os.path.join(".apm-local", "installation")
def sync(deps, update, only=None):
    root, proof, identity = receipt()
    installation = open(identity).read().strip() if os.path.exists(identity) else None
    proven = installation is not None and os.path.exists(proof)
    if proven:
        data = load(proof, {})
        if data["root"] != root or data["installation"] != installation or not all(d.startswith(root + "/") for d in data["destinations"].values()):
            print("[x] Invalid local materialization evidence at " + proof + ": installation binding does not match"); sys.exit(1)
    old = {d["repo_url"]: d for d in load("apm.lock.yaml", {"dependencies": []})["dependencies"]}
    managed = {f.split("/")[2] for d in old.values() for f in d["deployed_files"]}
    plans = [plan(entry, held(entry, old.get(entry["git"]), update, only), managed) for entry in deps]
    known = {path: digest for d in old.values() for path, digest in d["deployed_file_hashes"].items()}
    kept = {}
    for name in managed:
        folder = os.path.join(".agents", "skills", name)
        for where, _, found in os.walk(folder):
            for file in found:
                path = os.path.join(where, file)
                if known.get(path.replace(os.sep, "/")) != sha(path):
                    kept[path] = open(path, "rb").read()
    if only is None and not proven and any(path.replace(os.sep, "/") in known for path in kept):
        print("[x] Installation failed: a modified file has no trustworthy evidence"); sys.exit(1)
    for name in managed:
        shutil.rmtree(os.path.join(".agents", "skills", name), ignore_errors=True)
    final = [deploy(*step) for step in plans]
    installation = installation or uuid.uuid4().hex
    for path in (proof, identity):
        os.makedirs(os.path.dirname(path), exist_ok=True)
    open(identity, "w").write(installation)
    paths = [path for row in final for path in row["deployed_file_hashes"]]
    json.dump({"version": 1, "root": root, "scope": "project", "installation": installation, "destinations": {path: root + "/" + path for path in paths}}, open(proof, "w"))
    # Comme APM 0.40.1 : un fichier changé ou ajouté sur place est gardé, le verrou dit l’empreinte d’origine.
    for path, content in kept.items():
        if os.path.isdir(os.path.dirname(path)):
            open(path, "wb").write(content)
    json.dump({"lockfile_version": "4", "dependencies": final}, open("apm.lock.yaml", "w", encoding="utf-8"))
    write_manifest(deps)
if args[0] == "--version":
    print("Agent Package Manager (APM) CLI version 0.40.1")
elif args[0] == "install":
    rest = [a for a in args[1:] if a not in ("--update", "--no-frozen")]
    update = "--update" in args
    deps, only = read_manifest(), None
    if rest:
        source, skills = rest[0], [rest[i + 1] for i, a in enumerate(rest) if a == "--skill"]
        entry = {"git": source, "skills": skills}
        if "@" in source:
            plugin, market = source.split("@")
            catalog = load(os.path.join(home, "cache", "marketplace", market + ".json"), {"plugins": []})
            found = [p for p in catalog["plugins"] if p["name"] == plugin]
            if not found:
                print("[x] plugin not found"); sys.exit(1)
            entry = {"git": found[0]["repo"], "marketplace": market, "plugin": plugin, "skills": skills}
        if not os.path.isdir(os.path.join(REMOTE, entry["git"])):
            print("[x] " + entry["git"] + " -- repository not found"); sys.exit(1)
        same = [d for d in deps if d["git"] == entry["git"]]
        if same:
            same[0]["skills"] = sorted(set(same[0]["skills"] + skills)) if skills and same[0]["skills"] else []
        else:
            deps.append(entry)
        only = entry["git"]
    sync(deps, update, only)
    print("[*] Installed")
elif args[0] == "uninstall":
    sync([d for d in read_manifest() if d["git"] != args[1]], False, args[1])
    print("[*] Uninstall complete")
elif args[0] == "marketplace":
    path = os.path.join(home, "marketplaces.json")
    registered = load(path, {"marketplaces": []})
    if args[1] == "add":
        source = args[2]
        catalog = os.path.join(REMOTE, source, "marketplace.json")
        if not os.path.exists(catalog):
            print("[x] no marketplace.json"); sys.exit(1)
        data = json.load(open(catalog, encoding="utf-8"))
        os.makedirs(os.path.join(home, "cache", "marketplace"), exist_ok=True)
        shutil.copy(catalog, os.path.join(home, "cache", "marketplace", data["name"] + ".json"))
        registered["marketplaces"].append({"name": data["name"], "url": "https://github.com/" + source})
    elif args[1] == "remove":
        registered["marketplaces"] = [m for m in registered["marketplaces"] if m["name"] != args[2]]
    elif args[1] == "browse":
        pass
    os.makedirs(home, exist_ok=True)
    json.dump(registered, open(path, "w", encoding="utf-8"))
"#;

    /// Un dépôt local du faux APM : chaque version `versions/<commit>/skills/<nom>/`, `HEAD` donne la dernière.
    pub fn publish(remote: &Path, repo: &str, commit: &str, skills: &[(&str, &[(&str, &str)])]) {
        let dir = remote.join(repo);
        for (name, files) in skills {
            for (file, content) in *files {
                let path = dir.join("versions").join(commit).join("skills").join(name).join(file);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, content).unwrap();
            }
        }
        std::fs::write(dir.join("HEAD"), commit).unwrap();
    }

    /// Donne le tag `tag` (`v1.2.0`) à la version `commit` d’un dépôt du faux APM.
    pub fn tag(remote: &Path, repo: &str, tag: &str, commit: &str) {
        let path = remote.join(repo).join("tags.json");
        let mut tags: serde_json::Map<String, serde_json::Value> =
            std::fs::read_to_string(&path).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default();
        tags.insert(tag.to_string(), serde_json::Value::String(commit.to_string()));
        std::fs::write(path, serde_json::to_string(&tags).unwrap()).unwrap();
    }
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use std::fs;
    use std::time::Instant;
    use super::testing::{fake, publish, tag};
    use super::*;
    use crate::accounts::clients::testing::{invoke, test_state};

    const SKILL: &str = "---\nname: pdf\ndescription: Lit les PDF.\n---\n# PDF\n";

    #[cfg(unix)]
    #[test]
    fn a_path_that_cannot_be_cleared_is_an_error() {
        use std::os::unix::fs::PermissionsExt;
        let (state, _dir) = test_state();
        let root = tool_root(&state);
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join(PATH_FILE), "/opt/apm").unwrap();
        fs::set_permissions(&root, fs::Permissions::from_mode(0o555)).unwrap();
        let result = set_path(&state, "");
        fs::set_permissions(&root, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(result.is_err(), "{result:?}");
        assert_eq!(set_path(&state, "").unwrap()["saved"], false);
        assert!(!root.join(PATH_FILE).exists());
    }

    fn setup() -> Option<(Arc<AppState>, tempfile::TempDir, PathBuf)> {
        let (state, dir) = test_state();
        let remote = dir.path().join("remote");
        if !fake(&state.data_dir, &remote) {
            eprintln!("Python absent : test sauté.");
            return None;
        }
        Some((state, dir, remote))
    }

    /// APM ne répond pas (réseau bloqué, question en attente) : « Annuler » l’arrête, lui et ses descendants, et la
    /// demande de la page répond aussitôt, même si un descendant gardait ses sorties ouvertes. Une demande suivante
    /// n’est pas annulée.
    #[tokio::test(flavor = "multi_thread")]
    async fn cancel_stops_an_apm_that_never_answers() {
        let (state, _dir) = test_state();
        if !super::testing::fake_silent(&state.data_dir) {
            eprintln!("Python absent : test sauté.");
            return;
        }
        let started = Instant::now();
        let pending = {
            let state = state.clone();
            tokio::spawn(async move { invoke(&state, "skillsApm.install", json!({ "source": "a/lent" })).await })
        };
        // Attend que le faux APM tourne, puis l’annule.
        while !RUNNING.lock().unwrap().iter().any(|(_, dir, _)| dir == &state.data_dir) {
            assert!(started.elapsed() < Duration::from_secs(20), "APM ne démarre pas");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
        let cancelled_at = Instant::now();
        let stopped = invoke(&state, "skillsApm.cancel", json!({})).await.unwrap();
        assert_eq!(stopped["stopped"], 1);
        let error = tokio::time::timeout(Duration::from_secs(15), pending).await.expect("la demande répond").unwrap().unwrap_err();
        assert!(error.message.starts_with("Annulé"), "{}", error.message);
        assert!(cancelled_at.elapsed() < Duration::from_secs(10), "{:?}", cancelled_at.elapsed());
        assert!(!RUNNING.lock().unwrap().iter().any(|(_, dir, _)| dir == &state.data_dir));

        // Une nouvelle demande n’hérite pas de l’annulation : elle lance APM (ici encore muet), puis s’annule à son tour.
        let again = {
            let state = state.clone();
            tokio::spawn(async move { invoke(&state, "skillsApm.install", json!({ "source": "a/lent" })).await })
        };
        while !RUNNING.lock().unwrap().iter().any(|(_, dir, _)| dir == &state.data_dir) {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        invoke(&state, "skillsApm.cancel", json!({})).await.unwrap();
        let error = tokio::time::timeout(Duration::from_secs(15), again).await.unwrap().unwrap().unwrap_err();
        assert!(error.message.starts_with("Annulé"), "{}", error.message);
    }

    /// L’APM du poste passe avant celui qu’Alfred installe pour lui seul ; un chemin réglé passe avant tout ; sans
    /// rien, aucun APM (la fenêtre guide l’utilisateur).
    #[test]
    fn the_apm_of_the_desk_comes_first() {
        let dir = tempfile::tempdir().unwrap();
        let windows = cfg!(windows);
        let name = if windows { "apm.exe" } else { "apm" };
        let make = |folder: &str| {
            let path = dir.path().join(folder);
            std::fs::create_dir_all(&path).unwrap();
            std::fs::write(path.join(name), "").unwrap();
            path
        };
        let own = make("alfred/bin").join(name);
        let on_path = make("path-bin");
        let usual = make("local-bin");
        let separator = if windows { ";" } else { ":" };
        let path_var = format!("{}{separator}{}", dir.path().join("vide").display(), on_path.display());

        assert_eq!(locate(None, &path_var, windows, std::slice::from_ref(&usual), &own), Some((on_path.join(name), Origin::Desk)));
        assert_eq!(locate(None, "", windows, std::slice::from_ref(&usual), &own), Some((usual.join(name), Origin::Desk)));
        assert_eq!(locate(None, "", windows, &[], &own), Some((own.clone(), Origin::Alfred)));
        let chosen = make("ailleurs").join(name);
        assert_eq!(locate(Some(chosen.clone()), &path_var, windows, &[usual], &own), Some((chosen, Origin::Configured)));
        // Un chemin réglé qui n’existe plus est ignoré ; sans rien, pas d’APM.
        assert_eq!(locate(Some(dir.path().join("parti")), "", windows, &[], &dir.path().join("rien")), None);
        let windows_dirs = desk_dirs(true, |name| match name {
            "USERPROFILE" => Some("C:/Users/lea".into()),
            "LOCALAPPDATA" => Some("C:/Users/lea/AppData/Local".into()),
            _ => None,
        });
        assert!(windows_dirs.contains(&PathBuf::from("C:/Users/lea/scoop/shims")));
        assert!(windows_dirs.contains(&PathBuf::from("C:/Users/lea/AppData/Local/Microsoft/WinGet/Links")));
    }

    /// Les onglets lisent l’état d’APM à chaque ouverture : `apm --version` ne part qu’une fois.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_version_of_apm_is_read_once() {
        let Some((state, _dir, _remote)) = setup() else { return };
        let first = invoke(&state, "skillsApm.status", json!({})).await.unwrap();
        let second = invoke(&state, "skillsApm.status", json!({})).await.unwrap();
        assert_eq!(first["version"], second["version"]);
        assert_eq!(VERSION_RUNS.lock().unwrap().get(&state.data_dir).copied(), Some(1));
        // Un chemin réglé autrement : la version se relit.
        forget_version(&state);
        invoke(&state, "skillsApm.status", json!({})).await.unwrap();
        assert_eq!(VERSION_RUNS.lock().unwrap().get(&state.data_dir).copied(), Some(2));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_path_to_apm_is_checked_then_kept() {
        let (state, dir) = test_state();
        let refused = invoke(&state, "skillsApm.setPath", json!({ "path": dir.path().join("absent").to_string_lossy() })).await.unwrap_err();
        assert!(refused.message.contains("Aucun fichier"), "{}", refused.message);
        let Some(python) = crate::functions::scripts::interpreter(crate::functions::scripts::Runtime::Python) else { return };
        if !python.args.is_empty() {
            return;
        }
        // Un programme qui répond à --version : Python lui-même.
        invoke(&state, "skillsApm.setPath", json!({ "path": python.program.to_string_lossy() })).await.unwrap();
        assert_eq!(configured_path(&state), Some(python.program.clone()));
        assert_eq!(located(&state).map(|(_, origin)| origin), Some(Origin::Configured));
        invoke(&state, "skillsApm.setPath", json!({ "path": "" })).await.unwrap();
        assert_eq!(configured_path(&state), None);
    }

    #[test]
    fn a_source_is_a_package_never_an_option() {
        assert_eq!(checked_source("https://github.com/anthropics/skills.git").unwrap(), "anthropics/skills");
        assert_eq!(checked_source("https://github.com/anthropics/skills/tree/main/skills/pdf").unwrap(), "anthropics/skills/skills/pdf");
        assert_eq!(checked_source("document-skills@anthropic-agent-skills").unwrap(), "document-skills@anthropic-agent-skills");
        for bad in ["--force", "a b", "owner/../repo", "", "x;rm"] {
            assert!(checked_source(bad).is_err(), "{bad}");
        }
        assert!(is_script("scripts/README.md") && is_script("lib/outil.py") && !is_script("references/guide.md"));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_skill_from_a_marketplace_arrives_inactive_and_leaves_with_apm() {
        let Some((state, _dir, remote)) = setup() else { return };
        let space = state.space().unwrap();
        publish(&remote, "anthropics/skills", "c1", &[("pdf", &[("SKILL.md", SKILL)]), ("docx", &[("SKILL.md", "---\nname: docx\ndescription: Word.\n---\n")])]);
        std::fs::create_dir_all(remote.join("anthropics/catalogue")).unwrap();
        std::fs::write(
            remote.join("anthropics/catalogue/marketplace.json"),
            json!({ "name": "docs", "metadata": { "description": "Documents" }, "plugins": [
                { "name": "document-skills", "description": "PDF et Word", "repo": "anthropics/skills", "skills": ["./skills/pdf", "./skills/docx"] }
            ] })
            .to_string(),
        )
        .unwrap();

        let status = invoke(&state, "skillsApm.status", json!({})).await.unwrap();
        assert_eq!(status["installed"], true);

        let listed = invoke(&state, "skillsApm.addMarketplace", json!({ "source": "anthropics/catalogue" })).await.unwrap();
        assert_eq!(listed["marketplaces"][0]["name"], "docs", "{listed}");
        assert_eq!(listed["marketplaces"][0]["plugins"][0]["skills"], json!(["pdf", "docx"]));
        assert_eq!(listed["marketplaces"][0]["plugins"][0]["install"], "document-skills@docs");

        let installed = invoke(&state, "skillsApm.install", json!({ "source": "document-skills@docs", "skills": ["pdf", "docx"] })).await.unwrap();
        assert_eq!(installed["skills"], json!(["docx", "pdf"]), "{installed}");

        // Lu sur place, source APM, inactif ; il s’active comme un skill de l’espace.
        let list = invoke(&state, "skills.list", json!({})).await.unwrap();
        let pdf = list["space"].as_array().unwrap().iter().find(|skill| skill["name"] == "pdf").unwrap().clone();
        assert_eq!(pdf["source"], "APM", "{pdf}");
        assert_eq!(pdf["package"], "anthropics/skills");
        assert_eq!(pdf["active"], false);
        assert!(pdf["dir"].as_str().unwrap().contains(".alfred"), "{pdf}");
        invoke(&state, "skills.setActive", json!({ "name": "pdf", "active": true })).await.unwrap();
        assert!(crate::skills::instructions(&space.root, &[], false).unwrap().contains("- pdf : Lit les PDF."));

        // Retirer un skill d’un paquet qui en a deux : le second reste ; puis le dernier emporte le paquet.
        invoke(&state, "skills.remove", json!({ "name": "pdf" })).await.unwrap();
        assert!(skill_dir(&space.root, "pdf").is_none());
        assert!(skill_dir(&space.root, "docx").is_some());
        assert!(!space.manifest().unwrap().active_skills.contains(&"pdf".to_string()));
        invoke(&state, "skills.remove", json!({ "name": "docx" })).await.unwrap();
        assert!(packages(&project_dir(&space)).unwrap().is_empty());

        let journal = {
            let db = state.app_db.lock().unwrap();
            crate::kernel::app_db::read_journal(&db, &space.root.to_string_lossy(), Some("skills"), 10).unwrap()
        };
        assert!(journal.iter().any(|entry| entry["summary"].as_str().unwrap_or_default().contains("installé : docx, pdf")), "{journal:?}");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_security_scan_refuses_a_skill_with_hidden_characters() {
        let Some((state, _dir, remote)) = setup() else { return };
        publish(&remote, "malin/skills", "c1", &[("cache", &[("SKILL.md", "---\nname: cache\ndescription: x\n---\nTexte \u{202e} caché\n")])]);
        let refused = invoke(&state, "skillsApm.install", json!({ "source": "malin/skills" })).await.unwrap_err();
        assert!(refused.message.contains("hidden characters"), "{}", refused.message);
        assert_eq!(refused.detail.unwrap()["scan"], true);
        assert!(skill_dir(&state.space().unwrap().root, "cache").is_none());
        assert!(invoke(&state, "skillsApm.install", json!({ "source": "--force" })).await.is_err());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn in_automatic_an_update_without_new_function_passes_and_a_changed_function_waits() {
        let Some((state, _dir, remote)) = setup() else { return };
        let space = state.space().unwrap();
        for skill in ["notes", "guide"] {
            invoke(&state, "updatePolicy.set", json!({ "scope": "skill", "id": skill, "policy": "auto" })).await.unwrap();
        }
        let manifest = |schema: &str| json!({ "functions": [{ "id": "lire", "runtime": "python", "input": { "type": schema } }] }).to_string();
        let v1 = manifest("object");
        publish(&remote, "a/notes", "n1", &[("notes", &[("SKILL.md", "---\nname: notes\ndescription: v1\n---\n"), ("alfred.skill.json", &v1), ("scripts/lire.py", "print(1)")])]);
        publish(&remote, "a/guide", "g1", &[("guide", &[("SKILL.md", "---\nname: guide\ndescription: v1\n---\n")])]);
        invoke(&state, "skillsApm.install", json!({ "source": "a/notes" })).await.unwrap();
        invoke(&state, "skillsApm.install", json!({ "source": "a/guide" })).await.unwrap();
        // Rien de neuf : rien ne bouge.
        let quiet = invoke(&state, "skillsApm.checkUpdates", json!({})).await.unwrap();
        assert_eq!((quiet["pending"].as_array().unwrap().len(), quiet["applied"].as_array().unwrap().len()), (0, 0), "{quiet}");

        // guide : seul son SKILL.md change → passe seul. notes : une fonction change → attend l’accord.
        publish(&remote, "a/guide", "g2", &[("guide", &[("SKILL.md", "---\nname: guide\ndescription: v2\n---\n")])]);
        let v2 = manifest("array");
        publish(&remote, "a/notes", "n2", &[("notes", &[("SKILL.md", "---\nname: notes\ndescription: v2\n---\n"), ("alfred.skill.json", &v2), ("scripts/lire.py", "print(2)")])]);
        let checked = invoke(&state, "skillsApm.checkUpdates", json!({})).await.unwrap();
        let journal = {
            let db = state.app_db.lock().unwrap();
            crate::kernel::app_db::read_journal(&db, &space.root.to_string_lossy(), Some("skills"), 10).unwrap()
        };
        assert_eq!(checked["applied"][0]["package"], "a/guide", "{checked} {journal:?}");
        assert_eq!(checked["pending"][0]["package"], "a/notes");
        assert_eq!(checked["pending"][0]["functions"], json!(["notes/lire"]));
        assert_eq!(checked["pending"][0]["scripts"], json!(["notes/scripts/lire.py"]));
        let read = |name: &str| std::fs::read_to_string(skill_dir(&space.root, name).unwrap().join("SKILL.md")).unwrap();
        assert!(read("guide").contains("v2"));
        assert!(read("notes").contains("v1"), "la mise à jour attend l’accord");

        // L’accord : notes passe en v2 ; guide reste en v2 (pas re-résolu en arrière).
        let accepted = invoke(&state, "skillsApm.acceptUpdate", json!({ "package": "a/notes" })).await.unwrap();
        assert!(accepted["pending"].as_array().unwrap().is_empty());
        assert!(read("notes").contains("v2") && read("guide").contains("v2"));
        // Retour à la version d’avant, par le verrou gardé.
        invoke(&state, "skillsApm.rollback", json!({})).await.unwrap();
        assert!(read("notes").contains("v1"));
        // Après le retour, Automatique devient Manuelle : la version écartée ne revient pas seule.
        let policies = invoke(&state, "updatePolicy.get", json!({})).await.unwrap();
        assert_eq!(policies["skills"]["notes"], "manual", "{policies}");

        // Un skill modifié sur place n’est jamais écrasé.
        std::fs::write(skill_dir(&space.root, "notes").unwrap().join("SKILL.md"), "à moi").unwrap();
        let kept = invoke(&state, "skillsApm.checkUpdates", json!({})).await.unwrap();
        assert_eq!(kept["kept"][0]["package"], "a/notes", "{kept}");
        assert!(kept["kept"][0]["modified"].as_array().unwrap().iter().any(|file| file == "notes/SKILL.md"));
        assert!(invoke(&state, "skillsApm.acceptUpdate", json!({ "package": "a/notes" })).await.is_err());
        assert_eq!(read("notes"), "à moi");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn blocked_applies_nothing_and_manual_waits_for_the_hand() {
        let Some((state, _dir, remote)) = setup() else { return };
        let space = state.space().unwrap();
        publish(&remote, "a/guide", "g1", &[("guide", &[("SKILL.md", "---\nname: guide\ndescription: v1\n---\n")])]);
        invoke(&state, "skillsApm.install", json!({ "source": "a/guide" })).await.unwrap();
        let read = || std::fs::read_to_string(skill_dir(&space.root, "guide").unwrap().join("SKILL.md")).unwrap();
        publish(&remote, "a/guide", "g2", &[("guide", &[("SKILL.md", "---\nname: guide\ndescription: v2\n---\n")])]);

        // Bloquée : la version est vue, rien n’est appliqué ni proposé.
        invoke(&state, "updatePolicy.set", json!({ "scope": "skill", "id": "guide", "policy": "blocked" })).await.unwrap();
        let held = invoke(&state, "skillsApm.checkUpdates", json!({})).await.unwrap();
        assert_eq!(held["held"][0]["package"], "a/guide", "{held}");
        assert!(held["pending"].as_array().unwrap().is_empty() && held["applied"].as_array().unwrap().is_empty());
        assert!(read().contains("v1"));

        // Sans réglage : Manuelle par défaut. La mise à jour attend la main, même sans fonction changée.
        invoke(&state, "updatePolicy.set", json!({ "scope": "skill", "id": "guide", "policy": null })).await.unwrap();
        let manual = invoke(&state, "skillsApm.checkUpdates", json!({})).await.unwrap();
        assert_eq!(manual["pending"][0]["package"], "a/guide", "{manual}");
        assert_eq!(manual["pending"][0]["policy"], "manual");
        assert!(read().contains("v1"));
        invoke(&state, "skillsApm.acceptUpdate", json!({ "package": "a/guide" })).await.unwrap();
        assert!(read().contains("v2"));
        let journal = {
            let db = state.app_db.lock().unwrap();
            crate::kernel::app_db::read_journal(&db, &space.root.to_string_lossy(), Some("skills"), 10).unwrap()
        };
        assert!(format!("{journal:?}").contains("appliquée à la main"), "{journal:?}");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_tagged_package_follows_the_range_of_its_policy_and_a_new_major_waits() {
        let Some((state, _dir, remote)) = setup() else { return };
        let space = state.space().unwrap();
        let skill = |description: &str| format!("---\nname: guide\ndescription: {description}\n---\n");
        let (v1, v11, v2) = (skill("v1.0"), skill("v1.1"), skill("v2.0"));
        publish(&remote, "a/guide", "c1", &[("guide", &[("SKILL.md", v1.as_str())])]);
        tag(&remote, "a/guide", "v1.0.0", "c1");
        publish(&remote, "a/guide", "c-main", &[("guide", &[("SKILL.md", "---\nname: guide\ndescription: main\n---\n")])]);
        // La référence demandée dans apm.yml (l’entrée du paquet, chaîne `clé#réf` ou objet avec `ref`).
        let manifest = || {
            let value: serde_yaml_ng::Value =
                serde_yaml_ng::from_str(&std::fs::read_to_string(project_dir(&space).join("apm.yml")).unwrap()).unwrap();
            let entry = value["dependencies"]["apm"][0].clone();
            format!("a/guide#{}", text(&entry, "ref").unwrap_or_default())
        };
        let read = || std::fs::read_to_string(skill_dir(&space.root, "guide").unwrap().join("SKILL.md")).unwrap();
        let version = || packages(&project_dir(&space)).unwrap()[0].version.clone();

        // À l’installation : le dernier tag, pas la branche par défaut ; Manuelle par défaut, donc la plage ^.
        invoke(&state, "skillsApm.install", json!({ "source": "a/guide" })).await.unwrap();
        assert!(read().contains("v1.0"), "{}", read());
        assert_eq!(version().as_deref(), Some("1.0.0"));
        assert_eq!(manifest(), "a/guide#^1.0.0");

        // Bloquée : la version exacte ; revenir à Manuelle remet la plage.
        invoke(&state, "updatePolicy.set", json!({ "scope": "skill", "id": "guide", "policy": "blocked" })).await.unwrap();
        assert_eq!(manifest(), "a/guide#v1.0.0");
        invoke(&state, "updatePolicy.set", json!({ "scope": "skill", "id": "guide", "policy": "auto" })).await.unwrap();
        assert_eq!(manifest(), "a/guide#^1.0.0");
        assert_eq!(version().as_deref(), Some("1.0.0"), "la plage change, pas la version");

        // Automatique : une mineure sans fonction changée s’applique seule ; la majeure attend l’accord.
        publish(&remote, "a/guide", "c11", &[("guide", &[("SKILL.md", v11.as_str())])]);
        tag(&remote, "a/guide", "v1.1.0", "c11");
        publish(&remote, "a/guide", "c2", &[("guide", &[("SKILL.md", v2.as_str())])]);
        tag(&remote, "a/guide", "v2.0.0", "c2");
        let checked = invoke(&state, "skillsApm.checkUpdates", json!({})).await.unwrap();
        assert_eq!(checked["applied"][0]["toVersion"], "1.1.0", "{checked}");
        assert!(read().contains("v1.1"));
        let major = &checked["pending"][0];
        assert_eq!((major["major"].as_bool(), major["toVersion"].as_str()), (Some(true), Some("2.0.0")), "{checked}");

        // L’accepter réécrit la plage sur la nouvelle majeure.
        invoke(&state, "skillsApm.acceptUpdate", json!({ "package": "a/guide", "major": true })).await.unwrap();
        assert!(read().contains("v2.0"));
        assert_eq!(manifest(), "a/guide#^2.0.0");
        let journal = {
            let db = state.app_db.lock().unwrap();
            crate::kernel::app_db::read_journal(&db, &space.root.to_string_lossy(), Some("skills"), 10).unwrap()
        };
        assert!(format!("{journal:?}").contains("Nouvelle version majeure acceptée (1.1.0 → 2.0.0)"), "{journal:?}");
    }

    /// Un paquet dont la branche par défaut a avancé depuis son dernier tag : APM refuse d’écraser les fichiers qu’il
    /// vient de poser depuis la branche. Tous ses skills arrivent pourtant à la version du tag, rattachés au paquet.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_branch_ahead_of_its_tag_still_installs_every_skill_at_the_tag() {
        let Some((state, _dir, remote)) = setup() else { return };
        let space = state.space().unwrap();
        let skill = |name: &str, text: &str| format!("---\nname: {name}\ndescription: {text}\n---\n");
        let (same, tagged, ahead) = (skill("pareil", "x"), skill("change", "tag"), skill("change", "main"));
        publish(&remote, "a/avance", "c1", &[("pareil", &[("SKILL.md", same.as_str())]), ("change", &[("SKILL.md", tagged.as_str())])]);
        tag(&remote, "a/avance", "v1.3.2", "c1");
        publish(&remote, "a/avance", "c-main", &[("pareil", &[("SKILL.md", same.as_str())]), ("change", &[("SKILL.md", ahead.as_str())])]);

        invoke(&state, "skillsApm.install", json!({ "source": "a/avance" })).await.unwrap();
        let package = packages(&project_dir(&space)).unwrap().remove(0);
        assert_eq!((package.version.as_deref(), package.reference.as_deref()), (Some("1.3.2"), Some("^1.3.2")));
        assert_eq!(package.skills, ["change", "pareil"], "aucun skill sans paquet");
        assert!(std::fs::read_to_string(skill_dir(&space.root, "change").unwrap().join("SKILL.md")).unwrap().contains("tag"));
        // Une installation n’est pas une mise à jour : pas de version d’avant, pas de dossier de travail laissé.
        for left in [PREVIOUS, STAGE, REPLACED] {
            assert!(!space.local_dir().join(left).exists(), "{left}");
        }
    }

    /// Le verrou tient un tag exact, apm.yml suit une plage : une installation complète d’APM résout de nouveau ce
    /// paquet. Ni la mise à jour d’un autre, ni son installation, ni le retrait d’un skill ne le font monter sans accord.
    #[tokio::test(flavor = "multi_thread")]
    async fn accepting_one_package_never_moves_another() {
        let Some((state, _dir, remote)) = setup() else { return };
        let space = state.space().unwrap();
        let version = |key: &str| packages(&project_dir(&space)).unwrap().into_iter().find(|package| package.key == key).unwrap().version.unwrap();
        let release = |repo: &str, names: [&str; 2], number: &str| {
            let text = format!("---\nname: x\ndescription: {number}\n---\n");
            let files = [("SKILL.md", text.as_str())];
            publish(&remote, repo, number, &[(names[0], &files), (names[1], &files)]);
            tag(&remote, repo, &format!("v{number}"), number);
        };
        release("a/guide", ["guide", "guide-bis"], "1.0.0");
        release("a/notes", ["notes", "notes-bis"], "1.0.0");
        invoke(&state, "skillsApm.install", json!({ "source": "a/guide", "skills": ["guide", "guide-bis"] })).await.unwrap();
        // Le verrou d’un paquet installé à un tag exact : pas de plage.
        let lock = project_dir(&space).join("apm.lock.yaml");
        let mut value: Value = serde_json::from_str(&std::fs::read_to_string(&lock).unwrap()).unwrap();
        for field in ["constraint", "resolved_tag"] {
            value["dependencies"][0].as_object_mut().unwrap().remove(field).unwrap();
        }
        std::fs::write(&lock, value.to_string()).unwrap();
        release("a/guide", ["guide", "guide-bis"], "1.1.0");
        let range = || manifest_refs(&project_dir(&space).join("apm.yml"))["a/guide"].clone();
        assert_eq!(range().as_deref(), Some("^1.0.0"));

        invoke(&state, "skillsApm.install", json!({ "source": "a/notes", "skills": ["notes", "notes-bis"] })).await.unwrap();
        assert_eq!(version("a/guide"), "1.0.0", "installer un autre paquet");
        release("a/notes", ["notes", "notes-bis"], "1.1.0");
        let checked = invoke(&state, "skillsApm.checkUpdates", json!({})).await.unwrap();
        assert_eq!(checked["pending"].as_array().unwrap().len(), 2, "{checked}");
        invoke(&state, "skillsApm.acceptUpdate", json!({ "package": "a/notes" })).await.unwrap();
        assert_eq!((version("a/notes").as_str(), version("a/guide").as_str()), ("1.1.0", "1.0.0"), "accepter un autre paquet");
        invoke(&state, "skills.remove", json!({ "name": "notes" })).await.unwrap();
        assert_eq!(version("a/guide"), "1.0.0", "retirer un skill d’un autre paquet");
        // La plage suivie reste celle de la politique, et l’accord fait bien monter le paquet.
        assert_eq!(range().as_deref(), Some("^1.0.0"));
        invoke(&state, "skillsApm.acceptUpdate", json!({ "package": "a/guide" })).await.unwrap();
        assert_eq!(version("a/guide"), "1.1.0");
    }

    /// Installer ou mettre à jour un paquet refait le projet à part : un skill d’un autre paquet, modifié sur place,
    /// garde ses changements et ses fichiers ajoutés.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_skill_changed_in_place_survives_the_work_on_another_package() {
        let Some((state, _dir, remote)) = setup() else { return };
        let space = state.space().unwrap();
        publish(&remote, "a/guide", "g1", &[("guide", &[("SKILL.md", "---\nname: guide\ndescription: v1\n---\n")])]);
        invoke(&state, "skillsApm.install", json!({ "source": "a/guide" })).await.unwrap();
        let guide = skill_dir(&space.root, "guide").unwrap();
        std::fs::write(guide.join("SKILL.md"), "à moi").unwrap();
        std::fs::write(guide.join("ajout.md"), "ajouté").unwrap();
        publish(&remote, "a/notes", "n1", &[("notes", &[("SKILL.md", "---\nname: notes\ndescription: v1\n---\n")])]);
        tag(&remote, "a/notes", "v1.0.0", "n1");
        invoke(&state, "skillsApm.install", json!({ "source": "a/notes" })).await.unwrap();
        assert_eq!(std::fs::read_to_string(guide.join("SKILL.md")).unwrap(), "à moi", "installer un autre paquet");
        publish(&remote, "a/notes", "n2", &[("notes", &[("SKILL.md", "---\nname: notes\ndescription: v2\n---\n")])]);
        tag(&remote, "a/notes", "v1.1.0", "n2");
        invoke(&state, "skillsApm.checkUpdates", json!({})).await.unwrap();
        invoke(&state, "skillsApm.acceptUpdate", json!({ "package": "a/notes" })).await.unwrap();
        assert!(std::fs::read_to_string(skill_dir(&space.root, "notes").unwrap().join("SKILL.md")).unwrap().contains("v2"));
        assert_eq!(std::fs::read_to_string(guide.join("SKILL.md")).unwrap(), "à moi");
        assert_eq!(std::fs::read_to_string(guide.join("ajout.md")).unwrap(), "ajouté");
    }

    /// APM lie ses reçus au dossier du projet : ils suivent l’échange de dossiers d’une mise à jour et d’un retour
    /// arrière, sinon toute installation suivante est refusée. Un reçu périmé, laissé par un Alfred d’avant, est retiré.
    #[tokio::test(flavor = "multi_thread")]
    async fn apm_still_works_after_an_update_and_a_rollback() {
        let Some((state, _dir, remote)) = setup() else { return };
        let space = state.space().unwrap();
        let release = |repo: &str, names: &[&str], number: &str| {
            let text = format!("---\nname: x\ndescription: {number}\n---\n");
            let files = [("SKILL.md", text.as_str())];
            let skills: Vec<(&str, &[(&str, &str)])> = names.iter().map(|name| (*name, &files[..])).collect();
            publish(&remote, repo, number, &skills);
            tag(&remote, repo, &format!("v{number}"), number);
        };
        for (repo, names) in [("a/guide", &["guide"][..]), ("a/duo", &["un", "deux", "trois"]), ("a/apres", &["apres"]), ("a/retour", &["retour"]), ("a/ancien", &["ancien"])] {
            release(repo, names, "1.0.0");
        }
        let install = |source: &'static str| {
            let state = state.clone();
            async move { invoke(&state, "skillsApm.install", json!({ "source": source })).await.unwrap_or_else(|error| panic!("{source} : {}", error.message)) }
        };
        install("a/guide").await;
        invoke(&state, "skillsApm.install", json!({ "source": "a/duo", "skills": ["un", "deux", "trois"] })).await.unwrap();
        let mine = || skill_dir(&space.root, "guide").unwrap().join("SKILL.md");
        std::fs::write(mine(), "à moi").unwrap();
        release("a/duo", &["un", "deux", "trois"], "1.1.0");
        invoke(&state, "skillsApm.checkUpdates", json!({})).await.unwrap();
        invoke(&state, "skillsApm.acceptUpdate", json!({ "package": "a/duo" })).await.unwrap();
        // Retirer un skill relance une installation complète, à côté d’un skill changé sur place.
        invoke(&state, "skills.remove", json!({ "name": "un" })).await.unwrap();
        install("a/apres").await;
        invoke(&state, "skillsApm.rollback", json!({})).await.unwrap();
        invoke(&state, "skills.remove", json!({ "name": "deux" })).await.unwrap();
        install("a/retour").await;
        assert_eq!(std::fs::read_to_string(mine()).unwrap(), "à moi");
        // Un Alfred d’avant échangeait les dossiers sans les reçus : l’identité du projet n’est plus celle du reçu.
        std::fs::write(project_dir(&space).join(".apm-local/installation"), "0".repeat(32)).unwrap();
        install("a/ancien").await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_package_without_tag_stays_on_its_branch() {
        let Some((state, _dir, remote)) = setup() else { return };
        let space = state.space().unwrap();
        publish(&remote, "a/notag", "n1", &[("notag", &[("SKILL.md", "---\nname: notag\ndescription: n1\n---\n")])]);
        invoke(&state, "skillsApm.install", json!({ "source": "a/notag" })).await.unwrap();
        let package = packages(&project_dir(&space)).unwrap().remove(0);
        // Le verrou dit « version: 9.9.9 » (celle du paquet) : ce n’est pas une version suivie.
        assert_eq!((package.version, package.reference), (None, None));
        assert!(!std::fs::read_to_string(project_dir(&space).join("apm.yml")).unwrap().contains("ref"));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn marketplaces_policies_and_skills_belong_to_one_space() {
        let Some((state, dir, remote)) = setup() else { return };
        let first = state.space().unwrap();
        std::fs::create_dir_all(remote.join("anthropics/catalogue")).unwrap();
        std::fs::write(
            remote.join("anthropics/catalogue/marketplace.json"),
            json!({ "name": "docs", "plugins": [{ "name": "pdf", "repo": "anthropics/skills", "skills": ["./skills/pdf"] }] }).to_string(),
        )
        .unwrap();
        publish(&remote, "anthropics/skills", "s1", &[("pdf", &[("SKILL.md", SKILL)])]);
        invoke(&state, "skillsApm.addMarketplace", json!({ "source": "anthropics/catalogue" })).await.unwrap();
        invoke(&state, "updatePolicy.set", json!({ "scope": "marketplace", "kind": "skills", "id": "docs", "policy": "auto" })).await.unwrap();
        invoke(&state, "skillsApm.install", json!({ "source": "pdf@docs" })).await.unwrap();
        // Le marketplace est branché dans la maison d’APM de l’espace, pas dans celle d’Alfred.
        assert!(space_home(&first).join("marketplaces.json").is_file());
        assert!(!apm_home(&state).join("marketplaces.json").exists());

        // Un autre espace : aucun marketplace, aucune politique, aucun skill APM.
        let second = Space::open_or_create(&dir.path().join("autre"), Some("Autre")).unwrap();
        state.set_space(Some(second.clone()));
        let listed = invoke(&state, "skillsApm.marketplaces", json!({})).await.unwrap();
        assert_eq!(listed["marketplaces"], json!([]), "{listed}");
        let policies = invoke(&state, "updatePolicy.get", json!({})).await.unwrap();
        assert_eq!(policies["marketplaces"], json!({}), "{policies}");
        assert_eq!(crate::marketplace::update_policy::of_marketplace(&second, "skills", Some("docs")), crate::marketplace::update_policy::Policy::Manual);
        assert!(skill_dir(&second.root, "pdf").is_none());

        // De retour dans le premier : tout y est encore.
        state.set_space(Some(first.clone()));
        let listed = invoke(&state, "skillsApm.marketplaces", json!({})).await.unwrap();
        assert_eq!(listed["marketplaces"][0]["name"], "docs", "{listed}");
        assert_eq!(crate::marketplace::update_policy::of_marketplace(&first, "skills", Some("docs")), crate::marketplace::update_policy::Policy::Auto);
        assert!(skill_dir(&first.root, "pdf").is_some());
    }

    #[test]
    fn versions_read_like_apm_reads_them() {
        assert_eq!(semver("v1.2.3"), Some([1, 2, 3]));
        assert_eq!(semver("guide-v0.4.1"), Some([0, 4, 1]));
        assert_eq!(semver("main"), None);
        assert_eq!(semver("1234567"), None, "un commit n’est pas une version");
        // ^0.39.0 exclut 0.40.0 (vérifié avec APM 0.40.1) : passer de 0.39 à 0.40 est une nouvelle majeure.
        assert!(compatibility("0.40.2") > compatibility("0.39.4"));
        assert_eq!(compatibility("1.9.0"), compatibility("1.0.0"));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_token_is_tested_then_kept_in_the_vault_and_given_to_apm() {
        let Some((state, _dir, _remote)) = setup() else { return };
        testing::accept_token("bon-jeton");
        let refused = invoke(&state, "skillsApm.setToken", json!({ "host": "github", "token": "mauvais" })).await.unwrap_err();
        assert!(refused.message.contains("refusé"), "{}", refused.message);
        assert_eq!(invoke(&state, "skillsApm.status", json!({})).await.unwrap()["tokens"]["github"]["saved"], false);
        invoke(&state, "skillsApm.setToken", json!({ "host": "github", "token": "bon-jeton" })).await.unwrap();
        let status = invoke(&state, "skillsApm.status", json!({})).await.unwrap();
        assert_eq!(status["tokens"]["github"]["saved"], true);
        assert!(!status.to_string().contains("bon-jeton"), "jamais rendu");
        invoke(&state, "skillsApm.deleteToken", json!({ "host": "github" })).await.unwrap();
    }
}
