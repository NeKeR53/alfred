//! Le dessin d’une icône d’agent (AP-164). Un SVG d’une seule couleur se montre comme une icône de la liste, à la
//! couleur du texte, en clair comme en sombre : le cœur en lit les formes (`glyph` de `roster.list`), la coquille en
//! fait un composant. Liste fermée d’éléments et d’attributs : tout le reste laisse l’image telle quelle. Calculé à la
//! lecture : le fichier n’est jamais récrit. Et la bibliothèque des icônes Lucide, pour poser l’une d’elles par son nom.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

use quick_xml::events::{BytesStart, Event};
use quick_xml::{Reader, XmlVersion};
use serde_json::{json, Map, Value};

/// Au-delà, l’image reste une image : la liste des agents la porte à chaque lecture.
const MAX_NODES: usize = 300;
const MAX_GLYPH: usize = 32 * 1024;
/// Écart entre les composantes en dessous duquel une couleur est un gris (ou un noir).
const GREY: u8 = 24;

/// Attributs de présentation, hérités du `<svg>` et des groupes.
const PRESENTATION: [&str; 8] =
    ["fill", "stroke", "stroke-width", "stroke-linecap", "stroke-linejoin", "fill-rule", "clip-rule", "opacity"];

fn geometry(tag: &str) -> Option<&'static [&'static str]> {
    Some(match tag {
        "path" => &["d"],
        "circle" => &["cx", "cy", "r"],
        "ellipse" => &["cx", "cy", "rx", "ry"],
        "rect" => &["x", "y", "width", "height", "rx", "ry"],
        "line" => &["x1", "y1", "x2", "y2"],
        "polyline" | "polygon" => &["points"],
        _ => return None,
    })
}

type Attributes = BTreeMap<String, String>;

fn attributes(element: &BytesStart) -> Option<Attributes> {
    element
        .attributes()
        .map(|attribute| {
            let attribute = attribute.ok()?;
            let value = attribute.normalized_value(XmlVersion::Implicit1_0).ok()?;
            Some((attribute.key.as_ref().to_string(), value.trim().to_string()))
        })
        .collect()
}

/// Attributs qui ne dessinent rien : espaces de noms, identité, accessibilité, traces d’un éditeur.
fn silent(key: &str) -> bool {
    key == "xmlns"
        || key.contains(':')
        || key.starts_with("data-")
        || key.starts_with("aria-")
        || ["id", "class", "role", "version", "focusable"].contains(&key)
}

fn number(value: &str) -> bool {
    value.parse::<f64>().is_ok_and(f64::is_finite)
}

fn valid(key: &str, value: &str) -> bool {
    let only = |allowed: &str| !value.is_empty() && value.chars().all(|c| c.is_ascii_digit() || allowed.contains(c));
    match key {
        "d" => only("MmZzLlHhVvCcSsQqTtAaEe .,+-\t\r\n"),
        "points" => only("Ee .,+-\t\r\n"),
        "stroke-linecap" => ["butt", "round", "square"].contains(&value),
        "stroke-linejoin" => ["miter", "round", "bevel"].contains(&value),
        "fill-rule" | "clip-rule" => ["nonzero", "evenodd"].contains(&value),
        _ => number(value),
    }
}

enum Paint {
    Nothing,
    Current,
    Grey([u8; 3]),
}

/// La couleur d’un trait ou d’un fond ; `None` pour une couleur vive, un dégradé ou une valeur inconnue.
fn paint(value: &str) -> Option<Paint> {
    let value = value.to_ascii_lowercase();
    let rgb = match value.as_str() {
        "none" => return Some(Paint::Nothing),
        "currentcolor" => return Some(Paint::Current),
        "black" => [0; 3],
        "white" => [255; 3],
        "gray" | "grey" => [128; 3],
        _ => {
            if let Some(hex) = value.strip_prefix('#') {
                let digit = |from: usize, len: usize| u8::from_str_radix(hex.get(from..from + len)?, 16).ok();
                match hex.len() {
                    3 => [digit(0, 1)? * 17, digit(1, 1)? * 17, digit(2, 1)? * 17],
                    6 => [digit(0, 2)?, digit(2, 2)?, digit(4, 2)?],
                    _ => return None,
                }
            } else {
                let inside = value.strip_prefix("rgb(")?.strip_suffix(')')?;
                let parts: Vec<u8> = inside.split(',').map(|part| part.trim().parse::<u8>().ok()).collect::<Option<_>>()?;
                <[u8; 3]>::try_from(parts).ok()?
            }
        }
    };
    let spread = rgb.iter().max()? - rgb.iter().min()?;
    (spread <= GREY).then_some(Paint::Grey(rgb))
}

