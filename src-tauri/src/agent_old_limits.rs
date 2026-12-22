//! Reprise des limites d’une ancienne fiche dans ses consignes (AP-95, `docs/garde-fous.md`).
//!
//! Une fiche écrite avant porte `withoutAsking` : sans « exterieur », l’agent demandait avant d’envoyer ; sans « brouillon »
//! non plus, il demandait aussi pour un brouillon. Une demande d’accord s’écrit maintenant dans les consignes. À la lecture
//! d’une ancienne fiche, Alfred ajoute donc la phrase à ses consignes, sauf si elles la disent déjà. L’utilisateur la voit
//! et la change dans Réglages › Agents. Rien ne s’écrit sur le disque avant le prochain enregistrement ; il garde le nouveau
//! format, et la phrase ne revient alors plus, même retirée.
//!
//! Dans le doute, la phrase s’ajoute : une consigne en double gêne moins qu’une consigne perdue. « espace » et « ecoute » ne
//! laissent rien : l’autonomie et la case « Accès au micro » les remplacent.

/// La demande d’accord avant un envoi. Un brouillon est un changement chez le service : la phrase le couvre.
const SEND: &str = "Avant tout envoi ou changement chez un service (mail, message, ticket, publication), montre les destinataires, l’objet et le contenu exact, puis attends l’accord de l’utilisateur. Toute retouche redemande son accord. Une mission confiée ne vaut pas cet accord.";
/// La fiche laissait créer un brouillon sans demander.
const DRAFTS_FREE: &str = "Un brouillon se crée et se modifie sans demander.";
/// Les consignes parlaient déjà de l’envoi, pas du brouillon.
const DRAFTS_ASK: &str = "Demande aussi l’accord de l’utilisateur avant de créer ou de modifier un brouillon chez un service.";

/// Les consignes d’une ancienne fiche, avec ce que ses limites demandaient (`free` : son `withoutAsking`).
pub(super) fn carried(free: &[String], instructions: &str) -> String {
    let allows = |wanted: &str| free.iter().any(|item| item == wanted);
    if allows("exterieur") {
        return instructions.to_string();
    }
    let mut missing = Vec::new();
    if !asks_before_sending(instructions) {
        missing.push(SEND);
        if allows("brouillon") {
            missing.push(DRAFTS_FREE);
        }
    } else if !allows("brouillon") && !instructions.contains(SEND) && !asks_for_drafts(instructions) {
        missing.push(DRAFTS_ASK);
    }
    if missing.is_empty() {
        return instructions.to_string();
    }
    let before = instructions.trim_end();
    format!("{before}{}{}\n", if before.is_empty() { "" } else { "\n\n" }, missing.join(" "))
}

/// Lignes des consignes, sans puce ni casse, avec une seule apostrophe.
fn lines(instructions: &str) -> impl Iterator<Item = String> + '_ {
    instructions.lines().map(|line| line.trim_start_matches(|c: char| c.is_whitespace() || matches!(c, '-' | '*' | '#' | '>')).to_lowercase().replace('\'', "’"))
}

/// Les consignes demandent-elles l’accord avant **tout** envoi ? Une demande pour certains envois seulement ne suffit pas.
fn asks_before_sending(instructions: &str) -> bool {
    instructions.contains(SEND)
        || lines(instructions).any(|line| {
            let asks = ["accord", "autorisation", "validation"].iter().any(|word| line.contains(word));
            let waives = ["sans demander", "sans attendre", "pas besoin", "inutile", "sauf"].iter().any(|word| line.contains(word));
            let before = ["avant tout envoi,", "avant chaque envoi,"].iter().any(|start| line.starts_with(start)) && !line.contains("sans ");
            let never = ["n’envoie rien sans ", "n’envoie jamais rien sans ", "aucun envoi sans ", "pas d’envoi sans ", "jamais d’envoi sans "]
                .iter()
                .filter_map(|start| line.strip_prefix(start))
                .any(|rest| {
                    // La phrase s’arrête là : rien ne la borne à un destinataire.
                    let end = rest.find(['.', ',', ';', ':']).unwrap_or(rest.len());
                    rest[..end].split_whitespace().count() <= 2 || rest[..end].trim_end().ends_with("de l’utilisateur")
                });
            asks && !waives && (before || never)
        })
}

fn asks_for_drafts(instructions: &str) -> bool {
    lines(instructions).any(|line| {
        !line.contains("sans demander")
            && (line.contains("aucune écriture sans accord") || line.contains("aucune écriture sans mon accord") || (line.contains("brouillon") && line.contains("accord")))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn carry(free: &[&str], instructions: &str) -> String {
        carried(&free.iter().map(|item| item.to_string()).collect::<Vec<_>>(), instructions)
    }

    #[test]
    fn an_old_limit_becomes_one_sentence_of_the_instructions() {
        // « Demander avant d’envoyer » : la phrase, une seule fois, après les consignes ; relue, elle ne se double pas.
        let once = carry(&["espace"], "Lis les mails.\n");
        assert_eq!(once, format!("Lis les mails.\n\n{SEND}\n"));
        assert_eq!(carry(&["espace"], &once), once);
        assert_eq!(carry(&[], ""), format!("{SEND}\n"));
        // « brouillon » : la même demande, et le brouillon reste libre.
        let drafts = carry(&["brouillon"], "Lis les mails.");
        assert_eq!(drafts, format!("Lis les mails.\n\n{SEND} {DRAFTS_FREE}\n"));
        assert_eq!(carry(&["brouillon"], &drafts), drafts);
        // Sans limite : rien ne change.
        assert_eq!(carry(&["espace", "exterieur"], "Réponds.\n"), "Réponds.\n");
    }

    #[test]
    fn instructions_that_already_say_it_stay_as_they_are() {
        // Les consignes de l’agent Gmail d’Alexandre.
        let gmail = "## Écritures\n\n- Tu ne fais aucune écriture sans accord : ni envoi, ni réponse, ni archivage.\n- Avant tout envoi, montre le message complet (À, Cc, Cci, objet, corps) par `ask_user`, et attends l’accord explicite. Toute retouche demande un nouvel accord.\n";
        assert_eq!(carry(&["espace"], gmail), gmail);
        for said in ["N’envoie rien sans mon accord.", "* Pas d'envoi sans mon autorisation", "Aucun envoi sans l’accord de l’utilisateur."] {
            assert_eq!(carry(&["brouillon"], said), said);
            assert!(carry(&[], said).contains(DRAFTS_ASK), "{said}");
        }
    }

    /// Une phrase voisine ne vaut pas la règle : elle s’ajoute.
    #[test]
    fn a_doubt_adds_the_sentence() {
        for near in [
            "N’envoie rien.",
            "Envoie sans demander mon accord.",
            "Avant tout envoi, pas besoin de mon accord.",
            "Avant tout envoi à un client, demande mon accord.",
            "N’envoie rien sans mon accord à un client.",
            "N’envoie rien sans objet.",
            "Avant tout envoi, relis le texte.",
        ] {
            assert!(carry(&["espace"], near).contains(SEND), "{near}");
        }
    }
}
