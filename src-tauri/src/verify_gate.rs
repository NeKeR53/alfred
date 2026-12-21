//! `alfred verify` obligatoire : un tour qui a modifié une page ne se termine pas sans une vérification réussie.
//!
//! Pourquoi : les guides demandaient `verify`, mais l’agent ne le lançait presque jamais (« Non vérifié » sous ses
//! comptes rendus, signalé par Alexandre le 14 décembre 2026). Une règle écrite ne suffit pas : la coquille garde la
//! main. Au début de chaque tour de l’utilisateur, elle relève l’empreinte du code de chaque module et de chaque
//! fichier de page (`begin`). `verify` note, pour chaque page, l’empreinte du module qu’il a vérifiée et son issue
//! (`record`). À la fin du tour (`gate`), une page modifiée sans `verify` réussi sur son code actuel renvoie l’agent au
//! travail, avec la commande à lancer : la coquille envoie ce message à sa place, jusqu’à trois fois par demande. Après,
//! le tour s’arrête et l’encart « Non vérifié » reste, pour que l’utilisateur le voie.
//!
//! Pas de boucle (signalé par Alexandre le 21 décembre 2026 : 363 appels relus, 63 « Vérifié ») :
//! - la preuve d’une page tient tant que son fichier et le code commun du module ne changent pas ; retoucher une autre
//!   page ne l’annule plus (`page_code`) ;
//! - une capture impossible (fenêtre masquée) ne se répare pas dans le code : aucune relance (`Outcome::Blocked`) ;
//! - un échec déjà renvoyé à l’agent ne l’est pas une seconde fois sur le même code (`Turn::asked`) ;
//! - la page d’un délégué attend le `verify` du délégué, jamais celui de sa coordinatrice (`gate`).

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
    /// Pages en échec déjà renvoyées à l’agent, avec leur code à ce moment : un même échec ne repart pas.
    #[serde(default)]
    asked: HashMap<String, String>,
}

/// Issue du dernier `verify` d’une page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Outcome {
    Verified,
    Failed,
    /// Aucune capture possible : rien à corriger dans le code, le compte rendu le dit.
    Blocked,
}

fn turns() -> &'static Mutex<HashMap<String, Turn>> {
    static TURNS: OnceLock<Mutex<HashMap<String, Turn>>> = OnceLock::new();
    TURNS.get_or_init(Default::default)
}

/// Dernier `verify` de chaque page (`espace::module/page`) : code de la page vérifié (`page_code`), et son issue.
fn verified() -> &'static Mutex<HashMap<String, (String, Outcome)>> {
    static VERIFIED: OnceLock<Mutex<HashMap<String, (String, Outcome)>>> = OnceLock::new();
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

/// Empreinte de ce qu’un `verify` prouve pour une page : tout le code de son module (fonctions, `lib/`, `module.json`,
/// migrations), sauf le fichier des autres pages déclarées.
fn code_among(space: &Space, module: &str, key: &str, list: &[PageRef]) -> String {
    let others: Vec<std::path::PathBuf> = list
        .iter()
        .filter(|page| page.module == module && page.key != key)
        .filter_map(|page| Some(space.page_file(module, page.key.split_once('/')?.1)))
        .collect();
    crate::space::code_fingerprint_without(&space.module_dir(module), &others)
}

/// Le même relevé pour `verify`, qui connaît la page mais pas la liste.
pub fn page_code(space: &Space, snapshot: &Snapshot, page: &ResolvedPage) -> String {
    code_among(space, &page.module, &page_key(page), &refs(&pages(snapshot)))
}

fn refs(found: &[&ResolvedPage]) -> Vec<PageRef> {
    found
        .iter()
        .map(|page| PageRef { module: page.module.clone(), key: page_key(page), reference: page.reference.clone() })
        .collect()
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
    let list = refs(&found);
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
        let now = |page: &PageRef| code_among(space, &page.module, &page.key, &code.list);
        if turn.follow_up || !pending_in(turn, &root, &code.list, &code.modules, print, now, &verified).is_empty() {
            if !turn.follow_up {
                turn.relances = 0;
            }
            turn.follow_up = false;
            return;
        }
    }
    turns.insert(conversation.to_string(), Turn { space: root, modules: code.modules, pages: code.pages, relances: 0, follow_up: false, asked: HashMap::new() });
}

