//! `alfred verify` obligatoire : un tour qui a modifié une page ne se termine pas sans une vérification réussie.
//!
//! Pourquoi : les guides demandaient `verify`, mais l’agent ne le lançait presque jamais (« Non vérifié » sous ses
//! comptes rendus, signalé par Alexandre le 14 décembre 2026). Une règle écrite ne suffit pas : la coquille garde la
//! main. Au début de chaque tour de l’utilisateur, elle relève l’empreinte du code de chaque module et de chaque
//! fichier de page (`begin`). `verify` note, pour chaque page, l’empreinte du module qu’il a vérifiée et son issue
//! (`record`). À la fin du tour (`gate`), une page modifiée sans `verify` réussi sur son code actuel renvoie l’agent au
//! travail, avec la commande à lancer : la coquille envoie ce message à sa place, jusqu’à trois fois par demande. Après,
//! le tour s’arrête et l’encart « Non vérifié » reste, pour que l’utilisateur le voie.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Mutex, OnceLock};

use serde_json::{json, Value};

use crate::error::{arg, AppResult};
use crate::space::{ResolvedPage, Snapshot, Space};
use crate::state::AppState;

/// Relances au plus par demande de l’utilisateur : au-delà, l’agent n’y arrive pas, l’utilisateur doit le savoir.
pub const MAX_RELANCES: u8 = 3;

/// Ce qu’un tour a trouvé en commençant.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct Turn {
    space: String,
    /// Empreinte du code de chaque module (`code_fingerprint`).
    modules: HashMap<String, String>,
    /// Empreinte du fichier de chaque page (`module/page`) ; vide pour une page agent, sans fichier.
    pages: HashMap<String, String>,
    relances: u8,
    /// Le prochain tour est la relance envoyée par la coquille : il garde l’état du tour de l’utilisateur.
    follow_up: bool,
}

fn turns() -> &'static Mutex<HashMap<String, Turn>> {
    static TURNS: OnceLock<Mutex<HashMap<String, Turn>>> = OnceLock::new();
    TURNS.get_or_init(Default::default)
}

/// Dernier `verify` de chaque page (`espace::module/page`) : empreinte du module vérifiée, et si c’est « Vérifié ».
fn verified() -> &'static Mutex<HashMap<String, (String, bool)>> {
    static VERIFIED: OnceLock<Mutex<HashMap<String, (String, bool)>>> = OnceLock::new();
    VERIFIED.get_or_init(Default::default)
}

fn hash(bytes: &[u8]) -> String {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

/// Les pages de l’espace, une fois chacune (sans les copies par instance).
fn pages(snapshot: &Snapshot) -> Vec<&ResolvedPage> {
    let mut seen = BTreeSet::new();
    snapshot
        .sections
        .iter()
        .flat_map(|section| section.pages.iter())
        .flat_map(|page| std::iter::once(page).chain(page.panel.as_deref()))
        .chain(snapshot.settings_pages.iter())
        .chain(snapshot.conversation_views.iter())
        .filter(|page| page.instance.is_none() && seen.insert(format!("{}/{}", page.module, page.id)))
        .collect()
}

fn page_key(page: &ResolvedPage) -> String {
    format!("{}/{}", page.module, page.id)
}

fn page_print(space: &Space, page: &ResolvedPage) -> String {
    std::fs::read(space.page_file(&page.module, &page.id)).map(|bytes| hash(&bytes)).unwrap_or_default()
}

fn module_prints(space: &Space) -> HashMap<String, String> {
    space.module_ids().into_iter().map(|id| {
        let print = crate::space::code_fingerprint(&space.module_dir(&id));
        (id, print)
    }).collect()
}

/// Début d’un tour : l’état du code, pour savoir à la fin ce que le tour a changé. La relance envoyée par la coquille
/// ne le remet pas à zéro.
pub fn begin(space: &Space, conversation: &str) {
    let root = space.root.to_string_lossy().into_owned();
    // Pages encore à vérifier d’une demande précédente : un message mis en file pendant le travail, ou la réponse à
    // une question finale, ouvre un nouveau tour avant la relance. L’état de départ est gardé, pour que la fin de ce
    // tour exige toujours leur `verify`.
    let carried = !pending(space, conversation).is_empty();
    let Ok(mut turns) = turns().lock() else { return };
    if let Some(turn) = turns.get_mut(conversation).filter(|turn| turn.space == root && (turn.follow_up || carried)) {
        if !turn.follow_up {
            turn.relances = 0;
        }
        turn.follow_up = false;
        return;
    }
    let Ok(snapshot) = space.snapshot() else { return };
    let pages = pages(&snapshot).into_iter().map(|page| (page_key(page), page_print(space, page))).collect();
    turns.insert(conversation.to_string(), Turn { space: root, modules: module_prints(space), pages, relances: 0, follow_up: false });
}

/// Issue d’un `verify` sur une page : l’empreinte du code de son module à ce moment, et « Vérifié » ou non.
pub fn record(space: &Space, reference: &str, module_print: &str, ok: bool) {
    let reference = reference.split('@').next().unwrap_or(reference);
    if let Ok(mut verified) = verified().lock() {
        verified.insert(format!("{}::{reference}", space.root.to_string_lossy()), (module_print.to_string(), ok));
    }
}

/// Une page que le tour a modifiée et qui attend son `verify`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pending {
    pub reference: String,
    /// `verify` a tourné sur ce code sans rendre « Vérifié ».
    pub failed: bool,
}

