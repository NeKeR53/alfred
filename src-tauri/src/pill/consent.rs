//! Un accord ou un refus dit en quelques mots, lu sans l’agent. Un accord agit (le mail part) : il ne vaut que si la
//! phrase entière en est un. Une négation, une réserve, une question ou un mot de plus : rien n’est reconnu ici, les
//! mots vont à l’agent, qui comprend. Les cinq langues d’Alfred, mêlées : une transcription ne dit pas la sienne.

/// Accords pour une action montrée (« Envoyer », « Publier »).
const GO: &[&str] = &[
    // Français
    "oui", "ouais", "vas y", "allez y", "je confirme", "confirme", "confirmez", "confirmer", "je valide", "valide", "validez",
    "valider", "valide le", "valide la", "valide les", "valide ca", "envoie", "envoyez", "envoyer", "envoie le", "envoie la",
    "envoie les", "envoie ca", "envoyez le", "envoyez la", "envoyez les", "envoyez ca", "tu peux envoyer", "tu peux l envoyer",
    "tu peux y aller", "vous pouvez envoyer", "vous pouvez l envoyer", "vous pouvez y aller",
    // Anglais
    "yes", "yeah", "yep", "go", "go ahead", "do it", "confirm", "i confirm", "send", "send it", "send them", "send that",
    // Allemand
    "ja", "jawohl", "los", "mach das", "mach es", "machen sie das", "ich bestatige", "bestatige", "bestatigen", "schick es",
    "schicke es", "schick es ab", "schick sie ab", "schick ihn ab", "schicken", "schicken sie es", "schicken sie es ab",
    "abschicken", "sende es", "senden", "senden sie es", "absenden",
    // Espagnol
    "si", "adelante", "hazlo", "hagalo", "confirma", "confirmo", "confirme", "confirmar", "envia", "envie", "envialo",
    "enviala", "envialos", "envialas", "envielo", "enviela", "envielos", "envielas", "enviar", "mandalo", "mandala",
    "mandalos", "mandalas", "mandelo", "mandela",
    // Italien
    "vai", "vada", "procedi", "proceda", "fallo", "lo faccia", "conferma", "confermo", "confermi", "confermare", "invia",
    "invialo", "inviala", "inviali", "inviale", "invii", "lo invii", "la invii", "inviare", "manda", "mandali", "mandale",
    "lo mandi", "la mandi",
];

/// Accords pour une carte d’autorisation (« Autoriser », « Refuser »).
const ALLOW: &[&str] = &[
    "oui", "ouais", "ok", "okay", "d accord", "vas y", "allez y", "autorise", "autorisez", "autoriser", "j autorise",
    "autorise le", "autorise la", "autorise les", "autorise ca", "accepte", "acceptez", "accepter", "j accepte",
    "yes", "yeah", "yep", "allow", "allow it", "i allow it", "accept", "go ahead",
    "ja", "jawohl", "in ordnung", "einverstanden", "erlauben", "erlaube", "ich erlaube es", "erlaube es", "erlauben sie es",
    "akzeptieren", "zulassen",
    "si", "vale", "de acuerdo", "adelante", "autoriza", "autorizo", "autorizar", "autorice", "permitir", "permite", "permita",
    "acepta", "acepto", "aceptar",
    "va bene", "d accordo", "vai", "vada", "autorizza", "autorizzo", "autorizzi", "autorizzare", "consenti", "consenta",
    "consentire", "accetta", "accetto", "accettare",
];

/// Un non tout court. Jamais mêlé aux verbes de `CANCEL` : « non annullare », « no cancelar » veulent dire de ne pas
/// annuler.
const NO: &[&str] = &["non", "no", "nope", "nein"];

/// Refus entiers. « Non, envoie-le » n’en est pas un.
const CANCEL: &[&str] = &[
    "non annule", "non annulez", "non annule ca", "non laisse tomber", "annule", "annulez", "annuler", "annule ca", "annule tout", "annule le", "annule la", "laisse tomber", "stop",
    "cancel", "cancel it", "cancel that", "never mind",
    "nein abbrechen", "nein brich ab", "abbrechen", "brich ab", "brechen sie ab", "lass es",
    "cancela", "cancele", "cancelar", "cancelalo", "cancelala", "dejalo", "dejelo",
    "annulla", "annulli", "annullare", "annullalo", "annullala", "lascia stare", "lasci stare",
];

