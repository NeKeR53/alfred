//! Fenêtres de la pastille (AP-2, AP-103) et du calque « Montre-moi » (AP-4).
//!
//! - **Pastille** : transparente, sans bordure ni ombre, toujours au premier plan, hors de la barre des tâches, sur
//!   tous les bureaux (sous macOS, aussi par-dessus une app en plein écran). `stage.rs` la pose autour de l’icône d’Alfred
//!   près de l’heure, et la cache quand il n’a rien à montrer. Elle s’ouvre **sans prendre le focus** : la dictée ne le
//!   vole pas à l’app en cours. Seule la saisie au clavier le lui donne.
//! - **Calque** : plein écran sur l’écran actif, transparent, avec l’effet de flou du système (macOS : `hudWindow` ;
//!   Windows : Acrylic). Il prend le focus : Échap et les touches y répondent. La pastille reste, nette, par-dessus
//!   (AP-90) : un niveau plus haut sous macOS ; remise devant à l’ouverture et à chaque activation du calque sous Windows.
//! - macOS : les deux sont des panneaux qui n’activent pas Alfred (`NSPanel`), sur tous les espaces, plein écran
//!   compris. Une fenêtre ordinaire d’une app ordinaire n’entre pas dans l’espace d’une autre app en plein écran : la
//!   dictée partait, mais la pastille restait invisible (mesuré sous macOS 27).
//! - La pastille est créée au démarrage, cachée : son premier mot n’attend pas une page qui se charge. Cachée, elle ne
//!   dessine rien. Le calque n’est monté qu’à l’ouverture et détruit à la fermeture. Les deux chargent `pill.html`, une
//!   entrée légère, sans la coquille.
//! - Elles reprennent les arguments de WebView2 de la fenêtre principale (GPU, WebRTC) : toutes les vues du processus
//!   partagent un environnement, qui refuse des arguments différents.

use super::effect::Hooks;
use super::presence;
use super::adapters::window;
use super::adapters::screen::Screen;
use super::{stage, veil};

pub const PILL: &str = "pastille";
pub const OVERLAY: &str = "calque";
/// Entrée de la pastille et du calque (`pill.html`, `src/features/pill/main.tsx`).
pub const ENTRY: &str = "pill.html";

/// Ce que la pastille demande à ses fenêtres. Des demandes qui s’accumulent n’en font qu’une : la dernière compte.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Change {
    /// (pastille, calque) voulus ; `None` : inchangé.
    pub shown: Option<(bool, bool)>,
    /// La pastille prend le clavier.
    pub focus: bool,
    /// Alfred parle de lui-même : il attend que la notification posée dans son coin parte.
    pub patient: bool,
    /// Le calque s’ouvre sans geste : il ne prend pas le clavier (AP-150).
    pub quiet: bool,
}

impl Change {
    pub const NONE: Change = Change { shown: None, focus: false, patient: false, quiet: false };

    pub fn merge(&mut self, newer: Change) {
        if let Some(shown) = newer.shown {
            // La demande de clavier d’une pastille refermée depuis ne vaut plus.
            self.focus = shown.0 && (self.focus || newer.focus);
            self.patient = newer.patient;
            self.quiet = newer.quiet;
            self.shown = Some(shown);
        }
    }

    pub fn is_empty(&self) -> bool {
        *self == Change::NONE
    }
}

/// Fait la demande. Un calque détruit garde son nom un court moment : le rouvrir attend qu’il soit libre, sinon il ne
/// revient pas. La pastille, elle, se cache seulement quand la page a fini de se replier (`stage::hide`).
pub(super) async fn apply(screen: &Screen, change: Change, hooks: Hooks) {
    let Some((pill, overlay)) = change.shown else { return };
    if overlay {
        show_overlay(screen, change.quiet, hooks.failed);
    } else {
        close_overlay(screen).await;
    }
    // Après le calque, qui prend le clavier : la saisie dans la pastille le reprend.
    if pill {
        prepare(screen);
        let shown = screen.clone();
        // Lire la barre attend le fil principal et UI Automation.
        let _ = tokio::task::spawn_blocking(move || stage::show(&shown, hooks.hovered)).await;
        window::raise_pill(screen);
        // Refermée pendant qu’elle s’ouvrait : elle ne prend pas le clavier, ou le rend.
        if change.focus && presence::wants_window() {
            window::focus_pill(screen);
            if !presence::wants_window() {
                window::release_keyboard(screen);
            }
        }
    }
}

