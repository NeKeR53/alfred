//! Compte confié à un outil en ligne de commande (`cli.<outil>.account` de `module.json`) : une page lance l’outil
//! « avec ce compte » (`cli("hurl", args, { account: "recette" })`) sans jamais recevoir une valeur secrète.
//!
//! La déclaration dit comment l’outil lit le compte : des variables d’environnement et, s’il le faut, un fichier
//! d’options. Leurs textes sont des modèles (`{url}`, `{credential}`, `{realm}`…) qu’Alfred remplit au lancement.
//! Le fichier est écrit pour l’utilisateur seul dans un dossier temporaire, et effacé après l’appel. Ce que l’outil
//! écrit est masqué avant de revenir à la page (`redact`).

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use url::Url;

use crate::kernel::error::{AppError, AppResult};
use crate::kernel::space::ClientNeed;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct AccountDecl {
    /// Besoin du module (`clients[].id`) dont l’outil reçoit un compte.
    pub client: String,
    /// Variables d’environnement de l’outil, et leur modèle.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<FileDecl>,
}

/// Fichier d’options JSON passé à l’outil : `[arg, chemin]` s’ajoute à la fin de ses arguments.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct FileDecl {
    pub arg: String,
    pub name: String,
    pub content: Value,
}

/// Variables qui changeraient le programme lancé, ce qu’il charge ou l’endroit où il envoie ses requêtes.
const FORBIDDEN: [&str; 37] = [
    "PATH", "HOME", "SHELL", "USER", "LOGNAME", "PWD", "IFS", "ENV", "BASH_ENV", "ZDOTDIR", "TMPDIR", "TMP", "TEMP",
    "PATHEXT", "COMSPEC", "SYSTEMROOT", "SYSTEMDRIVE", "WINDIR", "USERPROFILE", "APPDATA", "LOCALAPPDATA",
    "PROGRAMDATA", "PROGRAMFILES", "HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "NO_PROXY", "SSL_CERT_FILE",
    "SSL_CERT_DIR", "CURL_CA_BUNDLE", "CURL_HOME", "NODE_OPTIONS", "NODE_PATH", "RUBYOPT", "RUBYLIB",
    "JAVA_TOOL_OPTIONS", "NODE_EXTRA_CA_CERTS",
];
const FORBIDDEN_PREFIXES: [&str; 7] = ["ALFRED_", "LD_", "DYLD_", "PYTHON", "PERL5", "GIT_", "XDG_"];

/// `[A-Za-z_][A-Za-z0-9_]*`. Les minuscules sont permises : `HURL_VARIABLE_base_url` nomme la variable `base_url`.
fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with(|c: char| c.is_ascii_digit())
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn forbidden(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    FORBIDDEN.contains(&upper.as_str()) || FORBIDDEN_PREFIXES.iter().any(|prefix| upper.starts_with(prefix))
}

/// Une variable qu’un script nomme pour une clé (`skill_keys`) : la même liste que pour le compte d’un outil.
pub fn check_variable(name: &str) -> AppResult<()> {
    if !valid_name(name) {
        return Err(AppError::new(format!("`secrets` : « {name} » n’est pas un nom de variable (lettres, chiffres et _).")));
    }
    if forbidden(name) {
        return Err(AppError::new(format!("`secrets` : la variable « {name} » change le programme lancé ou ce qu’il charge. Choisir un autre nom.")));
    }
    Ok(())
}

