//! Couper un texte trop long pour l’endroit où il s’affiche.

/// Au plus `max` caractères, « … » compris, sans espace avant lui. Les retours à la ligne restent à l’appelant.
pub fn shorten(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_string()
    } else {
        format!("{}…", text.chars().take(max.saturating_sub(1)).collect::<String>().trim_end())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cut_text_holds_in_the_limit() {
        assert_eq!(shorten("court", 5), "court");
        assert_eq!(shorten("un mot de trop", 8), "un mot…");
        assert_eq!(shorten("éàçèùô", 4), "éàç…");
    }
}