/// Les feuilles et le fond s’effacent ensemble, puis la fenêtre est détruite. Rouverte pendant le fondu, elle reste.
async fn close_overlay(screen: &Screen) {
    if !window::has_overlay(screen) {
        return;
    }
    veil::begin();
    veil::fade(screen, 0.0).await;
    if presence::wants_overlay() {
        return;
    }
    veil::mark("fondu fini");
    #[cfg(windows)]
    window::closing_overlay(screen);
    window::destroy(screen, OVERLAY).await;
    veil::mark("fenêtre détruite");
    veil::end("fermeture");
}

/// Ce qui distingue une fenêtre de l’autre : vérifié par les tests, appliqué par `builder`.
#[derive(Debug, Clone, PartialEq)]
pub struct Spec {
    pub label: &'static str,
    pub role: &'static str,
    pub transparent: bool,
    pub decorations: bool,
    pub always_on_top: bool,
    pub skip_taskbar: bool,
    pub focused: bool,
    /// Un clic dessus prend le clavier.
    pub focusable: bool,
    pub resizable: bool,
    pub shadow: bool,
    pub all_workspaces: bool,
    /// Visible aussi par-dessus une app en plein écran (macOS : panneau, `fullScreenAuxiliary`).
    pub above_full_screen: bool,
}

/// La pastille : elle ne prend jamais le clavier d’elle-même, ni par un clic (`focus_pill` le lui donne).
pub fn pill_spec() -> Spec {
    Spec {
        label: PILL,
        role: "pill",
        transparent: true,
        decorations: false,
        always_on_top: true,
        skip_taskbar: true,
        focused: false,
        focusable: false,
        resizable: false,
        shadow: false,
        all_workspaces: true,
        above_full_screen: true,
    }
}

/// Le calque : transparent, focus pris. Son fond flou vient de `veil`, quand la page a son contenu.
pub fn overlay_spec() -> Spec {
    Spec {
        label: OVERLAY,
        role: "overlay",
        transparent: true,
        decorations: false,
        always_on_top: true,
        skip_taskbar: true,
        focused: true,
        focusable: true,
        resizable: false,
        shadow: false,
        all_workspaces: true,
        above_full_screen: true,
    }
}

/// macOS : une page née avec le focus active toute l’application, même dans une fenêtre cachée (wry), et la grande
/// fenêtre passait devant (AP-149). Le clavier se prend ensuite, sans activer (`show_focused`).
pub(super) fn takes_focus_at_birth(spec: &Spec) -> bool {
    spec.focused && !cfg!(target_os = "macos")
}

/// Taille avant la première place : la scène en donne une dès qu’elle se montre.
const FIRST_SIZE: (f64, f64) = (700.0, 720.0);

/// Niveau du calque : celui que tao donne à `always_on_top` (5, et pas le 3 de `NSFloatingWindowLevel`). Alfred le pose
/// lui-même : l’écart avec la pastille ne dépend pas de tao.
const OVERLAY_LEVEL: isize = 5;
/// La pastille passe au-dessus du calque, et de la barre des menus et de ses icônes (`NSStatusWindowLevel`, 25).
pub(super) const PILL_LEVEL: isize = 26;

/// Crée la fenêtre de la pastille, cachée, si elle manque.
pub fn prepare(screen: &Screen) {
    window::create_pill(screen, &pill_spec(), FIRST_SIZE, PILL_LEVEL);
}