/// Problèmes de forme de la déclaration (`check`, et chaque lancement : le fichier peut changer entre les deux).
pub fn problems(owner: &str, tool: &str, decl: &AccountDecl, needs: &[ClientNeed]) -> Vec<String> {
    let mut problems = Vec::new();
    if !needs.iter().any(|need| need.id == decl.client) {
        problems.push(format!(
            "{owner} : `cli.{tool}.account.client` « {} » n’est pas un besoin de `clients` du module.",
            decl.client
        ));
    }
    for name in decl.env.keys() {
        if !valid_name(name) {
            problems.push(format!("{owner} : `cli.{tool}.account.env` : « {name} » n’est pas un nom de variable (lettres, chiffres et _)."));
        } else if forbidden(name) {
            problems.push(format!("{owner} : `cli.{tool}.account.env` : la variable « {name} » est réservée, un module ne la pose pas."));
        }
    }
    if let Some(file) = &decl.file {
        if !file.arg.starts_with('-') || file.arg.chars().any(|c| c.is_whitespace() || c.is_control()) {
            problems.push(format!("{owner} : `cli.{tool}.account.file.arg` « {} » n’est pas une option (« --load-options »).", file.arg));
        }
        let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-');
        if file.name.is_empty() || file.name.starts_with('.') || !file.name.chars().all(plain) {
            problems.push(format!("{owner} : `cli.{tool}.account.file.name` « {} » n’est pas un nom de fichier (« options.json »).", file.name));
        }
        if file.content.is_null() {
            problems.push(format!("{owner} : `cli.{tool}.account.file.content` est vide : y écrire le JSON à remplir."));
        }
    }
    problems
}

/// Compte résolu, prêt à remplir les modèles. Pas de `Debug` : il porte des valeurs secrètes.
#[derive(Default)]
pub struct Account {
    /// `client/instance`, pour le Journal.
    pub reference: String,
    /// Adresse du compte, sans `/` final.
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub username: String,
    pub password: String,
    pub token: String,
    /// Paramètres du compte, valeurs par défaut comprises.
    pub params: BTreeMap<String, String>,
    /// Paramètres déclarés par les méthodes du client : les seuls autres noms permis dans un modèle.
    pub known_params: BTreeSet<String>,
    pub insecure_tls: bool,
    /// Valeurs à masquer dans ce que l’outil écrit.
    pub secrets: Vec<String>,
}

/// Hôte, port et schéma d’une adresse. Le port par défaut du schéma, s’il n’est pas écrit.
fn endpoint(address: &str) -> (String, String, String) {
    let Ok(url) = Url::parse(address) else { return Default::default() };
    let port = url.port_or_known_default().or(match url.scheme() {
        "mqtt" => Some(1883),
        "mqtts" => Some(8883),
        _ => None,
    });
    let host = url.host_str().unwrap_or_default().trim_matches(['[', ']']).to_string();
    (host, port.map(|port| port.to_string()).unwrap_or_default(), url.scheme().to_string())
}

impl Account {
    /// Valeur d’un espace réservé ; vide si ce compte n’en a pas. Un paramètre passe avant `host`, `port` et `scheme`
    /// (un broker peut les saisir à part), jamais avant une valeur d’authentification.
    fn value(&self, name: &str) -> AppResult<String> {
        let header = self.headers.first();
        Ok(match name {
            "url" => self.url.clone(),
            "header" => header.map(|(name, _)| name.clone()).unwrap_or_default(),
            "credential" => header.map(|(_, value)| value.clone()).unwrap_or_default(),
            "headers" => {
                if self.headers.iter().any(|(_, value)| value.contains(['|', '\n', '\r'])) {
                    return Err(AppError::new(
                        "Le secret de ce compte contient « | » ou un retour à la ligne : `{headers}` ne peut pas le porter.",
                    ));
                }
                self.headers.iter().map(|(name, value)| format!("{name}:{value}")).collect::<Vec<_>>().join("|")
            }
            "username" => self.username.clone(),
            "password" => self.password.clone(),
            "token" => self.token.clone(),
            _ => match self.params.get(name) {
                Some(value) => value.clone(),
                None => match name {
                    "host" => endpoint(&self.url).0,
                    "port" => endpoint(&self.url).1,
                    "scheme" => endpoint(&self.url).2,
                    "insecure" => if self.insecure_tls { "true".to_string() } else { String::new() },
                    _ if self.known_params.contains(name) => String::new(),
                    _ => return Err(AppError::new(format!("`account` : « {name} » n’est ni une valeur du compte, ni un paramètre de son service."))),
                },
            },
        })
    }

