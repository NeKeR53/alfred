//! Skills : des dossiers au format standard des agents (`SKILL.md` avec un en-tête YAML `name` et `description`, puis
//! `scripts/`, `references/`, `assets/`…). Un skill est une notion à part entière, distincte d’un module : il vit dans
//! `<espace>/skills/<nom>/`, et on l’active ou non pour l’espace. Les agents reçoivent dans leurs consignes la liste
//! des skills actifs (nom, description, chemin du `SKILL.md`) ; rien n’est copié dans `.claude/skills` ni ailleurs.
//!
//! Les skills que les harnais trouvent déjà sur le poste (`~/.claude/skills`, `~/.agents/skills`, `~/.codex/skills`,
//! OpenCode, et ceux du dossier de l’espace) sont listés en lecture seule, avec leur origine ; « Importer » en fait une
//! copie dans l’espace. Alfred ne modifie jamais un skill : un module en dépend (`skill`, `skills`), sans jamais le
//! livrer ni l’écrire. Toutes les lectures et écritures passent hors des fils d’exécution (`spawn_blocking`).

mod adapters;
pub(crate) mod code_mode;
pub(crate) mod code_mode_skills;
mod commands;
mod folders;
mod grants;
mod instructions;
mod inventory;
pub(crate) mod kept_scripts;
mod library;
mod notices;
mod scripts;
pub(crate) mod skill_keys;
pub(crate) mod skill_modules;
pub(crate) mod skill_python;
pub(crate) mod skills_apm;

pub mod api;
pub mod provide;

#[cfg(test)]
pub use api::SKILLS_DIR;
pub use commands::handle;
pub use grants::{classic_grants, is_allowed_command, is_granted_command, program_commands, script_commands};
pub use instructions::instructions;
pub use inventory::{read_skills_named, skills_named};
#[cfg(test)]
pub use library::set_active;
pub use scripts::{programs_of, scripts_of, space_scripts};

#[cfg(test)]
mod tests;
