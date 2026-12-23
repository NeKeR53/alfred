//! Les fichiers de la mémoire : le journal du jour (une ligne par action, on n’y fait qu’ajouter), un dossier par
//! événement (`note.md`, et `brut.md` pour un texte brut), avec un front-matter YAML simple. Les fichiers font foi :
//! tout index se reconstruit à partir d’eux.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use chrono::{DateTime, Datelike, Local, NaiveDate};

use crate::error::{AppError, AppResult};

/// Une écriture à la fois : deux événements du même instant n’entremêlent pas leurs lignes.
static WRITE: Mutex<()> = Mutex::new(());

pub const JOURNAL_DIR: &str = "journal";
pub const EVENTS_DIR: &str = "evenements";
/// Fichiers envoyés par les modules (`memory.addFile`), gardés sans limite de durée : `fichiers/<module>/<nom>.md`.
pub const FILES_DIR: &str = "fichiers";
/// Anciens échanges du fil d’un agent, un fichier par archive : `echanges/<agent>/<archive>.md` (AP-122).
pub const EXCHANGES_DIR: &str = "echanges";
pub const PEOPLE_DIR: &str = "personnes";
pub const PROJECTS_DIR: &str = "projets";
pub const SYNTHESES_DIR: &str = "syntheses";
pub const ROOT_INDEX: &str = "MEMOIRE.md";
pub const FOLDER_INDEX: &str = "_index.md";
/// Caches jetables (manifeste, index plein texte, vecteurs, état de la consolidation).
pub const CACHE_DIR: &str = ".index";

/// Ce qu’un module, l’agent ou l’utilisateur demande de mémoriser.
#[derive(Debug, Clone)]
pub struct Entry {
    /// Source : l’identifiant d’un module de l’espace, ou `agent`.
    pub module: String,
    /// Type d’événement (`reunion-terminee`, `note`…).
    pub kind: String,
    pub title: String,
    pub at: DateTime<Local>,
    pub people: Vec<String>,
    pub project: Option<String>,
    /// Corps en Markdown : résumé, lignes `- [decision] …`, `- [action] …`, `- [fait] …`.
    pub body: String,
    /// Texte brut (transcription, texte lu par l’OCR), purgé après la durée de conservation.
    pub raw: Option<String>,
    /// D’où vient le contenu : `evenement`, `note`, `agent`…
    pub source: String,
}

// ---------------------------------------------------------------------------------------------------------------
// Front-matter
// ---------------------------------------------------------------------------------------------------------------

/// Valeur d’un front-matter : un texte ou une liste de textes.
#[derive(Debug, Clone, PartialEq)]
pub enum Field {
    Text(String),
    List(Vec<String>),
}

impl Field {
    pub fn text(&self) -> Option<&str> {
        match self {
            Field::Text(text) => Some(text),
            Field::List(_) => None,
        }
    }

    pub fn list(&self) -> Vec<String> {
        match self {
            Field::Text(text) if text.is_empty() => Vec::new(),
            Field::Text(text) => vec![text.clone()],
            Field::List(items) => items.clone(),
        }
    }
}

fn quote(text: &str) -> String {
    let plain = !text.is_empty()
        && !text.contains([':', '#', '[', ']', ',', '"', '\'', '{', '}', '\n'])
        && !text.starts_with([' ', '-', '>', '|', '*', '&', '!', '%', '@', '`'])
        && !text.ends_with(' ');
    if plain {
        text.to_string()
    } else {
        format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', " "))
    }
}

fn unquote(text: &str) -> String {
    let text = text.trim();
    if text.len() >= 2 && text.starts_with('"') && text.ends_with('"') {
        text[1..text.len() - 1].replace("\\\"", "\"").replace("\\\\", "\\")
    } else if text.len() >= 2 && text.starts_with('\'') && text.ends_with('\'') {
        text[1..text.len() - 1].replace("''", "'")
    } else {
        text.to_string()
    }
}

/// Découpe une liste `[a, "b, c", d]`.
fn split_list(inner: &str) -> Vec<String> {
    let mut items = Vec::new();
    let (mut current, mut quoted) = (String::new(), false);
    let mut chars = inner.chars().peekable();
    while let Some(character) = chars.next() {
        match character {
            '\\' if quoted => {
                current.push(character);
                if let Some(next) = chars.next() {
                    current.push(next);
                }
            }
            '"' => {
                quoted = !quoted;
                current.push(character);
            }
            ',' if !quoted => {
                items.push(unquote(&current));
                current.clear();
            }
            _ => current.push(character),
        }
    }
    if !current.trim().is_empty() {
        items.push(unquote(&current));
    }
    items.into_iter().filter(|item| !item.is_empty()).collect()
}