    /// Texte rempli, et s’il contenait un espace réservé. Une accolade qui n’en ouvre pas un reste telle quelle ; une
    /// valeur remplacée n’est jamais relue comme un modèle.
    fn fill(&self, text: &str) -> AppResult<(String, bool)> {
        let (mut filled, mut rest, mut replaced) = (String::new(), text, false);
        while let Some(start) = rest.find('{') {
            filled.push_str(&rest[..start]);
            let inner = &rest[start + 1..];
            let name = inner.find('}').map(|end| &inner[..end]);
            match name.filter(|name| valid_name(name.strip_suffix("|number").unwrap_or(name))) {
                Some(name) => {
                    filled.push_str(&self.value(name.strip_suffix("|number").unwrap_or(name))?);
                    replaced = true;
                    rest = &inner[name.len() + 1..];
                }
                None => {
                    filled.push('{');
                    rest = inner;
                }
            }
        }
        filled.push_str(rest);
        Ok((filled, replaced))
    }

    /// Variables à poser : celles dont le modèle donne un texte, sauf celles que la page retire.
    pub fn env(&self, decl: &AccountDecl, skip: &[String]) -> AppResult<Vec<(String, String)>> {
        let mut env = Vec::new();
        for (name, template) in decl.env.iter().filter(|(name, _)| !skip.contains(name)) {
            let (value, _) = self.fill(template)?;
            if value.contains('\0') {
                return Err(AppError::new(format!("`account.env` : la valeur de « {name} » n’est pas valide.")));
            }
            if !value.is_empty() {
                env.push((name.clone(), value));
            }
        }
        Ok(env)
    }

    /// JSON rempli ; `None` pour un texte devenu vide : sa clé est retirée (un compte sans mot de passe n’en envoie
    /// pas un vide).
    pub fn content(&self, value: &Value) -> AppResult<Option<Value>> {
        Ok(match value {
            Value::String(text) => {
                let (filled, replaced) = self.fill(text)?;
                if replaced && filled.is_empty() {
                    return Ok(None);
                }
                let number = text.strip_prefix('{').and_then(|text| text.strip_suffix("|number}")).filter(|name| valid_name(name));
                match number {
                    Some(name) => {
                        let number = filled.trim().parse::<serde_json::Number>().map_err(|_| {
                            AppError::new(format!("`account.file` : « {name} » doit être un nombre pour ce compte."))
                        })?;
                        Some(Value::Number(number))
                    }
                    None => Some(Value::String(filled)),
                }
            }
            Value::Array(items) => {
                let mut list = Vec::new();
                for item in items {
                    list.extend(self.content(item)?);
                }
                Some(Value::Array(list))
            }
            Value::Object(fields) => {
                let mut object = serde_json::Map::new();
                for (key, field) in fields {
                    if let Some(field) = self.content(field)? {
                        object.insert(key.clone(), field);
                    }
                }
                Some(Value::Object(object))
            }
            other => Some(other.clone()),
        })
    }
}

/// Fichier d’options d’un appel : lisible par l’utilisateur seul, effacé avec son dossier quand l’appel finit.
pub struct OptionsFile {
    dir: PathBuf,
    pub path: PathBuf,
}

impl OptionsFile {
    pub fn write(name: &str, content: &Value) -> AppResult<Self> {
        let dir = std::env::temp_dir().join(format!("alfred-cli-{}", uuid::Uuid::new_v4().simple()));
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut std::fs::DirBuilder::new(), 0o700).create(&dir)?;
        #[cfg(not(unix))]
        std::fs::create_dir(&dir)?;
        // Dès ici, une erreur efface le dossier.
        let file = Self { path: dir.join(name), dir };
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        std::io::Write::write_all(&mut options.open(&file.path)?, &serde_json::to_vec(content)?)?;
        Ok(file)
    }
}