/// Les couleurs vues : le dessin n’en a qu’une.
#[derive(Default)]
struct Inks {
    fixed: BTreeSet<[u8; 3]>,
    current: bool,
    /// Fond non écrit : noir pour SVG.
    implicit: bool,
}

impl Inks {
    fn single(&self) -> bool {
        match self.fixed.iter().next() {
            None => true,
            Some(color) => self.fixed.len() == 1 && !self.current && (!self.implicit || *color == [0; 3]),
        }
    }

    /// `currentColor` ou `none` pour la sortie ; l’encre est notée.
    fn take(&mut self, value: &str) -> Option<&'static str> {
        Some(match paint(value)? {
            Paint::Nothing => "none",
            Paint::Current => {
                self.current = true;
                "currentColor"
            }
            Paint::Grey(color) => {
                self.fixed.insert(color);
                "currentColor"
            }
        })
    }
}

/// Fond, trait et opacité hérités, avec ceux de l’élément par-dessus.
fn inherit(parent: &Attributes, own: &Attributes) -> Option<Attributes> {
    let mut style = parent.clone();
    for key in PRESENTATION {
        let Some(value) = own.get(key).filter(|value| *value != "inherit") else { continue };
        if key == "opacity" {
            let above: f64 = parent.get(key).map_or(Some(1.0), |value| value.parse().ok())?;
            style.insert(key.into(), (above * value.parse::<f64>().ok()?).to_string());
        } else {
            style.insert(key.into(), value.clone());
        }
    }
    Some(style)
}

fn node(tag: &str, own: &Attributes, style: &Attributes, inks: &mut Inks) -> Option<Value> {
    let allowed = geometry(tag)?;
    let mut out = Map::new();
    for (key, value) in own {
        if allowed.contains(&key.as_str()) {
            if !valid(key, value) {
                return None;
            }
            out.insert(key.clone(), json!(value));
        } else if !(PRESENTATION.contains(&key.as_str()) || silent(key)) {
            return None;
        }
    }
    let fill = match style.get("fill") {
        Some(value) => inks.take(value)?,
        None => {
            inks.implicit = true;
            "currentColor"
        }
    };
    let stroke = match style.get("stroke") {
        Some(value) => inks.take(value)?,
        None => "none",
    };
    out.insert("fill".into(), json!(fill));
    out.insert("stroke".into(), json!(stroke));
    // Les défauts de SVG sont écrits : ceux d’une icône Lucide (trait de 2, bouts ronds) ne s’appliquent pas.
    let mut written: Vec<(&str, Option<&str>)> = vec![("fill-rule", None), ("clip-rule", None), ("opacity", None)];
    if stroke != "none" {
        written.extend([("stroke-width", Some("1")), ("stroke-linecap", Some("butt")), ("stroke-linejoin", Some("miter"))]);
    }
    for (key, default) in written {
        if let Some(value) = style.get(key).map(String::as_str).or(default) {
            if !valid(key, value) {
                return None;
            }
            out.insert(key.into(), json!(value));
        }
    }
    Some(json!([tag, out]))
}

/// `viewBox` du document, sinon tirée de sa largeur et de sa hauteur.
fn view_box(root: &Attributes) -> Option<String> {
    let numbers = match root.get("viewBox") {
        Some(value) => value
            .split(|c: char| c.is_whitespace() || c == ',')
            .filter(|part| !part.is_empty())
            .map(|part| part.parse().ok())
            .collect::<Option<Vec<f64>>>()?,
        None => {
            let side = |key: &str| root.get(key)?.trim_end_matches("px").parse::<f64>().ok();
            vec![0.0, 0.0, side("width")?, side("height")?]
        }
    };
    let [x, y, width, height] = <[f64; 4]>::try_from(numbers).ok()?;
    (numbers_finite(&[x, y, width, height]) && width > 0.0 && height > 0.0).then(|| format!("{x} {y} {width} {height}"))
}

fn numbers_finite(numbers: &[f64]) -> bool {
    numbers.iter().all(|number| number.is_finite())
}

