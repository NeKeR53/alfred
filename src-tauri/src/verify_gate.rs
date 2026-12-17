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

use crate::error::{arg, opt_arg, AppResult};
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

/// Une page de l’espace, telle que la vérification la suit.
#[derive(Clone)]
struct PageRef {
    module: String,
    key: String,
    reference: String,
}

/// L’état du code d’un espace à un instant : empreinte de chaque module et du fichier de chaque page.
#[derive(Clone)]
struct Code {
    modules: HashMap<String, String>,
    pages: HashMap<String, String>,
    list: Vec<PageRef>,
}

#[cfg(test)]
thread_local! {
    /// Parcours complets faits sur ce fil : les tests comptent ceux que le début d’un tour s’épargne.
    static CAPTURES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Relevé complet du code : un seul parcours des modules et des pages.
fn capture(space: &Space) -> Option<Code> {
    #[cfg(test)]
    CAPTURES.with(|count| count.set(count.get() + 1));
    let snapshot = space.snapshot().ok()?;
    let found = pages(&snapshot);
    let list = found
        .iter()
        .map(|page| PageRef { module: page.module.clone(), key: page_key(page), reference: page.reference.clone() })
        .collect();
    let pages = found.into_iter().map(|page| (page_key(page), page_print(space, page))).collect();
    Some(Code { modules: module_prints(space), pages, list })
}

/// État du code relevé à la fin du dernier tour de chaque conversation (`end`) : le début du tour suivant le reprend
/// au lieu de reparcourir les modules, comme la photo git de départ reprend celle de fin (T3 Code fait de même). Une
/// modification faite à la main entre deux messages compte donc dans le tour suivant.
struct Ready {
    space: String,
    /// Tour dont la fin a été relevée : seul le tour qui le suit reprend ce relevé.
    turn: String,
    code: Code,
}

fn ready() -> &'static Mutex<HashMap<String, Ready>> {
    static READY: OnceLock<Mutex<HashMap<String, Ready>>> = OnceLock::new();
    READY.get_or_init(Default::default)
}

/// Fin d’un tour : relève l’état du code, que le message suivant reprendra au lieu de reparcourir l’espace.
pub fn end(space: &Space, conversation: &str, turn: &str) {
    let Some(code) = capture(space) else { return };
    remember(space, conversation, turn, code);
}

fn remember(space: &Space, conversation: &str, turn: &str, code: Code) {
    if let Ok(mut ready) = ready().lock() {
        let space = space.root.to_string_lossy().into_owned();
        ready.insert(conversation.to_string(), Ready { space, turn: turn.to_string(), code });
    }
}

/// Début d’un tour : l’état du code, pour savoir à la fin ce que le tour a changé. La relance envoyée par la coquille
/// ne le remet pas à zéro. `previous` : le tour précédent de la conversation ; son relevé de fin sert de départ, sinon
/// le code est relevé maintenant (un seul parcours).
pub fn begin(space: &Space, conversation: &str, previous: Option<&str>) {
    let root = space.root.to_string_lossy().into_owned();
    // La relance de la coquille garde l’état du tour de l’utilisateur : rien à relever.
    if let Ok(mut turns) = turns().lock() {
        if let Some(turn) = turns.get_mut(conversation).filter(|turn| turn.space == root && turn.follow_up) {
            turn.follow_up = false;
            return;
        }
    }
    let kept = ready().lock().ok().and_then(|mut ready| ready.remove(conversation)).filter(|ready| {
        ready.space == root && previous.is_some_and(|previous| previous == ready.turn)
    });
    let Some(code) = kept.map(|ready| ready.code).or_else(|| capture(space)) else { return };
    let verified = verified().lock().map(|verified| verified.clone()).unwrap_or_default();
    let Ok(mut turns) = turns().lock() else { return };
    // Pages encore à vérifier d’une demande précédente : un message mis en file pendant le travail, ou la réponse à
    // une question finale, ouvre un nouveau tour avant la relance. L’état de départ est gardé, pour que la fin de ce
    // tour exige toujours leur `verify`.
    if let Some(turn) = turns.get_mut(conversation).filter(|turn| turn.space == root) {
        let print = |page: &PageRef| code.pages.get(&page.key).cloned().unwrap_or_default();
        if turn.follow_up || !pending_in(turn, &root, &code.list, &code.modules, print, &verified).is_empty() {
            if !turn.follow_up {
                turn.relances = 0;
            }
            turn.follow_up = false;
            return;
        }
    }
    turns.insert(conversation.to_string(), Turn { space: root, modules: code.modules, pages: code.pages, relances: 0, follow_up: false });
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
    let found = pages(&snapshot);
    let list: Vec<PageRef> = found
        .iter()
        .map(|page| PageRef { module: page.module.clone(), key: page_key(page), reference: page.reference.clone() })
        .collect();
    let files: HashMap<String, &ResolvedPage> = found.iter().map(|page| (page_key(page), *page)).collect();
    let now = module_prints(space);
    let verified = verified().lock().map(|verified| verified.clone()).unwrap_or_default();
    // Seules les pages des modules changés sont relues.
    let print = |page: &PageRef| files.get(&page.key).map(|found| page_print(space, found)).unwrap_or_default();
    pending_in(turn, &root, &list, &now, print, &verified)
}

