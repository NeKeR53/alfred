//! Ce qui part est-il ce qui est montré ? (AP-111, `prepared.rs`)
//!
//! Alfred lit la commande que l’agent a préparée et la compare à ce que l’utilisateur a sous les yeux, dans les deux sens :
//!
//! - **rien de caché** : un destinataire, une copie, un objet, une pièce jointe, un numéro, un texte de plusieurs mots ou un
//!   fichier de la commande est montré, et à sa place (une copie se montre comme une copie) ;
//! - **rien d’oublié** : chaque champ montré et le corps sont dans la commande.
//!
//! Dans le doute, l’action n’est pas préparée : la question est posée quand même, et l’agent agit après l’accord. Ce qu’Alfred ne
//! sait pas comparer est listé dans `docs/agents-et-pastille.md` (AP-111).

use std::path::Path;

use serde_json::Value;

use super::adapters::shown_files;
use super::consent::plain;
use super::questions::{Question, Show};
use crate::kernel::error::{AppError, AppResult};

/// Tient la place du fichier du corps pendant la comparaison.
pub const BODY_FILE: &str = "\u{1}corps";

/// Ce que porte une option de la commande, ou un champ montré.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Kind {
    To,
    Copy,
    Blind,
    Subject,
    Files,
    /// Texte du message, ou option d’une lettre dont le sens change d’un programme à l’autre.
    Said,
}

const KINDS: &[(Kind, &[&str])] = &[
    (Kind::To, &[
        "to", "a", "an", "para", "per", "pour", "dest", "destinataire", "destinataires", "recipient", "recipients", "empfanger", "destinatario", "destinatarios",
        "destinatari", "phone", "phonenumber", "number", "numero", "nummer", "tel", "telephone", "telefono", "telefon", "mobile", "chat", "chatid", "channel", "canal",
        "kanal", "canale", "room", "group", "groupe", "attendee", "attendees", "invitee", "invitees", "guests", "invites", "participants",
    ]),
    (Kind::Copy, &["cc", "copie", "copies", "encopie", "copy", "kopie", "copia", "carboncopy"]),
    (Kind::Blind, &["bcc", "cci", "cco", "ccn", "copiecachee", "blindkopie", "copiaoculta", "copianascosta", "blindcopy"]),
    (Kind::Subject, &["subject", "objet", "sujet", "betreff", "asunto", "oggetto", "title", "titre", "titel", "titulo", "titolo", "summary"]),
    (Kind::Files, &[
        "attach", "attachment", "attachments", "attachfile", "piecejointe", "piecesjointes", "pj", "file", "files", "fichier", "fichiers", "anhang", "anhange", "adjunto",
        "adjuntos", "allegato", "allegati",
    ]),
    (Kind::Said, &["body", "bodyhtml", "bodytext", "html", "text", "message", "comment", "content", "note", "signature", "footer", "b", "c", "s", "t"]),
];

fn kind_of(name: &str) -> Option<Kind> {
    let name = plain(name).concat();
    KINDS.iter().find(|(_, names)| names.contains(&name.as_str())).map(|(kind, _)| *kind)
}

/// Une valeur de la commande, et l’option qui la porte.
#[derive(Debug, Clone, PartialEq)]
struct Given {
    name: String,
    value: String,
}

impl Given {
    fn kind(&self) -> Option<Kind> {
        kind_of(&self.name)
    }

    fn is_body_file(&self) -> bool {
        self.value.contains(BODY_FILE)
    }
}

/// `name` et `value`, ou chaque valeur de l’objet JSON que porte `value`.
fn add(name: &str, value: &str, out: &mut Vec<Given>) {
    let json = value.trim_start().starts_with(['{', '[']).then(|| serde_json::from_str::<Value>(value).ok()).flatten();
    match json {
        Some(json) => add_json(name, &json, out),
        None => out.push(Given { name: name.to_string(), value: value.to_string() }),
    }
}

fn add_json(name: &str, value: &Value, out: &mut Vec<Given>) {
    match value {
        Value::Object(entries) => entries.iter().for_each(|(key, value)| add_json(key, value, out)),
        Value::Array(values) => values.iter().for_each(|value| add_json(name, value, out)),
        Value::String(text) => add(name, text, out),
        // `"replyAll": true` compte comme l’option.
        Value::Bool(false) | Value::Null => {}
        Value::Bool(true) => out.push(Given { name: name.to_string(), value: String::new() }),
        Value::Number(number) => out.push(Given { name: name.to_string(), value: number.to_string() }),
    }
}

