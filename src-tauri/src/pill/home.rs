//! Alfred chez lui dans la barre des tâches de Windows (AP-126) : lui et tous ses agents en ligne, au milieu de la place
//! libre. Tout est calcul ici : des rectangles entrent, une place sort. La lecture de la barre est dans
//! `stage_windows.rs`, la fenêtre dans `stage.rs`.
//!
//! - **Démarrer au centre** : au milieu, entre le bord gauche (ou la météo) et Démarrer.
//! - **Démarrer à gauche** : au milieu, entre la dernière application et l’heure (ou la météo, si elle est là).
//! - Trop étroit : les agents se serrent. Encore trop étroit, ou barre illisible : Alfred retourne près de l’heure.

use super::stage::Rect;

/// Cotes de `Companion`, en pixels CSS : le visage, et la distance entre deux agents, au large puis serrés.
const FACE: f64 = 26.0;
const WIDE: f64 = 39.0;
const TIGHT: f64 = 34.0;
/// Air gardé de chaque côté.
const AIR: f64 = 12.0;
/// Sous cet écart, la barre n’a pas vraiment bougé.
const STILL: f64 = 2.0;
/// Reparti faute de place, il revient seulement quand elle est franche : jamais d’aller-retour.
const COMFORT: f64 = 16.0;
/// Lectures de suite qui décident d’un départ, ou d’un retour.
const SURE: u8 = 2;

/// Un bouton de la barre, comme UI Automation le donne.
#[derive(Debug, Clone, PartialEq)]
pub struct Button {
    /// `StartButton`, `WidgetsButton`… ; une application porte le sien.
    pub id: String,
    pub class: String,
    pub at: Rect,
}

/// La barre principale, en pixels de l’écran.
#[derive(Debug, Clone, PartialEq)]
pub struct Bar {
    pub screen: Rect,
    pub at: Rect,
    /// Pixels pour un pixel CSS.
    pub scale: f64,
    /// Démarrer au centre, lu dans le réglage de Windows : la place des boutons ne le dit pas quand la barre est pleine.
    pub centered: bool,
    pub buttons: Vec<Button>,
    /// La zone de l’heure.
    pub clock: Option<Rect>,
}

/// Où il vit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spot {
    /// Centre de son visage, au bout droit de la ligne.
    pub face: f64,
    /// D’un agent au suivant, en pixels CSS.
    pub step: f64,
    /// Début de la place libre, à sa gauche : son texte va jusque-là.
    pub from: f64,
    /// Fin de la place libre.
    pub to: f64,
    /// Ce qui reste une fois tout le monde posé, en pixels CSS.
    pub spare: f64,
}

/// Pourquoi il ne vit pas dans la barre en ce moment.
#[derive(Debug, Clone, PartialEq)]
pub enum Away {
    /// Plein écran, ou barre masquée : il part avec elle, et revient avec elle.
    Covered,
    /// Barre sur un côté de l’écran.
    Upright,
    /// Pas assez de place, même serré.
    Narrow,
    /// La barre ne s’est pas laissé lire.
    Unread(String),
}

/// Sa place dans cette barre, avec tous ses agents.
pub fn find(bar: &Bar, agents: usize) -> Result<Spot, Away> {
    let sane = |rect: &Rect| [rect.x, rect.y, rect.width, rect.height].iter().all(|side| side.is_finite());
    if !(sane(&bar.at) && sane(&bar.screen)) || bar.at.width <= 0.0 || !bar.scale.is_finite() || bar.scale <= 0.0 {
        return Err(Away::Unread("barre sans taille".into()));
    }
    if bar.at.height > bar.at.width {
        return Err(Away::Upright);
    }
    let (from, to) = free(bar, &sane)?;
    let width = (to - from) / bar.scale - 2.0 * AIR;
    let count = agents as f64;
    let step = if agents == 0 { WIDE } else { ((width - FACE) / count).min(WIDE) };
    if width < FACE || step < TIGHT {
        return Err(Away::Narrow);
    }
    let group = count * step + FACE;
    let face = (from + to) / 2.0 + (group - FACE) / 2.0 * bar.scale;
    Ok(Spot { face, step, from, to, spare: width - group })
}

