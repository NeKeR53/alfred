//! Les processus lancés avec l’exécutable d’Alfred dont plus personne ne lit la sortie : la CLI `alfred` d’un agent
//! (`alfred … 2>&1 | head -1`), un calcul encore en cours quand Alfred se ferme. Ils se terminent avec leur code, sans
//! panique : en release, elle ferme le processus par SIGABRT et macOS annonce qu’Alfred a quitté inopinément.

use std::process::{Command, Stdio};

/// Une sortie dont le lecteur est déjà parti.
fn closed() -> Stdio {
    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader);
    writer.into()
}

fn alfred(args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_alfred"));
    command.args(args).env_remove("ALFRED_SDK_URL").env_remove("ALFRED_SDK_TOKEN").stdin(Stdio::null()).stdout(closed()).stderr(closed());
    command
}

/// Plantage du 2026-12-22 à 03:04.
#[test]
fn the_agents_cli_ends_without_a_panic() {
    // Hors d’une conversation.
    assert_eq!(alfred(&["--alfred-cli", "help"]).status().unwrap().code(), Some(2));
    // Une réponse, puis un refus : `print_result` ne peut écrire ni l’une ni son erreur.
    for (reply, code) in [(r#"{"ok":"bonjour"}"#, 1), (r#"{"error":{"message":"non","detail":{"a":1}}}"#, 1)] {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", server.local_addr().unwrap());
        let answering = std::thread::spawn(move || {
            use std::io::{Read, Write};
            let (mut socket, _) = server.accept().unwrap();
            let mut request = Vec::new();
            let mut buffer = [0; 1024];
            // `{"argv":["help"],…}` : la demande finit avec son corps JSON.
            while !request.ends_with(b"}") {
                let read = socket.read(&mut buffer).unwrap();
                request.extend_from_slice(&buffer[..read]);
            }
            write!(socket, "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}", reply.len()).unwrap();
        });
        let ended = alfred(&["--alfred-cli", "help"]).env("ALFRED_SDK_URL", url).env("ALFRED_SDK_TOKEN", "jeton").status().unwrap();
        answering.join().unwrap();
        assert_eq!(ended.code(), Some(code), "{reply}");
    }
}

/// Un calcul finit alors qu’Alfred est déjà fermé : le processus s’arrête, sans panique.
#[test]
fn a_reader_ends_without_a_panic_when_alfred_is_gone() {
    // Un PDF illisible, puis un modèle absent.
    assert_eq!(alfred(&["--alfred-extraire-pdf"]).status().unwrap().code(), Some(1));
    assert_eq!(alfred(&["--ocr-worker", "absent", "absent"]).status().unwrap().code(), Some(1));
}