/// Écrit un front-matter, dans l’ordre donné.
pub fn front_matter(fields: &[(&str, Field)]) -> String {
    let mut text = String::from("---\n");
    for (key, value) in fields {
        match value {
            Field::Text(value) if value.is_empty() => continue,
            Field::Text(value) => text.push_str(&format!("{key}: {}\n", quote(value))),
            Field::List(items) if items.is_empty() => continue,
            Field::List(items) => {
                let items: Vec<String> = items.iter().map(|item| quote(item)).collect();
                text.push_str(&format!("{key}: [{}]\n", items.join(", ")));
            }
        }
    }
    text.push_str("---\n");
    text
}

/// Lit le front-matter d’un fichier (clés simples, listes entre crochets) et rend le reste du texte.
pub fn parse(content: &str) -> (BTreeMap<String, Field>, &str) {
    let mut fields = BTreeMap::new();
    let content = content.strip_prefix('\u{feff}').unwrap_or(content);
    let Some(rest) = content.strip_prefix("---\n").or_else(|| content.strip_prefix("---\r\n")) else {
        return (fields, content);
    };
    let mut offset = content.len() - rest.len();
    let mut pending_list: Option<String> = None;
    for line in rest.split_inclusive('\n') {
        offset += line.len();
        let trimmed = line.trim_end();
        if trimmed == "---" {
            return (fields, &content[offset..]);
        }
        // Liste YAML écrite à la main, un élément par ligne.
        if let (Some(key), Some(item)) = (&pending_list, trimmed.trim_start().strip_prefix("- ")) {
            if let Some(Field::List(items)) = fields.get_mut(key) {
                items.push(unquote(item));
            }
            continue;
        }
        pending_list = None;
        let Some((key, value)) = trimmed.split_once(':') else { continue };
        let (key, value) = (key.trim().to_string(), value.trim());
        if key.is_empty() || key.contains(' ') {
            continue;
        }
        if value.is_empty() {
            fields.insert(key.clone(), Field::List(Vec::new()));
            pending_list = Some(key);
        } else if let Some(inner) = value.strip_prefix('[').and_then(|value| value.strip_suffix(']')) {
            fields.insert(key, Field::List(split_list(inner)));
        } else {
            fields.insert(key, Field::Text(unquote(value)));
        }
    }
    // Pas de fin de front-matter : tout le texte est le corps.
    (BTreeMap::new(), content)
}

/// Le titre d’un texte Markdown : son premier titre `#`.
pub fn title_of(body: &str) -> Option<String> {
    body.lines().find_map(|line| line.strip_prefix("# ").map(|title| title.trim().to_string())).filter(|title| !title.is_empty())
}

/// La première phrase utile d’un texte (ni titre, ni ligne vide), raccourcie.
pub fn summary_of(body: &str, max: usize) -> String {
    let line = body
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with('#') && !line.starts_with("---") && !line.starts_with('_'))
        .unwrap_or_default();
    shorten(line.trim_start_matches("- "), max)
}

