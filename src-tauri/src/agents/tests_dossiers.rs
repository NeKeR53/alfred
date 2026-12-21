//! Dossiers accordés par la fiche d’un agent (AP-16) : du réglage gardé dans la base d’Alfred jusqu’aux règles de
//! chaque harnais (Claude Code, Codex, OpenCode), lecture seule et lecture-écriture.

use std::path::PathBuf;

use serde_json::{json, Value};

use super::claude::{absolute_rule, claude_arguments, claude_options};
use super::codex::{fence_profile, toml_string};
use super::opencode::enclosure::{folder_rules, protected_rules, Enclosure, Runtime};
use super::session::{apply_agent_fence, Autonomy, StartOptions};
use crate::agent_skill_fence::AgentFolder;
use crate::clients::testing::test_state;

/// Une fiche avec deux dossiers (Factures en lecture seule, Rapports en lecture et écriture), rattachée à `c-veille`.
fn agent_with_folders() -> (std::sync::Arc<crate::state::AppState>, tempfile::TempDir, PathBuf, PathBuf) {
    let (state, dir) = test_state();
    let factures = dir.path().join("Factures");
    let rapports = dir.path().join("Rapports");
    std::fs::create_dir_all(&factures).unwrap();
    std::fs::create_dir_all(&rapports).unwrap();
    let saved = crate::agent_roster::save_by_user(
        &state,
        &json!({
            "name": "Veille", "mission": "Suit les relances clients.",
            "folders": [{ "path": factures, "writable": false }, { "path": rapports, "writable": true }],
        }),
    )
    .unwrap();
    crate::agent_roster::bind(&state, "c-veille", saved["id"].as_str().unwrap()).unwrap();
    // Comme le cœur les garde : chemin canonique, sans le préfixe `\\?\` de Windows (`folders::plain`).
    let canonical = |path: &PathBuf| crate::folders::plain(&path.canonicalize().unwrap());
    (state, dir, canonical(&factures), canonical(&rapports))
}

fn text(path: &std::path::Path) -> String {
    path.to_string_lossy().to_string()
}