/// `{ viewBox, nodes }` d’un SVG d’une seule couleur (`currentColor`, noir ou gris) ; `None` dès qu’il sort de la
/// liste : l’image se montre alors telle quelle.
pub fn glyph_of(svg: &[u8]) -> Option<Value> {
    const ROOT: [&str; 7] = ["viewBox", "width", "height", "x", "y", "preserveAspectRatio", "baseProfile"];
    let text = std::str::from_utf8(svg).ok()?.trim_start_matches('\u{feff}');
    let mut reader = Reader::from_str(text);
    let mut inks = Inks::default();
    let mut nodes = Vec::new();
    let mut root: Option<String> = None;
    // Un niveau par élément ouvert : sa présentation, et s’il accepte des formes (`svg`, `g`).
    let mut open: Vec<(Attributes, bool)> = Vec::new();
    // Profondeur dans un titre ou une description : rien ne s’y dessine.
    let mut skipping = 0usize;
    loop {
        let event = reader.read_event().ok()?;
        let empty = matches!(event, Event::Empty(_));
        match event {
            Event::Eof => break,
            Event::Start(_) if skipping > 0 => skipping += 1,
            Event::End(_) if skipping > 0 => skipping -= 1,
            _ if skipping > 0 => {}
            Event::Start(element) | Event::Empty(element) => {
                let tag = element.name().as_ref().to_string();
                if ["title", "desc", "metadata", "sodipodi:namedview"].contains(&tag.as_str()) {
                    skipping = usize::from(!empty);
                    continue;
                }
                let own = attributes(&element)?;
                let (style, container) = match open.last() {
                    None => {
                        if tag != "svg" || root.is_some() {
                            return None;
                        }
                        let known = |key: &str| ROOT.contains(&key) || PRESENTATION.contains(&key) || silent(key);
                        if !own.keys().all(|key| known(key)) {
                            return None;
                        }
                        root = Some(view_box(&own)?);
                        (inherit(&Attributes::new(), &own)?, true)
                    }
                    Some((parent, true)) => {
                        let style = inherit(parent, &own)?;
                        if tag == "g" {
                            if !own.keys().all(|key| PRESENTATION.contains(&key.as_str()) || silent(key)) {
                                return None;
                            }
                            (style, true)
                        } else {
                            nodes.push(node(&tag, &own, &style, &mut inks)?);
                            if nodes.len() > MAX_NODES {
                                return None;
                            }
                            (style, false)
                        }
                    }
                    // Une forme ne contient rien qui se dessine.
                    Some((_, false)) => return None,
                };
                if !empty {
                    open.push((style, container));
                }
            }
            Event::End(_) => {
                open.pop()?;
            }
            _ => {}
        }
    }
    if nodes.is_empty() || !open.is_empty() || !inks.single() {
        return None;
    }
    let glyph = json!({ "viewBox": root?, "nodes": nodes });
    (glyph.to_string().len() <= MAX_GLYPH).then_some(glyph)
}

fn library() -> &'static BTreeMap<String, Vec<(String, BTreeMap<String, String>)>> {
    static LIBRARY: OnceLock<BTreeMap<String, Vec<(String, BTreeMap<String, String>)>>> = OnceLock::new();
    // Écrit par `scripts/icon-library.mjs`, que `pnpm check` relit.
    LIBRARY.get_or_init(|| serde_json::from_str(include_str!("../agent_icon_library.json")).unwrap_or_default())
}

