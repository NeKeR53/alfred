//! Le nom d’un module ou d’une fonction dans le code d’un agent.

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