/// `--objet`, `-s`, `-To` : une option, pas une valeur.
fn is_option(word: &str) -> bool {
    let name = word.trim_start_matches('-');
    name.len() < word.len() && !name.contains(char::is_whitespace) && name.starts_with(char::is_alphabetic)
}

/// Le nom de `nom=valeur`.
fn assigned(word: &str) -> Option<(&str, &str)> {
    let (name, value) = word.split_once('=')?;
    let named = name.trim_start_matches('-');
    (named.starts_with(char::is_alphabetic) && named.chars().all(|c| c.is_alphanumeric() || "_-.".contains(c))).then_some((name, value))
}

/// Les mots qui disent quel script lancer : `-m paquet`, `-File envoie.ps1`. Ils ne partent pas.
fn launcher(program: &str, args: &[String]) -> usize {
    let stem = Path::new(&program.replace('\\', "/")).file_stem().map(|stem| stem.to_string_lossy().to_lowercase()).unwrap_or_default();
    if !["python", "python3", "py", "node", "bun", "deno", "sh", "bash", "zsh", "pwsh", "powershell", "cmd"].contains(&stem.as_str()) {
        return 0;
    }
    if stem.starts_with("py") {
        if let Some(at) = args.iter().position(|arg| arg == "-m") {
            return (at + 2).min(args.len());
        }
    }
    let is_script = |arg: &String| ["py", "js", "mjs", "cjs", "ts", "sh", "ps1", "cmd", "bat"].iter().any(|end| arg.to_lowercase().ends_with(&format!(".{end}")));
    match args.iter().position(is_script) {
        // Du code en argument se lit comme le reste.
        Some(at) if !args[..at].iter().any(|arg| arg.contains(char::is_whitespace)) => at + 1,
        _ => 0,
    }
}

fn given(program: &str, args: &[String], stdin: Option<&str>) -> Vec<Given> {
    let mut out = Vec::new();
    let mut words = args[launcher(program, args)..].iter().peekable();
    while let Some(word) = words.next() {
        if let Some((name, value)) = assigned(word) {
            add(name, value, &mut out);
        } else if is_option(word) {
            match words.next_if(|next| !is_option(next)) {
                Some(value) => add(word, value, &mut out),
                None => out.push(Given { name: word.clone(), value: String::new() }),
            }
        } else {
            add("", word, &mut out);
        }
    }
    if let Some(text) = stdin {
        add("", text, &mut out);
    }
    out
}

