//! Couper un texte trop long pour l’endroit où il s’affiche, ou le rendre propre à nommer un fichier.

/// Au plus `max` caractères, « … » compris, sans espace avant lui. Les retours à la ligne restent à l’appelant.
pub fn shorten(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_string()
    } else {
        format!("{}…", text.chars().take(max.saturating_sub(1)).collect::<String>().trim_end())
    }
}

/// Nom de fichier sûr sur tous les systèmes, tiré d’un nom venu d’ailleurs.
pub fn safe_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| if c.is_alphanumeric() || matches!(c, '.' | '-' | '_' | ' ') { c } else { '_' })
        .collect();
    let cleaned = cleaned.trim_matches(|c| c == '.' || c == ' ').to_string();
    if cleaned.is_empty() {
        "fichier".to_string()
    } else if crate::kernel::space::windows_reserved(&cleaned) {
        // `CON.txt`, `nul.png`… ne peuvent pas être créés sous Windows.
        format!("_{}", cleaned.chars().take(119).collect::<String>())
    } else {
        cleaned.chars().take(120).collect()
    }
}

/// Les mois en français ; `i18n::tr` les dit dans la langue de l’utilisateur.
pub const MONTHS: [&str; 12] = [crate::kernel::i18n::fr("janvier"), crate::kernel::i18n::fr("février"), crate::kernel::i18n::fr("mars"), crate::kernel::i18n::fr("avril"), crate::kernel::i18n::fr("mai"), crate::kernel::i18n::fr("juin"), crate::kernel::i18n::fr("juillet"), crate::kernel::i18n::fr("août"), crate::kernel::i18n::fr("septembre"), crate::kernel::i18n::fr("octobre"), crate::kernel::i18n::fr("novembre"), crate::kernel::i18n::fr("décembre")];

/// Mots d’une phrase, sans accents, ponctuation ni majuscules.
pub fn plain(text: &str) -> Vec<String> {
    let fold = |c: char| match c {
        'à' | 'á' | 'â' | 'ä' | 'ã' => 'a',
        'è' | 'é' | 'ê' | 'ë' => 'e',
        'ì' | 'í' | 'î' | 'ï' => 'i',
        'ò' | 'ó' | 'ô' | 'ö' => 'o',
        'ù' | 'ú' | 'û' | 'ü' => 'u',
        'ç' => 'c',
        'ñ' => 'n',
        other => other,
    };
    let text: String = text.to_lowercase().chars().filter(|c| !('\u{300}'..='\u{36f}').contains(c)).map(fold).collect();
    text.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty()).map(str::to_string).collect()
}

/// Une lettre d’écart au plus : la transcription écrit parfois un nom de travers.
pub fn close(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    if a.len().min(b.len()) < 5 || a.len().abs_diff(b.len()) > 1 {
        return false;
    }
    let start = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let end = a[start..].iter().rev().zip(b[start..].iter().rev()).take_while(|(x, y)| x == y).count();
    a.len().max(b.len()) - start - end <= 1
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
