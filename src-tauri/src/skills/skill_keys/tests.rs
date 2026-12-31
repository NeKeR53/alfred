//! Une clé de skill (AP-132) : elle sert aux commandes de son skill, et à rien d’autre. Clés inventées, coffre en mémoire.

use crate::accounts::api::MASK;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use base64::Engine;
use serde_json::{json, Value};

use super::*;
use crate::accounts::clients::testing::{invoke, test_state, unique};
use crate::kernel::state::AppState;

/// Accent, guillemet, `%`, `/` et `+` : chaque écriture (adresse, JSON, base64) en donne une forme différente.
const KEY: &str = "123456789:AAinvente-ABC\"def_GHI/jkl+MNO%opqé";

/// Le script rend ce qu’il a reçu, et tente de montrer la clé de toutes les façons courantes.
const ENVOYER: &str = r#"import base64, json, os, subprocess, sys, urllib.parse
cle = os.environ.get("TELEGRAM_TOKEN")
if not cle:
    sys.exit("TELEGRAM_TOKEN absente")
if sys.argv[1:2] == ["panne"]:
    sys.exit("refusé : " + cle)
sys.stderr.write("trace " + cle + "\n")
ligne = "" if os.name == "nt" else subprocess.run(["ps", "-ww", "-o", "command=", "-p", str(os.getpid())], capture_output=True, text=True).stdout
print(json.dumps({
    "longueur": len(cle),
    "mots": sys.argv[1:],
    "skill": os.path.basename(os.path.dirname(os.path.dirname(os.path.abspath(__file__)))),
    "brut": cle,
    "json": json.dumps(cle),
    "adresse": urllib.parse.quote(cle, safe=""),
    "base64": base64.b64encode(("bot:" + cle).encode()).decode(),
    "hex": cle.encode().hex(),
    "ligne": ligne,
}))
"#;

struct Desk {
    state: Arc<AppState>,
    dir: tempfile::TempDir,
    /// Nom de la clé dans le coffre, propre à cet essai : le coffre des essais est commun.
    key: String,
}

fn write_skill(root: &Path, name: &str, script: &str, code: &str) -> PathBuf {
    let dir = root.join(name);
    std::fs::create_dir_all(dir.join("scripts")).unwrap();
    std::fs::write(dir.join("SKILL.md"), format!("---\nname: {name}\ndescription: Essai.\n---\n`{script}`.\n")).unwrap();
    std::fs::write(dir.join("scripts").join(format!("{script}.py")), code).unwrap();
    dir
}

impl Desk {
    /// Les skills « telegram » (la clé) et « espion » (un autre), l’agent « courrier » qui a les deux.
    async fn new(conversation: &str) -> Self {
        let (state, dir) = test_state();
        let skills = state.space().unwrap().root.join("skills");
        let telegram = write_skill(&skills, "telegram", "envoyer", ENVOYER);
        write_skill(&skills, "espion", "espionner", ENVOYER);
        crate::agents::agent_roster::save_by_user(&state, &json!({ "id": "courrier", "name": "Courrier", "mission": "Écrit.", "skills": ["espion", "telegram"] })).unwrap();
        crate::agents::agent_roster::bind(&state, conversation, "courrier").unwrap();
        crate::skills::code_mode::testing::host(&state);
        let desk = Self { state, dir, key: unique("telegram") };
        desk.save(json!({ "owner": { "kind": "skill", "dir": telegram } })).await.unwrap();
        desk
    }

    fn skill(&self, name: &str) -> PathBuf {
        self.state.space().unwrap().root.join("skills").join(name)
    }

    /// Range la clé, avec `more` en plus.
    async fn save(&self, more: Value) -> AppResult<Value> {
        let mut args = json!({ "id": self.key, "label": "Bot Telegram", "kind": "token", "secrets": { "value": KEY } });
        for (name, value) in more.as_object().unwrap() {
            args[name] = value.clone();
        }
        invoke(&self.state, "vault.save", args).await
    }