/// Pages modifiées depuis le début du tour sans `verify` réussi sur leur code actuel. Une page dont le fichier a
/// changé (ou une nouvelle page) attend le sien ; un module changé ailleurs (fonction, `lib/`, `module.json`) attend
/// celui d’une de ses pages au moins.
pub fn pending(space: &Space, conversation: &str) -> Vec<Pending> {
    let root = space.root.to_string_lossy().into_owned();
    let Ok(turns) = turns().lock() else { return Vec::new() };
    let Some(turn) = turns.get(conversation).filter(|turn| turn.space == root) else { return Vec::new() };
    let Ok(snapshot) = space.snapshot() else { return Vec::new() };
    let now = module_prints(space);
    let verified = verified().lock().map(|verified| verified.clone()).unwrap_or_default();
    let state = |reference: &str, module: &str| -> Option<bool> {
        let (print, ok) = verified.get(&format!("{root}::{reference}"))?;
        (Some(print) == now.get(module)).then_some(*ok)
    };
    let mut found = Vec::new();
    let mut by_module: HashMap<&str, Vec<&ResolvedPage>> = HashMap::new();
    for page in pages(&snapshot) {
        by_module.entry(page.module.as_str()).or_default().push(page);
    }
    let mut modules: Vec<&&str> = by_module.keys().collect();
    modules.sort();
    for module in modules {
        if turn.modules.get(*module) == now.get(*module) {
            continue;
        }
        let list = &by_module[*module];
        let changed: Vec<&&ResolvedPage> =
            list.iter().filter(|page| turn.pages.get(&page_key(page)) != Some(&page_print(space, page))).collect();
        if changed.is_empty() {
            // Le module a changé hors de ses pages : une page vérifiée sur ce code suffit.
            if list.iter().any(|page| state(&page.reference, module) == Some(true)) {
                continue;
            }
            let page = list[0];
            found.push(Pending { reference: page.reference.clone(), failed: state(&page.reference, module) == Some(false) });
            continue;
        }
        for page in changed {
            match state(&page.reference, module) {
                Some(true) => {}
                other => found.push(Pending { reference: page.reference.clone(), failed: other == Some(false) }),
            }
        }
    }
    found
}

/// Fin d’un tour : le message que la coquille envoie à l’agent quand une page modifiée n’est pas vérifiée, ou rien.
/// Trois relances au plus par demande ; ensuite le tour s’arrête et l’encart « Non vérifié » le dit.
pub fn gate(space: &Space, conversation: &str) -> Option<String> {
    let pending = pending(space, conversation);
    if pending.is_empty() {
        return None;
    }
    let mut turns = turns().lock().ok()?;
    let turn = turns.get_mut(conversation)?;
    if turn.relances >= MAX_RELANCES {
        return None;
    }
    turn.relances += 1;
    turn.follow_up = true;
    let never: Vec<&str> = pending.iter().filter(|item| !item.failed).map(|item| item.reference.as_str()).collect();
    let failed: Vec<&str> = pending.iter().filter(|item| item.failed).map(|item| item.reference.as_str()).collect();
    let mut text = String::from("Vérification obligatoire (message d’Alfred, pas de l’utilisateur). Une page modifiée n’est terminée qu’après un `alfred verify` qui rend « Vérifié » sur son code actuel.");
    if !never.is_empty() {
        text.push_str(&format!(" Sans `verify` sur leur code actuel : {}.", never.iter().map(|page| format!("`{page}`")).collect::<Vec<_>>().join(", ")));
    }
    if !failed.is_empty() {
        text.push_str(&format!(" `verify` n’a pas rendu « Vérifié » : {}.", failed.iter().map(|page| format!("`{page}`")).collect::<Vec<_>>().join(", ")));
    }
    let first = pending[0].reference.as_str();
    text.push_str(&format!(
        " Lance maintenant `alfred verify {first}` (puis chaque autre page citée), corrige ce qu’il signale, regarde la capture et renvoie ton auto-revue par `--review`, jusqu’à « Vérifié ». Puis refais ton compte rendu en citant `report`. Relance {} sur {MAX_RELANCES} : si une page ne peut pas être vérifiée, dis pourquoi dans ton compte rendu, avec « Non vérifié : … ».",
        turn.relances
    ));
    Some(text)
}