pub fn shorten(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_string()
    } else {
        format!("{}…", text.chars().take(max.saturating_sub(1)).collect::<String>().trim_end())
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Données sensibles
// ---------------------------------------------------------------------------------------------------------------

fn luhn(digits: &[u32]) -> bool {
    let sum: u32 = digits
        .iter()
        .rev()
        .enumerate()
        .map(|(index, digit)| if index % 2 == 1 { let double = digit * 2; if double > 9 { double - 9 } else { double } } else { *digit })
        .sum();
    sum.is_multiple_of(10)
}

/// Masque ce qui ne doit jamais être gardé : numéros de carte (13 à 19 chiffres qui passent la clé de Luhn) et
/// valeurs qui suivent « mot de passe », « password », « mdp », « code PIN ».
pub fn redact(text: &str) -> String {
    let mut lines = Vec::new();
    for line in text.lines() {
        // `to_lowercase` change parfois la longueur (`İ`) : les positions ne seraient plus celles de la ligne.
        let lower = line.to_ascii_lowercase();
        let secret = ["mot de passe", "password", "mdp", "code pin", "passcode"]
            .iter()
            .find_map(|word| lower.find(word).map(|at| at + word.len()));
        let line = match secret.and_then(|after| lower[after..].find([':', '=']).map(|colon| after + colon)) {
            Some(colon) => format!("{} [masqué]", &line[..=colon]),
            _ => line.to_string(),
        };
        lines.push(mask_cards(&line));
    }
    let mut result = lines.join("\n");
    if text.ends_with('\n') {
        result.push('\n');
    }
    result
}

fn mask_cards(line: &str) -> String {
    let chars: Vec<char> = line.chars().collect();
    let mut out = String::new();
    let mut index = 0;
    while index < chars.len() {
        if chars[index].is_ascii_digit() && (index == 0 || !chars[index - 1].is_ascii_alphanumeric()) {
            // Une suite de chiffres, avec des espaces ou des tirets entre les groupes.
            let (mut end, mut digits) = (index, Vec::new());
            while end < chars.len() && (chars[end].is_ascii_digit() || ((chars[end] == ' ' || chars[end] == '-') && end + 1 < chars.len() && chars[end + 1].is_ascii_digit())) {
                if let Some(digit) = chars[end].to_digit(10) {
                    digits.push(digit);
                }
                end += 1;
            }
            if (13..=19).contains(&digits.len()) && luhn(&digits) {
                out.push_str("[numéro de carte masqué]");
            } else {
                out.extend(&chars[index..end]);
            }
            index = end;
        } else {
            out.push(chars[index]);
            index += 1;
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------------------------
// Chemins
// ---------------------------------------------------------------------------------------------------------------

pub fn day_id(date: NaiveDate) -> String {
    date.format("%Y-%m-%d").to_string()
}

pub fn journal_path(folder: &Path, date: NaiveDate) -> PathBuf {
    folder.join(JOURNAL_DIR).join(format!("{:04}", date.year())).join(format!("{:02}", date.month())).join(format!("{}.md", day_id(date)))
}

const MONTHS: [&str; 12] =
    ["janvier", "février", "mars", "avril", "mai", "juin", "juillet", "août", "septembre", "octobre", "novembre", "décembre"];

pub fn long_date(date: NaiveDate) -> String {
    format!("{} {} {}", date.day(), MONTHS[date.month0() as usize], date.year())
}

/// Chemin relatif au dossier de la mémoire, avec des `/`.
pub fn relative(folder: &Path, path: &Path) -> String {
    path.strip_prefix(folder).unwrap_or(path).components().map(|part| part.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/")
}

/// Le chemin d’un fichier de la mémoire donné par l’interface ou l’agent, vérifié : il reste dans le dossier.
pub fn inside(folder: &Path, relative: &str) -> AppResult<PathBuf> {
    let relative = relative.trim();
    let path = Path::new(relative);
    if relative.is_empty() || path.is_absolute() || path.components().any(|part| !matches!(part, std::path::Component::Normal(_))) {
        return Err(AppError::new(format!("« {relative} » n’est pas un fichier de la mémoire.")));
    }
    let full = folder.join(path);
    if path.starts_with(CACHE_DIR) {
        return Err(AppError::new(format!("« {relative} » n’est pas un fichier de la mémoire.")));
    }
    // Un lien qui sortirait du dossier est refusé.
    if let (Ok(real), Ok(root)) = (fs::canonicalize(&full), fs::canonicalize(folder)) {
        if !real.starts_with(&root) {
            return Err(AppError::new(format!("« {relative} » sort du dossier de la mémoire.")));
        }
    }
    Ok(full)
}

/// Écrit le fichier d’une archive du fil d’un agent ; il remplace le précédent. `month` : « 2026-11 ».
pub fn write_exchanges(folder: &Path, relative: &str, module: &str, title: &str, month: &str, body: &str) -> AppResult<()> {
    let _guard = WRITE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let fields = front_matter(&[
        ("type", Field::Text("echange".into())),
        ("titre", Field::Text(title.into())),
        ("module", Field::Text(module.into())),
        ("debut", Field::Text(format!("{month}-01"))),
        ("source", Field::Text("fil".into())),
    ]);
    write_atomic(&inside(folder, relative)?, &format!("{fields}# {title}\n\n{}", redact(body)))
}

/// Écrit un fichier en entier, par un fichier temporaire : une coupure ne laisse jamais un fichier à moitié écrit.
pub fn write_atomic(path: &Path, content: &str) -> AppResult<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let temporary = path.with_extension(format!("tmp-{}", std::process::id()));
    fs::write(&temporary, content)?;
    fs::rename(&temporary, path)?;
    Ok(())
}

// ---------------------------------------------------------------------------------------------------------------
// Écriture d’une entrée
// ---------------------------------------------------------------------------------------------------------------

fn journal_header(date: NaiveDate) -> String {
    format!(
        "{}# Journal du {}\n\n",
        front_matter(&[("type", Field::Text("journal".into())), ("date", Field::Text(day_id(date)))]),
        long_date(date)
    )
}

fn event_dir(folder: &Path, entry: &Entry) -> PathBuf {
    let date = entry.at.date_naive();
    let base = folder.join(EVENTS_DIR).join(format!("{:04}", date.year())).join(format!("{:02}", date.month()));
    let mut slug = crate::space::slug(&entry.title);
    if slug.len() > 48 {
        slug.truncate(48);
        slug = slug.trim_end_matches('-').to_string();
    }
    if slug.is_empty() {
        slug = crate::space::slug(&entry.kind);
    }
    let stem = format!("{}_{}_{}", day_id(date), entry.at.format("%H%M"), slug);
    let mut candidate = base.join(&stem);
    let mut count = 2;
    while candidate.exists() {
        candidate = base.join(format!("{stem}-{count}"));
        count += 1;
    }
    candidate
}

/// Les personnes en liens `[[slug]]`, pour le journal.
fn people_links(people: &[String]) -> String {
    let links: Vec<String> = people.iter().map(|name| format!("[[{}]]", crate::space::slug(name))).filter(|link| link != "[[]]").collect();
    if links.is_empty() { String::new() } else { format!(" avec {}", links.join(", ")) }
}

/// Écrit l’entrée : une ligne au journal du jour et, si elle a un contenu, son dossier d’événement. Rend le chemin de
/// la note (ou du journal) écrite.
pub fn write_entry(folder: &Path, entry: &Entry) -> AppResult<PathBuf> {
    let _guard = WRITE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let date = entry.at.date_naive();
    let title = redact(entry.title.trim()).replace('\n', " ");
    let title = if title.is_empty() { entry.kind.clone() } else { title };
    let body = redact(entry.body.trim());
    let raw = entry.raw.as_deref().map(redact).filter(|raw| !raw.trim().is_empty());

    let mut link = String::new();
    let mut written = journal_path(folder, date);
    if !body.is_empty() || raw.is_some() {
        let dir = event_dir(folder, entry);
        fs::create_dir_all(&dir)?;
        let mut fields = vec![
            ("type", Field::Text(entry.kind.clone())),
            ("titre", Field::Text(title.clone())),
            ("module", Field::Text(entry.module.clone())),
            ("debut", Field::Text(entry.at.format("%Y-%m-%dT%H:%M").to_string())),
            ("personnes", Field::List(entry.people.clone())),
            ("projet", Field::Text(entry.project.clone().unwrap_or_default())),
            ("source", Field::Text(entry.source.clone())),
        ];
        if raw.is_some() {
            fields.push(("brut", Field::Text("brut.md".into())));
        }
        let note = format!("{}# {title}\n\n{}\n", front_matter(&fields), if body.is_empty() { "_Texte brut joint._" } else { &body });
        write_atomic(&dir.join("note.md"), &note)?;
        if let Some(raw) = &raw {
            let header = front_matter(&[
                ("type", Field::Text("brut".into())),
                ("module", Field::Text(entry.module.clone())),
                ("debut", Field::Text(entry.at.format("%Y-%m-%dT%H:%M").to_string())),
            ]);
            write_atomic(&dir.join("brut.md"), &format!("{header}# {title} (texte brut)\n\n{raw}\n"))?;
        }
        let target = dir.join("note.md");
        link = journal_link(folder, date, &target);
        written = target;
    }

    append_journal(folder, entry, &title, &link)?;
    Ok(written)
}

/// Ajoute la ligne de l’entrée au journal du jour. `WRITE` est déjà pris par l’appelant.
fn append_journal(folder: &Path, entry: &Entry, title: &str, link: &str) -> AppResult<()> {
    let date = entry.at.date_naive();
    let journal = journal_path(folder, date);
    if let Some(parent) = journal.parent() {
        fs::create_dir_all(parent)?;
    }
    let new = !journal.exists();
    let mut file = fs::OpenOptions::new().create(true).append(true).open(&journal)?;
    if new {
        file.write_all(journal_header(date).as_bytes())?;
    }
    let line = format!("- {} [{}] {}{}{}\n", entry.at.format("%H:%M"), entry.module, title, people_links(&entry.people), link);
    file.write_all(line.as_bytes())?;
    Ok(())
}

/// Lien d’une ligne du journal vers un fichier de la mémoire.
fn journal_link(folder: &Path, date: NaiveDate, target: &Path) -> String {
    let from = journal_path(folder, date);
    let up = from.parent().map(|parent| relative(folder, parent).split('/').filter(|part| !part.is_empty()).count()).unwrap_or(0);
    format!(" → [détail]({}{})", "../".repeat(up), relative(folder, target))
}

/// La place du fichier `name` d’un module. Deux noms qui donnent le même nom de fichier ont chacun le leur : le nom
/// d’origine est dans le front-matter (`fichier`).
fn module_file_path(folder: &Path, module: &str, name: &str) -> PathBuf {
    let dir = folder.join(FILES_DIR).join(crate::space::slug(module));
    let mut slug: String = crate::space::slug(name).chars().take(80).collect();
    slug = slug.trim_matches('-').to_string();
    if slug.is_empty() {
        slug = "fichier".into();
    }
    let mut candidate = dir.join(format!("{slug}.md"));
    let mut count = 2;
    while candidate.exists() && name_of_file(&candidate).as_deref() != Some(name) {
        candidate = dir.join(format!("{slug}-{count}.md"));
        count += 1;
    }
    candidate
}

fn name_of_file(path: &Path) -> Option<String> {
    let content = fs::read_to_string(path).ok()?;
    parse(&content).0.get("fichier").and_then(Field::text).map(str::to_string)
}

/// Garde un fichier texte d’un module (`entry.body`). Le même nom remplace le fichier précédent. Rend son chemin, et
/// `false` si la mémoire avait déjà ce contenu : rien n’est alors écrit, ni au journal.
pub fn write_module_file(folder: &Path, entry: &Entry, name: &str) -> AppResult<(PathBuf, bool)> {
    let _guard = WRITE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let date = entry.at.date_naive();
    let name = redact(name.trim());
    let title = redact(entry.title.trim()).replace('\n', " ");
    let path = module_file_path(folder, &entry.module, &name);
    let content = |since: &str| {
        let fields = [
            ("type", Field::Text(entry.kind.clone())),
            ("titre", Field::Text(title.clone())),
            ("fichier", Field::Text(name.clone())),
            ("module", Field::Text(entry.module.clone())),
            ("debut", Field::Text(since.to_string())),
            ("personnes", Field::List(entry.people.clone())),
            ("projet", Field::Text(entry.project.clone().unwrap_or_default())),
            ("source", Field::Text(entry.source.clone())),
        ];
        format!("{}# {title}\n\n{}\n", front_matter(&fields), redact(entry.body.trim()))
    };
    if let Ok(current) = fs::read_to_string(&path) {
        let since = parse(&current).0.get("debut").and_then(Field::text).unwrap_or_default().to_string();
        if current == content(&since) {
            return Ok((path, false));
        }
    }
    write_atomic(&path, &content(&entry.at.format("%Y-%m-%dT%H:%M").to_string()))?;
    append_journal(folder, entry, &title, &journal_link(folder, date, &path))?;
    Ok((path, true))
}

/// Une ligne du journal : heure, module, texte, et le lien vers le détail s’il y en a un.
#[derive(Debug, Clone, PartialEq)]
pub struct JournalLine {
    pub time: String,
    pub module: String,
    pub text: String,
    /// Chemin relatif au dossier de la mémoire.
    pub detail: Option<String>,
}

pub fn journal_lines(folder: &Path, date: NaiveDate) -> Vec<JournalLine> {
    let path = journal_path(folder, date);
    let Ok(content) = fs::read_to_string(&path) else { return Vec::new() };
    let (_, body) = parse(&content);
    body.lines().filter_map(|line| parse_journal_line(folder, &path, line)).collect()
}

pub fn parse_journal_line(folder: &Path, journal: &Path, line: &str) -> Option<JournalLine> {
    let rest = line.strip_prefix("- ")?;
    let (time, rest) = rest.split_once(' ')?;
    if time.len() != 5 || !time.contains(':') {
        return None;
    }
    let rest = rest.strip_prefix('[')?;
    let (module, text) = rest.split_once("] ")?;
    let (text, detail) = match text.rsplit_once(" → [détail](") {
        Some((text, link)) => {
            let link = link.trim_end_matches(')');
            let base = journal.parent().unwrap_or(folder).join(link);
            let resolved = normalize(&base);
            (text.to_string(), Some(relative(folder, &resolved)))
        }
        None => (text.to_string(), None),
    };
    Some(JournalLine { time: time.to_string(), module: module.to_string(), text, detail })
}

/// Résout les `..` d’un chemin sans toucher au disque.
fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            std::path::Component::ParentDir => {
                out.pop();
            }
            std::path::Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Retire du journal les lignes que `drop` désigne ; le fichier disparaît s’il ne reste aucune ligne.
pub fn rewrite_journal(folder: &Path, journal: &Path, drop: impl Fn(&JournalLine) -> bool) -> AppResult<usize> {
    let _guard = WRITE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let Ok(content) = fs::read_to_string(journal) else { return Ok(0) };
    let mut kept = String::new();
    let (mut removed, mut lines) = (0, 0);
    for line in content.split_inclusive('\n') {
        match parse_journal_line(folder, journal, line.trim_end()) {
            Some(parsed) if drop(&parsed) => removed += 1,
            Some(_) => {
                lines += 1;
                kept.push_str(line);
            }
            None => kept.push_str(line),
        }
    }
    if removed > 0 {
        if lines == 0 {
            fs::remove_file(journal)?;
        } else {
            write_atomic(journal, &kept)?;
        }
    }
    Ok(removed)
}

/// Les fichiers Markdown du dossier, hors caches et fichiers cachés, en chemins relatifs triés.
pub fn markdown_files(folder: &Path) -> Vec<String> {
    fn walk(folder: &Path, dir: &Path, found: &mut Vec<String>, depth: usize) {
        if depth > 8 {
            return;
        }
        let Ok(entries) = fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                continue;
            }
            let path = entry.path();
            let Ok(kind) = entry.file_type() else { continue };
            if kind.is_dir() {
                walk(folder, &path, found, depth + 1);
            } else if kind.is_file() && name.ends_with(".md") && name != FOLDER_INDEX && !name.contains(".tmp-") {
                found.push(relative(folder, &path));
            }
        }
    }
    let mut found = Vec::new();
    walk(folder, folder, &mut found, 0);
    found.sort();
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn at(hour: u32, minute: u32) -> DateTime<Local> {
        Local.with_ymd_and_hms(2026, 12, 9, hour, minute, 0).unwrap()
    }

    fn entry(title: &str, body: &str) -> Entry {
        Entry {
            module: "reunions".into(),
            kind: "reunion".into(),
            title: title.into(),
            at: at(14, 0),
            people: vec!["Marie Dupont".into()],
            project: Some("alfred".into()),
            body: body.into(),
            raw: None,
            source: "evenement".into(),
        }
    }

    #[test]
    fn front_matter_round_trips() {
        let text = front_matter(&[
            ("type", Field::Text("reunion".into())),
            ("titre", Field::Text("Point : budget, « Q1 »".into())),
            ("personnes", Field::List(vec!["marie-dupont".into(), "Jean, Paul".into()])),
            ("projet", Field::Text(String::new())),
        ]);
        let whole = format!("{text}# Titre\n\nCorps");
        let (fields, body) = parse(&whole);
        assert_eq!(fields["type"], Field::Text("reunion".into()));
        assert_eq!(fields["titre"], Field::Text("Point : budget, « Q1 »".into()));
        assert_eq!(fields["personnes"].list(), vec!["marie-dupont".to_string(), "Jean, Paul".to_string()]);
        assert!(!fields.contains_key("projet"));
        assert_eq!(body, "# Titre\n\nCorps");
        // Une liste écrite à la main, un élément par ligne.
        let (fields, _) = parse("---\npersonnes:\n  - Marie\n  - Jean\n---\ncorps");
        assert_eq!(fields["personnes"].list(), vec!["Marie".to_string(), "Jean".to_string()]);
        // Sans front-matter : tout est corps.
        assert_eq!(parse("# Titre").1, "# Titre");
    }

    #[test]
    fn secrets_and_cards_are_masked() {
        let text = redact("Carte 4111 1111 1111 1111 ?\nMot de passe : hunter2\nCommande 1234567890123 livrée");
        assert!(text.contains("[numéro de carte masqué]"), "{text}");
        assert!(!text.contains("hunter2"), "{text}");
        // 13 chiffres qui ne passent pas la clé de Luhn : un numéro de commande, gardé.
        assert!(text.contains("1234567890123"), "{text}");

        // En minuscules, « İ » prend un octet de plus : la position du mot n’est plus celle de la ligne d’origine.
        assert_eq!(redact("İİ password:été"), "İİ password: [masqué]");
        assert_eq!(redact("PASSWORD: secret"), "PASSWORD: [masqué]");
    }

    #[test]
    fn an_entry_writes_its_note_and_a_journal_line_that_links_to_it() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path();
        let note = write_entry(folder, &entry("Point budget", "Résumé.\n\n- [decision] Budget validé")).unwrap();
        assert!(note.ends_with("note.md"));
        let content = fs::read_to_string(&note).unwrap();
        let (fields, body) = parse(&content);
        assert_eq!(fields["module"].text(), Some("reunions"));
        assert!(body.contains("[decision] Budget validé"));

        // Une entrée sans contenu : une ligne au journal seulement.
        write_entry(folder, &Entry { body: String::new(), title: "Facture lue".into(), people: vec![], ..entry("", "") }).unwrap();
        let lines = journal_lines(folder, at(0, 0).date_naive());
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].module, "reunions");
        assert!(lines[0].text.starts_with("Point budget avec [[marie-dupont]]"), "{:?}", lines[0]);
        assert_eq!(lines[0].detail.as_deref(), Some(relative(folder, &note).as_str()));
        assert_eq!(lines[1].detail, None);

        // Même titre à la même minute : un second dossier.
        let second = write_entry(folder, &entry("Point budget", "Autre")).unwrap();
        assert_ne!(second, note);

        // Les fichiers listés, sans le cache.
        fs::create_dir_all(folder.join(CACHE_DIR)).unwrap();
        fs::write(folder.join(CACHE_DIR).join("x.md"), "").unwrap();
        let files = markdown_files(folder);
        assert_eq!(files.len(), 3, "{files:?}");
        assert!(files.iter().all(|file| !file.starts_with(".index")));
    }

    #[test]
    fn raw_text_goes_to_its_own_file() {
        let dir = tempfile::tempdir().unwrap();
        let note = write_entry(dir.path(), &Entry { raw: Some("Bonjour à tous…".into()), ..entry("Réunion", "") }).unwrap();
        let raw = note.with_file_name("brut.md");
        assert!(fs::read_to_string(raw).unwrap().contains("Bonjour à tous"));
        assert!(fs::read_to_string(&note).unwrap().contains("brut: brut.md"));
    }

    #[test]
    fn paths_stay_inside_the_folder() {
        let dir = tempfile::tempdir().unwrap();
        assert!(inside(dir.path(), "../secret.md").is_err());
        assert!(inside(dir.path(), "/etc/passwd").is_err());
        assert!(inside(dir.path(), ".index/manifeste.json").is_err());
        assert!(inside(dir.path(), "journal/2026/12/2026-12-09.md").is_ok());
    }

    #[test]
    fn journal_lines_can_be_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path();
        write_entry(folder, &entry("Un", "a")).unwrap();
        write_entry(folder, &Entry { module: "ocr".into(), ..entry("Deux", "") }).unwrap();
        let journal = journal_path(folder, at(0, 0).date_naive());
        assert_eq!(rewrite_journal(folder, &journal, |line| line.module == "reunions").unwrap(), 1);
        assert_eq!(journal_lines(folder, at(0, 0).date_naive()).len(), 1);
        assert_eq!(rewrite_journal(folder, &journal, |_| true).unwrap(), 1);
        assert!(!journal.exists());
    }
}
