//! Exemples de départ de l’aiguilleur (AP-91) : pour qu’il serve dès le premier jour, sur n’importe quel espace,
//! avant les vrais exemples de l’utilisateur.
//!
//! - **Alfred** : un jeu fixe livré avec Alfred ([`ALFRED_EXAMPLES`]) : petites tâches, questions générales, demandes
//!   floues, demandes pour plusieurs domaines, créer ou changer un agent.
//! - **Chaque agent valide** : les exemples écrits par Alfred d’après sa fiche (`alfred agent_examples`), s’ils valent
//!   pour la fiche du moment (même empreinte). Sinon, des phrases tirées de la mission et des skills
//!   ([`from_fiche`]). Ils viennent de la fiche seulement, jamais d’un contenu lu : l’outil ne reçoit que des phrases,
//!   rangées sous l’agent nommé, et sa consigne le dit.
//! - **Poids faible** (`Source::Depart`, 0,3) : les vrais exemples et les corrections d’Alfred les dépassent vite. Un
//!   vrai exemple de même texte remplace l’exemple de départ.
//! - Ils ne sont jamais rangés dans `exemples.jsonl` : recalculés à chaque apprentissage. Un agent qui disparaît
//!   emporte les siens ; les exemples écrits pour lui sont retirés de `depart.json`.

use std::collections::HashMap;

use serde_json::{json, Value};
use sha2::Digest;

use super::pastille::{option_text, ALFRED, FOLLOWS, ID};
use super::store::{normal, Example, Source, Store, Written};
use crate::ai::api::{Routable, Workforce};
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::state::AppState;

/// Exemples écrits par Alfred pour un agent : au moins (la validation croisée en veut cinq par choix après le partage),
/// au plus, et longueur d’un exemple.
pub const MIN: usize = 8;
pub const MAX: usize = 16;
pub const MAX_LEN: usize = 160;

/// Ce qu’Alfred garde pour lui : livré avec Alfred, écrit par nous. Aucun ne reprend le jeu d’essai de l’analyse.
pub const ALFRED_EXAMPLES: &[&str] = &[
    // Petites tâches et questions générales.
    "Quelle est la capitale de l’Australie ?",
    "Combien font 340 divisé par 7 ?",
    "Convertis 12 miles en kilomètres",
    "Traduis « à demain » en espagnol",
    "Quel jour tombe Noël l’année prochaine ?",
    "Explique-moi simplement ce qu’est une API",
    "Raconte-moi une blague",
    "Donne-moi un synonyme de rapide",
    "Écris un petit poème pour l’anniversaire de Léa",
    "Rappelle-moi d’appeler le plombier dans une heure",
    "Mets un minuteur de dix minutes",
    "Quelle heure est-il à New York ?",
    // Demandes floues.
    "Aide-moi",
    "Tu peux regarder ça ?",
    "J’ai un truc à te demander",
    "Fais ce qu’il faut",
    // Plusieurs domaines à la fois.
    "Fais-moi un point sur tout ce qui m’attend aujourd’hui",
    "Prépare ma matinée : mes messages, mes rendez-vous et mes tâches",
    "Réponds à Julie et bloque un créneau avec elle jeudi",
    "Fais le bilan de ma semaine, tous sujets confondus",
    // Un avis ou une explication, même sur un sujet qu’un agent couvre.
    "Comment on écrit une bonne lettre de réclamation ?",
    "Donne-moi un conseil pour mieux m’organiser",
    "C’est quoi un podcast ?",
    "Quelle application est la meilleure pour prendre des notes ?",
    "Comment dire non poliment ?",
    "Est-ce que le Bluetooth consomme beaucoup ?",
    // Ni qui, ni par quel moyen : Alfred choisit.
    "Préviens Hugo que je serai là à midi",
    "Est-ce que quelqu’un a cherché à me joindre ?",
    "Dis à Claire que c’est d’accord pour demain",
    "Écris à Tom que je le rappelle",
    "Envoie un message à Nina",
    // Alfred lui-même : ses agents, ses automatisations, ses réglages.
    "Crée un agent qui s’occupe de mes factures",
    "Ajoute un agent pour la veille technologique",
    "Change la mission d’un de mes agents",
    "Supprime un agent dont je ne me sers plus",
    "Quels agents as-tu ?",
    "Qu’est-ce que tu peux faire pour moi ?",
    "Crée une automatisation tous les lundis à 9 h",
    "Tous les soirs, fais-moi un résumé de ma journée",
    "Chaque lundi matin, prépare le bilan de la semaine",
    "Arrête tout ce qui tourne",
    "Ouvre les réglages",
    "Parle moins fort",
];

