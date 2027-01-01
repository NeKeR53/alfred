//! Les consignes des skills actifs, ajoutées à celles d’un agent.

use crate::kernel::space::Space;
use crate::skills::api::Skill;
use crate::skills::inventory::active_skills;
use std::path::Path;

/// Skills actifs repris dans les consignes d’un agent, au plus.
const MAX_IN_INSTRUCTIONS: usize = 50;

/// Consignes à ajouter à celles d’un agent qui travaille pour l’espace `space_dir` : la liste des skills actifs, avec
/// le chemin de leur `SKILL.md`. `None` quand aucun n’est actif (ou que l’espace est illisible).
///
/// Un skill classique (sans module) s’utilise comme partout : l’agent lit son `SKILL.md` et lance ses scripts. Un skill
/// avec un module passe par lui : ses fonctions s’appellent par Alfred (`alfred run`, `api.<module>.<fonction>`), qui
/// garde les comptes, les accords et le journal ; l’agent ne lance pas ses scripts.
///
/// `entrusted` : skills confiés à un agent (nom, agent), pour Alfred et ses workers (AP-82) : nommés avec leur agent, sans
/// chemin. `brief` : descriptions courtes, pour Alfred, qui confie le plus souvent.
pub fn instructions(space_dir: &Path, entrusted: &[(String, String)], brief: bool) -> Option<String> {
    let space = Space { root: space_dir.to_path_buf() };
    let mut active: Vec<Skill> = active_skills(&space).ok()?;
    active.retain(|skill| !entrusted.iter().any(|(name, _)| *name == skill.name));
    active.truncate(MAX_IN_INSTRUCTIONS);
    let theirs = (!entrusted.is_empty()).then(|| {
        let lines: Vec<String> = entrusted.iter().map(|(skill, agent)| format!("- {skill} → {agent}")).collect();
        format!(
            "Skills confiés à un agent : leur travail lui revient, même court. Confie-le-lui plutôt que de lancer leurs commandes.\n{}",
            lines.join("\n")
        )
    });
    if active.is_empty() {
        return theirs;
    }
    let described = |description: &str| {
        if brief && description.chars().count() > 120 {
            format!("{}…", description.chars().take(120).collect::<String>().trim_end())
        } else {
            description.to_string()
        }
    };
    let lines: Vec<String> = active
        .iter()
        .map(|skill| {
            let head = match &skill.description {
                Some(description) => format!("- {} : {} ({})", skill.name, described(description), skill.path),
                None => format!("- {} ({})", skill.name, skill.path),
            };
            match skill.modules.first() {
                None => head,
                Some(module) => format!("{head}{}", module_line(&space, module)),
            }
        })
        .collect();
    let through_module = if active.iter().any(|skill| !skill.modules.is_empty()) {
        " Un skill marqué « module » passe par son module : appelle ses fonctions par Alfred (`alfred run`, `return await api.<module>.<fonction>({…})`), qui joint ses comptes et note l’appel au journal ; ne lance pas ses scripts toi-même. Les autres skills s’utilisent comme d’habitude."
    } else {
        ""
    };
    let usable = format!(
        "Skills actifs de l’espace de travail. Chacun est un dossier : des consignes (SKILL.md), des scripts, des références, des fichiers. Quand une demande correspond à l’un d’eux, lis d’abord son SKILL.md en entier, une seule fois dans la conversation, puis suis-le ; ses chemins relatifs partent de son dossier. Ne modifie jamais un skill (ni son SKILL.md, ni ses fichiers) : il appartient à son auteur, et ce qu’Alfred y ajoute va dans le module. Une page faite à partir d’un skill va dans le module de ce skill, créé au besoin : `alfred place_page \"…\" --skill <nom>`.{through_module}\n{}",
        lines.join("\n")
    );
    Some(theirs.map_or(usable.clone(), |theirs| format!("{usable}\n\n{theirs}")))
}

/// « module » d’un skill dans les consignes : le module et les fonctions qu’il apporte au skill.
fn module_line(space: &Space, module: &str) -> String {
    let functions: Vec<String> = space
        .module(module)
        .ok()
        .and_then(|manifest| {
            let link = manifest.skill_link.as_ref()?;
            Some(manifest.functions.iter().filter(|function| link.files.contains_key(&function.id)).map(|function| function.id.clone()).collect())
        })
        .unwrap_or_default();
    if functions.is_empty() {
        format!(" — module « {module} » : passe par Alfred, pas par ses scripts.")
    } else {
        format!(" — module « {module} » : `api.{module}.<fonction>` ({}), pas ses scripts.", functions.join(", "))
    }
}