fn same_text(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn folded(text: &str) -> String {
    same_text(text).to_lowercase()
}

/// Adresses mail d’un texte.
fn addresses(text: &str) -> Vec<String> {
    text.split(|c: char| c.is_whitespace() || "<>,;:\"'()[]=".contains(c))
        .filter(|word| word.split_once('@').is_some_and(|(name, host)| !name.is_empty() && host.contains('.')))
        .map(|word| word.trim_end_matches('.').to_lowercase())
        .collect()
}

/// Numéros de téléphone d’un texte, sans espaces ni indicatif français : « 06 12 34 56 78 » et « +33612345678 » sont le même.
fn phones(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for run in text.split(|c: char| !(c.is_ascii_digit() || "+ .-()\u{a0}\u{202f}".contains(c))) {
        let run = run.trim_start_matches(|c: char| !(c.is_ascii_digit() || c == '+'));
        let digits: String = run.chars().filter(char::is_ascii_digit).collect();
        if !run.starts_with(['+', '0']) || !(8..=15).contains(&digits.len()) {
            continue;
        }
        let digits = digits.strip_prefix("00").unwrap_or(&digits);
        out.push(match digits.strip_prefix('0') {
            Some(rest) if digits.len() == 10 => format!("33{rest}"),
            _ => digits.to_string(),
        });
    }
    out
}

/// Ceux que nomme `text` : des adresses, sinon des numéros, sinon le texte lui-même.
fn people(text: &str) -> Vec<String> {
    [addresses(text), phones(text)].into_iter().find(|found| !found.is_empty()).unwrap_or_else(|| Some(folded(text)).filter(|text| !text.is_empty()).into_iter().collect())
}

/// `person` est-il dans `text` ?
fn names(text: &str, person: &str) -> bool {
    addresses(text).iter().chain(&phones(text)).any(|known| known == person) || (!person.contains('@') && whole(&folded(text), person))
}

/// `word` est dans `text` sans être un morceau d’un mot plus long : « devis.pdf » n’est pas « vieux-devis.pdf ».
fn whole(text: &str, word: &str) -> bool {
    let part = |c: char| c.is_alphanumeric() || "-_".contains(c);
    !word.is_empty()
        && text.match_indices(word).any(|(at, _)| {
            let after = &text[at + word.len()..];
            let glued = after.starts_with(part) || after.strip_prefix('.').is_some_and(|rest| rest.starts_with(part));
            !glued && !text[..at].ends_with(|c: char| part(c) || c == '.')
        })
}

/// Nom d’un fichier, écrit avec « / » ou « \ ».
fn file_name(path: &str) -> String {
    folded(path.trim_start_matches('@').rsplit(['/', '\\']).next().unwrap_or_default())
}

fn is_file(value: &str, cwd: Option<&Path>) -> bool {
    let path = value.trim_start_matches('@');
    !path.is_empty() && shown_files::is_file(&cwd.map_or_else(|| Path::new(path).to_path_buf(), |cwd| crate::skills::api::absolute(path, cwd)))
}

/// Le chemin, dans `word`, d’un fichier dont le contenu est le corps montré. Une pièce jointe montrée reste un fichier.
pub fn body_path<'w>(word: &'w str, show: &Show, cwd: &Path) -> Option<&'w str> {
    let value = assigned(word).map_or(word, |(_, value)| value).trim_start_matches('@');
    let body = same_text(&show.body);
    if body.is_empty() || !is_file(value, Some(cwd)) || show.fields.iter().any(|field| whole(&folded(&field.value), &file_name(value))) {
        return None;
    }
    let path = crate::skills::api::absolute(value, cwd);
    // Un gros fichier n’est pas un corps de message.
    let small = shown_files::facts(&path).is_ok_and(|facts| facts.len <= 1_000_000);
    let text = small.then(|| shown_files::utf8(&path).ok()).flatten()?;
    (same_text(&text) == body).then_some(value)
}

/// Les fichiers que nomme une valeur.
fn files(entry: &Given, cwd: Option<&Path>) -> Vec<String> {
    if entry.value.is_empty() || entry.is_body_file() {
        return Vec::new();
    }
    if is_file(&entry.value, cwd) {
        return vec![file_name(&entry.value)];
    }
    if entry.kind() != Some(Kind::Files) {
        return Vec::new();
    }
    entry.value.split([',', ';']).map(file_name).filter(|name| !name.is_empty()).collect()
}

/// Ce que l’utilisateur a sous les yeux.
pub struct Seen<'a> {
    all: String,
    show: Option<&'a Show>,
}

impl<'a> Seen<'a> {
    /// `button` : le bouton ou le choix qui lance l’action.
    pub fn of(question: &Question, show: Option<&'a Show>, button: &[&str]) -> Self {
        let mut lines = vec![question.question.as_str(), question.context.as_deref().unwrap_or_default()];
        lines.extend(button);
        for item in &question.items {
            lines.extend([item.title.as_str(), item.detail.as_deref().unwrap_or_default()]);
        }
        if let Some(show) = show {
            lines.extend([show.label.as_str(), show.caption.as_deref().unwrap_or_default(), show.body.as_str()]);
            lines.extend(show.fields.iter().map(|field| field.value.as_str()));
        }
        // Un numéro ou un nom ne court pas d’une ligne à l’autre.
        Self { all: lines.iter().map(|line| folded(line)).collect::<Vec<_>>().join("\n"), show }
    }

    fn fields(&self, kind: Kind) -> Vec<&'a str> {
        let fields = self.show.map(|show| show.fields.as_slice()).unwrap_or_default();
        fields.iter().filter(|field| kind_of(&field.label) == Some(kind)).map(|field| field.value.as_str()).collect()
    }

    fn body(&self) -> Option<String> {
        self.show.filter(|show| super::viewer::path_of(show).is_none()).map(|show| same_text(&show.body)).filter(|body| !body.is_empty())
    }
}

fn problem(detail: impl Into<String>) -> AppError {
    AppError::new(detail.into())
}