/// L’interface appelle `begin` quand l’utilisateur envoie un message à l’agent, et `gate` quand le tour se termine.
pub async fn handle(state: &std::sync::Arc<AppState>, command: &str, args: &Value) -> Option<AppResult<Value>> {
    let run = |gate_it: bool| -> AppResult<Value> {
        let conversation: String = arg(args, "conversation")?;
        let space = state.space()?;
        if gate_it {
            return Ok(json!({ "text": gate(&space, &conversation) }));
        }
        begin(&space, &conversation);
        Ok(Value::Null)
    };
    let gate_it = match command {
        "agents.verifyGate.begin" => false,
        "agents.verifyGate.gate" => true,
        _ => return None,
    };
    let file = state.data_dir.join("verify-gate.json");
    restore(&file);
    let result = run(gate_it);
    save(&file);
    Some(result)
}

/// Ce que la vérification obligatoire attend survit à un redémarrage d’Alfred (`pnpm tauri dev` relance le binaire à
/// chaque modification) : sinon une page modifiée juste avant serait oubliée.
#[derive(serde::Serialize, serde::Deserialize, Default)]
struct Stored {
    turns: HashMap<String, Turn>,
    verified: HashMap<String, (String, bool)>,
}

fn restore(file: &std::path::Path) {
    static DONE: OnceLock<()> = OnceLock::new();
    DONE.get_or_init(|| {
        let Some(stored) = std::fs::read(file).ok().and_then(|bytes| serde_json::from_slice::<Stored>(&bytes).ok()) else { return };
        if let Ok(mut turns) = turns().lock() {
            for (id, turn) in stored.turns {
                turns.entry(id).or_insert(turn);
            }
        }
        if let Ok(mut verified) = verified().lock() {
            for (key, value) in stored.verified {
                verified.entry(key).or_insert(value);
            }
        }
    });
}

fn save(file: &std::path::Path) {
    let stored = Stored {
        turns: turns().lock().map(|turns| turns.clone()).unwrap_or_default(),
        verified: verified().lock().map(|verified| verified.clone()).unwrap_or_default(),
    };
    if let Ok(bytes) = serde_json::to_vec(&stored) {
        let _ = std::fs::write(file, bytes);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_page(space: &Space, module: &str, page: &str, code: &str) {
        let file = space.page_file(module, page);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, code).unwrap();
    }

    #[test]
    fn une_page_modifiee_sans_verify_reussi_renvoie_l_agent_au_travail() {
        let dir = tempfile::tempdir().unwrap();
        let space = Space::open_or_create(&dir.path().join("espace"), Some("Test")).unwrap();
        let placed = space.place_page("Factures", None, "", &crate::space::PlaceTarget::Menu { label: "Factures".into(), icon: None, color: None, hidden_by_default: false }, None).unwrap();
        let reference = placed.reference.clone();
        let (module, page) = reference.split_once('/').unwrap();
        write_page(&space, module, page, "export default function A() { return null; }\n");

        // Un tour qui ne change rien se termine.
        begin(&space, "c1");
        assert_eq!(gate(&space, "c1"), None);

        // Un tour qui modifie la page sans `verify` : relancé, avec la commande.
        begin(&space, "c1");
        write_page(&space, module, page, "export default function A() { return 1; }\n");
        let text = gate(&space, "c1").expect("relance");
        assert!(text.contains(&format!("`alfred verify {reference}`")) && text.contains("Relance 1 sur 3"), "{text}");

        // La relance de la coquille ne remet pas le tour à zéro ; un `verify` en échec est dit comme tel.
        begin(&space, "c1");
        let print = crate::space::code_fingerprint(&space.module_dir(module));
        record(&space, &reference, &print, false);
        let text = gate(&space, "c1").expect("relance");
        assert!(text.contains("n’a pas rendu « Vérifié »") && text.contains("Relance 2 sur 3"), "{text}");

        // « Vérifié » sur le code actuel : le tour se termine.
        begin(&space, "c1");
        record(&space, &reference, &print, true);
        assert_eq!(gate(&space, "c1"), None);

        // Le code change encore après le `verify` : il ne compte plus.
        write_page(&space, module, page, "export default function A() { return 2; }\n");
        assert!(gate(&space, "c1").is_some(), "verify sur un code plus ancien");

        // Trois relances au plus par demande : ensuite, le tour s’arrête.
        begin(&space, "c1");
        assert_eq!(gate(&space, "c1"), None);
        assert_eq!(pending(&space, "c1").len(), 1, "la page reste à vérifier : l’encart le dit");

        // Un nouveau message de l’utilisateur (file d’attente, réponse à une question) ne fait pas oublier la page :
        // la demande suivante la réclame encore, avec trois nouvelles relances.
        begin(&space, "c1");
        assert!(gate(&space, "c1").expect("relance").contains("Relance 1 sur 3"));
        begin(&space, "c1");
        record(&space, &reference, &crate::space::code_fingerprint(&space.module_dir(module)), true);
        assert_eq!(gate(&space, "c1"), None);
        // Tout est vérifié : la demande suivante repart de l’état du moment.
        begin(&space, "c1");
        assert_eq!(gate(&space, "c1"), None);
    }
}