/// Ouvre le calque plein écran sur l’écran actif. Déjà ouvert, il ne reprend pas le clavier : l’utilisateur écrit
/// peut-être dans la pastille.
pub fn show_overlay(screen: &Screen, quiet: bool, failed: fn(&'static str, &str)) {
    if window::has_overlay(screen) {
        return;
    }
    veil::begin();
    veil::reset();
    // Ouvert sans geste, il naît sans le focus (Windows) ; un clic dedans le lui donne.
    let spec = Spec { focused: !quiet, ..overlay_spec() };
    match window::create_overlay(screen, &spec, OVERLAY_LEVEL, window::raise_pill) {
        Ok(overlay) => {
            veil::mark("fenêtre créée");
            window::reveal_overlay(&overlay, quiet);
            veil::mark("fenêtre montrée");
            let screen = screen.clone();
            super::background(async move { veil::watch(&screen, failed).await });
        }
        Err(error) => log::error!("Calque impossible à ouvrir : {error}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Les demandes qui s’accumulent : la dernière compte, pas l’ordre des tâches.
    #[test]
    fn the_last_window_request_wins() {
        let mut wanted = Change::default();
        assert!(wanted.is_empty());
        wanted.merge(Change { shown: Some((true, false)), focus: true, patient: false, quiet: false });
        // Un état redit sans focus ne retire pas le clavier demandé.
        wanted.merge(Change { shown: Some((true, true)), ..Change::default() });
        assert_eq!(wanted, Change { shown: Some((true, true)), focus: true, patient: false, quiet: false });
        wanted.merge(Change { shown: Some((false, false)), ..Change::default() });
        assert_eq!((wanted.shown, wanted.focus), (Some((false, false)), false));
    }

    #[test]
    fn the_pill_is_a_floating_window_that_does_not_take_the_focus() {
        let pill = pill_spec();
        assert_eq!(pill.label, "pastille");
        assert!(pill.transparent && !pill.decorations && pill.always_on_top && pill.skip_taskbar);
        assert!(!pill.focused && !pill.focusable, "ni la dictée ni un clic ne volent le clavier");
        assert!(!pill.resizable && !pill.shadow && pill.all_workspaces);
        assert!(pill.above_full_screen, "visible aussi par-dessus une app en plein écran");
        assert!(PILL_LEVEL > 25 && PILL_LEVEL > OVERLAY_LEVEL, "devant la barre des menus et le calque");
    }

    #[test]
    fn the_overlay_opens_transparent_and_takes_the_focus() {
        let overlay = overlay_spec();
        assert_eq!(overlay.label, "calque");
        assert!(overlay.transparent && !overlay.decorations && overlay.always_on_top && overlay.skip_taskbar);
        assert!(overlay.focused);
        assert_eq!(takes_focus_at_birth(&overlay), cfg!(not(target_os = "macos")), "sur Mac, rien n’active Alfred");
        assert!(overlay.above_full_screen, "« Montre-moi » se voit aussi par-dessus une app en plein écran");
    }

    /// La transparence demande l’API privée de macOS : la configuration et la fonctionnalité de Tauri vont ensemble.
    #[test]
    fn transparency_is_allowed_on_macos() {
        let config: serde_json::Value = serde_json::from_str(include_str!("../../tauri.conf.json")).unwrap();
        assert_eq!(config["app"]["macOSPrivateApi"], true);
        assert!(include_str!("../../Cargo.toml").contains("\"macos-private-api\""));
    }

    /// Les deux fenêtres ont les droits de la coquille (événements, commandes) : leurs étiquettes sont dans la
    /// capacité par défaut.
    #[test]
    fn floating_windows_have_the_shell_capability() {
        let capability: serde_json::Value = serde_json::from_str(include_str!("../../capabilities/default.json")).unwrap();
        let windows: Vec<&str> = capability["windows"].as_array().unwrap().iter().filter_map(|w| w.as_str()).collect();
        assert!(windows.contains(&PILL) && windows.contains(&OVERLAY), "{windows:?}");
    }
}