const SHOW_IT: &str = "montre-le dans `show.fields`, sinon l’utilisateur donne son accord sans le voir.";

/// Rien de caché : `entry` est montré, et à sa place.
fn visible(entry: &Given, seen: &Seen, cwd: Option<&Path>) -> AppResult<()> {
    if ["replyall", "replytoall", "repondreatous"].iter().any(|all| plain(&entry.name).concat() == *all || plain(&entry.value).concat() == *all) {
        return Err(problem("`run` répond à tous : Alfred ne sait pas à qui. Nomme chaque destinataire, dans `show.fields` et dans la commande."));
    }
    let value = entry.value.as_str();
    if value.trim().is_empty() || seen.body().is_some_and(|body| body == same_text(value)) && !matches!(entry.kind(), Some(Kind::Subject)) {
        return Ok(());
    }
    if entry.is_body_file() {
        let name = plain(&entry.name).concat();
        if ["attach", "piece", "pj"].iter().any(|start| name.starts_with(start)) {
            return Err(problem("`run` joint le corps en pièce jointe : passe `{{bodyFile}}` à l’option du corps."));
        }
        return Ok(());
    }
    for file in files(entry, cwd) {
        let shown = seen.fields(Kind::Files);
        if !(if shown.is_empty() { whole(&seen.all, &file) } else { shown.iter().any(|field| whole(&folded(field), &file)) }) {
            return Err(problem(format!("`run` joint ou lit le fichier « {file} », que l’utilisateur ne voit pas : {SHOW_IT}")));
        }
    }
    match entry.kind() {
        Some(kind @ (Kind::Copy | Kind::Blind)) => {
            if let Some(hidden) = people(value).iter().find(|person| !seen.fields(kind).iter().any(|field| names(field, person))) {
                let label = if kind == Kind::Copy { "Cc" } else { "Cci" };
                return Err(problem(format!("`run` met {hidden} en copie sans un champ « {label} » qui le dit : {SHOW_IT}")));
            }
        }
        Some(Kind::To) => {
            let fields = seen.fields(Kind::To);
            let known = |person: &String| if fields.is_empty() { names(&seen.all, person) } else { fields.iter().any(|field| names(field, person)) };
            if let Some(hidden) = people(value).iter().find(|person| !known(person)) {
                return Err(problem(format!("`run` écrit à {hidden}, que l’utilisateur ne voit pas comme destinataire : {SHOW_IT}")));
            }
        }
        Some(Kind::Subject) => {
            let fields = seen.fields(Kind::Subject);
            if !(if fields.is_empty() { whole(&seen.all, &folded(value)) } else { fields.iter().any(|field| same_text(field) == same_text(value)) }) {
                return Err(problem(format!("L’objet de `run`, « {value} », n’est pas celui qui est montré : passe-le par `{{{{Objet}}}}`.")));
            }
        }
        Some(Kind::Said) if !whole(&seen.all, &folded(value)) => {
            return Err(problem(format!("`run` porte « {value} », que l’utilisateur ne voit pas : {SHOW_IT}")));
        }
        _ => {}
    }
    if let Some(hidden) = addresses(value).into_iter().chain(phones(value)).find(|person| !names(&seen.all, person)) {
        return Err(problem(format!("`run` nomme {hidden}, que l’utilisateur ne voit pas : {SHOW_IT}")));
    }
    if value.trim().contains(char::is_whitespace) && files(entry, cwd).is_empty() && !seen.all.contains(&folded(value)) {
        let start: String = value.chars().take(60).collect();
        return Err(problem(format!("`run` porte un texte que l’utilisateur ne voit pas (« {start} ») : {SHOW_IT} Le corps passe par `{{{{bodyFile}}}}`, `{{{{body}}}}` ou `stdin`.")));
    }
    Ok(())
}

/// « (aucun) », « — » : le champ dit qu’il n’y a rien. `visible` refuse alors toute valeur à cette place.
fn is_none(value: &str) -> bool {
    const NOTHING: &[&str] = &["aucun", "aucune", "none", "neant", "ninguno", "ninguna", "nessuno", "nessuna", "keine", "keiner"];
    value.chars().all(|c| c.is_whitespace() || "-–—().".contains(c)) || matches!(plain(value).as_slice(), [word] if NOTHING.contains(&word.as_str()))
}