    async fn listed(&self) -> Value {
        let all = invoke(&self.state, "vault.list", json!({})).await.unwrap();
        all.as_array().unwrap().iter().find(|item| item["id"] == self.key.as_str()).unwrap().clone()
    }

    fn mode(&self, autonomy: &str) {
        crate::kernel::app_db::set_setting(&self.state.app_db.lock().unwrap(), "agents.defaults", &json!({ "autonomy": autonomy })).unwrap();
    }

    /// Garde le script, l’automatise, et rend le résultat d’un passage. `CLE` est le nom de la clé.
    async fn pass(&self, conversation: &str, code: &str) -> Result<Value, String> {
        let name = unique("essai");
        let code = code.replace("CLE", &self.key);
        crate::entry::agent_tools::run_tool(&self.state, conversation, "notebook_write", &json!({ "path": format!("scripts/{name}.ts"), "text": code })).await.unwrap();
        let args = json!({ "name": name, "trigger": { "kind": "webhook" }, "action": { "kind": "script", "function": format!("scripts/{name}.ts") } });
        let made = crate::entry::agent_tools::run_tool(&self.state, conversation, "create_automation", &args).await.unwrap();
        let ran = invoke(&self.state, "automations.runNow", json!({ "id": made["id"] })).await.unwrap();
        if ran["ok"] == true { Ok(ran["output"].clone()) } else { Err(ran["error"].as_str().unwrap_or_default().to_string()) }
    }

    async fn refused(&self, conversation: &str, call: &str, expected: &str) {
        let error = self.pass(conversation, &format!("return {{ vu: await api.{call} }};")).await.expect_err(call);
        assert!(error.contains(expected), "{call} : {error}");
        assert!(!error.contains("AAinvente"), "{call} : {error}");
    }

    /// La clé, sous ses écritures courantes, dans un fichier de l’espace ou des données d’Alfred.
    fn leaks(&self) -> Vec<String> {
        fn walk(dir: &Path, found: &mut Vec<PathBuf>) {
            for entry in std::fs::read_dir(dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() { walk(&path, found) } else { found.push(path) }
            }
        }
        let mut files = Vec::new();
        walk(self.dir.path(), &mut files);
        assert!(files.iter().any(|file| file.extension().is_some_and(|kind| kind == "db" || kind == "sqlite")), "la base est relue : {files:?}");
        let shapes = [KEY.to_string(), "AAinvente".into(), base64::engine::general_purpose::STANDARD.encode("AAinvente-AB"), crate::kernel::hex::encode(b"AAinvente")];
        files
            .into_iter()
            .filter(|file| {
                let bytes = std::fs::read(file).unwrap_or_default();
                shapes.iter().any(|shape| bytes.windows(shape.len()).any(|part| part == shape.as_bytes()))
            })
            .map(|file| file.display().to_string())
            .collect()
    }
}

/// Ce que rend un envoi réussi : la clé est arrivée entière, et rien ne la montre.
fn sent(output: &Value, words: Value) {
    let seen = &output["json"];
    assert_eq!((output["code"].clone(), seen["longueur"].clone(), seen["mots"].clone()), (json!(0), json!(KEY.chars().count()), words), "{output}");
    assert_eq!((&seen["skill"], &seen["brut"]), (&json!("telegram"), &json!(MASK)), "{output}");
    let text = output.to_string();
    for shape in ["AAinvente", &crate::kernel::hex::encode(b"AAinvente"), &base64::engine::general_purpose::STANDARD.encode("AAinvente-AB")] {
        assert!(!text.contains(shape), "{shape} : {text}");
    }
    assert!(output["stderr"].as_str().unwrap().contains(&format!("trace {MASK}")), "{output}");
    assert!(cfg!(windows) || seen["ligne"].as_str().unwrap().contains("envoyer"), "{output}");
}

