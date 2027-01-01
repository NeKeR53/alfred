//! Les essais des skills : liste, import, activation, consignes et règles de commande.

use std::fs;
use std::path::Path;

use serde_json::json;

use super::folders::SKILL_FILE;
use super::inventory::*;
use super::library::*;
use super::*;
use crate::kernel::space::Space;
use crate::skills::api::skill_files::{header_description, header_name};
use crate::skills::api::{prefix_commands, Grants};

#[test]
fn the_tools_of_a_module_pass_only_with_their_allowed_commands() {
    let rules = prefix_commands(&["gws gmail".to_string(), "gh".to_string()]);
    assert_eq!(rules, ["gws gmail *", "gws gmail", "gh *", "gh"]);
    assert!(is_allowed_command("gws gmail list --max 10", &rules));
    assert!(is_allowed_command("bash -lc 'gws gmail list'", &rules));
    assert!(is_allowed_command("gh pr list", &rules));
    assert!(!is_allowed_command("gws drive list", &rules));
    assert!(!is_allowed_command("gws gmailx", &rules));
    assert!(!is_allowed_command("gws gmail list; rm -rf ~", &rules));
    assert!(!is_allowed_command("gws gmail list | sh", &rules));
    assert!(!is_allowed_command("gws gmail $(whoami)", &rules));
    assert!(!is_allowed_command("ghx", &rules));
}

fn write_skill(dir: &Path, name: &str, description: &str) {
    fs::create_dir_all(dir.join("scripts")).unwrap();
    fs::write(dir.join(SKILL_FILE), format!("---\nname: {name}\ndescription: {description}\n---\n# {name}\nCorps")).unwrap();
    fs::write(dir.join("scripts/run.sh"), "echo ok").unwrap();
}

fn space() -> (tempfile::TempDir, Space) {
    let dir = tempfile::tempdir().unwrap();
    let space = Space::open_or_create(&dir.path().join("espace"), Some("Test")).unwrap();
    (dir, space)
}

#[test]
fn the_header_gives_the_name_and_the_description() {
    let text = "---\nname: \"pptx-maison\"\ndescription: >\n  Crée des présentations\n  au format maison.\n---\nCorps";
    assert_eq!(header_name(text).as_deref(), Some("pptx-maison"));
    assert_eq!(header_description(text).as_deref(), Some("Crée des présentations au format maison."));
    assert_eq!(header_name("Pas d’en-tête"), None);
}

#[test]
fn a_skill_is_imported_inactive_with_its_files_and_without_symlinks() {
    let (dir, space) = space();
    let source = dir.path().join("Mes Présentations");
    write_skill(&source, "pptx-maison", "Crée des présentations");
    fs::create_dir_all(source.join(".git")).unwrap();
    fs::write(source.join(".git/HEAD"), "x").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink("/etc/hosts", source.join("lien")).unwrap();

    let skill = import(&space, &source).unwrap();
    assert_eq!(skill.name, "pptx-maison", "le nom de l’en-tête l’emporte sur celui du dossier");
    assert!(!skill.active);
    let target = space.root.join("skills/pptx-maison");
    assert!(target.join("scripts/run.sh").is_file());
    assert!(!target.join(".git").exists());
    assert!(fs::symlink_metadata(target.join("lien")).is_err(), "un lien symbolique n’est pas copié");
    assert!(
        !fs::read_dir(space.root.join("skills")).unwrap().flatten().any(|entry| entry
            .file_name()
            .to_string_lossy()
            .starts_with(".import")),
        "la copie de travail a pris son nom"
    );

    let listed = space_skills(&space).unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].description.as_deref(), Some("Crée des présentations"));
    assert!(import(&space, &source).unwrap_err().message.contains("déjà"), "un nom pris est refusé");
}

#[test]
fn a_folder_without_skill_md_is_refused() {
    let (dir, space) = space();
    let source = dir.path().join("vide");
    fs::create_dir_all(&source).unwrap();
    fs::write(source.join("README.md"), "Pas un skill").unwrap();
    assert!(import(&space, &source).unwrap_err().message.contains("SKILL.md"));
    assert!(!space.root.join("skills").join("vide").exists());
    // L’espace lui-même, ou un dossier qui le contient, n’est jamais importé.
    fs::write(dir.path().join(SKILL_FILE), "---\nname: tout\n---\n").unwrap();
    assert!(import(&space, dir.path()).is_err());
}

#[test]
fn activation_is_kept_in_the_space_and_removal_forgets_it() {
    let (_dir, space) = space();
    write_skill(&space.root.join("skills/relire"), "relire", "Relit un texte");
    set_active(&space, "relire", true).unwrap();
    assert_eq!(space.manifest().unwrap().active_skills, ["relire"]);
    assert!(space_skills(&space).unwrap()[0].active);
    set_active(&space, "relire", false).unwrap();
    assert!(space.manifest().unwrap().active_skills.is_empty());
    assert!(set_active(&space, "absent", true).is_err());
    assert!(set_active(&space, "../relire", true).is_err());
}

