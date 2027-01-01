//! Les rangs dits à la voix, dans les cinq langues.












/// « Le dernier », dans les cinq langues, sans accents.
pub(super) const LAST: &[&str] = &["dernier", "derniere", "last", "letzte", "letzten", "letztes", "ultimo", "ultima"];

/// Rang de 1 à 9 dit par un mot, dans les cinq langues, sans accents. « Un » n’en est pas un : c’est aussi un article.
pub(super) fn ordinal(word: &str) -> Option<usize> {
    const RANKS: [&[&str]; 9] = [
        &["premier", "premiere", "first", "1er", "1re", "erste", "ersten", "erster", "erstes", "primero", "primera", "primer", "primo", "prima"],
        &["deux", "deuxieme", "second", "seconde", "two", "zwei", "zweite", "zweiten", "zweites", "dos", "segundo", "segunda", "due", "secondo", "seconda"],
        &["trois", "troisieme", "three", "third", "drei", "dritte", "dritten", "drittes", "tres", "tercero", "tercera", "tercer", "tre", "terzo", "terza"],
        &["quatre", "quatrieme", "four", "fourth", "vier", "vierte", "vierten", "viertes", "cuatro", "cuarto", "cuarta", "quattro", "quarto", "quarta"],
        &["cinq", "cinquieme", "five", "fifth", "funf", "funfte", "funften", "cinco", "quinto", "quinta", "cinque"],
        &["six", "sixieme", "sixth", "sechs", "sechste", "sechsten", "seis", "sexto", "sexta", "sei", "sesto", "sesta"],
        &["sept", "septieme", "seven", "seventh", "sieben", "siebte", "siebten", "siete", "septimo", "septima", "sette", "settimo", "settima"],
        &["huit", "huitieme", "eight", "eighth", "acht", "achte", "achten", "ocho", "octavo", "octava", "otto", "ottavo", "ottava"],
        &["neuf", "neuvieme", "nine", "ninth", "neun", "neunte", "neunten", "nueve", "noveno", "novena", "nove", "nono", "nona"],
    ];
    RANKS.iter().position(|words| words.contains(&word)).map(|index| index + 1)
}

/// Le rang dit par un mot, ou écrit en chiffres, parmi `count` lignes.
pub(super) fn rank_of(word: &str, count: usize) -> Option<usize> {
    if LAST.contains(&word) {
        return (count > 0).then_some(count);
    }
    word.parse().ok().or_else(|| ordinal(word)).filter(|rank| (1..=count).contains(rank))
}