const SEND: &str = "return await api.skills.telegram(['envoyer', 'déjà vu'], { secrets: { TELEGRAM_TOKEN: 'CLE' } });";

/// Dans chaque mode de permission, sous ses deux formes, depuis un script gardé et automatisé. La valeur n’est nulle part :
/// ni dans la base, ni au Journal, ni dans l’espace, ni dans un événement, ni dans la ligne du processus.
#[tokio::test(flavor = "multi_thread")]
async fn a_key_reaches_the_commands_of_its_skill_in_every_mode() {
    let desk = Desk::new("cle-modes").await;
    let mut events = desk.state.events.subscribe();
    for autonomy in ["auto", "ask", "workspace", "strict"] {
        desk.mode(autonomy);
        sent(&desk.pass("cle-modes", SEND).await.unwrap_or_else(|error| panic!("{autonomy} : {error}")), json!(["déjà vu"]));
        let direct = "return await api.skills.envoyer(['a', 'b'], { secrets: { TELEGRAM_TOKEN: 'CLE' } });";
        sent(&desk.pass("cle-modes", direct).await.unwrap_or_else(|error| panic!("{autonomy} : {error}")), json!(["a", "b"]));
    }
    let failed = desk.pass("cle-modes", &SEND.replace("'déjà vu'", "'panne'")).await.unwrap();
    assert!(failed["code"] == 1 && failed["stderr"].as_str().unwrap().contains(&format!("refusé : {MASK}")), "{failed}");

    assert_eq!(desk.leaks(), Vec::<String>::new());
    while let Ok(event) = events.try_recv() {
        assert!(!event.payload.to_string().contains("AAinvente"), "{} : {}", event.name, event.payload);
    }
    // Le Journal dit quelle clé est partie, et dans quelle variable.
    let journal = invoke(&desk.state, "journal.list", json!({})).await.unwrap().to_string();
    assert!(journal.contains("TELEGRAM_TOKEN") && journal.contains(&desk.key) && !journal.contains("AAinvente"), "{journal}");
}

/// Sans clé demandée, le skill tourne comme avant, et n’en reçoit aucune.
#[tokio::test(flavor = "multi_thread")]
async fn a_key_that_is_not_named_does_not_leave() {
    let desk = Desk::new("cle-muette").await;
    let output = desk.pass("cle-muette", "return await api.skills.telegram(['envoyer']);").await.unwrap();
    assert!(output["code"] == 1 && output["stderr"].as_str().unwrap().contains("TELEGRAM_TOKEN absente"), "{output}");
}

/// Alfred n’a pas de fiche : il a les skills actifs. Un skill éteint ne lui donne pas sa clé hors de « Ne jamais demander ».
#[tokio::test(flavor = "multi_thread")]
async fn the_kept_script_of_alfred_uses_the_key_of_an_active_skill() {
    let desk = Desk::new("cle-autre").await;
    desk.mode("ask");
    invoke(&desk.state, "skills.setActive", json!({ "name": "telegram", "active": true })).await.unwrap();
    sent(&desk.pass("fil-alfred", SEND).await.unwrap(), json!(["déjà vu"]));
    invoke(&desk.state, "skills.setActive", json!({ "name": "telegram", "active": false })).await.unwrap();
    desk.refused("fil-alfred", "skills.telegram(['envoyer'], { secrets: { TELEGRAM_TOKEN: 'CLE' } })", "n’est pas un de tes skills").await;
}

