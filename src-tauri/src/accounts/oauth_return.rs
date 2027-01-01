//! Le retour du navigateur après une connexion : les jetons sont pris, le compte testé, la page rendue.

use std::collections::HashMap;
use std::sync::Arc;

use axum::http::StatusCode;
use serde_json::json;

use crate::accounts::{clients, oauth};
use crate::kernel::state::AppState;

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&#39;")
}

/// La page montrée au navigateur à son retour.
pub(super) struct Page {
    pub(super) status: StatusCode,
    pub(super) html: String,
}

fn page(status: StatusCode, title: &str, message: &str) -> Page {
    let html = format!(
        r#"<!doctype html>
<html lang="{lang}">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title} · Alfred</title>
<style>
  body {{ margin: 0; min-height: 100vh; display: grid; place-items: center; font: 15px/1.5 system-ui, sans-serif; background: #faf9f6; color: #26251f; }}
  main {{ max-width: 440px; padding: 32px; }}
  h1 {{ margin: 0 0 8px; font-size: 20px; }}
  p {{ margin: 0; color: #6b695f; }}
  @media (prefers-color-scheme: dark) {{ body {{ background: #1c1b18; color: #ecebe6; }} p {{ color: #a3a196; }} }}
</style>
</head>
<body><main><h1>{title}</h1><p>{message}</p></main></body>
</html>"#,
        lang = crate::kernel::i18n::locale(),
        title = escape(&crate::kernel::i18n::tr(title)),
        message = escape(&crate::kernel::i18n::translate(message)),
    );
    Page { status, html }
}

/// `GET /oauth/callback` : retour du navigateur après la connexion. Le paramètre `state`, aléatoire et à usage
/// unique, est la seule preuve que ce retour répond à une demande d’Alfred.
pub(super) async fn finish(state: &Arc<AppState>, params: &HashMap<String, String>) -> Page {
    let flow = oauth::pending_flow(params);
    let Some(flow) = flow else {
        return page(
            StatusCode::BAD_REQUEST,
            crate::kernel::i18n::fr("Connexion impossible"),
            crate::kernel::i18n::fr("Cette demande de connexion est inconnue, déjà utilisée ou a expiré (10 minutes). Relancez la connexion depuis Alfred."),
        );
    };
    match oauth::exchange(&flow, params).await {
        Ok(()) => {
            state.emit("clients:changed", json!({ "client": flow.client, "instance": flow.instance, "connected": true }));
            // Le compte vient d’être connecté : on le teste aussitôt, pour qu’un module qui l’attend devienne prêt
            // sans un clic de plus.
            let (tested, client, instance) = (state.clone(), flow.client.clone(), flow.instance.clone());
            tokio::spawn(async move {
                let _ = clients::test_instance(&tested, &client, &instance).await;
            });
            page(
                StatusCode::OK,
                crate::kernel::i18n::fr("Connexion réussie"),
                &crate::kernel::i18n::fr(format!(
                    "Le client « {} » est connecté. Vous pouvez fermer cet onglet et revenir dans Alfred.",
                    flow.label
                )),
            )
        }
        Err(error) => {
            state.emit(
                "clients:changed",
                json!({ "client": flow.client, "instance": flow.instance, "connected": false, "error": crate::kernel::i18n::translate(&error.message) }),
            );
            page(StatusCode::BAD_REQUEST, crate::kernel::i18n::fr("Connexion impossible"), &error.message)
        }
    }
}