/// Issue d’un `verify` sur une page, avec son code à ce moment (`page_code`).
pub fn record(space: &Space, reference: &str, code: &str, outcome: Outcome) {
    let reference = reference.split('@').next().unwrap_or(reference);
    if let Ok(mut verified) = verified().lock() {
        verified.insert(format!("{}::{reference}", space.root.to_string_lossy()), (code.to_string(), outcome));
    }
}

/// Une page que le tour a modifiée et qui attend son `verify`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pending {
    pub reference: String,
    /// `verify` a tourné sur ce code sans rendre « Vérifié ».
    pub failed: bool,
    /// Aucune capture n’a pu être prise sur ce code.
    pub blocked: bool,
    code: String,
}

/// Pages modifiées depuis le début du tour sans `verify` réussi sur leur code actuel. Une page dont le fichier a
/// changé (ou une nouvelle page) attend le sien ; un module changé ailleurs (fonction, `lib/`, `module.json`) attend
/// celui d’une de ses pages au moins.
///
/// Les pages que `is_delegate` (une conversation à qui celle-ci a confié une tâche) attend encore ne comptent pas ici.
pub fn pending(space: &Space, conversation: &str, is_delegate: impl Fn(&str) -> bool) -> Vec<Pending> {
    let root = space.root.to_string_lossy().into_owned();
    let (turn, others) = {
        let Ok(turns) = turns().lock() else { return Vec::new() };
        let Some(turn) = turns.get(conversation).filter(|turn| turn.space == root).cloned() else { return Vec::new() };
        let others: Vec<(String, Turn)> = turns
            .iter()
            .filter(|(id, other)| *id != conversation && other.space == root)
            .map(|(id, other)| (id.clone(), other.clone()))
            .collect();
        (turn, others)
    };
    let Ok(snapshot) = space.snapshot() else { return Vec::new() };
    let found = pages(&snapshot);
    let list = refs(&found);
    let files: HashMap<String, &ResolvedPage> = found.iter().map(|page| (page_key(page), *page)).collect();
    let now = module_prints(space);
    let verified = verified().lock().map(|verified| verified.clone()).unwrap_or_default();
    // Seules les pages des modules changés sont relues.
    let print = |page: &PageRef| files.get(&page.key).map(|found| page_print(space, found)).unwrap_or_default();
    let code = |page: &PageRef| code_among(space, &page.module, &page.key, &list);
    let mut mine = pending_in(&turn, &root, &list, &now, print, code, &verified);
    if mine.is_empty() {
        return mine;
    }
    for (_, delegate) in others.iter().filter(|(id, _)| is_delegate(id)) {
        let theirs = pending_in(delegate, &root, &list, &now, print, code, &verified);
        mine.retain(|page| !theirs.iter().any(|item| item.reference == page.reference));
    }
    mine
}

/// Pages en attente de `verify` pour l’état `now` du code, par rapport au début du tour `turn`.
fn pending_in(
    turn: &Turn,
    root: &str,
    list: &[PageRef],
    now: &HashMap<String, String>,
    print: impl Fn(&PageRef) -> String,
    code: impl Fn(&PageRef) -> String,
    verified: &HashMap<String, (String, Outcome)>,
) -> Vec<Pending> {
    // `None` : prouvée sur son code actuel.
    let waiting = |page: &PageRef| -> Option<Pending> {
        let code = code(page);
        let outcome = verified.get(&format!("{root}::{}", page.reference)).filter(|(print, _)| *print == code).map(|(_, outcome)| *outcome);
        (outcome != Some(Outcome::Verified)).then(|| Pending {
            reference: page.reference.clone(),
            failed: outcome.is_some(),
            blocked: outcome == Some(Outcome::Blocked),
            code,
        })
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
            // Le module a changé hors de ses pages : une page vérifiée sur ce code suffit. Sinon, celle qui a déjà un
            // résultat passe devant : une autre page repartirait de zéro.
            let mut waits = Vec::new();
            for page in list {
                match waiting(page) {
                    Some(item) => waits.push(item),
                    None => {
                        waits.clear();
                        break;
                    }
                }
            }
            waits.sort_by_key(|item| !item.failed);
            found.extend(waits.into_iter().next());
            continue;
        }
        found.extend(changed.into_iter().filter_map(|page| waiting(page)));
    }
    found
}