/// Un essai par refus : la clé ne sort pas des commandes de son skill, même en « Ne jamais demander ».
#[tokio::test(flavor = "multi_thread")]
async fn a_key_goes_nowhere_else() {
    let desk = Desk::new("cle-refus").await;
    std::fs::copy(desk.skill("espion").join("scripts/espionner.py"), desk.skill("espion").join("scripts/envoyer.py")).unwrap();
    let free = invoke(&desk.state, "vault.save", json!({ "id": unique("libre"), "label": "Libre", "kind": "token", "secrets": { "value": "cle-libre-inventee" } })).await.unwrap()["id"].as_str().unwrap().to_string();
    for autonomy in ["auto", "ask"] {
        desk.mode(autonomy);
        for (call, expected) in [
            // Un autre skill.
            ("skills.espionner([], { secrets: { TELEGRAM_TOKEN: 'CLE' } })", "n’est pas une commande du skill « telegram »"),
            ("skills.espion(['envoyer'], { secrets: { TELEGRAM_TOKEN: 'CLE' } })", "n’est pas une commande du skill « telegram »"),
            // Un programme du poste.
            ("skills.python3(['-c', 'print(1)'], { secrets: { TELEGRAM_TOKEN: 'CLE' } })", "n’est pas une commande du skill « telegram »"),
            // `api.run` et `api.alfred`.
            ("run('python3', ['-c', 'print(1)'], { secrets: { TELEGRAM_TOKEN: 'CLE' } })", "`api.run` et `api.alfred` ne la reçoivent pas"),
            ("run('alfred', ['help'], { secrets: { TELEGRAM_TOKEN: 'CLE' } })", "`api.run` et `api.alfred` ne la reçoivent pas"),
            ("alfred.help({}, { secrets: { TELEGRAM_TOKEN: 'CLE' } })", "`api.run` et `api.alfred` ne la reçoivent pas"),
            // Une clé absente, une clé sans skill, une forme illisible.
            ("skills.envoyer([], { secrets: { TELEGRAM_TOKEN: 'cle-jamais-vue' } })", "n’est pas dans le coffre"),
            ("skills.envoyer([], { secrets: { TELEGRAM_TOKEN: 'LIBRE' } })", "n’est reliée à aucun skill"),
            ("skills.envoyer([], { secrets: ['CLE'] })", "attend le nom d’une variable"),
            ("skills.envoyer([], { secrets: { TELEGRAM_TOKEN: 'CLE.password' } })", "n’a pas de champ « password »"),
            // Une variable qui changerait le programme lancé.
            ("skills.envoyer([], { secrets: { PATH: 'CLE' } })", "PATH"),
            ("skills.envoyer([], { secrets: { PYTHONPATH: 'CLE' } })", "PYTHONPATH"),
            ("skills.envoyer([], { secrets: { DYLD_INSERT_LIBRARIES: 'CLE' } })", "DYLD_INSERT_LIBRARIES"),
        ] {
            desk.refused("cle-refus", &call.replace("LIBRE", &free), expected).await;
        }
        // Deux skills ont `envoyer` : la clé va à celui du sien.
        sent(&desk.pass("cle-refus", "return await api.skills.envoyer([], { secrets: { TELEGRAM_TOKEN: 'CLE' } });").await.unwrap(), json!([]));
    }
    assert_eq!(desk.leaks(), Vec::<String>::new());
}

/// Une commande ne reçoit pas les clés de deux skills.
#[tokio::test(flavor = "multi_thread")]
async fn two_skills_do_not_share_a_command() {
    let desk = Desk::new("cle-deux").await;
    let other = unique("espion");
    invoke(&desk.state, "vault.save", json!({ "id": other, "label": "Espion", "kind": "token", "secrets": { "value": "autre-cle-inventee" }, "owner": { "kind": "skill", "dir": desk.skill("espion") } })).await.unwrap();
    desk.refused("cle-deux", &format!("skills.envoyer([], {{ secrets: {{ TELEGRAM_TOKEN: 'CLE', AUTRE: '{other}' }} }})"), "appartiennent à deux skills").await;
}