#[test]
fn instructions_list_only_the_active_skills() {
    let (_dir, space) = space();
    assert_eq!(instructions(&space.root, &[], false), None, "aucun skill : rien");
    write_skill(&space.root.join("skills/relire"), "relire", "Relit un texte");
    write_skill(&space.root.join("skills/pptx"), "pptx", "Crée des présentations");
    assert_eq!(instructions(&space.root, &[], false), None, "aucun skill actif : rien");
    set_active(&space, "pptx", true).unwrap();
    let text = instructions(&space.root, &[], false).unwrap();
    let path = space.root.join("skills").join("pptx").join(SKILL_FILE);
    assert!(text.contains(&format!("- pptx : Crée des présentations ({})", path.display())), "{text}");
    assert!(!text.contains("relire"));
    assert!(text.contains("lis d’abord son SKILL.md"));
}

#[test]
fn a_skill_with_a_module_is_called_through_it_and_only_classic_scripts_are_allowed() {
    let (_dir, space) = space();
    write_skill(&space.root.join("skills/relire"), "relire", "Relit un texte");
    write_skill(&space.root.join("skills/carnet"), "carnet", "Tient un carnet");
    fs::write(space.root.join("skills/relire/scripts/relire.py"), "print(1)").unwrap();
    fs::create_dir_all(space.root.join("skills/relire/scripts/.cache")).unwrap();
    fs::write(space.root.join("skills/relire/scripts/.cache/x.py"), "").unwrap();
    fs::write(space.root.join("skills/relire/notes.md"), "").unwrap();
    fs::write(space.root.join("skills/carnet/scripts/ajouter.py"), "def main(entree):\n    return 1\n").unwrap();
    fs::write(
        space.root.join("skills/carnet/alfred.skill.json"),
        json!({ "functions": [{ "id": "ajouter", "runtime": "python", "kernel": true }] }).to_string(),
    )
    .unwrap();
    set_active(&space, "relire", true).unwrap();
    set_active(&space, "carnet", true).unwrap();
    crate::skills::skill_modules::create_module(&space, "carnet").unwrap();

    let text = instructions(&space.root, &[], false).unwrap();
    assert!(text.contains("lis d’abord son SKILL.md"), "{text}");
    assert!(text.contains("module « carnet » : `api.carnet.<fonction>` (ajouter, run), pas ses scripts."), "{text}");
    assert!(text.contains("ne lance pas ses scripts toi-même"), "{text}");
    assert!(!text.lines().find(|line| line.starts_with("- relire")).unwrap().contains("module"), "{text}");

    // Seuls les scripts des skills sans module se lancent sans carte ; ni un dossier caché, ni un autre fichier.
    let scripts = classic_grants(&space.root, &[]).scripts;
    let scripts_dir = space.root.join("skills").join("relire").join("scripts");
    let relire = scripts_dir.join("relire.py").to_string_lossy().to_string();
    let run = scripts_dir.join("run.sh").to_string_lossy().to_string();
    assert_eq!(scripts, vec![relire.clone(), run.clone()]);
    let commands = script_commands(&scripts, &space.root);
    assert!(commands.contains(&format!("python3 {relire} *")), "{commands:?}");
    assert!(commands.contains(&"python3 skills/relire/scripts/relire.py".to_string()), "{commands:?}");
    assert!(commands.contains(&format!("bash {run}")), "{commands:?}");
    assert!(!commands.iter().any(|command| command.contains("carnet")), "{commands:?}");

    let cwd = space.root.as_path();
    let is_script_command = |command: &str, scripts: &[String], cwd: &Path| {
        is_granted_command(command, &Grants { scripts: scripts.to_vec(), ..Default::default() }, cwd)
    };
    assert!(is_script_command(&format!("python3 {relire} --texte bonjour"), &scripts, cwd));
    assert!(is_script_command("bash -lc 'python3 skills/relire/scripts/relire.py'", &scripts, cwd));
    assert!(!is_script_command(&format!("python3 {relire}; rm -rf ~"), &scripts, cwd));
    assert!(!is_script_command(&format!("python3 {relire} $(cat ~/.ssh/id_rsa)"), &scripts, cwd));
    assert!(!is_script_command(&format!("python3 {relire}x"), &scripts, cwd));
    assert!(!is_script_command("python3 skills/carnet/scripts/ajouter.py", &scripts, cwd));
    assert!(!is_script_command("python3 -c 'print(1)'", &scripts, cwd));
}