/// Fin d’un tour : le message que la coquille envoie à l’agent quand une page modifiée n’est pas vérifiée, ou rien.
/// Trois relances au plus par demande ; ensuite le tour s’arrête et l’encart « Non vérifié » le dit. Une relance qui ne
/// peut rien changer ne part pas : capture impossible, ou échec déjà renvoyé sur le même code.
pub fn gate(space: &Space, conversation: &str, is_delegate: impl Fn(&str) -> bool) -> Option<String> {
    let mut pending = pending(space, conversation, is_delegate);
    let mut turns = turns().lock().ok()?;
    let turn = turns.get_mut(conversation)?;
    pending.retain(|item| !item.blocked && !(item.failed && turn.asked.get(&item.reference) == Some(&item.code)));
    if pending.is_empty() || turn.relances >= MAX_RELANCES {
        return None;
    }
    turn.relances += 1;
    turn.follow_up = true;
    for item in pending.iter().filter(|item| item.failed) {
        turn.asked.insert(item.reference.clone(), item.code.clone());
    }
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
        // Alfred et les agents à fiche n’ont pas `verify` (AP-35) : rien à relever, rien à leur réclamer.
        if !crate::agent_roster::builds(state, &conversation) {
            return Ok(if command == "agents.verifyGate.gate" { json!({ "text": null }) } else { Value::Null });
        }
        let space = state.space()?;
        let file = state.data_dir.join("verify-gate.json");
        Ok(match command {
            "agents.verifyGate.gate" => {
                let text = gate(&space, &conversation, |other| {
                    crate::agents::delegation::coordinator_of(state, other).as_deref() == Some(conversation.as_str())
                });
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
    verified: HashMap<String, (String, Outcome)>,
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

    fn code_of(space: &Space, reference: &str) -> String {
        let snapshot = space.snapshot().unwrap();
        let page = pages(&snapshot).into_iter().find(|page| page.reference == reference).unwrap().clone();
        page_code(space, &snapshot, &page)
    }

    fn place(space: &Space, title: &str) -> (String, String, String) {
        let menu = crate::space::PlaceTarget::Menu { label: title.into(), icon: None, color: None, hidden_by_default: false };
        let placed = space.place_page(title, None, "", &menu, None).unwrap();
        let (module, page) = placed.reference.split_once('/').unwrap();
        write_page(space, module, page, "export default function A() { return null; }\n");
        (placed.reference.clone(), module.to_string(), page.to_string())
    }

    /// Signalé par Alexandre le 21 décembre 2026 : `alfred verify` en boucle.
    #[test]
    fn une_relance_inutile_ne_part_pas() {
        let dir = tempfile::tempdir().unwrap();
        let space = Space::open_or_create(&dir.path().join("espace"), Some("Test")).unwrap();
        let (reference, module, page) = place(&space, "Stocks");
        let edit = |text: &str| write_page(&space, &module, &page, &format!("export default function A() {{ return {text:?}; }}\n"));

        // Fenêtre masquée : aucune capture possible, rien à corriger. Aucune relance, ni à ce tour ni au suivant.
        begin(&space, "b1", None);
        // Autre longueur que `null` : sous Windows, deux écritures proches peuvent porter la même date.
        edit("un !");
        record(&space, &reference, &code_of(&space, &reference), Outcome::Blocked);
        assert_eq!(gate(&space, "b1", |_| false), None);
        begin(&space, "b1", None);
        assert_eq!(gate(&space, "b1", |_| false), None);
        assert_eq!(pending(&space, "b1", |_| false).len(), 1, "elle reste non vérifiée");

        // Un échec repart une fois ; le même échec sur le même code, plus jamais.
        edit("deux !");
        record(&space, &reference, &code_of(&space, &reference), Outcome::Failed);
        assert!(gate(&space, "b1", |_| false).is_some());
        begin(&space, "b1", None);
        record(&space, &reference, &code_of(&space, &reference), Outcome::Failed);
        assert_eq!(gate(&space, "b1", |_| false), None);
        begin(&space, "b1", None);
        assert_eq!(gate(&space, "b1", |_| false), None, "un message sans rapport ne relance rien");
        // Le code change : la page se vérifie de nouveau.
        edit("trois !!");
        assert!(gate(&space, "b1", |_| false).is_some());
    }

    #[test]
    fn retoucher_une_page_garde_la_preuve_des_autres_et_un_delegue_verifie_la_sienne() {
        let dir = tempfile::tempdir().unwrap();
        let space = Space::open_or_create(&dir.path().join("espace"), Some("Test")).unwrap();
        let (first, module, page) = place(&space, "Achats");
        let second = {
            let mut manifest = space.module(&module).unwrap();
            let mut copy = manifest.pages[0].clone();
            copy.id = "suivi".into();
            manifest.pages.push(copy);
            space.write_module(&manifest).unwrap();
            write_page(&space, &module, "suivi", "export default function B() { return null; }\n");
            format!("{module}/suivi")
        };
        let proof = code_of(&space, &first);
        write_page(&space, &module, "suivi", "export default function B() { return 12; }\n");
        assert_eq!(proof, code_of(&space, &first), "l’autre page ne compte pas");
        write_page(&space, &module, &page, "export default function A() { return 12; }\n");
        assert_ne!(proof, code_of(&space, &first));
        let (proof, other) = (code_of(&space, &first), code_of(&space, &second));
        std::fs::create_dir_all(space.module_dir(&module).join("lib")).unwrap();
        std::fs::write(space.module_dir(&module).join("lib/calcul.ts"), "export const un = 1;\n").unwrap();
        assert!(proof != code_of(&space, &first) && other != code_of(&space, &second), "le code commun compte pour toutes");

        // Le délégué travaille encore sur sa page : sa coordinatrice ne la vérifie pas à sa place.
        begin(&space, "chef", None);
        begin(&space, "aide", None);
        write_page(&space, &module, "suivi", "export default function B() { return 123; }\n");
        assert_eq!(gate(&space, "chef", |other| other == "aide"), None);
        assert!(gate(&space, "aide", |_| false).unwrap().contains("suivi"));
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
        assert_eq!(gate(&space, "c1", |_| false), None);

        // Un tour qui modifie la page sans `verify` : relancé, avec la commande.
        begin(&space, "c1", None);
        write_page(&space, module, page, "export default function A() { return 1; }\n");
        let text = gate(&space, "c1", |_| false).expect("relance");
        assert!(text.contains(&format!("`alfred verify {reference}`")) && text.contains("Relance 1 sur 3"), "{text}");

        // La relance de la coquille ne remet pas le tour à zéro ; un `verify` en échec est dit comme tel.
        begin(&space, "c1", None);
        let print = code_of(&space, &reference);
        record(&space, &reference, &print, Outcome::Failed);
        let text = gate(&space, "c1", |_| false).expect("relance");
        assert!(text.contains("n’a pas rendu « Vérifié »") && text.contains("Relance 2 sur 3"), "{text}");

        // « Vérifié » sur le code actuel : le tour se termine.
        begin(&space, "c1", None);
        record(&space, &reference, &print, Outcome::Verified);
        assert_eq!(gate(&space, "c1", |_| false), None);

        // Le code change encore après le `verify` : il ne compte plus.
        write_page(&space, module, page, "export default function A() { return 2; }\n");
        assert!(gate(&space, "c1", |_| false).is_some(), "verify sur un code plus ancien");

        // Trois relances au plus par demande : ensuite, le tour s’arrête.
        begin(&space, "c1", None);
        assert_eq!(gate(&space, "c1", |_| false), None);
        assert_eq!(pending(&space, "c1", |_| false).len(), 1, "la page reste à vérifier : l’encart le dit");

        // Un nouveau message de l’utilisateur (file d’attente, réponse à une question) ne fait pas oublier la page :
        // la demande suivante la réclame encore, avec trois nouvelles relances.
        begin(&space, "c1", None);
        assert!(gate(&space, "c1", |_| false).expect("relance").contains("Relance 1 sur 3"));
        begin(&space, "c1", None);
        record(&space, &reference, &code_of(&space, &reference), Outcome::Verified);
        assert_eq!(gate(&space, "c1", |_| false), None);
        // Tout est vérifié : la demande suivante repart de l’état du moment.
        begin(&space, "c1", None);
        assert_eq!(gate(&space, "c1", |_| false), None);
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
        assert_eq!(gate(&space, "r1", |_| false), None);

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
        let text = gate(&space, "r1", |_| false).expect("verify exigé");
        assert!(text.contains(&format!("`alfred verify {reference}`")), "{text}");
        record(&space, &reference, &code_of(&space, &reference), Outcome::Verified);
        assert_eq!(gate(&space, "r1", |_| false), None);
    }
}