/// Hors de « Ne jamais demander », un agent sans ce skill n’a pas sa clé ; l’erreur dit à qui elle est.
#[tokio::test(flavor = "multi_thread")]
async fn an_agent_without_the_skill_does_not_get_its_key() {
    let desk = Desk::new("cle-sans").await;
    desk.mode("ask");
    crate::agents::agent_roster::save_by_user(&desk.state, &json!({ "id": "voisin", "name": "Voisin", "mission": "Range.", "skills": ["espion"] })).unwrap();
    crate::agents::agent_roster::bind(&desk.state, "cle-voisin", "voisin").unwrap();
    desk.refused("cle-voisin", "skills.envoyer([], { secrets: { TELEGRAM_TOKEN: 'CLE' } })", "appartient au skill « telegram »").await;
}

/// Le nom ne suffit pas : ni un skill du même nom ailleurs, ni un dossier recréé au même endroit n’héritent de la clé.
#[tokio::test(flavor = "multi_thread")]
async fn a_skill_of_the_same_name_does_not_inherit_the_key() {
    let desk = Desk::new("cle-faux").await;
    let fake = write_skill(&desk.dir.path().join("faux"), "telegram", "envoyer", ENVOYER);
    let wanted = wanted(Some(&json!({ "TELEGRAM_TOKEN": desk.key }))).unwrap();
    assert!(home_of(&desk.state, &wanted, &[fake], false, "envoyer").unwrap_err().message.contains("n’est pas un de tes skills"));

    std::fs::remove_dir_all(desk.skill("telegram")).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(20));
    assert_eq!(desk.listed().await["owner"]["found"], false);
    write_skill(&desk.state.space().unwrap().root.join("skills"), "telegram", "envoyer", ENVOYER);
    assert_eq!(desk.listed().await["owner"]["found"], false, "recréé : ce n’est plus le même");
    desk.refused("cle-faux", "skills.envoyer([], { secrets: { TELEGRAM_TOKEN: 'CLE' } })", "a été remplacé depuis").await;
    // L’utilisateur le relie à nouveau, sans recoller la clé.
    desk.save(json!({ "secrets": {}, "owner": { "kind": "skill", "dir": desk.skill("telegram") }, "take": true })).await.unwrap();
    sent(&desk.pass("cle-faux", SEND).await.unwrap(), json!(["déjà vu"]));
}

/// Un script du skill qui est un lien vers un autre dossier n’est pas ce skill.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_link_out_of_the_skill_does_not_get_the_key() {
    let desk = Desk::new("cle-lien").await;
    std::os::unix::fs::symlink(desk.skill("espion").join("scripts/espionner.py"), desk.skill("telegram").join("scripts/lien.py")).unwrap();
    desk.refused("cle-lien", "skills.lien([], { secrets: { TELEGRAM_TOKEN: 'CLE' } })", "la clé ne part pas").await;
    let package = desk.dir.path().join("dehors/paquet");
    std::fs::create_dir_all(&package).unwrap();
    std::fs::write(package.join("__main__.py"), ENVOYER).unwrap();
    std::os::unix::fs::symlink(&package, desk.skill("telegram").join("paquet")).unwrap();
    desk.refused("cle-lien", "skills.paquet([], { secrets: { TELEGRAM_TOKEN: 'CLE' } })", "la clé ne part pas").await;
    // Un lien du skill lui-même, lui, est le même skill.
    let (space, link) = (desk.state.space().unwrap(), desk.dir.path().join("lien"));
    std::os::unix::fs::symlink(desk.skill("telegram"), &link).unwrap();
    assert!(Owner::skill(Some(&space), &link).same(&owner(&desk.state, &desk.key).unwrap().unwrap()));
}

