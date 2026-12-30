//! Clés du coffre reliées à un skill (AP-132, `docs/agents-et-pastille.md`).
//!
//! Une clé a un seul propriétaire. Un skill : elle ne sert qu’aux commandes de ce skill, ni à un compte, ni à un autre
//! skill, ni à `api.run`. Sans propriétaire écrit ici, elle suit la règle des comptes (`clients.rs`), inchangée. Le type du
//! propriétaire est dans la donnée (`kind`) : d’autres viendront sans changer la table.
//!
//! Un script nomme la clé, jamais sa valeur : `api.skills.relever([…], { secrets: { TELEGRAM_TOKEN: "telegram" } })`. Le
//! cœur pose la valeur dans l’environnement de ce processus seul, au lancement, et masque ce que le programme écrit. La
//! valeur ne va ni dans les arguments, ni dans un fichier, ni au Journal, ni dans une erreur.
//!
//! Le masquage reconnaît la clé telle quelle et ses écritures courantes (adresse, JSON, base64, hexadécimal). Il ne
//! reconnaît pas une clé que le programme transforme autrement, ni ce qu’il envoie ailleurs : relier une clé à un skill,
//! c’est faire confiance à ses scripts.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use base64::Engine;
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use crate::agents::real;
use crate::clients::MASK;
use crate::error::{AppError, AppResult};
use crate::space::types::Space;
use crate::state::AppState;
use crate::vault::{self, Entry};

/// Seul type de propriétaire écrit aujourd’hui.
const SKILL: &str = "skill";

/// Propriétaire d’une clé. `dir`, `born` et `package` sont l’identité du skill : son nom ne suffit pas, un autre skill du
/// même nom n’hérite pas de la clé.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Owner {
    pub kind: String,
    /// Nom montré à l’utilisateur.
    pub name: String,
    /// Dossier réel du skill, liens résolus.
    pub dir: PathBuf,
    /// Naissance de ce dossier (ms) : supprimé puis recréé au même endroit, ce n’est plus le même skill. `None` : le
    /// système ne la donne pas.
    pub born: Option<i64>,
    /// Paquet APM qui l’a posé : une mise à jour remplace le dossier sans changer de skill.
    pub package: Option<String>,
}

fn born(dir: &Path) -> Option<i64> {
    let created = std::fs::metadata(dir).ok()?.created().ok()?;
    created.duration_since(std::time::UNIX_EPOCH).ok().and_then(|since| i64::try_from(since.as_millis()).ok())
}

impl Owner {
    /// Le skill de ce dossier, tel qu’il est maintenant.
    pub fn skill(space: Option<&Space>, dir: &Path) -> Self {
        let name = dir.file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_default();
        let package = space
            .filter(|space| dir.parent().is_some_and(|parent| real(parent) == real(&crate::skills_apm::skills_root(&space.root))))
            .and_then(|space| crate::skills_apm::package_of(space, &name))
            .map(|package| package.key);
        Self { kind: SKILL.into(), name, dir: real(dir), born: born(dir), package }
    }

    fn same(&self, other: &Self) -> bool {
        let same_birth = match (&self.package, &other.package) {
            (Some(one), Some(two)) => one == two,
            (None, None) => self.born.is_none() || other.born.is_none() || self.born == other.born,
            _ => false,
        };
        self.kind == other.kind && self.dir == other.dir && same_birth
    }

    /// Le dossier contient-il encore le skill à qui la clé a été donnée ?
    pub fn is_there(&self, space: Option<&Space>) -> bool {
        self.dir.join("SKILL.md").is_file() && self.same(&Self::skill(space, &self.dir))
    }