/// Refus d’une autorisation, en plus de `NO` et `CANCEL`.
const DENY: &[&str] = &[
    "non refuse", "non refusez", "non je refuse", "refuse", "refusez", "refuser", "je refuse", "deny", "deny it", "refuse it", "i refuse", "ablehnen", "verweigern",
    "ich lehne ab", "rechaza", "rechazo", "rechazar", "rechace", "deniega", "denegar", "rifiuta", "rifiuto", "rifiutare",
    "rifiuti", "nega", "negare",
];

/// Ce qui accompagne un accord sans en être un : « ok » seul peut dire « j’ai lu ».
const WITH: &[&str] = &["ok", "okay", "d accord", "allez", "parfait", "tres bien", "vale", "de acuerdo", "va bene", "d accordo", "in ordnung"];

/// Politesses, sans effet sur le sens.
const POLITE: &[&str] = &[
    "alfred", "merci", "stp", "svp", "s il te plait", "s il vous plait", "please", "thanks", "thank you", "bitte", "danke",
    "por favor", "gracias", "per favore", "grazie",
];

/// Mots d’une phrase, sans accents, ponctuation ni majuscules.
fn plain(text: &str) -> Vec<String> {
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

/// Toute la phrase est faite de `meant` et de `around`, avec au moins une expression de `meant`.
fn whole(text: &str, meant: &[&[&str]], around: &[&[&str]]) -> bool {
    // « Envoie ? » demande, il n’accorde pas.
    if text.contains(['?', '？', '¿']) {
        return false;
    }
    fn read(words: &[String], meant: &[&[&str]], around: &[&[&str]], found: bool) -> bool {
        if words.is_empty() {
            return found;
        }
        let next = |lists: &[&[&str]], found: bool| {
            lists.iter().flat_map(|list| list.iter()).any(|phrase| {
                let length = phrase.split(' ').count();
                words.len() >= length
                    && phrase.split(' ').zip(words).all(|(expected, word)| expected == word)
                    && read(&words[length..], meant, around, found)
            })
        };
        next(meant, true) || next(around, found)
    }
    let words = plain(text);
    words.len() <= 12 && read(&words, meant, around, false)
}

/// « Oui », « envoie-le », « ok, envoie », « vas-y » : la phrase entière accorde l’action montrée.
pub fn agrees(text: &str) -> bool {
    whole(text, &[GO], &[WITH, POLITE])
}

/// « Non », « annule », « non merci » : la phrase entière refuse.
pub fn refuses(text: &str) -> bool {
    whole(text, &[NO], &[POLITE]) || whole(text, &[CANCEL], &[POLITE])
}

/// « Autorise », « oui », « d’accord » : la phrase entière accorde l’autorisation demandée.
pub fn allows(text: &str) -> bool {
    whole(text, &[ALLOW], &[WITH, POLITE])
}

/// « Refuse », « non » : la phrase entière refuse l’autorisation demandée.
pub fn denies(text: &str) -> bool {
    refuses(text) || whole(text, &[DENY], &[POLITE])
}

#[cfg(test)]
mod tests {
    use super::super::questions::{interpret_preview, SpokenPreview};
    use super::*;

    /// Un mail montré, avec son bouton « Envoyer ».
    fn mail(said: &str) -> SpokenPreview {
        interpret_preview(said, Some("Envoyer"))
    }

    #[test]
    fn a_whole_phrase_of_agreement_sends() {
        for said in [
            "oui", "Oui.", "envoie", "envoie-le", "Envoie-les !", "envoyez", "Envoyer", "oui envoie", "Oui, envoie-le.", "vas-y",
            "Vas-y, envoie", "allez-y", "ok envoie", "D’accord, envoie-le", "oui oui", "Envoie ça, merci", "Oui Alfred, vas-y",
            "je confirme", "valide", "envoie-le s’il te plaît", "allez, envoie",
            "yes", "Send it", "yes, send it please", "ok go ahead", "go", "confirm",
            "ja", "Ja, bitte", "schick es ab", "okay, senden", "ich bestätige",
            "sí", "si", "envíalo", "vale, envíalo", "Sí, adelante", "confirmo",
            "sì", "invialo", "va bene, invia", "sì, procedi", "confermo",
        ] {
            assert_eq!(mail(said), SpokenPreview::Approve, "{said}");
        }
    }

    #[test]
    fn a_negation_a_reserve_or_one_more_word_never_sends() {
        for said in [
            "envoie pas", "envoie pas ça", "n’envoie pas", "ne l’envoie pas", "envoie rien", "envoie plus", "oui mais attends",
            "oui mais non", "oui non", "oui et non", "vas-y pas", "vas-y doucement", "vas-tu l’envoyer", "ok", "d’accord", "merci",
            "envoie ?", "oui ?", "envoie demain", "envoie à Marie", "oui demain", "oui à Paul", "valide pas", "confirme avec Paul",
            "non, envoie-le", "non non envoie", "allez", "allez non", "ouille", "attends", "pas encore", "pas maintenant",
            "don’t send", "do not send it", "yes but wait", "yes but no", "go back", "go away", "send later", "send it to Paul",
            "nicht senden", "ja aber warte", "ja nein", "schick es nicht", "senden Sie nicht",
            "no lo envíes", "sí pero espera", "sí no", "envíalo mañana", "no envíes",
            "non inviarlo", "sì ma aspetta", "sì no", "invia dopo", "non inviare",
        ] {
            assert_eq!(mail(said), SpokenPreview::Free, "{said}");
        }
    }

    #[test]
    fn only_a_whole_refusal_refuses() {
        for said in [
            "non", "Non merci", "non non", "annule", "Annule ça", "non, annule", "stop", "laisse tomber", "no", "No thanks", "cancel",
            "nein", "Nein danke", "abbrechen", "cancela", "no gracias", "annulla", "no grazie",
        ] {
            assert_eq!(mail(said), SpokenPreview::Decline, "{said}");
        }
        for said in [
            "non, envoie-le", "non mais envoie", "non attends", "non plutôt demain", "annule pas", "stop ou encore", "nous verrons",
            "no wait", "no, send it", "nein, schick es", "no, envíalo", "no, invialo", "non annullare", "no cancelar", "no cancel",
        ] {
            assert_eq!(mail(said), SpokenPreview::Free, "{said}");
        }
    }

    #[test]
    fn a_change_needs_something_to_change() {
        assert_eq!(mail("Modifie : mets mardi 24"), SpokenPreview::Change("mets mardi 24".into()));
        assert_eq!(mail("modifie"), SpokenPreview::Change(String::new()));
        for said in ["modifie pas", "change rien, envoie", "ne modifie rien", "change nothing"] {
            assert_eq!(mail(said), SpokenPreview::Free, "{said}");
        }
    }

    #[test]
    fn an_authorization_needs_a_whole_phrase_too() {
        for said in ["Autorise", "oui", "ok", "D’accord", "oui, autorise", "vas-y", "j’accepte", "allow", "yes please", "erlauben", "sí, autoriza", "va bene"] {
            assert!(allows(said) && !denies(said), "{said}");
        }
        for said in ["Refuse", "non", "non merci", "je refuse", "non, refuse", "deny", "nein", "rechazar", "rifiuta"] {
            assert!(denies(said) && !allows(said), "{said}");
        }
        for said in [
            "oui mais attends", "autorise pas", "n’autorise pas", "ok non", "oui non", "okapi", "non, autorise", "nous verrons", "refuse pas",
            "d’accord mais pas là", "vas-y pas", "yes but no", "not now", "ja nein", "no, autoriza", "non rifiutare", "no rechazar", "autorise ?", "",
        ] {
            assert!(!allows(said) && !denies(said), "{said}");
        }
    }
}