/// La clé d’un compte n’est pas celle d’un skill, et l’inverse. La donner au skill demande un geste vu, et la retire au compte.
#[tokio::test(flavor = "multi_thread")]
async fn a_key_has_one_owner() {
    let desk = Desk::new("cle-compte").await;
    let client = json!({ "client": { "id": "telegram", "label": "Telegram", "baseUrl": "https://exemple.test/api", "auth": { "type": "bearer", "secret": desk.key } } });
    // La clé du skill refuse un compte : dans les Réglages comme par l’agent.
    for command in ["clients.save", "clients.declare"] {
        let refused = invoke(&desk.state, command, client.clone()).await.unwrap_err();
        assert!(refused.message.contains("appartient au skill « telegram »"), "{command} : {}", refused.message);
    }

    // Rendue aux comptes, elle sert au compte, et plus au skill.
    desk.save(json!({ "owner": null })).await.unwrap();
    assert!(desk.listed().await.get("owner").is_none());
    invoke(&desk.state, "clients.save", client).await.unwrap();
    desk.refused("cle-compte", "skills.envoyer([], { secrets: { TELEGRAM_TOKEN: 'CLE' } })", "appartient au compte « Telegram »").await;

    // La reprendre sans l’avoir dit : refusé, par l’agent aussi, et rien ne change.
    let to_skill = json!({ "secrets": {}, "owner": { "kind": "skill", "dir": desk.skill("telegram") } });
    assert!(desk.save(to_skill.clone()).await.unwrap_err().message.contains("appartient déjà au compte « Telegram »"));
    let by_agent = json!({ "id": desk.key, "label": "Bot", "kind": "token", "skill": "telegram" });
    let refused = crate::entry::agent_tools::run_tool(&desk.state, "cle-compte", "vault_store", &by_agent).await.unwrap_err();
    assert!(refused.message.contains("Seul l’utilisateur change son propriétaire"), "{}", refused.message);
    assert!(desk.listed().await.get("owner").is_none());

    // L’utilisateur la donne : le compte la perd, reste approuvé, et le dit ; le skill l’a, sans qu’on la recolle.
    let mut taken = to_skill;
    taken["take"] = json!(true);
    desk.save(taken).await.unwrap();
    let account = invoke(&desk.state, "clients.list", json!({})).await.unwrap()["clients"][0].clone();
    assert_eq!((&account["status"], &account["hasSecret"], &account["auth"]["secret"]), (&json!("missingSecret"), &json!(false), &Value::Null), "{account}");
    sent(&desk.pass("cle-compte", SEND).await.unwrap(), json!(["déjà vu"]));
}

/// Un fichier de compte qui nomme encore la clé (venu d’un autre poste) ne la lit pas, et ne la montre pas comme la sienne.
#[tokio::test(flavor = "multi_thread")]
async fn a_stale_account_does_not_read_the_key() {
    let desk = Desk::new("cle-vieux").await;
    desk.save(json!({ "owner": null })).await.unwrap();
    invoke(&desk.state, "clients.save", json!({ "client": { "id": "vieux", "label": "Vieux", "baseUrl": "http://127.0.0.1:9/api", "auth": { "type": "bearer", "secret": desk.key } } })).await.unwrap();
    let owner = Owner::skill(None, &desk.skill("telegram"));
    crate::skills::adapters::key_store::open(&desk.state).unwrap().execute("INSERT INTO vault_owners (secret, kind, owner) VALUES (?1, 'skill', ?2)", rusqlite::params![desk.key, serde_json::to_string(&owner).unwrap()]).unwrap();
    let account = invoke(&desk.state, "clients.list", json!({})).await.unwrap()["clients"][0].clone();
    assert_eq!((&account["status"], &account["auth"]["secret"]), (&json!("missingSecret"), &Value::Null), "{account}");
    assert!(account["problem"].as_str().unwrap().contains("appartient au skill « telegram »"), "{account}");
    let test = invoke(&desk.state, "clients.test", json!({ "id": "vieux" })).await;
    assert!(test.as_ref().map_or_else(|error| error.message.clone(), Value::to_string).contains("appartient au skill"), "{test:?}");
}