    /// Ce que l’interface en montre.
    pub fn shown(&self, space: Option<&Space>) -> Value {
        json!({ "kind": self.kind, "name": self.name, "dir": self.dir, "found": self.is_there(space) })
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Qui possède quoi
// ---------------------------------------------------------------------------------------------------------------

#[track_caller]
fn db(state: &AppState) -> AppResult<crate::held::Guard<'_, rusqlite::Connection>> {
    let db = state.app_db.lock().map_err(|_| AppError::new("La base d’Alfred est indisponible."))?;
    db.execute("CREATE TABLE IF NOT EXISTS vault_owners (secret TEXT PRIMARY KEY, kind TEXT NOT NULL, owner TEXT NOT NULL)", [])?;
    Ok(db)
}

fn read(text: &str) -> AppResult<Owner> {
    // Un propriétaire illisible n’est pas une clé libre.
    serde_json::from_str(text).map_err(|_| AppError::new("Le propriétaire de cette clé est illisible dans la base d’Alfred. Le choisir à nouveau dans Réglages › Comptes."))
}

/// Propriétaire écrit de cette clé ; `None` : elle suit la règle des comptes.
pub fn owner(state: &AppState, secret: &str) -> AppResult<Option<Owner>> {
    let found: Option<String> = db(state)?.query_row("SELECT owner FROM vault_owners WHERE secret = ?1", [secret], |row| row.get(0)).optional()?;
    found.map(|text| read(&text)).transpose()
}

pub fn forget(state: &AppState, secret: &str) -> AppResult<()> {
    db(state)?.execute("DELETE FROM vault_owners WHERE secret = ?1", [secret])?;
    Ok(())
}

fn owned(state: &AppState) -> AppResult<Vec<(String, Owner)>> {
    let db = db(state)?;
    let mut statement = db.prepare("SELECT secret, owner FROM vault_owners ORDER BY secret")?;
    let rows = statement.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))?;
    let mut found = Vec::new();
    for row in rows {
        let (secret, text) = row?;
        found.push((secret, read(&text)?));
    }
    Ok(found)
}

/// Parmi `skills`, ceux à qui des clés du coffre sont reliées (AP-165) : leurs noms seuls, aucune clé n’est lue.
pub(crate) fn skills_with_keys(state: &AppState, skills: &[String]) -> AppResult<Vec<String>> {
    let found: std::collections::BTreeSet<String> = owned(state)?.into_iter().map(|(_, owner)| owner.name).filter(|name| skills.contains(name)).collect();
    Ok(found.into_iter().collect())
}

/// Refus d’un compte qui nomme la clé d’un skill.
pub fn refuse_account(state: &AppState, secret: &str) -> AppResult<()> {
    match owner(state, secret)? {
        None => Ok(()),
        Some(owner) => Err(AppError::new(format!(
            "La clé « {secret} » du coffre appartient au skill « {} » : elle ne sert qu’à ses commandes. Donner une autre clé à ce compte dans Réglages › Comptes.",
            owner.name
        ))),
    }
}

/// Un changement de propriétaire demandé avec une clé (`owner` de `vault.save`).
pub enum Change {
    /// Rien n’est dit du propriétaire : il reste.
    Keep,
    /// La clé redevient libre.
    Free,
    Give { owner: Owner, take: bool },
}

impl Change {
    /// `owner` absent : inchangé ; `null` : libre ; `{ kind: "skill", dir }` : ce skill. `take` : l’utilisateur a vu à qui il
    /// la retire. `dir` doit être un skill connu.
    pub fn read(state: &AppState, args: &Value) -> AppResult<Self> {
        let Some(asked) = args.get("owner") else { return Ok(Self::Keep) };
        if asked.is_null() {
            return Ok(Self::Free);
        }
        let (Some(SKILL), Some(dir)) = (asked["kind"].as_str(), asked["dir"].as_str()) else {
            return Err(AppError::new("Propriétaire d’une clé invalide : un skill est attendu."));
        };
        let space = state.space()?;
        let dir = crate::skills::known_dir(&space, &crate::dispatch::home_dir(), Path::new(dir))?;
        Ok(Self::Give { owner: Owner::skill(Some(&space), &dir), take: args["take"] == true })
    }