/// La plus large place libre du bon côté des applications. Un bouton inconnu (météo, outil d’un autre éditeur) y coupe un
/// morceau : Alfred ne se pose jamais dessus.
fn free(bar: &Bar, sane: &impl Fn(&Rect) -> bool) -> Result<(f64, f64), Away> {
    let unread = |why: &str| Away::Unread(why.into());
    let inside = |rect: &Rect| {
        sane(rect) && rect.width > 0.0 && rect.height > 0.0 && rect.right() > bar.at.x && rect.x < bar.at.right() && rect.y < bar.at.bottom() && rect.bottom() > bar.at.y
    };
    let mut taken: Vec<&Button> = bar.buttons.iter().filter(|button| inside(&button.at)).collect();
    taken.sort_by(|a, b| a.at.x.total_cmp(&b.at.x));
    let start = taken.iter().find(|button| button.id == "StartButton").ok_or_else(|| unread("bouton Démarrer introuvable"))?.at;
    let (from, to) = if bar.centered {
        (bar.at.x, start.x)
    } else {
        // Les icônes de l’heure sont aussi des boutons : la première d’entre elles la commence.
        let icons = taken.iter().filter(|button| button.class.starts_with("SystemTray.")).map(|button| button.at.x);
        let clock = bar.clock.filter(inside).map(|clock| clock.x);
        let end = icons.chain(clock).reduce(f64::min).ok_or_else(|| unread("zone de l’heure introuvable"))?;
        (start.right(), end)
    };
    if to < from {
        return Err(unread("boutons dans un ordre inattendu"));
    }
    let (mut best, mut at) = ((from, from), from);
    let walls = taken.iter().map(|button| (button.at.x, button.at.right())).filter(|(left, _)| *left < to);
    for (left, right) in walls.chain([(to, to)]) {
        if left - at > best.1 - best.0 {
            best = (at, left);
        }
        at = at.max(right);
    }
    Ok(best)
}

/// Ce que devient sa place.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Lives {
    /// Dans la barre.
    Bar(Spot),
    /// Caché avec la barre ; son icône près de l’heure ne revient pas.
    Covered,
    /// Près de l’heure, par son icône.
    Clock,
}

/// Suit la barre, lecture après lecture, sans sauter ni hésiter.
#[derive(Debug, Default)]
pub struct Follower {
    lives: Option<Lives>,
    /// La dernière place dans la barre, reprise après un plein écran.
    spot: Option<Spot>,
    /// Écran, barre et échelle de cette place : s’ils changent, elle ne vaut plus rien.
    frame: Option<(Rect, Rect, f64)>,
    /// Lectures de suite contraires à l’état.
    against: u8,
    /// Il est parti faute de place.
    was_narrow: bool,
    told: String,
}

impl Follower {
    pub const fn new() -> Self {
        Follower { lives: None, spot: None, frame: None, against: 0, was_narrow: false, told: String::new() }
    }

    pub fn lives(&self) -> Lives {
        self.lives.unwrap_or(Lives::Clock)
    }

    pub fn spot(&self) -> Option<Spot> {
        match self.lives() {
            Lives::Bar(spot) => Some(spot),
            _ => None,
        }
    }

    /// Une lecture a contredit l’état : la suivante n’attend pas.
    pub fn hesitates(&self) -> bool {
        self.against > 0
    }

    /// Une lecture de plus. `held` : il parle, une phrase est affichée ou la souris est sur lui ; il ne bouge pas.
    pub fn follow(&mut self, frame: Option<(Rect, Rect, f64)>, found: Result<Spot, Away>, held: bool) -> Lives {
        let moved = frame.is_some() && self.frame.is_some() && frame != self.frame;
        let next = match (found, self.lives) {
            (Err(Away::Covered), _) => Lives::Covered,
            (Ok(spot), Some(Lives::Bar(_)) | Some(Lives::Covered)) => match self.spot.filter(|_| !moved) {
                Some(kept) if held || (kept.step == spot.step && (kept.face - spot.face).abs() < STILL) => {
                    // Le texte suit la place libre ; le visage, lui, reste.
                    Lives::Bar(if held { kept } else { Spot { face: kept.face, ..spot } })
                }
                _ => Lives::Bar(spot),
            },
            // La première lecture suffit : rien n’est encore à l’écran.
            (Ok(spot), None) => Lives::Bar(spot),
            (Ok(spot), Some(Lives::Clock)) => {
                let comes = !held && (!self.was_narrow || spot.spare >= COMFORT);
                match self.enough(comes) {
                    true => Lives::Bar(spot),
                    false => return Lives::Clock,
                }
            }
            (Err(away), Some(Lives::Bar(kept))) => match self.enough(!held || moved) {
                true => self.leave(&away),
                false => return Lives::Bar(kept),
            },
            (Err(away), _) => self.leave(&away),
        };
        self.against = 0;
        if let Lives::Bar(spot) = next {
            (self.spot, self.was_narrow) = (Some(spot), false);
        }
        if frame.is_some() {
            self.frame = frame;
        }
        self.lives = Some(next);
        next
    }

