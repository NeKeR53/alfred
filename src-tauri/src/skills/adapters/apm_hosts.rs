//! L’hébergeur d’un dépôt privé, joint avec un jeton.

use std::time::Duration;

pub(in crate::skills) enum Unreached {
    Client(reqwest::Error),
    Service(reqwest::Error),
}

/// Demande à l’hébergeur qui porte ce jeton, et rend le code HTTP de sa réponse.
pub(in crate::skills) async fn who(host: &str, token: &str) -> Result<reqwest::StatusCode, Unreached> {
    let client = reqwest::Client::builder().timeout(Duration::from_secs(15)).user_agent("Alfred").build().map_err(Unreached::Client)?;
    let request = match host {
        "github" => client.get("https://api.github.com/user").bearer_auth(token),
        "gitlab" => client.get("https://gitlab.com/api/v4/user").header("PRIVATE-TOKEN", token),
        // Azure DevOps : le profil de l’utilisateur, en authentification simple (nom vide, jeton).
        _ => client.get("https://app.vssps.visualstudio.com/_apis/profile/profiles/me?api-version=7.1").basic_auth("", Some(token)),
    };
    Ok(request.send().await.map_err(Unreached::Service)?.status())
}