    /// Vérifie, avant toute écriture, que la clé peut changer de main.
    pub fn check(&self, state: &AppState, id: &str, kind: &str) -> AppResult<()> {
        let Self::Give { owner: next, take } = self else { return Ok(()) };
        if kind == vault::KIND_OAUTH2 {
            return Err(AppError::new("Une connexion OAuth 2 sert à un compte, pas à un skill : ses jetons se renouvellent par le service."));
        }
        if *take {
            return Ok(());
        }
        if let Some(owner) = owner(state, id)?.filter(|owner| !owner.same(next)) {
            return Err(AppError::with_detail(
                format!("La clé « {id} » appartient déjà au skill « {} ». Seul l’utilisateur change son propriétaire, dans Réglages › Comptes : l’ancien ne s’en sert plus.", owner.name),
                json!({ "reason": "owned" }),
            ));
        }
        let accounts = state.try_space().map(|space| crate::clients::using_secret(&space, id)).unwrap_or_default();
        if !accounts.is_empty() {
            return Err(AppError::with_detail(
                format!("La clé « {id} » appartient déjà au compte « {} ». Seul l’utilisateur change son propriétaire, dans Réglages › Comptes : l’ancien ne s’en sert plus.", accounts.join(" », « ")),
                json!({ "reason": "owned" }),
            ));
        }
        Ok(())
    }

