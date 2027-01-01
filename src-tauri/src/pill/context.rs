//! Ce que l’agent apprend avec un message de la pastille.

use serde_json::{json, Value};

use super::{subject, SHORT_REPLY};

/// Ce que l’agent apprend d’un message dit dans la pastille.
pub(super) fn pill_context() -> Value {
    json!({
        "title": "Pastille",
        "text": format!(
            "Message dit dans la pastille d’Alfred, près de l’heure, sur l’écran de l’utilisateur. Réponds en une phrase courte ({SHORT_REPLY} caractères au plus), lisible d’un coup d’œil. Exception : l’utilisateur demande un contenu. Un mail, un ticket, un agenda, un document, ou ce qu’il demande de montrer : `ask_user` avec un élément et son `show` par contenu, qui s’ouvrent au centre de l’écran ; `together` s’ils se lisent ensemble. Des photos, des diapositives, plus de 3 contenus : un élément par photo ou par page, montrés en présentation. Une liste ou un résumé à lire vite : donne-le en entier, sans renvoyer à une conversation, la pastille le fait défiler. Pour une question ou un choix : `alfred ask_user`. Une question s’affiche aussitôt devant lui : elle a toujours ses choix, ou finit par « ? ». Pas de question de politesse (« Autre chose ? », « Ça vous va ? ») : une réponse dont la dernière phrase finit par « ? » devient une question à laquelle il doit répondre. Pour montrer un contenu préparé ou proposer une action chez un service (mail, ticket, message) : `ask_user` avec `show`, son `action` et le `run` qui la fait, qu’Alfred lance dès l’accord ; sans `run`, attends l’accord. Un geste à l’écran (diapo, pause, ouvrir, fermer, voix, écoute) : `alfred screen <action>` d’abord, sans enquête, puis une phrase courte au plus. {}",
            subject::INSTRUCTION
        ),
    })
}