/// Pages en attente de `verify` pour l’état `now` du code, par rapport au début du tour `turn`.
fn pending_in(
    turn: &Turn,
    root: &str,
    list: &[PageRef],
    now: &HashMap<String, String>,
    print: impl Fn(&PageRef) -> String,
    verified: &HashMap<String, (String, bool)>,
) -> Vec<Pending> {
    let state = |reference: &str, module: &str| -> Option<bool> {
        let (print, ok) = verified.get(&format!("{root}::{reference}"))?;
        (Some(print) == now.get(module)).then_some(*ok)
    };
    let mut found = Vec::new();
    let mut by_module: HashMap<&str, Vec<&PageRef>> = HashMap::new();
    for page in list {
        by_module.entry(page.module.as_str()).or_default().push(page);
    }
    let mut modules: Vec<&&str> = by_module.keys().collect();
    modules.sort();
    for module in modules {
        if turn.modules.get(*module) == now.get(*module) {
            continue;
        }
        let list = &by_module[*module];
        let changed: Vec<&&PageRef> =
            list.iter().filter(|page| turn.pages.get(&page.key) != Some(&print(page))).collect();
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

/// L’interface appelle `begin` quand l’utilisateur envoie un message à l’agent, `end` quand un tour s’arrête, et `gate`
/// quand il se termine. Parcours des modules et écriture du fichier : hors des fils d’exécution.
pub async fn handle(state: &std::sync::Arc<AppState>, command: &str, args: &Value) -> Option<AppResult<Value>> {
    if !matches!(command, "agents.verifyGate.begin" | "agents.verifyGate.end" | "agents.verifyGate.gate") {
        return None;
    }
    let run = || -> AppResult<Value> {
        let conversation: String = arg(args, "conversation")?;
        let space = state.space()?;
        let file = state.data_dir.join("verify-gate.json");
        Ok(match command {
            "agents.verifyGate.gate" => {
                let text = gate(&space, &conversation);
                save(&file);
                json!({ "text": text })
            }
            // Relevé gardé en mémoire seulement : rien à écrire.
            "agents.verifyGate.end" => {
                end(&space, &conversation, &arg::<String>(args, "turn")?);
                Value::Null
            }
            _ => {
                begin(&space, &conversation, opt_arg::<String>(args, "previous")?.as_deref());
                save(&file);
                Value::Null
            }
        })
    };
    Some(crate::blocking::run(|| {
        restore(&state.data_dir.join("verify-gate.json"));
        run()
    }))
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
        crate::best_effort::write(file, bytes);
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
        begin(&space, "c1", None);
        assert_eq!(gate(&space, "c1"), None);

        // Un tour qui modifie la page sans `verify` : relancé, avec la commande.
        begin(&space, "c1", None);
        write_page(&space, module, page, "export default function A() { return 1; }\n");
        let text = gate(&space, "c1").expect("relance");
        assert!(text.contains(&format!("`alfred verify {reference}`")) && text.contains("Relance 1 sur 3"), "{text}");

        // La relance de la coquille ne remet pas le tour à zéro ; un `verify` en échec est dit comme tel.
        begin(&space, "c1", None);
        let print = crate::space::code_fingerprint(&space.module_dir(module));
        record(&space, &reference, &print, false);
        let text = gate(&space, "c1").expect("relance");
        assert!(text.contains("n’a pas rendu « Vérifié »") && text.contains("Relance 2 sur 3"), "{text}");

        // « Vérifié » sur le code actuel : le tour se termine.
        begin(&space, "c1", None);
        record(&space, &reference, &print, true);
        assert_eq!(gate(&space, "c1"), None);

        // Le code change encore après le `verify` : il ne compte plus.
        write_page(&space, module, page, "export default function A() { return 2; }\n");
        assert!(gate(&space, "c1").is_some(), "verify sur un code plus ancien");

        // Trois relances au plus par demande : ensuite, le tour s’arrête.
        begin(&space, "c1", None);
        assert_eq!(gate(&space, "c1"), None);
        assert_eq!(pending(&space, "c1").len(), 1, "la page reste à vérifier : l’encart le dit");

        // Un nouveau message de l’utilisateur (file d’attente, réponse à une question) ne fait pas oublier la page :
        // la demande suivante la réclame encore, avec trois nouvelles relances.
        begin(&space, "c1", None);
        assert!(gate(&space, "c1").expect("relance").contains("Relance 1 sur 3"));
        begin(&space, "c1", None);
        record(&space, &reference, &crate::space::code_fingerprint(&space.module_dir(module)), true);
        assert_eq!(gate(&space, "c1"), None);
        // Tout est vérifié : la demande suivante repart de l’état du moment.
        begin(&space, "c1", None);
        assert_eq!(gate(&space, "c1"), None);
    }

    #[test]
    fn le_debut_d_un_tour_reprend_le_releve_de_fin_du_precedent_et_exige_toujours_verify() {
        let dir = tempfile::tempdir().unwrap();
        let space = Space::open_or_create(&dir.path().join("espace"), Some("Test")).unwrap();
        let placed = space.place_page("Devis", None, "", &crate::space::PlaceTarget::Menu { label: "Devis".into(), icon: None, color: None, hidden_by_default: false }, None).unwrap();
        let reference = placed.reference.clone();
        let (module, page) = reference.split_once('/').unwrap();
        write_page(&space, module, page, "export default function A() { return null; }\n");
        let kept = |conversation: &str| ready().lock().unwrap().contains_key(conversation);
        let captures = || CAPTURES.with(|count| count.get());

        // Premier message : un seul parcours des modules (il y en avait deux).
        begin(&space, "r1", None);
        assert_eq!(captures(), 1);
        assert_eq!(gate(&space, "r1"), None);

        // Le relevé de fin d’un autre tour (arrivé en retard) ne sert pas : le départ est relevé à nouveau.
        end(&space, "r1", "t1");
        assert_eq!(captures(), 2);
        begin(&space, "r1", Some("t0"));
        assert_eq!(captures(), 3);
        assert!(!kept("r1"), "un relevé ne sert qu’une fois");

        // Message suivant : le relevé de fin du tour précédent sert de départ, sans reparcourir les modules.
        end(&space, "r1", "t2");
        assert!(kept("r1"));
        begin(&space, "r1", Some("t2"));
        assert_eq!(captures(), 4, "aucun parcours de plus au début du tour");
        assert!(!kept("r1"));

        // Départ repris : une page que l’agent modifie exige toujours son `verify`, jusqu’à « Vérifié ».
        write_page(&space, module, page, "export default function A() { return 3; }\n");
        let text = gate(&space, "r1").expect("verify exigé");
        assert!(text.contains(&format!("`alfred verify {reference}`")), "{text}");
        record(&space, &reference, &crate::space::code_fingerprint(&space.module_dir(module)), true);
        assert_eq!(gate(&space, "r1"), None);
    }
}