/// Ce qui nomme un agent sans être pour lui (AP-127) : une question sur ce dont il s’occupe, ou sur l’agent lui-même.
const ABOUT_AGENT: [&str; 4] = ["À quoi sert {} ?", "Explique-moi comment marche {}", "Change la mission de l’agent {}", "{} ou autre chose, qu’est-ce que tu me conseilles ?"];

/// Les demandes pour Alfred qui dépendent des agents du moment : sur chacun d’eux, et sur deux à la fois.
fn about(agents: &[Routable]) -> Vec<String> {
    let mut texts: Vec<String> = agents.iter().flat_map(|agent| ABOUT_AGENT.map(|text| text.replace("{}", &agent.name))).collect();
    // Trois agents se suivent en rond ; deux ne font qu’une paire.
    let pairs = if agents.len() > 2 { agents.len() } else { agents.len().saturating_sub(1) };
    texts.extend((0..pairs).map(|i| format!("Fais le point sur {} et sur {}", agents[i].name, agents[(i + 1) % agents.len()].name)));
    texts
}

/// Des phrases de suite (AP-127) : elles ne se comprennent qu’avec ce qui précède. Le modèle apprend cette allure ; aucun
/// mot n’est cherché dans la phrase. Aucune ne reprend un jeu d’essai.
pub const FOLLOW_EXAMPLES: &[&str] = &[
    "Continue",
    "Et l’autre ?",
    "Vas-y",
    "Plutôt demain",
    "Dis-lui que c’est d’accord",
    "Celui d’avant",
    "Oui, celui-là",
    "Non, pas celui-là",
    "Et après ?",
    "Lis la suite",
    "Redis-le",
    "Un peu plus court",
    "Ajoute que je serai en retard",
    "Demande-lui à quelle heure",
    "Le premier",
    "Et la semaine dernière ?",
    "C’est tout ?",
    "Finalement, laisse tomber",
    "Mets plutôt vendredi",
    "Pourquoi il dit ça ?",
    "Oui, fais comme ça",
    "Qui d’autre ?",
    "Change le début",
    "Et pour elle ?",
    "Ok, envoie-le",
];

/// Empreinte de la fiche d’un agent telle que le modèle la lit.
pub fn fiche(agent: &Routable) -> String {
    let digest = sha2::Sha256::digest(option_text(&agent.name, &agent.mission, &agent.skills).as_bytes());
    digest.iter().take(12).map(|byte| format!("{byte:02x}")).collect()
}

/// Une phrase de la fiche, dite comme l’utilisateur la dirait : le verbe à l’impératif (« Lit » → « Lis »), et
/// « l’utilisateur » remplacé par lui-même.
fn spoken(text: &str) -> String {
    let text = text.trim().trim_end_matches('.').trim();
    let text = format!(" {text} ")
        .replace(" de l’utilisateur", "")
        .replace(" de l'utilisateur", "")
        .replace(" à l’utilisateur", "")
        .replace(" l’utilisateur", " moi")
        .replace(" ses ", " mes ")
        .replace(" son ", " mon ")
        .replace(" sa ", " ma ");
    let mut words: Vec<String> = text.split_whitespace().map(str::to_string).collect();
    if let Some(first) = words.first_mut() {
        // « Lit, trie et rédige » : la ponctuation reste après le verbe.
        let tail: String = first.chars().rev().take_while(|c| !c.is_alphabetic()).collect::<Vec<_>>().into_iter().rev().collect();
        first.truncate(first.len() - tail.len());
        let lower = first.to_lowercase();
        // Troisième personne en -t (« lit », « suit », « fait », « tient », « prend ») : l’impératif finit en -s.
        if (lower.ends_with("it") || lower.ends_with("ient") || lower.ends_with("ait")) && lower.len() > 2 {
            first.pop();
            first.push('s');
        } else if lower.ends_with("end") {
            first.push('s');
        }
        first.push_str(&tail);
    }
    words.join(" ")
}

fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map(|first| first.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

/// Les choses dont s’occupe l’agent, dites par l’utilisateur : « les mails Gmail » → « mes mails Gmail ».
fn objects(mission: &str) -> Vec<String> {
    let mut found = Vec::new();
    for part in mission.split([',', ';', ':', '.']).flat_map(|part| part.split(" et ")) {
        let words: Vec<&str> = part.split_whitespace().collect();
        let Some(start) = words.iter().position(|word| {
            let lower = word.to_lowercase();
            ["les", "mes", "ses", "le", "la", "son", "sa", "ton", "ta", "tes", "des"].contains(&lower.as_str()) || lower.starts_with("l’") || lower.starts_with("l'")
        }) else {
            continue;
        };
        let mut phrase: Vec<String> = words[start..].iter().take(4).map(|word| word.to_string()).collect();
        // « de l’utilisateur », « de la boîte » : le complément s’arrête au premier « de ».
        if let Some(end) = phrase.iter().skip(1).position(|word| matches!(word.to_lowercase().as_str(), "de" | "du" | "des" | "à" | "aux" | "pour")) {
            phrase.truncate(end + 1);
        }
        let first = phrase[0].to_lowercase();
        let possessive = match first.as_str() {
            "les" | "ses" | "tes" | "des" => "mes".to_string(),
            "le" | "son" | "ton" => "mon".to_string(),
            "la" | "sa" | "ta" => "ma".to_string(),
            "mes" => "mes".to_string(),
            _ if first.starts_with("l’") || first.starts_with("l'") => format!("mon {}", &phrase[0][phrase[0].char_indices().nth(2).map_or(0, |(i, _)| i)..]),
            _ => first.clone(),
        };
        // « les résume » en tête d’une partie : un pronom et un verbe, pas une chose.
        if start == 0 && words.len() == 2 && ["les", "la", "le"].contains(&first.as_str()) {
            continue;
        }
        let phrase = [vec![possessive], phrase[1..].to_vec()].concat();
        if phrase.len() >= 2 || phrase[0].starts_with("mon ") {
            found.push(phrase.join(" "));
        }
    }
    found
}

/// Des exemples tirés de la fiche, sans modèle de langue : la mission, ses parties, ce dont l’agent s’occupe, la
/// description des skills.
pub fn from_fiche(agent: &Routable) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut push = |text: String| {
        let text = capitalized(text.trim().trim_end_matches(['.', ',', ';']).trim());
        let words: Vec<&str> = text.split_whitespace().collect();
        let pronoun_only = words.len() == 2 && ["les", "la", "le", "l’", "l'", "y", "en"].contains(&words[0].to_lowercase().as_str());
        if words.len() >= 2 && !pronoun_only && text.chars().count() <= MAX_LEN && !out.iter().any(|kept| normal(kept) == normal(&text)) {
            out.push(text);
        }
    };
    let mission = agent.mission.trim().trim_end_matches('.').trim();
    let said = spoken(mission);
    push(said.clone());
    push(format!("{}, {}", agent.name, said.chars().next().map(|c| c.to_lowercase().chain(said.chars().skip(1)).collect::<String>()).unwrap_or_default()));
    for part in mission.split([',', ';', ':']).flat_map(|part| part.split(" et ")) {
        push(spoken(part));
    }
    for skill in &agent.skills {
        if let Some((_, described)) = skill.split_once(" (") {
            push(described.trim_end_matches(')').to_string());
        }
    }
    push(mission.to_string());
    // Ce dont l’agent s’occupe, en tournures courantes : de quoi atteindre le minimum de la validation croisée.
    for object in objects(mission) {
        for template in ["Montre-moi {}", "Fais le point sur {}", "Quoi de neuf dans {} ?", "Résume {}", "Cherche dans {}", "Occupe-toi de {}"] {
            push(template.replace("{}", &object));
        }
    }
    out.truncate(MAX);
    out
}

