//! Ouvrir une application par son nom, tel qu’il est dit ou mal entendu. Seulement une application installée : jamais
//! un fichier, jamais une adresse.

use super::slots::plain;
use super::Done;
use super::machine::{App, Machine};
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::i18n::tr;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Found<'a> {
    One(&'a App),
    Several(Vec<&'a str>),
    None,
}

/// Lettres à changer pour passer de `a` à `b`, deux lettres échangées comptant une fois.
fn distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut table = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for (i, row) in table.iter_mut().enumerate() {
        row[0] = i;
    }
    table[0] = (0..=b.len()).collect();
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            let change = usize::from(a[i - 1] != b[j - 1]);
            table[i][j] = (table[i - 1][j] + 1).min(table[i][j - 1] + 1).min(table[i - 1][j - 1] + change);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                table[i][j] = table[i][j].min(table[i - 2][j - 2] + 1);
            }
        }
    }
    table[a.len()][b.len()]
}

/// À quel point `said` désigne `name` : plus petit est meilleur.
fn rank(said: &str, name: &str) -> Option<usize> {
    let tight = |text: &str| text.replace(' ', "");
    if said == name || tight(said) == tight(name) {
        return Some(0);
    }
    // Des mots entiers du nom : « chrome » pour « Google Chrome », « word » pour « Microsoft Word ».
    let words: Vec<&str> = name.split(' ').collect();
    if said.split(' ').all(|word| words.contains(&word)) {
        return Some(1);
    }
    if said.len() >= 4 && (name.starts_with(said) || tight(name).starts_with(&tight(said))) {
        return Some(2);
    }
    let allowed = match said.chars().count() {
        0..=3 => return None,
        4..=6 => 1,
        _ => 2,
    };
    // Le nom entier mal entendu, sinon un de ses mots : « excell » pour « Microsoft Excel ».
    let whole = distance(&tight(said), &tight(name));
    if whole <= allowed {
        return Some(2 + whole);
    }
    words.iter().filter(|word| word.len() >= 4).map(|word| distance(said, word)).filter(|near| *near <= allowed).min().map(|near| 4 + near)
}

pub(super) fn find<'a>(said: &str, apps: &'a [App]) -> Found<'a> {
    let said = plain(said);
    if said.is_empty() {
        return Found::None;
    }
    let ranked: Vec<(usize, &App)> = apps
        .iter()
        .filter_map(|app| std::iter::once(&app.name).chain(&app.names).filter_map(|name| rank(&said, &plain(name))).min().map(|rank| (rank, app)))
        .collect();
    let Some(best) = ranked.iter().map(|(rank, _)| *rank).min() else { return Found::None };
    let mut best: Vec<&App> = ranked.iter().filter(|(rank, _)| *rank == best).map(|(_, app)| *app).collect();
    // La même application posée à deux endroits n’en fait qu’une.
    best.sort_by(|a, b| a.name.cmp(&b.name));
    best.dedup_by(|a, b| a.name == b.name);
    match best[..] {
        [one] => Found::One(one),
        _ => Found::Several(best.iter().take(4).map(|app| app.name.as_str()).collect()),
    }
}

pub(super) fn open(machine: &dyn Machine, said: &str) -> AppResult<Done> {
    let apps = machine.apps()?;
    match find(said, &apps) {
        Found::One(app) => {
            machine.open(app)?;
            let name = &app.name;
            Ok(Done::shown(tr(&crate::kernel::i18n::fr(format!("J’ouvre {name}")))))
        }
        Found::Several(names) => {
            let names = names.join(", ");
            Err(AppError::new(format!("Plusieurs applications correspondent : {names}. Dites son nom entier.")))
        }
        Found::None => Err(AppError::new(format!("Aucune application ne s’appelle « {said} »."))),
    }
}
