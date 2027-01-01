//! Un secret renvoyé en écho ne ressort pas.

use base64::Engine;
use crate::accounts::clients::*;

/// Un service qui renvoie la requête en écho, sous une forme transformée, ne livre pas le secret à la page.
#[test]
fn a_secret_echoed_in_another_form_is_still_masked() {
    let secret = "s3cr3t/+= é&x".to_string();
    let engine = &base64::engine::general_purpose::STANDARD;
    let echoes = [
        format!("valeur {secret}"),
        format!("q={}", url::form_urlencoded::byte_serialize(secret.as_bytes()).collect::<String>()),
        format!("{{\"a\":{}}}", serde_json::to_string(&secret).unwrap()),
        r#"{"a":"s3cr3t\/+= é&x"}"#.to_string(),
        format!("auth {}", engine.encode(&secret)),
    ];
    for echo in echoes {
        let masked = redact(&echo, std::slice::from_ref(&secret));
        assert!(masked.contains(MASK), "{echo} → {masked}");
        assert!(!masked.contains("s3cr3t"), "{echo} → {masked}");
    }
    assert!(RESERVED_HEADERS.contains(&"range"));
}