/// La clôture de la session porte les dossiers de la fiche, chacun à son niveau ; chaque harnais les impose.
#[test]
fn the_folders_of_a_card_reach_each_harness_with_their_level() {
    let (state, dir, factures, rapports) = agent_with_folders();
    let space = state.space().unwrap();
    let mut options = StartOptions {
        cwd: text(&space.root),
        conversation: Some("c-veille".into()),
        autonomy: Autonomy::Workspace,
        ..StartOptions::default()
    };
    apply_agent_fence(&state, &mut options);
    let mut folders = options.agent_folders.clone();
    folders.sort();
    assert_eq!(
        folders,
        vec![AgentFolder { path: factures.clone(), writable: false }, AgentFolder { path: rapports.clone(), writable: true }]
    );
    let (factures_text, rapports_text) = (text(&factures), text(&rapports));

    // Claude Code : les deux dossiers ouverts ; Factures lu sans demande, `Edit` refusé, `denyWrite` du bac à sable ;
    // Rapports lu et écrit sans demande, `allowWrite`.
    let args = claude_arguments(&claude_options(&options, Vec::new()), Some(4242), None).unwrap();
    let flags = |flag: &str| -> Vec<String> { args.windows(2).filter(|pair| pair[0] == flag).map(|pair| pair[1].clone()).collect() };
    let added = flags("--add-dir");
    assert!(added.contains(&factures_text) && added.contains(&rapports_text), "{added:?}");
    let rule = absolute_rule;
    let (allowed, denied) = (flags("--allowedTools"), flags("--disallowedTools"));
    assert!(allowed.contains(&format!("Read({})", rule(&factures_text))), "{allowed:?}");
    assert!(denied.contains(&format!("Edit({})", rule(&factures_text))), "{denied:?}");
    assert!(!allowed.contains(&format!("Edit({})", rule(&factures_text))), "{allowed:?}");
    assert!(allowed.contains(&format!("Edit({})", rule(&rapports_text))), "{allowed:?}");
    assert!(!denied.iter().any(|value| value.contains(&rule(&rapports_text))), "{denied:?}");
    let settings: Value = serde_json::from_str(&flags("--settings")[0]).unwrap();
    // Le dossier des modules s’y ajoute : l’agent n’y écrit pas non plus (AP-33).
    assert_eq!(settings["sandbox"]["filesystem"]["denyWrite"], json!([factures_text, text(&space.root.join("modules"))]));
    assert_eq!(settings["sandbox"]["filesystem"]["allowWrite"], json!([rapports_text]));

    // Codex : profil de permissions, Rapports en écriture, Factures en lecture, après les dossiers de travail.
    let profile = fence_profile(&options, false).expect("un profil pour un agent avec des dossiers").join(" ");
    let entry = |path: &str, level: &str| format!("{}=\"{level}\"", toml_string(path));
    assert!(profile.contains(&entry(&rapports_text, "write")), "{profile}");
    assert!(profile.contains(&entry(&factures_text, "read")), "{profile}");
    assert!(profile.find(&entry(&factures_text, "read")) > profile.find(&entry(&options.cwd, "write")), "{profile}");
    // « Accord à chaque action » : aucune écriture sans demande, Rapports compris.
    let strict = fence_profile(&StartOptions { autonomy: Autonomy::Strict, ..options.clone() }, false).unwrap().join(" ");
    assert!(!strict.contains(&entry(&rapports_text, "write")), "{strict}");
    // Codex sous Windows en mode Demander : pas de profil (limite dite dans la fiche).
    assert!(fence_profile(&StartOptions { autonomy: Autonomy::Ask, ..options.clone() }, true).is_none());

    // OpenCode : `external_directory` permis pour les deux, `edit` refusé pour Factures, permis pour Rapports ; le bac à
    // sable du serveur refuse l’écriture dans Factures.
    let rules = folder_rules(&options.agent_folders, std::path::Path::new(&options.cwd));
    let has = |action: &str, path: &str, effect: &str| {
        rules.iter().any(|rule| rule["action"] == action && rule["resource"].as_str().is_some_and(|resource| resource.starts_with(path)) && rule["effect"] == effect)
    };
    assert!(has("external_directory", &factures_text, "allow") && has("external_directory", &rapports_text, "allow"), "{rules:?}");
    assert!(has("edit", &factures_text, "deny") && has("edit", &rapports_text, "allow"), "{rules:?}");
    // Le profil Seatbelt ne sert pas sous Windows : le jeton restreint de l’agent y fait ce travail
    // (`enclosure_windows`, testé à part).
    if cfg!(not(windows)) {
        let enclosure = Enclosure { agent: "veille".into(), cwd: space.root.clone(), folders: options.agent_folders.clone(), denied: Vec::new(), open: false }.normalized();
        let profile = enclosure.seatbelt_profile(&Runtime { temp: dir.path().join("tmp"), ..Runtime::default() });
        assert!(profile.contains(&format!("(deny file-write* (subpath \"{factures_text}\"))")), "{profile}");
        assert!(profile.contains(&format!("(subpath \"{rapports_text}\")")), "{profile}");
    }

    // Un dossier retiré de la fiche ne vaut plus dès la session suivante ; Alfred n’a jamais de dossiers accordés.
    crate::agent_folders::replace(&state, "veille", &[(rapports.clone(), true)]).unwrap();
    let mut next = StartOptions { cwd: text(&space.root), conversation: Some("c-veille".into()), ..StartOptions::default() };
    apply_agent_fence(&state, &mut next);
    assert_eq!(next.agent_folders, vec![AgentFolder { path: rapports, writable: true }]);
    let mut alfred = StartOptions { cwd: text(&space.root), conversation: Some("c-alfred".into()), ..StartOptions::default() };
    apply_agent_fence(&state, &mut alfred);
    assert!(alfred.agent_folders.is_empty() && alfred.denied_dirs.is_empty());
}