    /// Écrit le propriétaire. L’ancien perd la clé : les comptes de l’espace ne la nomment plus.
    pub fn apply(self, state: &Arc<AppState>, id: &str) -> AppResult<()> {
        match self {
            Self::Keep => Ok(()),
            Self::Free => forget(state, id),
            Self::Give { owner, .. } => {
                // Le propriétaire d’abord : même si un fichier de compte résiste, le compte ne lit plus la clé.
                db(state)?.execute(
                    "INSERT INTO vault_owners (secret, kind, owner) VALUES (?1, ?2, ?3)
                     ON CONFLICT (secret) DO UPDATE SET kind = excluded.kind, owner = excluded.owner",
                    params![id, owner.kind, serde_json::to_string(&owner)?],
                )?;
                crate::clients::release_secret(state, id)
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Lancer une commande avec ses clés
// ---------------------------------------------------------------------------------------------------------------

/// `secrets` d’un appel : variable → clé (`telegram`, ou `compte.username`). Vide : aucun.
pub type Wanted = BTreeMap<String, String>;

pub fn wanted(value: Option<&Value>) -> AppResult<Wanted> {
    let fields = match value {
        None | Some(Value::Null) => return Ok(Wanted::new()),
        Some(Value::Object(fields)) => fields,
        Some(_) => return Err(shape()),
    };
    let mut wanted = Wanted::new();
    for (variable, key) in fields {
        crate::cli_account::check_variable(variable)?;
        wanted.insert(variable.clone(), key.as_str().filter(|key| !key.trim().is_empty()).ok_or_else(shape)?.trim().to_string());
    }
    Ok(wanted)
}

fn shape() -> AppError {
    AppError::new("`secrets` attend le nom d’une variable et le nom d’une clé du coffre : `{ secrets: { TELEGRAM_TOKEN: \"telegram\" } }`.")
}

/// Une clé demandée hors d’`api.skills` : elle ne part pas.
pub fn refuse_elsewhere(value: Option<&Value>) -> AppResult<()> {
    if wanted(value)?.is_empty() {
        return Ok(());
    }
    Err(AppError::new("Une clé du coffre ne part que dans une commande de son skill : `await api.skills.<commande>([…], { secrets: { VARIABLE: \"cle\" } })`. `api.run` et `api.alfred` ne la reçoivent pas."))
}

fn id_of(key: &str) -> &str {
    key.split_once('.').map_or(key, |(id, _)| id)
}

/// Où l’utilisateur range une clé, et ce que l’agent peut faire pour lui.
fn how(id: &str, skill: &str) -> String {
    format!(
        "L’utilisateur la range dans Réglages › Comptes et la relie au skill « {skill} ». Pour lui préparer la ligne : `alfred vault_store --json '{{\"id\": \"{id}\", \"label\": \"…\", \"kind\": \"token\", \"skill\": \"{skill}\"}}'`, sans demander la valeur dans la conversation."
    )
}

/// Dossier du skill à qui appartiennent toutes ces clés, vérifié. `homes` : les skills de l’agent ; `free` : son mode lance
/// déjà n’importe quelle commande, le skill n’a pas à être sur sa fiche. `command` : pour les messages.
pub fn home_of(state: &AppState, wanted: &Wanted, homes: &[PathBuf], free: bool, command: &str) -> AppResult<PathBuf> {
    let space = state.try_space();
    let mut home: Option<Owner> = None;
    for id in wanted.values().map(|key| id_of(key)) {
        if vault::entry(state, id)?.is_none() {
            let known = list(state, homes)?.into_iter().map(|key| format!("« {} » (skill « {} »)", key.id, key.skill)).collect::<Vec<_>>();
            let known = if known.is_empty() { String::new() } else { format!(" Clés de tes skills : {}.", known.join(", ")) };
            return Err(AppError::new(format!("La clé « {id} » n’est pas dans le coffre de ce poste. {}{known}", how(id, command))));
        }
        let Some(owner) = owner(state, id)? else {
            let accounts = space.as_ref().map(|space| crate::clients::using_secret(space, id)).unwrap_or_default();
            return Err(if accounts.is_empty() {
                AppError::new(format!("La clé « {id} » n’est reliée à aucun skill. {}", how(id, command)))
            } else {
                AppError::new(format!(
                    "La clé « {id} » appartient au compte « {} », pas à un skill. L’utilisateur peut la donner au skill dans Réglages › Comptes : le compte ne s’en sert alors plus.",
                    accounts.join(" », « ")
                ))
            });
        };
        if !owner.is_there(space.as_ref()) {
            return Err(AppError::new(format!(
                "La clé « {id} » appartient au skill « {} » ({}), qui n’est plus là ou a été remplacé depuis. L’utilisateur la relie à nouveau dans Réglages › Comptes.",
                owner.name,
                owner.dir.display()
            )));
        }
        if let Some(first) = home.as_ref().filter(|first| !first.same(&owner)) {
            return Err(AppError::new(format!(
                "Ces clés appartiennent à deux skills, « {} » et « {} » : une commande ne reçoit que celles de son skill.",
                first.name, owner.name
            )));
        }
        home = Some(owner);
    }
    let owner = home.ok_or_else(shape)?;
    match homes.iter().find(|home| real(home) == owner.dir) {
        Some(home) => Ok(home.clone()),
        None if free => Ok(owner.dir),
        None => Err(AppError::new(format!(
            "La clé « {} » appartient au skill « {} » ({}), qui n’est pas un de tes skills.",
            wanted.values().map(|key| id_of(key)).collect::<Vec<_>>().join(" », « "),
            owner.name,
            owner.dir.display()
        ))),
    }
}

/// Valeurs d’un lancement. Pas de `Debug` : elles sont secrètes.
#[derive(Default)]
pub struct Keys {
    env: Vec<(String, String)>,
    /// Écritures à masquer, les plus longues d’abord.
    forms: Vec<String>,
}

/// Lit les valeurs au coffre. L’appelant a vérifié le propriétaire (`home_of`).
pub async fn open(state: &Arc<AppState>, wanted: &Wanted) -> AppResult<Keys> {
    let mut keys = Keys::default();
    for (variable, key) in wanted {
        let id = id_of(key);
        let entry = vault::entry(state, id)?.ok_or_else(|| AppError::new(format!("La clé « {id} » n’est pas dans le coffre de ce poste.")))?;
        let secret = vault::read_secret_async(id).await?;
        let (value, is_secret) = value_of(&entry, secret.as_ref(), key.split_once('.').map(|(_, field)| field))?;
        if value.contains('\0') {
            return Err(AppError::new(format!("La clé « {id} » contient un caractère nul : une variable ne peut pas la porter.")));
        }
        if is_secret {
            keys.mask(&value);
        }
        keys.env.push((variable.clone(), value));
    }
    Ok(keys)
}

/// Un champ de la clé : `value` d’un jeton, `password` ou `username` d’un identifiant, `clientSecret` ou `clientId`.
fn value_of(entry: &Entry, secret: Option<&Value>, field: Option<&str>) -> AppResult<(String, bool)> {
    let (secret_field, open_field) = match entry.kind.as_str() {
        vault::KIND_TOKEN => ("value", None),
        vault::KIND_BASIC => ("password", Some("username")),
        _ => ("clientSecret", Some("clientId")),
    };
    let field = field.unwrap_or(secret_field);
    if Some(field) == open_field {
        return Ok((entry.meta_text(field).unwrap_or_default().to_string(), false));
    }
    if field != secret_field {
        let known = [Some(secret_field), open_field].into_iter().flatten().map(|field| format!("`{}.{field}`", entry.id)).collect::<Vec<_>>();
        return Err(AppError::new(format!("La clé « {} » n’a pas de champ « {field} » : {}.", entry.id, known.join(" ou "))));
    }
    vault::field(secret, field).map(|value| (value.to_string(), true)).ok_or_else(|| {
        AppError::new(format!("La clé « {} » attend sa valeur : l’utilisateur la colle dans Réglages › Comptes, sur sa ligne.", entry.id))
    })
}

/// Longueur au-dessous de laquelle masquer un morceau abîmerait le texte sans rien protéger.
const MIN_PIECE: usize = 16;

impl Keys {
    pub fn is_empty(&self) -> bool {
        self.env.is_empty()
    }

    pub fn env(&self) -> &[(String, String)] {
        &self.env
    }

    fn mask(&mut self, value: &str) {
        let mut parts = vec![value.to_string(), value.trim().to_string()];
        // Une clé sur plusieurs lignes (PEM) ressort souvent ligne à ligne.
        parts.extend(value.lines().map(str::trim).filter(|line| line.len() >= MIN_PIECE).map(str::to_string));
        // Une adresse secrète : ses morceaux, et le jeton d’un segment (`bot123:ABC…`).
        if let Ok(url) = url::Url::parse(value.trim()) {
            if url.has_host() {
                let pieces = crate::sessions::url_secrets(&url);
                let target = &url[url::Position::BeforePath..];
                parts.extend((target.len() >= MIN_PIECE).then(|| target.to_string()));
                parts.extend(url.password().map(str::to_string));
                parts.extend(
                    pieces[2.min(pieces.len())..].iter().flat_map(|piece| piece.split([':', '=', ',', ';', '@'])).filter(|piece| piece.len() >= MIN_PIECE).map(str::to_string),
                );
                parts.extend(pieces);
            }
        }
        for part in parts.iter().filter(|part| part.len() >= 4) {
            self.forms.extend(forms(part));
        }
        self.forms.sort_by(|one, two| two.len().cmp(&one.len()).then_with(|| one.cmp(two)));
        self.forms.dedup();
    }

    pub fn redact(&self, text: &str) -> String {
        let mut text = text.to_string();
        for form in &self.forms {
            if text.contains(form.as_str()) {
                text = text.replace(form.as_str(), MASK);
            }
        }
        text
    }

    /// Fin d’un texte coupé en tête : un bout de clé peut y rester, sans pouvoir être reconnu.
    pub fn redact_tail(&self, text: &str) -> String {
        let longest = self.forms.first().map_or(0, String::len);
        let start = (longest.min(text.len())..=text.len()).find(|at| text.is_char_boundary(*at)).unwrap_or(text.len());
        self.redact(&text[start..])
    }

    pub fn redact_value(&self, value: Value) -> Value {
        if self.forms.is_empty() {
            return value;
        }
        match value {
            Value::String(text) => Value::String(self.redact(&text)),
            Value::Array(items) => items.into_iter().map(|item| self.redact_value(item)).collect(),
            Value::Object(fields) => Value::Object(fields.into_iter().map(|(name, field)| (self.redact(&name), self.redact_value(field))).collect::<Map<_, _>>()),
            // Une clé faite de chiffres revient parfois en nombre.
            Value::Number(number) if self.redact(&number.to_string()) != number.to_string() => json!(MASK),
            other => other,
        }
    }
}

/// Écritures courantes d’une valeur : celles des services (`clients::written_forms`), puis JSON en ASCII, adresse en
/// minuscules, hexadécimal, base64 au milieu d’un autre texte (`utilisateur:clé`), et UTF-16 lu comme de l’UTF-8.
fn forms(value: &str) -> Vec<String> {
    let mut forms = crate::clients::written_forms(value);
    let lower = |text: &str| {
        let mut out = String::new();
        let mut code = 0;
        for character in text.chars() {
            out.push(if code > 0 { character.to_ascii_lowercase() } else { character });
            code = if character == '%' { 2 } else { code.max(1) - 1 };
        }
        out
    };
    forms.extend(forms.iter().map(|form| lower(form)).collect::<Vec<_>>());
    // `encodeURIComponent` et `urllib.parse.quote` laissent d’autres signes que `form_urlencoded`.
    for kept in ["-_.~/", "-_.~", "-_.!~*'()"] {
        let quoted: String = value
            .bytes()
            .map(|byte| if byte.is_ascii_alphanumeric() || kept.as_bytes().contains(&byte) { char::from(byte).to_string() } else { format!("%{byte:02X}") })
            .collect();
        forms.push(lower(&quoted));
        forms.push(quoted);
    }
    // En JSON, accents gardés ou non, puis ce JSON rangé dans un autre (une réponse recopiée dans la sortie du script).
    let ascii = |text: &str| -> String { text.encode_utf16().map(|unit| if unit < 0x7f { char::from(unit as u8).to_string() } else { format!("\\u{unit:04x}") }).collect() };
    let quoted = |text: &str| {
        let written = json!(text).to_string();
        written[1..written.len() - 1].to_string()
    };
    let once = quoted(value);
    for form in [ascii(&once), once] {
        forms.extend([quoted(&form), ascii(&quoted(&form)), form]);
    }
    let hex = crate::hex::encode(value.as_bytes());
    forms.push(hex.to_uppercase());
    forms.push(hex);
    forms.push(value.chars().map(String::from).collect::<Vec<_>>().join("\0"));
    for engine in [&base64::engine::general_purpose::STANDARD_NO_PAD, &base64::engine::general_purpose::URL_SAFE_NO_PAD] {
        for offset in 0..3usize {
            let mut bytes = vec![0u8; offset];
            bytes.extend(value.as_bytes());
            let encoded = engine.encode(&bytes);
            // Les bouts qui dépendent des octets voisins sont laissés.
            let (head, tail) = ([0, 2, 3][offset], usize::from(!bytes.len().is_multiple_of(3)));
            if encoded.len() >= head + tail + 8 {
                forms.push(encoded[head..encoded.len() - tail].to_string());
            }
        }
    }
    forms.retain(|form| form.len() >= 4);
    forms
}

// ---------------------------------------------------------------------------------------------------------------
// Ce qu’un agent en sait : des noms
// ---------------------------------------------------------------------------------------------------------------

pub struct Named {
    pub id: String,
    pub label: String,
    pub skill: String,
}

/// Clés des skills de `homes`.
fn list(state: &AppState, homes: &[PathBuf]) -> AppResult<Vec<Named>> {
    let mut found = Vec::new();
    for (id, owner) in owned(state)? {
        if !homes.iter().any(|home| real(home) == owner.dir) {
            continue;
        }
        if let Some(entry) = vault::entry(state, &id)? {
            found.push(Named { id, label: entry.label, skill: owner.name });
        }
    }
    Ok(found)
}

/// Lignes d’`alfred api` : les clés des skills de cette conversation. Vide sans clé reliée, sans rien lire des skills.
pub fn lines(state: &AppState, conversation: &str) -> Vec<String> {
    let read = || -> AppResult<Vec<Named>> {
        if owned(state)?.is_empty() {
            return Ok(Vec::new());
        }
        let gate = match crate::agents::session::skill_gate(state, conversation) {
            Some(gate) => gate,
            None => crate::agents::session::agent_skill_gate(state, &crate::agent_roster::agent_of(state, conversation))?,
        };
        list(state, &gate.homes)
    };
    match read() {
        Ok(keys) if keys.is_empty() => Vec::new(),
        Ok(keys) => std::iter::once("Clés de tes skills. Un script les nomme, la valeur ne se montre jamais :".to_string())
            .chain(keys.iter().map(|key| {
                format!("  api.skills.<commande de {}>([…], {{ secrets: {{ VARIABLE: \"{}\" }} }})  {}", key.skill, key.id, key.label)
            }))
            .collect(),
        Err(error) => vec![format!("Clés de tes skills illisibles : {}", error.message)],
    }
}

#[cfg(test)]
mod tests;