impl Drop for OptionsFile {
    fn drop(&mut self) {
        if let Err(error) = std::fs::remove_dir_all(&self.dir) {
            log::error!("fichier d’options d’un outil non effacé ({}) : {error}", self.dir.display());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn account() -> Account {
        Account {
            url: "https://api.exemple.fr/v1".into(),
            headers: vec![("Authorization".into(), "Bearer abc{url}".into())],
            token: "abc{url}".into(),
            params: BTreeMap::from([("version".into(), "5".into())]),
            known_params: BTreeSet::from(["version".to_string(), "realm".to_string()]),
            ..Account::default()
        }
    }

    fn needs() -> Vec<ClientNeed> {
        vec![ClientNeed { id: "api".into(), ..Default::default() }]
    }

    #[test]
    fn a_template_is_filled_once_and_an_empty_variable_is_not_set() {
        let decl: AccountDecl = serde_json::from_value(json!({ "client": "api", "env": {
            "HURL_VARIABLE_base_url": "{url}", "CRED": "{credential}", "HEADERS": "{headers}", "NAME": "{header}",
            "WHERE": "{scheme}://{host}:{port} { x } {", "USERNAME_ONLY": "{username}", "REALM": "{realm}", "SKIPPED": "{token}"
        } }))
        .unwrap();
        let env: BTreeMap<String, String> = account().env(&decl, &["SKIPPED".to_string()]).unwrap().into_iter().collect();
        assert_eq!(env["HURL_VARIABLE_base_url"], "https://api.exemple.fr/v1");
        // Une valeur qui ressemble à un modèle n’est pas relue.
        assert_eq!(env["CRED"], "Bearer abc{url}");
        assert_eq!(env["HEADERS"], "Authorization:Bearer abc{url}");
        assert_eq!(env["NAME"], "Authorization");
        assert_eq!(env["WHERE"], "https://api.exemple.fr:443 { x } {");
        for absent in ["USERNAME_ONLY", "REALM", "SKIPPED"] {
            assert!(!env.contains_key(absent), "{absent}");
        }
        let typo: AccountDecl = serde_json::from_value(json!({ "client": "api", "env": { "X": "{tokne}" } })).unwrap();
        assert!(account().env(&typo, &[]).unwrap_err().message.contains("tokne"));
        let mut piped = account();
        piped.headers[0].1 = "Bearer a|X-Autre:b".into();
        assert!(piped.env(&decl, &[]).is_err());
    }

    #[test]
    fn the_options_file_of_a_broker_drops_what_the_account_does_not_have() {
        let content = json!({ "pub": { "hostname": "{host}", "port": "{port|number}", "protocol": "{scheme}",
            "mqttVersion": "{version|number}", "username": "{username}", "password": "{password}", "clean": true, "will": "" } });
        let mut broker = account();
        broker.url = "mqtts://broker.exemple.fr".into();
        assert_eq!(
            broker.content(&content).unwrap().unwrap(),
            json!({ "pub": { "hostname": "broker.exemple.fr", "port": 8883, "protocol": "mqtts", "mqttVersion": 5, "clean": true, "will": "" } })
        );
        (broker.username, broker.password) = ("alice".into(), "p\"w".into());
        broker.params.insert("port".into(), "18883".into());
        let filled = broker.content(&content).unwrap().unwrap();
        assert_eq!((&filled["pub"]["password"], &filled["pub"]["port"]), (&json!("p\"w"), &json!(18883)));
        broker.params.insert("version".into(), "cinq".into());
        assert!(broker.content(&content).unwrap_err().message.contains("nombre"));
    }

    #[test]
    fn a_declaration_names_a_need_of_the_module_and_no_sensitive_variable() {
        let good: AccountDecl = serde_json::from_value(json!({ "client": "api", "env": { "HURL_SECRET_token": "{token}" },
            "file": { "arg": "--load-options", "name": "options.json", "content": {} } })).unwrap();
        assert!(problems("module.json", "hurl", &good, &needs()).is_empty());
        for name in ["PATH", "Path", "HOME", "ALFRED_SPACE", "LD_PRELOAD", "DYLD_INSERT_LIBRARIES", "https_proxy", "1X", "A-B", ""] {
            let bad = AccountDecl { client: "api".into(), env: BTreeMap::from([(name.to_string(), "x".into())]), file: None };
            assert_eq!(problems("module.json", "hurl", &bad, &needs()).len(), 1, "{name}");
        }
        let bad: AccountDecl = serde_json::from_value(json!({ "client": "autre", "file": { "arg": "fichier", "name": "../x" } })).unwrap();
        assert_eq!(problems("module.json", "hurl", &bad, &needs()).len(), 4);
    }

    #[test]
    fn the_options_file_is_private_and_erased() {
        let file = OptionsFile::write("options.json", &json!({ "a": 1 })).unwrap();
        let (dir, path) = (file.dir.clone(), file.path.clone());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{\"a\":1}");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
            assert_eq!(std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777, 0o700);
        }
        drop(file);
        assert!(!dir.exists());
    }
}