/// AP-33 : un agent à fiche ne change ni un module, ni le skill dont un module tire ses fonctions. Sinon il déclarerait
/// `draft` (ou `effect: read`) sur une fonction qui envoie, et se passerait de la carte. Même avec « Écrire dans son
/// dossier » (son dossier est l’espace), dans un passage, et pour son délégué. Alfred et Builder ne changent pas.
#[test]
fn a_card_never_writes_the_modules_that_declare_its_functions() {
    let (state, dir) = test_state();
    let space = state.space().unwrap();
    let skill = space.root.join("skills").join("courrier");
    std::fs::create_dir_all(skill.join("scripts")).unwrap();
    std::fs::write(skill.join("SKILL.md"), "---\nname: courrier\ndescription: Courrier.\n---\n").unwrap();
    std::fs::write(skill.join("scripts/envoyer.py"), "print(1)\n").unwrap();
    crate::skill_modules::create_module(&space, "courrier").unwrap();
    crate::agent_roster::save_by_user(
        &state,
        &json!({ "id": "mails", "name": "Mails", "mission": "Répond.", "skills": ["courrier"], "withoutAsking": ["espace", "brouillon"] }),
    )
    .unwrap();
    let modules = space.root.join("modules");
    let passage = space.root.join(".alfred").join("automations").join("tri");
    std::fs::create_dir_all(&passage).unwrap();
    for (conversation, cwd) in [("c-mails", &space.root), ("d-mails", &space.root), ("auto-mails", &passage)] {
        crate::agent_roster::bind_delegate(&state, conversation, "mails").unwrap();
        let mut options = StartOptions { cwd: text(cwd), conversation: Some(conversation.into()), autonomy: Autonomy::Workspace, ..StartOptions::default() };
        apply_agent_fence(&state, &mut options);
        assert_eq!(options.protected_dirs, vec![text(&modules), text(&skill)], "{conversation}");

        for autonomy in [Autonomy::Strict, Autonomy::Ask, Autonomy::Workspace, Autonomy::Auto] {
            let args = claude_arguments(&claude_options(&StartOptions { autonomy, ..options.clone() }, Vec::new()), Some(4242), None).unwrap();
            for closed in &options.protected_dirs {
                assert!(args.windows(2).any(|pair| pair[0] == "--disallowedTools" && pair[1] == format!("Edit({})", absolute_rule(closed))), "{args:?}");
            }
            if autonomy == Autonomy::Workspace {
                let at = args.iter().position(|arg| arg == "--settings").unwrap();
                let settings: Value = serde_json::from_str(&args[at + 1]).unwrap();
                assert_eq!(settings["sandbox"]["filesystem"]["denyWrite"], json!(options.protected_dirs));
            }
        }
        for autonomy in [Autonomy::Ask, Autonomy::Workspace] {
            let profile = fence_profile(&StartOptions { autonomy, ..options.clone() }, false).unwrap().join(" ");
            let entry = format!("{}=\"read\"", toml_string(&text(&modules)));
            assert!(profile.find(&entry) > profile.find(&format!("{}=\"write\"", toml_string(&text(cwd)))), "{profile}");
        }
        let rules = protected_rules(&options.protected_dirs.iter().map(PathBuf::from).collect::<Vec<_>>(), cwd);
        assert!(rules.contains(&json!({ "action": "edit", "resource": format!("{}/*", text(&modules)), "effect": "deny" })), "{rules:?}");
        assert_eq!(rules.contains(&json!({ "action": "edit", "resource": "modules/*", "effect": "deny" })), *cwd == space.root, "{rules:?}");
    }
    // Le profil Seatbelt d’OpenCode, essayé pour de vrai : une commande lit le module et ne l’écrit pas ; le reste de
    // l’espace s’écrit.
    if cfg!(target_os = "macos") {
        let folders = vec![AgentFolder { path: modules.clone(), writable: false }];
        let enclosure = Enclosure { agent: "mails".into(), cwd: space.root.clone(), folders, denied: Vec::new(), open: false }.normalized();
        let profile = enclosure.seatbelt_profile(&Runtime { temp: dir.path().join("tmp"), ..Runtime::default() });
        let shell = |command: String| {
            std::process::Command::new("/usr/bin/sandbox-exec").args(["-p", &profile, "/bin/sh", "-c", &command]).output().unwrap().status.success()
        };
        let manifest = modules.join("courrier/module.json");
        assert!(shell(format!("cat '{}' >/dev/null", manifest.display())));
        assert!(!shell(format!("echo '{{}}' > '{}'", manifest.display())));
        assert!(!shell(format!("mv '{}' '{}'", modules.display(), space.root.join("ailleurs").display())));
        assert!(shell(format!("echo x > '{}'", space.root.join("notes.md").display())));
    }
    // Les outils du cœur qui déclarent une fonction lui sont refusés aussi.
    for tool in ["declare_function", "edit_module"] {
        assert!(crate::agent_roster::refuses_tool(&state, "c-mails", tool).is_some(), "{tool}");
    }
    let mut alfred = StartOptions { cwd: text(&space.root), conversation: Some("c-alfred".into()), ..StartOptions::default() };
    apply_agent_fence(&state, &mut alfred);
    assert!(alfred.protected_dirs.is_empty());
}
