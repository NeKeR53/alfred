//! Les questions que la pastille fabrique pour montrer un contenu.



use super::shown_file;









use super::question::{Item, Question, Show};




/// Début de l’identifiant d’un contenu annoncé : il ne se confond avec aucune question.
pub const PREFIX: &str = "content:";

/// Le texte ne se lit pas d’un coup d’œil : c’est un contenu.
pub fn is_long(text: &str) -> bool {
    let text = text.trim();
    text.contains('\n') || text.chars().count() > super::SHORT_REPLY
}

pub(super) fn announced(conversation: &str, agent: &str, title: &str, items: Vec<Item>, together: bool) -> Question {
    Question {
        id: format!("{PREFIX}{}", uuid::Uuid::new_v4().simple()),
        conversation: conversation.to_string(),
        agent: agent.to_string(),
        context: None,
        question: title.to_string(),
        subject: None,
        request: None,
        room: None,
        note: None,
        problem: None,
        items,
        together,
        choices: Vec::new(),
        actions: Vec::new(),
        sheet: None,
        done: None,
        approval: None,
        automation: None,
        passage: None,
        plan: None,
        own: None,
        from_reply: false,
        full: None,
        asked_at: super::now_ms(),
        turn: None,
    }
}

/// Une vidéo ou un son suivi depuis un lien (AP-179) : un contenu à lui, que son retour retire. `conversation` : où
/// partent les mots dits devant lui.
pub(super) fn of_clip(conversation: &str, agent: &str, path: &std::path::Path, start: Option<u32>) -> Question {
    let path = path.to_string_lossy().into_owned();
    let title = shown_file::name_of(&path).to_string();
    let show = Show {
        label: title.clone(),
        caption: None,
        fields: Vec::new(),
        body: String::new(),
        say: Vec::new(),
        voice: None,
        base: None,
        image: None,
        file: Some(shown_file::ShownFile { kind: shown_file::shown_as(&path), path, size: None }),
        start,
        end: None,
        mockup: None,
        marks: Vec::new(),
        sources: Vec::new(),
        action: None,
    };
    let item = Item { id: "1".into(), title: title.clone(), detail: None, status: None, show: Some(show) };
    announced(conversation, agent, &title, vec![item], false)
}

/// Des contenus réunis, à parcourir l’un après l’autre.
pub(super) fn of_items(conversation: &str, agent: &str, title: &str, mut items: Vec<Item>) -> Question {
    renumber(&mut items);
    announced(conversation, agent, title, items, false)
}

/// Chaque élément garde un identifiant à lui.
pub(super) fn renumber(items: &mut [Item]) {
    for (rank, item) in items.iter_mut().enumerate() {
        item.id = (rank + 1).to_string();
    }
}

/// Une question qui montre seulement : ce que la notification annonce.
pub(super) fn of_question(question: Question) -> Question {
    announced(&question.conversation, &question.agent, &question.question, question.items, question.together)
}

/// Un long texte, entier. `conversation` : où partent les mots dits devant lui.
pub fn of_text(conversation: &str, agent: &str, title: &str, text: &str) -> Question {
    let show = Show {
        label: title.to_string(),
        caption: None,
        fields: Vec::new(),
        body: text.trim().to_string(),
        say: Vec::new(),
        voice: None,
        base: None,
        image: None,
        file: None,
        start: None,
        end: None,
        mockup: None,
        marks: Vec::new(),
        sources: Vec::new(),
        action: None,
    };
    let item = Item { id: "1".into(), title: title.to_string(), detail: None, status: None, show: Some(show) };
    announced(conversation, agent, title, vec![item], false)
}