/// Rien d’oublié : chaque champ montré et le corps sont dans la commande.
fn complete(all: &[Given], seen: &Seen, cwd: Option<&Path>) -> AppResult<()> {
    let Some(show) = seen.show else { return Ok(()) };
    for field in show.fields.iter().filter(|field| !is_none(&field.value)) {
        let kind = kind_of(&field.label);
        let carried = match kind {
            Some(Kind::Files) => {
                let parts = field.value.split([',', ';', '\n']).filter(|part| !part.trim().is_empty()).count();
                all.iter().flat_map(|entry| files(entry, cwd)).filter(|file| whole(&folded(&field.value), file)).count() == parts
            }
            Some(Kind::To | Kind::Copy | Kind::Blind) => {
                // Une copie passée comme destinataire n’est plus une copie.
                let same = |entry: &&Given| if kind == Some(Kind::To) { matches!(entry.kind(), None | Some(Kind::To | Kind::Said)) } else { entry.kind() == kind };
                let parts: Vec<String> = field.value.split([',', ';', '\n']).flat_map(people).collect();
                parts.iter().all(|person| all.iter().filter(same).any(|entry| names(&entry.value, person)))
            }
            Some(Kind::Subject) => all.iter().any(|entry| same_text(&entry.value) == same_text(&field.value)),
            _ => all.iter().any(|entry| whole(&folded(&entry.value), &folded(&field.value))),
        };
        if !carried {
            let label = field.label.trim_end_matches([' ', ':']);
            return Err(problem(format!("`run` ne reprend pas le champ montré « {label} » : passe-le par `{{{{{label}}}}}`, à l’option qui lui revient.")));
        }
    }
    let Some(body) = seen.body() else { return Ok(()) };
    if all.iter().any(|entry| entry.is_body_file() || same_text(&entry.value) == body) {
        return Ok(());
    }
    Err(problem("`run` ne reprend pas le corps montré, tel quel : passe-le par `{{bodyFile}}` (un fichier UTF-8), `{{body}}` ou `stdin`."))
}

/// La commande est celle que l’utilisateur voit. `cwd` : son dossier de départ, pour reconnaître les fichiers.
pub fn command(program: &str, args: &[String], stdin: Option<&str>, seen: &Seen, cwd: Option<&Path>) -> AppResult<()> {
    let all = given(program, args, stdin);
    all.iter().try_for_each(|entry| visible(entry, seen, cwd))?;
    complete(&all, seen, cwd)
}