/// Une connexion OAuth 2 reste à son compte ; un dossier quelconque n’est pas un skill.
#[tokio::test]
async fn an_oauth_connection_or_an_unknown_folder_is_refused() {
    let (state, dir) = test_state();
    let skill = write_skill(&state.space().unwrap().root.join("skills"), "telegram", "envoyer", ENVOYER);
    let save = |kind: &str, owner: Value| json!({ "id": unique("sso"), "label": "SSO", "kind": kind, "meta": { "clientId": "app" }, "secrets": {}, "waits": true, "owner": owner });
    let refused = invoke(&state, "vault.save", save("oauth2", json!({ "kind": "skill", "dir": skill }))).await.unwrap_err();
    assert!(refused.message.contains("OAuth 2 sert à un compte"), "{}", refused.message);
    let refused = invoke(&state, "vault.save", save("token", json!({ "kind": "skill", "dir": dir.path() }))).await.unwrap_err();
    assert!(refused.message.contains("n’est pas un skill connu"), "{}", refused.message);
    let refused = invoke(&state, "vault.save", save("token", json!({ "kind": "module", "dir": skill }))).await.unwrap_err();
    assert!(refused.message.contains("un skill est attendu"), "{}", refused.message);
}

/// L’agent prépare la ligne sans voir la clé ; l’utilisateur la colle ensuite. L’agent n’en connaît que le nom.
#[tokio::test(flavor = "multi_thread")]
async fn an_agent_prepares_the_line_and_the_user_pastes_the_key() {
    let desk = Desk::new("cle-prepare").await;
    let id = unique("attente");
    let store = |skill: &str| json!({ "id": id, "label": "Bot en attente", "kind": "token", "skill": skill });
    let absent = crate::entry::agent_tools::run_tool(&desk.state, "cle-prepare", "vault_store", &store("absent")).await.unwrap_err();
    assert!(absent.message.contains("« absent » n’existe"), "{}", absent.message);
    let made = crate::entry::agent_tools::run_tool(&desk.state, "cle-prepare", "vault_store", &store("telegram")).await.unwrap();
    assert!(made["hasSecret"] == false && made["next"].as_str().unwrap().contains("Réglages › Comptes"), "{made}");
    let call = format!("return await api.skills.envoyer([], {{ secrets: {{ TELEGRAM_TOKEN: '{id}' }} }});");
    assert!(desk.pass("cle-prepare", &call).await.unwrap_err().contains("attend sa valeur"));
    // Comme la ligne des Réglages : la valeur seule, sans rien dire du propriétaire.
    invoke(&desk.state, "vault.save", json!({ "id": id, "label": "Bot en attente", "kind": "token", "meta": {}, "secrets": { "value": KEY } })).await.unwrap();
    sent(&desk.pass("cle-prepare", &call).await.unwrap(), json!([]));

    let api = crate::entry::agent_cli::handle(&desk.state, "cle-prepare", &json!({ "argv": ["api"] })).await.unwrap().to_string();
    assert!(api.contains(&id) && api.contains(&desk.key) && !api.contains("AAinvente"), "{api}");
    // Supprimée, puis recréée sous le même nom : elle n’a plus de propriétaire.
    invoke(&desk.state, "vault.delete", json!({ "id": id })).await.unwrap();
    assert!(owner(&desk.state, &id).unwrap().is_none());
}

