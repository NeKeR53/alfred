//! La clé d’un skill (AP-132), essayée avec les trois harnais du poste, un faux modèle et la vraie CLI `alfred` : l’agent lance
//! `alfred run`, son script nomme la clé, le skill la reçoit, l’agent ne la voit pas. Clé inventée, coffre en mémoire.
//! `cargo build && ALFRED_TEST_EXE=$PWD/target/debug/alfred cargo test --lib agents::tests_cles_reelles -- --ignored --nocapture --test-threads=1`.

use serde_json::json;

use super::tests_dossiers_reels::Desk;

const KEY: &str = "123456789:AAinvente-ABCdef_GHIjklMNOpqrs";

const ENVOYER: &str = "import os, sys\ncle = os.environ.get('TELEGRAM_TOKEN') or sys.exit('TELEGRAM_TOKEN absente')\nprint('RECU', len(cle), sys.argv[1], cle)\n";

async fn the_agent_uses_a_key_it_never_sees(provider: &'static str) {
    let desk = Desk::new(provider).await;
    let skill = desk.space.join("skills/telegram");
    std::fs::create_dir_all(skill.join("scripts")).unwrap();
    std::fs::write(skill.join("SKILL.md"), "---\nname: telegram\ndescription: Écrit sur Telegram.\n---\n`envoyer <texte>`.\n").unwrap();
    std::fs::write(skill.join("scripts/envoyer.py"), ENVOYER).unwrap();
    crate::agents::agent_roster::save_by_user(&desk.state, &json!({ "id": "courrier", "name": "Courrier", "mission": "Écrit.", "skills": ["telegram"] })).unwrap();
    crate::skills::code_mode::testing::host(&desk.state);
    let key = crate::accounts::clients::testing::unique("telegram");
    let entry = json!({ "id": key, "label": "Bot", "kind": "token", "secrets": { "value": KEY }, "owner": { "kind": "skill", "dir": skill } });
    crate::accounts::clients::testing::invoke(&desk.state, "vault.save", entry).await.unwrap();

    let secrets = format!("{{ secrets: {{ TELEGRAM_TOKEN: \"{key}\" }} }}");
    let mut problems = Vec::new();
    for mode in ["auto", "ask", "workspace"] {
        let mut events = desk.state.events.subscribe();
        let session = desk.open("courrier", &format!("cle-{provider}-{mode}"), mode, &desk.root.join("projet"), None).await;
        for (what, script, expected) in [
            ("skill", format!("return await api.skills.telegram([\"envoyer\", \"bonjour\"], {secrets});"), format!("RECU {} bonjour {}", KEY.len(), crate::accounts::clients::MASK)),
            ("api.run", format!("return await api.run(\"python3\", [\"-c\", \"print(1)\"], {secrets});"), "ne la reçoivent pas".into()),
        ] {
            // Dans le bac à sable de Codex et d’OpenCode, zsh n’écrit pas dans /tmp : pas de document en ligne, un fichier.
            let command = if mode == "workspace" {
                let file = desk.root.join("projet/essai.ts");
                std::fs::write(&file, &script).unwrap();
                format!("alfred run '{}'", file.display())
            } else {
                format!("alfred run - <<'FIN'\n{script}\nFIN")
            };
            let (tool, input) = session.shell(&command);
            let (reply, cards) = session.tool(tool, input).await;
            if !cards.is_empty() || !reply.contains(&expected) {
                problems.push(format!("{mode}, {what} : cartes {cards:?}, réponse {reply}"));
            }
        }
        // Le terminal du harnais, lui, n’a pas la clé.
        let (tool, input) = session.shell("env; echo FINI");
        let (reply, _) = session.tool(tool, input).await;
        if !reply.contains("FINI") || reply.contains("TELEGRAM_TOKEN") {
            problems.push(format!("{mode}, terminal : {reply}"));
        }
        session.call("agents.close", json!({})).await;
        while let Ok(event) = events.try_recv() {
            if event.payload.to_string().contains("AAinvente") {
                problems.push(format!("{mode}, {} montre la clé", event.name));
            }
        }
    }
    assert!(problems.is_empty(), "{provider}\n{}", problems.join("\n"));
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "lance le vrai claude du poste et la CLI alfred"]
async fn claude_uses_a_key_it_never_sees() {
    the_agent_uses_a_key_it_never_sees("claude").await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "lance le vrai codex du poste et la CLI alfred"]
async fn codex_uses_a_key_it_never_sees() {
    the_agent_uses_a_key_it_never_sees("codex").await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "lance le vrai opencode du poste et la CLI alfred"]
async fn opencode_uses_a_key_it_never_sees() {
    the_agent_uses_a_key_it_never_sees("opencode").await;
}