    fn enough(&mut self, counts: bool) -> bool {
        self.against = if counts { self.against + 1 } else { 0 };
        self.against >= SURE
    }

    fn leave(&mut self, away: &Away) -> Lives {
        self.spot = None;
        self.was_narrow = *away == Away::Narrow;
        Lives::Clock
    }

    /// De quoi comprendre une mauvaise place : ce qui a été lu, ce qui a été choisi. `None` : déjà dit.
    pub fn log(&mut self, bar: Option<&Bar>, agents: usize, found: &Result<Spot, Away>) -> Option<String> {
        let area = |rect: &Rect| format!("{:.0}..{:.0}", rect.x, rect.right());
        let read = bar.map_or_else(
            || "rien".to_string(),
            |bar| {
                let buttons = bar.buttons.iter().map(|button| {
                    let name = if button.class.contains("TaskListButton") { "application" } else if button.id.is_empty() { &button.class } else { &button.id };
                    format!("{name} {}", area(&button.at))
                });
                format!(
                    "écran {}, barre {} (haut {:.0}, épaisseur {:.0}), échelle {:.2}, Démarrer {}, heure {}, boutons [{}]",
                    area(&bar.screen),
                    area(&bar.at),
                    bar.at.y,
                    bar.at.height,
                    bar.scale,
                    if bar.centered { "au centre" } else { "à gauche" },
                    bar.clock.as_ref().map_or("non lue".to_string(), area),
                    buttons.collect::<Vec<_>>().join(", ")
                )
            },
        );
        let choice = match (found, self.lives()) {
            (Ok(spot), _) => format!("libre {:.0}..{:.0}, visage à {:.0}, pas de {:.1}", spot.from, spot.to, spot.face, spot.step),
            (Err(Away::Covered), _) => "plein écran ou barre masquée".into(),
            (Err(Away::Upright), _) => "barre sur un côté".into(),
            (Err(Away::Narrow), _) => "pas assez de place".into(),
            (Err(Away::Unread(why)), _) => format!("illisible ({why})"),
        };
        let lives = match self.lives() {
            Lives::Bar(spot) => format!("dans la barre à {:.0}", spot.face),
            Lives::Covered => "caché avec la barre".into(),
            Lives::Clock => "près de l’heure".into(),
        };
        let line = format!("Alfred vit {lives}. Lu : {read}. {agents} agents. Choix : {choice}.");
        (line != self.told).then(|| {
            self.told.clone_from(&line);
            line
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BUTTON: f64 = 44.0;
    /// Bouton de la météo, avec son texte.
    const WEATHER: f64 = 150.0;
    const CLOCK: f64 = 210.0;

    fn button(id: &str, class: &str, x: f64, width: f64, scale: f64, height: f64) -> Button {
        Button { id: id.into(), class: class.into(), at: Rect { x, y: height - 48.0 * scale, width, height: 48.0 * scale } }
    }

    /// Une barre de Windows 11 : `apps` boutons après Démarrer et la recherche.
    fn windows(screen: (f64, f64), scale: f64, centered: bool, apps: usize, weather: bool) -> Bar {
        let (width, height) = screen;
        let (count, one) = (apps + 2, BUTTON * scale);
        let start = if centered { (width - count as f64 * one) / 2.0 } else { 8.0 * scale };
        let mut buttons: Vec<Button> = (0..count)
            .map(|at| {
                let (id, class) = match at {
                    0 => ("StartButton", "ToggleButton"),
                    1 => ("SearchButton", "ToggleButton"),
                    _ => ("Appid: une.application", "Taskbar.TaskListButtonAutomationPeer"),
                };
                button(id, class, start + at as f64 * one, one, scale, height)
            })
            .collect();
        let clock = width - CLOCK * scale;
        if weather {
            let x = if centered { 8.0 * scale } else { clock - WEATHER * scale };
            buttons.push(button("WidgetsButton", "ToggleButton", x, WEATHER * scale, scale, height));
        }
        buttons.push(button("SystemTrayIcon", "SystemTray.NormalButton", clock, 32.0 * scale, scale, height));
        Bar {
            screen: Rect { x: 0.0, y: 0.0, width, height },
            at: Rect { x: 0.0, y: height - 48.0 * scale, width, height: 48.0 * scale },
            scale,
            centered,
            buttons,
            clock: Some(Rect { x: clock, y: height - 48.0 * scale, width: CLOCK * scale, height: 48.0 * scale }),
        }
    }

    fn frame(bar: &Bar) -> Option<(Rect, Rect, f64)> {
        Some((bar.screen, bar.at, bar.scale))
    }

    /// Sur beaucoup de barres : toujours au milieu, jamais sur un bouton, tous les agents visibles.
    #[test]
    fn he_stands_in_the_middle_of_the_free_part_on_every_bar() {
        let mut seen = 0;
        for screen in [(1366.0, 768.0), (1920.0, 1080.0), (2560.0, 1440.0), (3440.0, 1440.0), (3840.0, 2160.0)] {
            for scale in [1.0, 1.25, 1.5, 1.75, 2.0] {
                for centered in [true, false] {
                    for apps in 0..30 {
                        for weather in [true, false] {
                            for agents in 0..12 {
                                let bar = windows(screen, scale, centered, apps, weather);
                                let Ok(spot) = find(&bar, agents) else { continue };
                                seen += 1;
                                let case = format!("{screen:?} {scale} centre:{centered} {apps} applications météo:{weather} {agents} agents");
                                let left = spot.face - (agents as f64 * spot.step + FACE / 2.0) * scale;
                                let right = spot.face + FACE / 2.0 * scale;
                                assert!((left - spot.from - (spot.to - right)).abs() < 1e-6, "au milieu : {case}");
                                assert!(left - spot.from >= AIR * scale - 1e-6, "de l’air : {case}");
                                assert!((TIGHT..=WIDE).contains(&spot.step), "{case}");
                                for button in &bar.buttons {
                                    assert!(button.at.right() <= left || button.at.x >= right, "jamais sur un bouton : {case}");
                                }
                                let start = bar.buttons[0].at;
                                assert_eq!(right <= start.x, centered, "du bon côté de Démarrer : {case}");
                                assert!(right <= bar.clock.unwrap().x, "avant l’heure : {case}");
                            }
                        }
                    }
                }
            }
        }
        assert!(seen > 10_000, "{seen}");
    }

    #[test]
    fn the_weather_starts_or_ends_the_free_part() {
        let screen = (1920.0, 1080.0);
        let spot = |centered, weather| find(&windows(screen, 1.0, centered, 8, weather), 4).unwrap();
        assert_eq!((spot(true, false).from, spot(true, false).to), (0.0, 740.0));
        assert_eq!(spot(true, true).from, 158.0, "après la météo");
        assert_eq!((spot(false, false).from, spot(false, false).to), (448.0, 1710.0));
        assert_eq!(spot(false, true).to, 1560.0, "avant la météo");
        // Les agents, puis lui au bout droit : 4 × 39 + 26 = 182 px, centrés en 449.
        assert_eq!((spot(true, true).face, spot(true, true).step), (527.0, 39.0));
    }

    /// Un outil d’un autre éditeur dans la place libre : il prend le plus grand des deux morceaux.
    #[test]
    fn an_unknown_button_is_never_covered() {
        let mut bar = windows((1920.0, 1080.0), 1.0, true, 8, true);
        bar.buttons.push(button("", "Outil", 300.0, 60.0, 1.0, 1080.0));
        let spot = find(&bar, 4).unwrap();
        assert_eq!((spot.from, spot.to), (360.0, 740.0));
    }

    #[test]
    fn a_narrow_part_tightens_the_agents_then_sends_him_back() {
        let mut bar = windows((1920.0, 1080.0), 1.0, true, 8, false);
        let mut wide = |to: f64, agents| {
            bar.buttons[0].at.x = to;
            find(&bar, agents).map(|spot| spot.step)
        };
        assert_eq!(wide(24.0 + 26.0 + 4.0 * 39.0, 4), Ok(39.0));
        assert_eq!(wide(24.0 + 26.0 + 4.0 * 36.0, 4), Ok(36.0));
        assert_eq!(wide(24.0 + 26.0 + 4.0 * 34.0, 4), Ok(34.0));
        assert_eq!(wide(24.0 + 26.0 + 4.0 * 33.9, 4), Err(Away::Narrow));
        assert_eq!(wide(24.0 + 25.0, 0), Err(Away::Narrow), "même seul");
    }

    /// Toute barre qu’il ne comprend pas le ramène près de l’heure, sans jamais tomber.
    #[test]
    fn an_unreadable_bar_is_an_error_never_a_crash() {
        let good = windows((1920.0, 1080.0), 1.0, true, 8, true);
        let unread = |bar: Bar| matches!(find(&bar, 4), Err(Away::Unread(_)));
        assert!(unread(Bar { buttons: Vec::new(), ..good.clone() }), "aucun bouton");
        assert!(unread(Bar { buttons: good.buttons[1..].to_vec(), ..good.clone() }), "sans Démarrer");
        assert!(unread(Bar { at: Rect::default(), ..good.clone() }), "barre sans taille");
        assert!(unread(Bar { scale: 0.0, ..good.clone() }));
        assert!(unread(Bar { scale: f64::NAN, ..good.clone() }));
        let mut away = good.clone();
        away.buttons.iter_mut().for_each(|button| button.at.y = -4000.0);
        assert!(unread(away), "boutons hors de la barre");
        let mut left = windows((1920.0, 1080.0), 1.0, false, 8, true);
        left.clock = None;
        left.buttons.retain(|button| !button.class.starts_with("SystemTray."));
        assert!(unread(left), "à gauche, il faut l’heure");
        let upright = Bar { at: Rect { x: 0.0, y: 0.0, width: 48.0, height: 1080.0 }, ..good.clone() };
        assert_eq!(find(&upright, 4), Err(Away::Upright));
        let mut broken = good;
        broken.buttons[3].at.width = f64::NAN;
        assert!(find(&broken, 4).is_ok(), "un seul bouton illisible ne compte pas");
    }

    /// Le réglage a changé, les boutons pas encore : trop étroit une fois, il attend la lecture suivante.
    #[test]
    fn he_follows_start_when_it_changes_side() {
        let centered = windows((1920.0, 1080.0), 1.0, true, 8, true);
        let left = windows((1920.0, 1080.0), 1.0, false, 8, true);
        let between = Bar { centered: true, ..left.clone() };
        let mut follower = Follower::new();
        let mut follow = |bar: &Bar| follower.follow(frame(bar), find(bar, 4), false);
        let Lives::Bar(before) = follow(&centered) else { panic!("dans la barre dès la première lecture") };
        assert_eq!(follow(&between), Lives::Bar(before));
        let Lives::Bar(after) = follow(&left) else { panic!("il suit") };
        assert!(before.face < 740.0 && after.face > 960.0);
    }

    #[test]
    fn he_does_not_move_while_he_speaks() {
        let bar = |apps| windows((1920.0, 1080.0), 1.0, true, apps, true);
        let mut follower = Follower::new();
        let first = follower.follow(frame(&bar(8)), find(&bar(8), 4), false);
        assert_eq!(follower.follow(frame(&bar(10)), find(&bar(10), 4), true), first, "une application s’ouvre pendant qu’il parle");
        assert_eq!(follower.follow(frame(&bar(10)), Err(Away::Narrow), true), first);
        assert_eq!(follower.follow(frame(&bar(10)), Err(Away::Narrow), true), first, "même sans place, il finit sa phrase");
        assert_ne!(follower.follow(frame(&bar(10)), find(&bar(10), 4), false), first, "puis il suit");
        // L’échelle a changé : sa place d’avant ne veut plus rien dire.
        let larger = windows((1920.0, 1080.0), 1.25, true, 8, true);
        assert_eq!(follower.follow(frame(&larger), find(&larger, 4), true), Lives::Bar(find(&larger, 4).unwrap()));
    }

    #[test]
    fn a_pixel_is_not_a_move() {
        let bar = windows((1920.0, 1080.0), 1.0, true, 8, true);
        let mut follower = Follower::new();
        let first = follower.follow(frame(&bar), find(&bar, 4), false);
        let mut close = bar.clone();
        close.buttons[0].at.x += 2.0;
        let Lives::Bar(spot) = follower.follow(frame(&close), find(&close, 4), false) else { panic!() };
        assert_eq!(Some(spot.face), if let Lives::Bar(first) = first { Some(first.face) } else { None });
    }

    #[test]
    fn he_leaves_and_comes_back_without_hesitating() {
        let bar = windows((1920.0, 1080.0), 1.0, true, 8, true);
        let spot = find(&bar, 4).unwrap();
        let mut follower = Follower::new();
        let mut follow = |found| follower.follow(frame(&bar), found, false);
        assert_eq!(follow(Ok(spot)), Lives::Bar(spot));
        assert_eq!(follow(Err(Away::Unread("délai".into()))), Lives::Bar(spot), "une lecture ratée ne compte pas");
        assert_eq!(follow(Ok(spot)), Lives::Bar(spot));
        assert_eq!(follow(Err(Away::Narrow)), Lives::Bar(spot));
        assert_eq!(follow(Err(Away::Narrow)), Lives::Clock);
        let barely = Spot { spare: 4.0, ..spot };
        assert_eq!([follow(Ok(barely)), follow(Ok(barely)), follow(Ok(barely))], [Lives::Clock; 3], "une place juste ne le fait pas revenir");
        assert_eq!([follow(Ok(spot)), follow(Ok(spot))], [Lives::Clock, Lives::Bar(spot)]);
        // Un film en plein écran : il part avec la barre, et revient au même endroit.
        assert_eq!(follow(Err(Away::Covered)), Lives::Covered);
        assert_eq!(follow(Ok(spot)), Lives::Bar(spot));
        // Démarré sur une barre illisible : près de l’heure tout de suite.
        assert_eq!(Follower::new().follow(None, Err(Away::Unread("rien".into())), false), Lives::Clock);
    }

    #[test]
    fn the_log_says_what_was_read_and_chosen_once() {
        let bar = windows((1920.0, 1080.0), 1.25, true, 3, true);
        let found = find(&bar, 4);
        let mut follower = Follower::new();
        follower.follow(frame(&bar), found.clone(), false);
        let line = follower.log(Some(&bar), 4, &found).expect("la première fois");
        for part in ["échelle 1.25", "Démarrer au centre", "WidgetsButton", "application", "heure", "4 agents", "libre", "dans la barre"] {
            assert!(line.contains(part), "{part} manque : {line}");
        }
        assert_eq!(follower.log(Some(&bar), 4, &found), None, "rien de neuf");
    }

    /// Combien d’agents tiennent en 1920 × 1080, avec 8 applications, la météo et Démarrer (AP-126).
    #[test]
    fn how_many_agents_fit_on_a_common_screen() {
        for (scale, centered, wide, most) in WANTED_FITS {
            let steps: Vec<f64> = (0..60).map_while(|agents| find(&windows((1920.0, 1080.0), scale, centered, 8, true), agents).ok()).map(|spot| spot.step).collect();
            let large = steps.iter().filter(|step| **step == WIDE).count() - 1;
            assert_eq!((large, steps.len() - 1), (wide, most), "{scale} centre:{centered}");
        }
    }
    /// Échelle, Démarrer au centre, agents au large, agents serrés.
    const WANTED_FITS: [(f64, bool, usize, usize); 6] =
        [(1.0, true, 13, 15), (1.25, true, 8, 10), (1.5, true, 5, 6), (1.0, false, 27, 31), (1.25, false, 17, 19), (1.5, false, 10, 12)];
}