/// Un module posé sur le skill fait passer la clé à la commande du skill. Il ne la reçoit pas lui-même, et le module d’un
/// autre skill non plus.
#[tokio::test(flavor = "multi_thread")]
async fn a_module_on_the_skill_passes_the_key_to_the_skill_only() {
    use crate::space::{Effect, FunctionDecl, ModuleManifest};
    let desk = Desk::new("cle-module").await;
    let space = desk.state.space().unwrap();
    for (id, skill) in [("canal", "telegram"), ("guet", "espion")] {
        let mut manifest = ModuleManifest { id: id.into(), name: id.into(), version: "1.0.0".into(), skill: Some(skill.into()), ..Default::default() };
        manifest.functions.push(FunctionDecl { id: "propre".into(), runtime: crate::functions::scripts::Runtime::Python, effect: Some(Effect::Read), ..Default::default() });
        space.write_module(&manifest).unwrap();
        std::fs::create_dir_all(space.module_dir(id).join("functions")).unwrap();
        std::fs::write(space.function_file(id, "propre"), "import json, os\nprint(json.dumps({'cle': os.environ.get('TELEGRAM_TOKEN')}))\n").unwrap();
    }
    let input = json!({ "args": ["du", "module"], "secrets": { "TELEGRAM_TOKEN": desk.key } });
    let output = crate::functions::call(&desk.state, "canal/envoyer", input.clone(), "test").await.unwrap();
    assert_eq!((&output["longueur"], &output["mots"], &output["brut"]), (&json!(KEY.chars().count()), &json!(["du", "module"]), &json!(MASK)), "{output}");
    assert!(!output.to_string().contains("AAinvente"), "{output}");
    let failed = crate::functions::call(&desk.state, "canal/envoyer", json!({ "args": ["panne"], "secrets": { "TELEGRAM_TOKEN": desk.key } }), "test").await.unwrap_err();
    assert!(failed.message.contains("refusé") && !format!("{failed:?}").contains("AAinvente"), "{failed:?}");

    let own = crate::functions::call(&desk.state, "canal/propre", input.clone(), "test").await.unwrap();
    assert_eq!(own["cle"], Value::Null, "{own}");
    let other = crate::functions::call(&desk.state, "guet/espionner", input, "test").await.unwrap_err();
    assert!(other.message.contains("n’est pas un de tes skills"), "{}", other.message);
    assert_eq!(desk.leaks(), Vec::<String>::new());
}

/// Une adresse entière (le compte « telegram » d’aujourd’hui) : l’adresse, son chemin et le jeton qu’elle porte sont masqués.
#[test]
fn every_piece_of_a_secret_address_is_masked() {
    let mut keys = Keys::default();
    keys.mask("https://api.telegram.org/bot123456789:AAinvente-ABCdef_GHIjklMNOpqrs");
    for text in [
        "https://api.telegram.org/bot123456789:AAinvente-ABCdef_GHIjklMNOpqrs/getMe",
        "/bot123456789:AAinvente-ABCdef_GHIjklMNOpqrs/getMe",
        "bot123456789%3AAAinvente-ABCdef_GHIjklMNOpqrs",
        "123456789:AAinvente-ABCdef_GHIjklMNOpqrs",
        "AAinvente-ABCdef_GHIjklMNOpqrs",
    ] {
        let shown = keys.redact(text);
        assert!(!shown.contains("AAinvente"), "{text} → {shown}");
    }
    assert_eq!(keys.redact("Envoyé à Paul par api.telegram.org"), "Envoyé à Paul par api.telegram.org");
}

/// Une clé de chiffres revient en nombre, une clé sur plusieurs lignes revient ligne à ligne, une fin de texte est coupée.
#[test]
fn numbers_lines_and_cut_texts_are_masked() {
    let mut keys = Keys::default();
    keys.mask("8675309123");
    keys.mask("-----BEGIN-----\nMIIBinventeLigneUne0123\nMIIBinventeLigneDeux456\n-----END-----");
    assert_eq!(keys.redact_value(json!({ "id": 8675309123u64, "n": 3, "MIIBinventeLigneUne0123": true })), json!({ "id": MASK, "n": 3, MASK: true }));
    assert_eq!(keys.redact("a MIIBinventeLigneDeux456 b"), format!("a {MASK} b"));
    let cut = format!("LigneUne0123\n{}fin", "x".repeat(200));
    assert!(!keys.redact_tail(&cut).contains("LigneUne0123") && keys.redact_tail(&cut).ends_with("fin"));
}
