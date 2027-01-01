use std::fs;
use std::path::Path;

use super::*;

/// Un manifeste gardé ne cache rien : une écriture à la main, une autre version posée par git et un import inscrit dans
/// `alfred.lock.json` se voient à la lecture suivante, sans surveillance du dossier.
#[test]
fn a_kept_manifest_follows_the_disk() {
    let dir = tempfile::tempdir().unwrap();
    let space = Space::open_or_create(dir.path(), Some("Test")).unwrap();
    let file = space.module_dir("notes").join(MODULE_FILE);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    let old = |path: &Path, hours: u64| {
        let date = std::time::SystemTime::now() - std::time::Duration::from_secs(hours * 3_600);
        fs::File::options().write(true).open(path).unwrap().set_modified(date).unwrap();
    };
    let name = || space.module("notes").unwrap().name;
    fs::write(&file, r#"{"name":"Un"}"#).unwrap();
    old(&file, 1);
    assert_eq!((name(), name()), ("Un".into(), "Un".into()));
    fs::write(&file, r#"{"name":"Do"}"#).unwrap();
    assert_eq!(name(), "Do");
    old(&file, 1);
    assert_eq!(name(), "Do");
    let other = dir.path().join("autre.json");
    fs::write(&other, r#"{"name":"Tr"}"#).unwrap();
    old(&other, 5);
    fs::rename(&other, &file).unwrap();
    assert_eq!(name(), "Tr");

    assert!(space.module("notes").unwrap().origin.is_none());
    let origin = Origin { version: "2.0.0".into(), ..Origin::default() };
    crate::marketplace::module_lock::record(&space.root, "notes", Some(&origin), &[]).unwrap();
    assert_eq!(space.module("notes").unwrap().origin.unwrap().version, "2.0.0");
    fs::remove_file(space.root.join(crate::marketplace::module_lock::LOCK_FILE)).unwrap();
    assert!(space.module("notes").unwrap().origin.is_none());

    fs::remove_file(&file).unwrap();
    assert!(space.module("notes").unwrap_err().message.contains("n’existe pas"));
}

/// Les trois `slug` (identifiants de module, de dossier, d’automatisation) donnent des noms déjà enregistrés sur
/// le disque : leurs sorties ne changent jamais. Chacune garde sa table d’accents, sa longueur et son repli.
#[test]
fn the_three_slugs_keep_their_outputs() {
    let expected: [(&str, &str, &str, &str); 14] = [
        ("Relance des impayés !", "relance-des-impayes", "relance-des-impayes", "relance-des-impayes"),
        ("   ", "element", "dossier", "automatisation"),
        ("Été 2026 — Rapport", "ete-2026-rapport", "ete-2026-rapport", "ete-2026-rapport"),
        ("ÀÉÈÊËÎÏÔÖÙÛÜÇ", "aeeeeiioouuuc", "aee", "aeeeeiioouuuc"),
        ("àâäáã éèêë îïí ôöó ùûüú ç", "aaaaa-eeee-iii-ooo-uuuu-c", "aaa-eeee-ii-oo-uuu-c", "aaa-eeee-ii-oo-uuu-c"),
        ("Ñandú über Straße", "andu-uber-stra-e", "and-uber-stra-e", "and-uber-stra-e"),
        ("--déjà--vu--", "deja-vu", "deja-vu", "deja-vu"),
        ("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"),
        ("Projet : Alpha/Beta_2", "projet-alpha-beta-2", "projet-alpha-beta-2", "projet-alpha-beta-2"),
        ("İstanbul", "stanbul", "stanbul", "i-stanbul"),
        ("日本語", "element", "dossier", "automatisation"),
        ("x", "x", "x", "x"),
        ("Suivi des congés de l’équipe commerciale 2026 (version longue)", "suivi-des-conges-de-l-equipe-commerciale-2026-version-longue", "suivi-des-conges-de-l-equipe-commerciale", "suivi-des-conges-de-l-equipe-commerciale-2026-ve"),
        ("2026", "2026", "2026", "2026"),
    ];
    for (input, space, folder, automation) in expected {
        assert_eq!(slug(input), space, "space::slug({input:?})");
        assert_eq!(crate::accounts::folders::slug(input), folder, "folders::slug({input:?})");
        assert_eq!(crate::automations::slug(input), automation, "automations::slug({input:?})");
    }
}

#[test]
fn the_code_fingerprint_changes_only_with_the_module_files() {
    let dir = tempfile::tempdir().unwrap();
    let module = dir.path().join("suivi");
    fs::create_dir_all(module.join("pages")).unwrap();
    fs::write(module.join("pages/taches.tsx"), "export default function Page() { return null; }").unwrap();
    let first = crate::platform::files::code_fingerprint(&module);
    assert_eq!(first, crate::platform::files::code_fingerprint(&module), "rien n’a changé");
    // Un dossier caché (git) n’est pas du code de page.
    fs::create_dir_all(module.join(".git")).unwrap();
    fs::write(module.join(".git/HEAD"), "ref: refs/heads/main").unwrap();
    assert_eq!(first, crate::platform::files::code_fingerprint(&module));
    fs::write(module.join("pages/liste.tsx"), "export default function Liste() { return null; }").unwrap();
    let added = crate::platform::files::code_fingerprint(&module);
    assert_ne!(first, added, "un fichier ajouté");
    fs::write(module.join("pages/liste.tsx"), "export default function Liste() { return <p />; }").unwrap();
    assert_ne!(added, crate::platform::files::code_fingerprint(&module), "un fichier réécrit");
}

#[test]
fn windows_device_names_are_not_valid_ids() {
    for reserved in ["con", "nul", "aux", "prn", "com1", "lpt9"] {
        assert!(!valid_id(reserved), "{reserved}");
    }
    for allowed in ["console", "contacts", "com", "com10", "nul-1"] {
        assert!(valid_id(allowed), "{allowed}");
    }
    assert!(windows_reserved("CON.txt") && windows_reserved("Nul.tar.gz") && !windows_reserved("connexion.md"));
}

#[test]
fn builds_navigation_from_placements_and_keeps_installed_modules_untouched() {
    let dir = tempfile::tempdir().unwrap();
    let space = Space::open_or_create(dir.path(), Some("Test")).unwrap();

    // Une entrée de menu crée un module local et sa section.
    let first = space
        .place_page(
            "Tableau de bord",
            None,
            "",
            &PlaceTarget::Menu { label: "Suivi".into(), icon: Some("list".into()), color: None, hidden_by_default: false },
            None,
        )
        .unwrap();
    assert_eq!(first.reference, "suivi/tableau-de-bord");
    fs::write(&first.file, "export default function Page() { return <p>Bonjour</p>; }").unwrap();

    // Un onglet rejoint le module de sa section ; un panneau rejoint celui de sa page.
    let tab =
        space.place_page("Détails", None, "", &PlaceTarget::Tab { section: "suivi/principal".into() }, None).unwrap();
    assert_eq!(tab.module, "suivi");
    let panel =
        space.place_page("Aide", None, "", &PlaceTarget::Panel { page: first.reference.clone(), role: PanelRole::Detail }, None).unwrap();
    fs::write(&panel.file, "export default function Panel() { return <p>; }").unwrap();
    assert!(space.place_page("Autre", None, "", &PlaceTarget::Panel { page: first.reference.clone(), role: PanelRole::Detail }, None).is_err());

    // Un module installé reste intact : l’ajout va dans un module local d’accompagnement.
    let mut installed = space.module("suivi").unwrap();
    installed.origin = Some(Origin { marketplace: "git@exemple:mp.git".into(), ..Origin::default() });
    space.write_module(&installed).unwrap();
    let added =
        space.place_page("Notes", None, "", &PlaceTarget::Tab { section: "suivi/principal".into() }, None).unwrap();
    assert_eq!(added.module, "suivi-ajouts");
    assert!(space.delete_page("suivi/details").is_err());

    let snapshot = space.snapshot().unwrap();
    assert_eq!(snapshot.sections.len(), 1);
    let section = &snapshot.sections[0];
    let titles: Vec<&str> = section.pages.iter().map(|page| page.title.as_str()).collect();
    assert_eq!(titles, ["Tableau de bord", "Détails", "Notes"]);
    let dashboard = &section.pages[0];
    assert!(dashboard.errors.is_empty() && !dashboard.missing && dashboard.read_only);
    let help = dashboard.panel.as_ref().unwrap();
    assert_eq!(help.errors.len(), 1, "le panneau cassé porte son erreur de compilation");
    assert!(section.pages[1].missing, "page enregistrée mais pas encore écrite");

    // L’ordre choisi par l’utilisateur prime, sans modifier les modules.
    let mut manifest = space.manifest().unwrap();
    manifest.layout.tabs.insert("suivi/principal".into(), vec!["suivi-ajouts/notes".into()]);
    space.write_manifest(&manifest).unwrap();
    assert_eq!(space.snapshot().unwrap().sections[0].pages[0].title, "Notes");
}

#[test]
fn reports_broken_dependencies_and_hides_a_whole_module() {
    let dir = tempfile::tempdir().unwrap();
    let space = Space::open_or_create(dir.path(), Some("Test")).unwrap();
    for label in ["CRM", "Devis", "Boucle"] {
        space.place_page("Liste", None, "", &PlaceTarget::Menu { label: label.into(), icon: None, color: None, hidden_by_default: false }, None).unwrap();
    }
    let require = |id: &str, requires: Vec<Requirement>| {
        let mut module = space.module(id).unwrap();
        module.requires = requires;
        space.write_module(&module).unwrap();
    };
    let on = |module: &str, min: Option<&str>| Requirement { module: module.into(), min_version: min.map(str::to_string) };
    require("devis", vec![on("crm", Some("0.2.0")), on("absent", None)]);
    let problems: Vec<String> = space.snapshot().unwrap().problems.into_iter().map(|p| format!("{}: {}", p.module, p.message)).collect();
    assert!(problems.iter().any(|p| p.starts_with("devis:") && p.contains("v0.1.0")), "{problems:?}");
    assert!(problems.iter().any(|p| p.starts_with("devis:") && p.contains("« absent »")), "{problems:?}");

    require("devis", vec![on("crm", Some("0.1"))]);
    require("crm", vec![on("boucle", None)]);
    require("boucle", vec![on("devis", None)]);
    let snapshot = space.snapshot().unwrap();
    assert!(snapshot.problems.iter().any(|p| p.module == "crm" && p.message.contains("crm → boucle → devis → crm")));
    require("boucle", vec![]);
    let snapshot = space.snapshot().unwrap();
    assert!(snapshot.problems.is_empty(), "{:?}", snapshot.problems);
    let crm = snapshot.modules.iter().find(|module| module.id == "crm").unwrap();
    assert_eq!(crm.required_by, ["devis"]);
    assert_eq!(space.dependents("crm"), ["devis"]);

    // Masquer le module retire du menu sa section et ses pages, où qu’elles soient rangées.
    assert!(space.set_visibility("module:crm", true).unwrap().is_some());
    assert!(space.set_visibility("module:crm", true).unwrap().is_none(), "rien à changer");
    let snapshot = space.snapshot().unwrap();
    let section = snapshot.sections.iter().find(|section| section.module == "crm").unwrap();
    assert!(section.hidden && section.pages.iter().all(|page| page.hidden));
    assert!(snapshot.modules.iter().find(|module| module.id == "crm").unwrap().hidden);
    assert!(snapshot.sections.iter().filter(|section| section.module != "crm").all(|section| !section.hidden));
    space.set_visibility("module:crm", false).unwrap();
    assert!(space.manifest().unwrap().layout.overrides.is_empty(), "un réglage revenu par défaut disparaît");
    assert!(space.set_visibility("page:crm/liste", true).unwrap().is_some());
    assert!(space.set_visibility("page:crm/absente", true).is_err());
    assert!(space.set_visibility("crm", true).is_err());
}