/// Le SVG d’une icône Lucide, par son nom (« bike », « shuttlecock »).
pub fn library_svg(name: &str) -> Option<String> {
    let nodes = library().get(name)?;
    let shapes: String = nodes
        .iter()
        .map(|(tag, attributes)| {
            let attributes: String = attributes.iter().map(|(key, value)| format!(" {key}=\"{value}\"")).collect();
            format!("<{tag}{attributes}/>")
        })
        .collect();
    Some(format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" \
         stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\">{shapes}</svg>"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// L’icône de l’agent Badminton, dessinée par Builder.
    const BADMINTON: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
  <path d="M4.52 14.98L9.02 19.48L8.06 20.45A3.19 3.19 0 0 1 3.55 15.94Z"/>
  <path d="M4.52 14.98L9.6 3.59A2.58 2.58 0 0 1 13.66 6.74A2.58 2.58 0 0 1 17.26 10.34A2.58 2.58 0 0 1 20.41 14.4L9.02 19.48"/>
  <path d="M9.6 12.34L13.66 6.74"/>
  <path d="M11.66 14.4L17.26 10.34"/>
</svg>"#;

    fn svg(inside: &str) -> String {
        format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24">{inside}</svg>"#)
    }

    #[test]
    fn the_badminton_icon_is_a_drawing_of_four_shapes() {
        let glyph = glyph_of(BADMINTON.as_bytes()).unwrap();
        assert_eq!(glyph["viewBox"], "0 0 24 24");
        let nodes = glyph["nodes"].as_array().unwrap();
        assert_eq!(nodes.len(), 4);
        assert_eq!(nodes[2][0], "path");
        assert_eq!(nodes[2][1]["d"], "M9.6 12.34L13.66 6.74");
        assert_eq!((&nodes[2][1]["fill"], &nodes[2][1]["stroke"]), (&json!("none"), &json!("currentColor")));
        assert_eq!(nodes[2][1]["stroke-width"], "2");
        assert_eq!(nodes[2][1]["stroke-linecap"], "round");
    }

    #[test]
    fn a_fixed_black_or_grey_takes_the_text_color() {
        for color in ["#000", "#181717", "black", "rgb(51, 51, 51)", "#FFFFFF"] {
            let glyph = glyph_of(svg(&format!(r#"<g fill="{color}"><path d="M0 0h24v24z"/></g>"#)).as_bytes()).unwrap();
            assert_eq!(glyph["nodes"][0][1]["fill"], "currentColor", "{color}");
        }
        // Sans couleur écrite, SVG peint en noir.
        assert_eq!(glyph_of(svg("<title>X</title><circle cx=\"12\" cy=\"12\" r=\"4\"/>").as_bytes()).unwrap()["nodes"][0][1]["fill"], "currentColor");
        // Sans `viewBox` : la largeur et la hauteur.
        let sized = r#"<svg xmlns="http://www.w3.org/2000/svg" width="48px" height="48"><rect width="4" height="4"/></svg>"#;
        assert_eq!(glyph_of(sized.as_bytes()).unwrap()["viewBox"], "0 0 48 48");
    }

    #[test]
    fn a_logo_of_several_colors_keeps_them() {
        for inside in [
            r##"<path fill="#26A5E4" d="M0 0h1z"/>"##,
            r##"<path fill="#000" d="M0 0h1z"/><path fill="#fff" d="M1 1h1z"/>"##,
            r##"<path fill="currentColor" d="M0 0h1z"/><path fill="#fff" d="M1 1h1z"/>"##,
            r##"<path d="M0 0h1z"/><path fill="#fff" d="M1 1h1z"/>"##,
        ] {
            assert_eq!(glyph_of(svg(inside).as_bytes()), None, "{inside}");
        }
    }

    #[test]
    fn nothing_outside_the_list_gets_through() {
        for inside in [
            "<script>alert(1)</script>",
            r#"<path d="M0 0h1z" onclick="alert(1)"/>"#,
            r#"<path d="M0 0h1z" href="https://evil.example"/>"#,
            r#"<path d="M0 0h1z" style="fill:url(https://evil.example/x)"/>"#,
            r#"<path d="M0 0h1z" fill="url(#g)"/>"#,
            r#"<path d="M0 0h1z" transform="scale(2)"/>"#,
            r#"<g transform="scale(2)"><path d="M0 0h1z"/></g>"#,
            r#"<path d="M0 0h1z'/><script"/>"#,
            r#"<image width="1" height="1"/>"#,
            r#"<text>a</text>"#,
            r#"<style>path{fill:red}</style><path d="M0 0h1z"/>"#,
            r#"<a href="javascript:alert(1)"><path d="M0 0h1z"/></a>"#,
            r#"<path d="M0 0h1z"><set attributeName="d"/></path>"#,
            r#"<linearGradient id="g"/><path d="M0 0h1z"/>"#,
            "",
        ] {
            assert_eq!(glyph_of(svg(inside).as_bytes()), None, "{inside}");
        }
        let loud = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 2 2" onload="alert(1)"><path d="M0 0h1z"/></svg>"#;
        assert_eq!(glyph_of(loud.as_bytes()), None);
        assert_eq!(glyph_of(b"<html></html>"), None);
    }

    #[test]
    fn every_library_icon_is_a_drawing() {
        assert!(library().len() > 1600);
        for name in library().keys() {
            assert!(glyph_of(library_svg(name).unwrap().as_bytes()).is_some(), "{name}");
        }
        assert!(library_svg("shuttlecock").is_some() && library_svg("bike").is_some());
        assert_eq!(library_svg("licorne-absente"), None);
    }
}