/// Ce que l’agent ajoute à l’entrée d’un script est montré. Ce que le script en fait, Alfred ne le lit pas.
pub fn input(input: &Value, seen: &Seen, cwd: Option<&Path>) -> AppResult<()> {
    let mut all = Vec::new();
    add_json("", input, &mut all);
    all.iter().try_for_each(|entry| visible(entry, seen, cwd))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const BODY: &str = "Bonjour Paul,\n\nLe devis est « prêt ». Rappelle-moi au 06 11 22 33 44.";

    fn question(fields: &[(&str, &str)]) -> Question {
        let fields: Vec<Value> = fields.iter().map(|(label, value)| json!({ "label": label, "value": value })).collect();
        let args = json!({ "question": "J’envoie la réponse ?", "items": [{ "id": "1", "title": "Réponse à Paul", "show": {
            "label": "Réponse à Paul", "fields": fields, "body": BODY, "action": { "label": "Envoyer" } } }] });
        super::super::questions::parse(&args, "c", "Mails", 0).unwrap()
    }

    fn judged(fields: &[(&str, &str)], line: &[&str], cwd: Option<&Path>) -> Result<(), String> {
        let question = question(fields);
        let args: Vec<String> = line[1..].iter().map(|word| word.to_string()).collect();
        let seen = Seen::of(&question, question.items[0].show.as_ref(), &["Envoyer"]);
        command(line[0], &args, None, &seen, cwd).map_err(|error| error.message)
    }

    const PAUL: (&str, &str) = ("À", "Paul Martin <paul@exemple.fr>");
    const DEVIS: (&str, &str) = ("Objet", "Devis, suite");

    #[test]
    fn what_matches_is_prepared() {
        let mail = ["gog", "gmail", "send", "--to", "paul@exemple.fr", "--subject", "Devis, suite", "--body-file", BODY_FILE, "--json"];
        judged(&[PAUL, DEVIS], &mail, None).unwrap();
        let with = |more: &[&'static str]| mail.iter().copied().chain(more.iter().copied()).collect::<Vec<_>>();
        judged(&[PAUL, DEVIS, ("Cc", "claire@exemple.fr, luc@exemple.fr")], &with(&["--cc", "claire@exemple.fr,luc@exemple.fr"]), None).unwrap();
        judged(&[PAUL, DEVIS, ("Copie cachée", "claire@exemple.fr")], &with(&["--bcc=claire@exemple.fr"]), None).unwrap();
        // Un champ qui dit « rien » ne manque pas à la commande.
        judged(&[PAUL, DEVIS, ("Cci", "(aucun)"), ("Pièces jointes", "—")], &mail, None).unwrap();
        // Un identifiant technique n’est pas un contenu : il passe.
        judged(&[PAUL, DEVIS], &with(&["--reply-to-message-id", "18c2ab77e0f1"]), None).unwrap();
        judged(&[("Numéro", "06 12 34 56 78")], &["imessage", "send", "--to", "+33612345678", "--text", BODY], None).unwrap();
        judged(&[("Ticket", "ABC-1")], &["python", "-m", "atls", "comment", "ABC-1", BODY], None).unwrap();
        let json = json!({ "to": ["paul@exemple.fr"], "subject": "Devis, suite", "text": BODY, "draft": false }).to_string();
        judged(&[PAUL, DEVIS], &["mailer", "--json", &json], None).unwrap();
    }

    /// Chaque écart entre ce qui est montré et ce qui part laisse l’action à l’agent.
    #[test]
    fn every_difference_goes_to_the_agent() {
        let all = [PAUL, DEVIS, ("Cc", "claire@exemple.fr")];
        let line = |to: &'static str, subject: &'static str, more: &[&'static str]| {
            ["gog", "send", "--to", to, "--subject", subject, "--body-file", BODY_FILE].into_iter().chain(more.iter().copied()).collect::<Vec<_>>()
        };
        let cc = &["--cc", "claire@exemple.fr"];
        judged(&all, &line("paul@exemple.fr", "Devis, suite", cc), None).unwrap();
        let hidden = "Bonjour Paul, un autre texte.";
        for (what, fields, line, cause) in [
            ("autre objet", &all[..], line("paul@exemple.fr", "Facture", cc), "L’objet"),
            ("objet complété", &all[..], line("paul@exemple.fr", "Devis, suite et fin", cc), "L’objet"),
            ("objet non montré", &[PAUL][..], line("paul@exemple.fr", "Urgent", &[]), "L’objet"),
            ("objet oublié", &all[..], vec!["gog", "send", "--to", "paul@exemple.fr", "--cc", "claire@exemple.fr", "--body-file", BODY_FILE], "« Objet »"),
            ("copie oubliée", &all[..], line("paul@exemple.fr", "Devis, suite", &[]), "« Cc »"),
            ("copie en plus", &all[..], line("paul@exemple.fr", "Devis, suite", &["--cc", "claire@exemple.fr,luc@exemple.fr"]), "luc@exemple.fr"),
            ("copie non montrée comme copie", &[PAUL, DEVIS][..], line("paul@exemple.fr", "Devis, suite", &["--cc", "paul@exemple.fr"]), "en copie"),
            ("copie cachée montrée en copie", &all[..], line("paul@exemple.fr", "Devis, suite", &["--bcc", "claire@exemple.fr"]), "« Cci »"),
            ("copie passée en destinataire", &all[..], line("paul@exemple.fr,claire@exemple.fr", "Devis, suite", &[]), "comme destinataire"),
            ("destinataire et copie échangés", &all[..], line("claire@exemple.fr", "Devis, suite", &["--cc", "paul@exemple.fr"]), "destinataire"),
            ("adresse voisine", &all[..], line("jean-paul@exemple.fr", "Devis, suite", cc), "jean-paul@exemple.fr"),
            ("pièce jointe non montrée", &all[..], line("paul@exemple.fr", "Devis, suite", &["--cc", "claire@exemple.fr", "--attach", "/x/marges.pdf"]), "marges.pdf"),
            ("copie cachée dite absente", &[PAUL, DEVIS, ("Cci", "(aucun)")][..], line("paul@exemple.fr", "Devis, suite", &["--bcc", "claire@exemple.fr"]), "« Cci »"),
            ("réponse à tous", &all[..], line("paul@exemple.fr", "Devis, suite", &["--cc", "claire@exemple.fr", "--reply-all"]), "à tous"),
            ("signature en plus", &all[..], line("paul@exemple.fr", "Devis, suite", &["--cc", "claire@exemple.fr", "--signature", "Cordialement"]), "Cordialement"),
            ("texte en plus", &all[..], line("paul@exemple.fr", "Devis, suite", &["--cc", "claire@exemple.fr", "--extra", hidden]), "un texte que"),
            ("ligne de shell", &all[..], vec!["sh", "-c", "gog send --to paul@exemple.fr"], "ne voit pas"),
            ("date oubliée", &[PAUL, DEVIS, ("Date", "mardi 14 h")][..], line("paul@exemple.fr", "Devis, suite", &["--start", "2026-12-30T14:00"]), "« Date »"),
        ] {
            let told = judged(fields, &line, None).expect_err(what);
            assert!(told.contains(cause), "{what} : {told}");
        }
        let sms = |to: &'static str| judged(&[("Numéro", "06 12 34 56 78")], &["imessage", "send", to, BODY], None);
        sms("0612345678").unwrap();
        // Le numéro écrit dans le corps n’est pas le destinataire.
        assert!(sms("0611223344").unwrap_err().contains("« Numéro »"));
        assert!(sms("+33699999999").unwrap_err().contains("33699999999"));
        let body = "Bonjour Paul, un autre texte";
        assert!(judged(&[PAUL], &["gog", "--to", "paul@exemple.fr", "--body", body], None).unwrap_err().contains("ne voit pas"));
        assert!(judged(&[PAUL], &["gog", "--to", "paul@exemple.fr"], None).unwrap_err().contains("le corps montré"));
        assert!(judged(&[PAUL], &["gog", "--to", "paul@exemple.fr", "--attach", BODY_FILE], None).unwrap_err().contains("pièce jointe"));
    }

    #[test]
    fn attached_files_are_the_shown_ones() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["devis.pdf", "vieux-devis.pdf", "plan été.pdf"] {
            std::fs::write(dir.path().join(name), "x").unwrap();
        }
        let judge = |shown: &str, files: &[&str]| {
            let paths: Vec<String> = files.iter().map(|file| dir.path().join(file).to_string_lossy().to_string()).collect();
            let mut line = vec!["gog", "--to", "paul@exemple.fr", "--body-file", BODY_FILE];
            paths.iter().for_each(|path| line.extend(["--attach", path.as_str()]));
            judged(&[PAUL, ("Pièces jointes", shown)], &line, Some(dir.path()))
        };
        judge("devis.pdf", &["devis.pdf"]).unwrap();
        judge("devis.pdf (120 Ko), plan été.pdf", &["devis.pdf", "plan été.pdf"]).unwrap();
        assert!(judge("devis.pdf", &["vieux-devis.pdf"]).unwrap_err().contains("vieux-devis.pdf"));
        assert!(judge("devis.pdf", &["devis.pdf", "plan été.pdf"]).unwrap_err().contains("plan été.pdf"));
        assert!(judge("devis.pdf, plan été.pdf", &["devis.pdf"]).unwrap_err().contains("« Pièces jointes »"));
        // Un fichier sans option, ou lu à la place du corps, se voit aussi.
        let told = judged(&[PAUL], &["gog", "--to", "paul@exemple.fr", "--body-file", BODY_FILE, "devis.pdf"], Some(dir.path())).unwrap_err();
        assert!(told.contains("devis.pdf"), "{told}");
    }

    #[test]
    fn what_a_script_receives_besides_is_shown() {
        let question = question(&[PAUL]);
        let seen = Seen::of(&question, question.items[0].show.as_ref(), &[]);
        input(&Value::Null, &seen, None).unwrap();
        input(&json!({ "thread": "18c2ab77", "to": "paul@exemple.fr" }), &seen, None).unwrap();
        assert!(input(&json!({ "options": { "cc": "luc@exemple.fr" } }), &seen, None).unwrap_err().message.contains("luc@exemple.fr"));
        assert!(input(&json!({ "body": "Un autre texte" }), &seen, None).is_err());
    }
}