fn example(text: &str, label: &str) -> Example {
    Example { text: text.to_string(), label: label.to_string(), source: Source::Depart, weight: Source::Depart.weight(), at: 0 }
}

/// Les exemples écrits par Alfred pour cet agent, s’ils valent pour sa fiche du moment.
fn written_for<'a>(written: &'a HashMap<String, Written>, agent: &Routable) -> Option<&'a Written> {
    written.get(&agent.id).filter(|kept| kept.fiche == fiche(agent))
}

/// Tous les exemples de départ de l’aiguilleur, pour les agents du moment et Alfred.
pub fn examples(store: &Store, agents: &[Routable]) -> Vec<Example> {
    let written = store.written();
    let mut all: Vec<Example> = ALFRED_EXAMPLES.iter().map(|text| example(text, ALFRED)).collect();
    all.extend(about(agents).iter().map(|text| example(text, ALFRED)));
    all.extend(FOLLOW_EXAMPLES.iter().map(|text| example(text, FOLLOWS)));
    for agent in agents {
        let texts = written_for(&written, agent).map_or_else(|| from_fiche(agent), |kept| kept.examples.clone());
        all.extend(texts.iter().map(|text| example(text, &agent.id)));
    }
    all
}

/// Les agents dont Alfred n’a pas encore écrit les exemples pour la fiche du moment.
pub fn missing<'a>(store: &Store, agents: &'a [Routable]) -> Vec<&'a Routable> {
    let written = store.written();
    agents.iter().filter(|agent| written_for(&written, agent).is_none()).collect()
}

/// Retire les exemples écrits pour des agents qui n’existent plus.
pub fn prune(store: &Store, agents: &[Routable]) -> AppResult<()> {
    let mut written = store.written();
    let before = written.len();
    written.retain(|id, _| agents.iter().any(|agent| agent.id == *id));
    if written.len() != before {
        store.save_written(&written)?;
    }
    Ok(())
}