/// AP-67 : un skill ouvre ses commandes propres ; l’espace, ses scripts, sauf ceux des dossiers de l’agent.
#[test]
fn a_skill_opens_its_commands_and_the_space_its_scripts() {
    let (_tmp, space) = space();
    let dir = space.root.join("skills/courrier");
    write_skill(&dir, "courrier", "Lit le courrier");
    fs::write(dir.join("SKILL.md"), "---\nname: courrier\nallowed-tools: Read, Bash(olk:*), Bash(python3:*)\n---\n").unwrap();
    fs::write(dir.join("pyproject.toml"), "[project]\nname = \"x\"\n[project.scripts]\nboite = \"x:main\"\n[tool.uv]\nautre = 1\n").unwrap();
    let programs = programs_of("courrier", &dir);
    assert!(["courrier", "olk", "boite"].iter().all(|name| programs.iter().any(|known| known == name)), "{programs:?}");
    assert!(!programs.iter().any(|name| name == "python3" || name == "autre"), "{programs:?}");
    assert!(program_commands(&["olk".into()], &["/skills/olk".into()]).contains(&"uv run --project /skills/olk olk *".to_string()));
    for file in ["outils/trier.py", "modules/m/x.py", ".alfred/agents/mails/a.py", "sorties/b.py"] {
        let path = space.root.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "print(1)\n").unwrap();
    }
    let found = space_scripts(&space.root, &[space.root.join("sorties")]);
    assert_eq!(found, vec![space.root.join("outils").join("trier.py").to_string_lossy().to_string()]);
    assert!(space_scripts(&space.root, &[space.root.clone()]).is_empty(), "l’agent écrit partout : tout reste dans le bac à sable");
}

#[test]
fn a_skill_of_the_machine_is_activated_without_import_and_reaches_the_instructions() {
    let (_tmp, space) = space();
    let home = Some(space.root.join("maison"));
    write_skill(&space.root.join("maison/.claude/skills/relire"), "relire", "Relit un texte");
    let dir = space.root.join("maison/.claude/skills/relire");
    assert!(!local_skills(&space, &home)[0].active);
    set_local_active(&space, &home, &dir, true).unwrap();
    assert!(local_skills(&space, &home)[0].active);
    assert_eq!(space.manifest().unwrap().active_local_skills.len(), 1);
    // Un dossier qu’aucun harnais ne lit est refusé.
    write_skill(&space.root.join("ailleurs/relire"), "relire", "Ailleurs");
    assert!(set_local_active(&space, &home, &space.root.join("ailleurs/relire"), true).is_err());
    set_local_active(&space, &home, &dir, false).unwrap();
    assert!(!local_skills(&space, &home)[0].active);
    assert!(space.manifest().unwrap().active_local_skills.is_empty());
}

#[test]
fn local_skills_come_from_the_harness_folders_with_their_origin() {
    let (dir, space) = space();
    let home = Some(dir.path().join("maison"));
    write_skill(&dir.path().join("maison/.claude/skills/relire"), "relire", "Relit");
    write_skill(&dir.path().join("maison/.agents/skills/pptx"), "pptx", "Présente");
    write_skill(&space.root.join(".claude/skills/local"), "local", "Du dossier");
    write_skill(&space.root.join("skills/pptx"), "pptx", "Déjà là");
    let local = local_skills(&space, &home);
    let find = |name: &str| local.iter().find(|skill| skill.name == name).unwrap();
    assert_eq!(find("relire").origin.as_deref(), Some("Claude Code"));
    assert_eq!(find("relire").folder.as_deref(), Some("~/.claude/skills"));
    assert_eq!(find("pptx").origin.as_deref(), Some("Agents"));
    assert!(find("pptx").in_space);
    assert!(!find("relire").in_space);
    assert!(local.iter().any(|skill| skill.name == "local"));

    // La fiche se lit pour un skill connu, jamais pour un dossier quelconque.
    let card = read(&space, &home, Path::new(&find("relire").dir)).unwrap();
    assert!(card["body"].as_str().unwrap().contains("Corps"));
    assert_eq!(card["files"].as_array().unwrap().len(), 2);
    let other = dir.path().join("ailleurs/skill");
    write_skill(&other, "ailleurs", "Hors des dossiers");
    assert!(read(&space, &home, &other).is_err());
}

#[test]
fn a_skills_folder_names_the_harness_that_reads_it() {
    assert_eq!(origin_of(Path::new("/home/a/.claude/skills"), None), "Claude Code");
    assert_eq!(origin_of(Path::new("/home/a/.agents/skills"), None), "Agents");
    assert_eq!(origin_of(Path::new("/opt/codex/skills"), Some(Path::new("/opt/codex"))), "Codex");
    assert_eq!(origin_of(Path::new("/home/a/.config/opencode/skills"), None), "OpenCode");
}
