//! Dossiers accordés par la fiche d’un agent (AP-16) : du réglage gardé dans la base d’Alfred jusqu’aux règles de
//! chaque harnais (Claude Code, Codex, OpenCode), lecture seule et lecture-écriture.

use std::path::PathBuf;

use serde_json::{json, Value};

use super::claude::{absolute_rule, claude_arguments, claude_options};
use super::codex::{fence_profile, toml_string};
use super::opencode::enclosure::{folder_rules, Enclosure, Runtime};
use super::session::{apply_agent_fence, Autonomy, StartOptions};
use crate::agents::agent_skill_fence::AgentFolder;
use crate::accounts::clients::testing::test_state;

/// Une fiche avec deux dossiers (Factures en lecture seule, Rapports en lecture et écriture), rattachée à `c-veille`.
fn agent_with_folders() -> (std::sync::Arc<crate::kernel::state::AppState>, tempfile::TempDir, PathBuf, PathBuf) {
    let (state, dir) = test_state();
    let factures = dir.path().join("Factures");
    let rapports = dir.path().join("Rapports");
    std::fs::create_dir_all(&factures).unwrap();
    std::fs::create_dir_all(&rapports).unwrap();
    let saved = crate::agents::agent_roster::save_by_user(
        &state,
        &json!({
            "name": "Veille", "mission": "Suit les relances clients.",
            "folders": [{ "path": factures, "writable": false }, { "path": rapports, "writable": true }],
        }),
    )
    .unwrap();
    crate::agents::agent_roster::bind(&state, "c-veille", saved["id"].as_str().unwrap()).unwrap();
    // Comme le cœur les garde : chemin canonique, sans le préfixe `\\?\` de Windows (`folders::plain`).
    let canonical = |path: &PathBuf| crate::accounts::api::plain(&path.canonicalize().unwrap());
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
    let args = claude_arguments(&claude_options(crate::agents::test_skills::<dyn crate::skills::api::SkillCommands>().as_ref(), &options, Vec::new()), Some(4242), None).unwrap();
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
    // Seulement le dossier choisi par l’utilisateur : `modules/` ne se ferme plus (AP-33 retiré le 2026-12-22).
    assert_eq!(settings["sandbox"]["filesystem"]["denyWrite"], json!([factures_text]));
    assert_eq!(settings["sandbox"]["filesystem"]["allowWrite"], json!([rapports_text]));

    // Codex : profil de permissions, Rapports en écriture, Factures en lecture, après les dossiers de travail.
    let profile = fence_profile(&options, false).expect("un profil pour un agent avec des dossiers").join(" ");
    let entry = |path: &str, level: &str| format!("{}=\"{level}\"", toml_string(path));
    assert!(profile.contains(&entry(&rapports_text, "write")), "{profile}");
    assert!(profile.contains(&entry(&factures_text, "read")), "{profile}");
    assert!(profile.find(&entry(&factures_text, "read")) > profile.find(&entry(&options.cwd, "write")), "{profile}");
    // « Accord à chaque action » : les mêmes dossiers. La politique `untrusted` montre une carte avant chaque écriture.
    for windows in [false, true] {
        let strict = fence_profile(&StartOptions { autonomy: Autonomy::Strict, ..options.clone() }, windows).unwrap().join(" ");
        assert_eq!(strict, profile, "windows : {windows}");
        assert_eq!(super::codex::policy(Autonomy::Strict, &options.roots(), false, windows).0, "untrusted");
    }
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
    crate::agents::agent_folders::replace(&state, "veille", &[(rapports.clone(), true)]).unwrap();
    let mut next = StartOptions { cwd: text(&space.root), conversation: Some("c-veille".into()), ..StartOptions::default() };
    apply_agent_fence(&state, &mut next);
    assert_eq!(next.agent_folders, vec![AgentFolder { path: rapports, writable: true }]);
    let mut alfred = StartOptions { cwd: text(&space.root), conversation: Some("c-alfred".into()), ..StartOptions::default() };
    apply_agent_fence(&state, &mut alfred);
    assert!(alfred.agent_folders.is_empty());
}

/// Seuls son dossier, ses dossiers et ses skills bornent un agent (2026-12-22, `docs/garde-fous.md`) : il écrit les modules
/// et a les outils de construction.
#[test]
fn a_card_closes_no_module_and_no_tool() {
    let (state, _dir) = test_state();
    let space = state.space().unwrap();
    crate::kernel::app_db::set_setting(&state.app_db.lock().unwrap(), crate::studio::creator_access::PROFILE_SETTING, &json!("creator")).unwrap();
    std::fs::create_dir_all(space.root.join("modules")).unwrap();
    {
        let id = "prudent";
        crate::agents::agent_roster::save_by_user(&state, &json!({ "id": id, "name": id, "mission": "Répond." })).unwrap();
        crate::agents::agent_roster::bind(&state, id, id).unwrap();
        let mut options = StartOptions { cwd: text(&space.root), conversation: Some(id.into()), autonomy: Autonomy::Workspace, ..StartOptions::default() };
        apply_agent_fence(&state, &mut options);
        let args = claude_arguments(&claude_options(crate::agents::test_skills::<dyn crate::skills::api::SkillCommands>().as_ref(), &options, Vec::new()), Some(4242), None).unwrap().join(" ");
        assert!(!args.contains("Edit(") || !args.contains("modules"), "{id} : {args}");
        assert!(!fence_profile(&options, false).unwrap_or_default().join(" ").contains("modules"), "{id}");
        let tools = crate::entry::agent_tools::tools(&state, id);
        for name in ["declare_function", "edit_module"] {
            assert!(tools.iter().any(|tool| tool["name"] == name), "{id} {name}");
        }
    }
}

/// Le profil Seatbelt d’OpenCode, essayé pour de vrai : une commande lit un dossier en lecture seule et ne l’écrit pas ;
/// le reste s’écrit.
#[cfg(target_os = "macos")]
#[test]
fn the_seatbelt_keeps_a_read_only_folder() {
    let (state, dir) = test_state();
    let root = state.space().unwrap().root.clone();
    let closed = root.join("contrats");
    std::fs::create_dir_all(&closed).unwrap();
    std::fs::write(closed.join("a.json"), "{}").unwrap();
    let folders = vec![AgentFolder { path: closed.clone(), writable: false }];
    let enclosure = Enclosure { agent: "mails".into(), cwd: root.clone(), folders, denied: Vec::new(), open: false }.normalized();
    let profile = enclosure.seatbelt_profile(&Runtime { temp: dir.path().join("tmp"), ..Runtime::default() });
    let shell = |command: String| {
        std::process::Command::new("/usr/bin/sandbox-exec").args(["-p", &profile, "/bin/sh", "-c", &command]).output().unwrap().status.success()
    };
    let file = closed.join("a.json");
    assert!(shell(format!("cat '{}' >/dev/null", file.display())));
    assert!(!shell(format!("echo '{{}}' > '{}'", file.display())));
    assert!(!shell(format!("mv '{}' '{}'", closed.display(), root.join("ailleurs").display())));
    assert!(shell(format!("echo x > '{}'", root.join("notes.md").display())));
}