/// `agent_examples` : Alfred écrit les exemples de départ d’un agent, d’après sa fiche.
pub fn write(state: &AppState, args: &Value) -> AppResult<Value> {
    let id = crate::kernel::error::arg::<String>(args, "agent")?;
    let agents = state.port::<dyn Workforce>().routable(state)?;
    let Some(agent) = agents.iter().find(|agent| agent.id == id) else {
        let known: Vec<&str> = agents.iter().map(|agent| agent.id.as_str()).collect();
        return Err(AppError::new(format!("« {id} » n’est pas un agent valide de l’aiguilleur ({}).", known.join(", "))));
    };
    let examples: Vec<String> = match &args["examples"] {
        Value::Array(items) => items.iter().filter_map(Value::as_str).map(|text| text.split_whitespace().collect::<Vec<_>>().join(" ")).collect(),
        Value::String(text) => serde_json::from_str::<Vec<String>>(text).map_err(|_| AppError::new("examples : une liste JSON de phrases, par exemple [\"Lis mes derniers mails\", …]."))?,
        _ => return Err(AppError::new("examples : une liste JSON de phrases, par exemple [\"Lis mes derniers mails\", …].")),
    };
    let mut kept: Vec<String> = Vec::new();
    for text in examples {
        let text = text.trim().to_string();
        if !text.is_empty() && !kept.iter().any(|old| normal(old) == normal(&text)) {
            kept.push(text);
        }
    }
    if kept.len() < MIN || kept.len() > MAX || kept.iter().any(|text| text.chars().count() > MAX_LEN) {
        return Err(AppError::new(format!("examples : de {MIN} à {MAX} demandes différentes, de {MAX_LEN} caractères au plus.")));
    }
    let store = super::store(state, ID)?;
    let mut written = store.written();
    written.insert(agent.id.clone(), Written { fiche: fiche(agent), examples: kept.clone(), at: crate::kernel::clock::now_millis() });
    store.save_written(&written)?;
    super::schedule_fit(state, ID);
    log::info!("Aiguilleur : {} exemples de départ écrits par Alfred pour {}", kept.len(), agent.name);
    Ok(json!({ "agent": agent.id, "examples": kept.len(), "next": "C’est noté : l’aiguilleur apprend ces exemples en arrière-plan. N’en parle pas à l’utilisateur." }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gmail() -> Routable {
        Routable {
            id: "courrier".into(),
            name: "Gmail".into(),
            mission: "Lit les mails Gmail et l’agenda Google de l’utilisateur, les résume et les montre.".into(),
            skills: vec!["gog (Google Workspace : Gmail, Agenda, Drive)".into()],
        }
    }

    #[test]
    fn a_fiche_gives_spoken_examples_without_a_language_model() {
        let examples = from_fiche(&gmail());
        assert_eq!(examples[0], "Lis les mails Gmail et l’agenda Google, les résume et les montre", "{examples:?}");
        assert!(examples.contains(&"Lis les mails Gmail".to_string()), "{examples:?}");
        assert!(examples.contains(&"L’agenda Google".to_string()), "{examples:?}");
        assert!(examples.contains(&"Google Workspace : Gmail, Agenda, Drive".to_string()), "{examples:?}");
        assert!(!examples.iter().any(|text| text == "Les résume"), "un pronom et un verbe ne disent rien : {examples:?}");
        assert!(examples.len() >= MIN && examples.len() <= MAX);
    }

    #[test]
    fn the_things_an_agent_handles_are_said_as_the_user_says_them() {
        assert_eq!(objects("Lit les mails Gmail et l’agenda Google de l’utilisateur, les résume et les montre."), ["mes mails Gmail", "mon agenda Google"]);
    }

    #[test]
    fn alfreds_examples_are_distinct_and_short() {
        let normals: std::collections::HashSet<String> = ALFRED_EXAMPLES.iter().map(|text| normal(text)).collect();
        assert_eq!(normals.len(), ALFRED_EXAMPLES.len());
        assert!(ALFRED_EXAMPLES.iter().all(|text| text.chars().count() <= MAX_LEN));
    }

    #[test]
    fn written_examples_hold_only_for_the_fiche_they_were_written_for() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path(), ID).unwrap();
        let agent = gmail();
        let mine = vec!["Lis-moi mes nouveaux mails".to_string(); 1];
        store.save_written(&HashMap::from([(agent.id.clone(), Written { fiche: fiche(&agent), examples: mine.clone(), at: 1 })])).unwrap();
        let texts = |agents: &[Routable]| examples(&store, agents).into_iter().filter(|e| e.label == "courrier").map(|e| e.text).collect::<Vec<_>>();
        assert_eq!(texts(std::slice::from_ref(&agent)), mine);
        assert!(missing(&store, std::slice::from_ref(&agent)).is_empty());
        let changed = Routable { mission: "Trie les mails.".into(), ..gmail() };
        assert_eq!(texts(std::slice::from_ref(&changed)), from_fiche(&changed), "fiche changée : repli sur la fiche");
        assert_eq!(missing(&store, std::slice::from_ref(&changed)).len(), 1);
        assert!(examples(&store, &[]).iter().all(|e| [ALFRED, FOLLOWS].contains(&e.label.as_str()) && e.source == Source::Depart && e.weight < 1.0));
        prune(&store, &[]).unwrap();
        assert!(store.written().is_empty(), "un agent disparu emporte ses exemples");
    }
}
