//! Les options d’une commande de Code Mode.

use crate::kernel::error::{AppError, AppResult};
use serde_json::{Map, Value};

/// Options d’une commande de Code Mode : `--nom valeur` et valeurs sans nom.
pub(super) fn options(argv: &[String], known: &[&str]) -> AppResult<(Vec<String>, Map<String, Value>)> {
    options_with(argv, known, &[])
}

/// Comme `options`, avec des drapeaux sans valeur (`--examples`).
pub(super) fn options_with(argv: &[String], known: &[&str], switches: &[&str]) -> AppResult<(Vec<String>, Map<String, Value>)> {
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
