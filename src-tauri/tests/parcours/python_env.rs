//! Paquets Python d’un module : déclarés dans `module.json`, installés avec uv au premier appel d’une fonction
//! Python, réinstallés au prochain appel quand ils sont abîmés. Sauté sans uv ou sans réseau.

use serde_json::json;

use crate::common::Desk;

const MANIFEST: &str = r#"{
  "id": "analyse",
  "name": "Analyse",
  "version": "0.1.0",
  "python": { "requirements": ["six==1.16.0"] },
  "functions": [{ "id": "version", "description": "Version de six.", "runtime": "python" }]
}"#;

const SCRIPT: &str = "import alfred, json, six, sys\njson.load(sys.stdin)\nprint(json.dumps({\"six\": six.__version__, \"python\": sys.executable}))\n";

#[tokio::test]
async fn un_module_declare_ses_paquets_et_les_trouve_au_premier_appel() {
    let desk = Desk::open("Labo").await;
    desk.write("modules/analyse/module.json", MANIFEST);
    desk.write("modules/analyse/functions/version.py", SCRIPT);

    let call = || desk.try_invoke("functions.call", json!({ "function": "analyse/version", "input": {} }));
    let output = match call().await {
        Ok(output) => output,
        Err(error) if error.contains("sans réseau") || error.contains("installe avec uv") => {
            eprintln!("uv absent ou hors ligne : parcours sauté ({error})");
            return;
        }
        Err(error) => panic!("{error}"),
    };
    assert_eq!(output["six"], json!("1.16.0"));
    let python = output["python"].as_str().unwrap();
    assert!(python.contains(".alfred/python/analyse"), "l’interpréteur de l’environnement du module : {python}");

    // Le dossier de l’environnement n’est pas suivi par git.
    let ignore = desk.read(".gitignore").unwrap_or_default();
    assert!(ignore.contains(".alfred/"), "{ignore}");

    // Une déclaration fautive est signalée dans la vue de l’espace, sans casser le module.
    desk.write("modules/analyse/module.json", &MANIFEST.replace("\"requirements\"", "\"requirement\""));
    let snapshot = desk.snapshot().await.to_string();
    assert!(snapshot.contains("Champ inconnu dans `python`"), "{snapshot}");
    desk.write("modules/analyse/module.json", MANIFEST);

    // Un paquet effacé à la main : l’appel échoue et le dit, le suivant réinstalle et réussit.
    let env = std::path::Path::new(python).ancestors().nth(2).unwrap();
    let site = std::fs::read_dir(env.join("lib"))
        .map(|mut found| found.next().unwrap().unwrap().path())
        .unwrap_or_else(|_| env.join("Lib"))
        .join("site-packages");
    std::fs::remove_file(site.join("six.py")).unwrap();
    let error = call().await.unwrap_err();
    assert!(error.contains("est abîmé"), "{error}");
    assert_eq!(call().await.unwrap()["six"], json!("1.16.0"));
}
