//! Les règles lues élément par élément, pendant le parcours de la page.

use std::collections::{BTreeMap, BTreeSet};

use oxc::ast::ast::{Expression, JSXAttribute, JSXAttributeItem, JSXAttributeName, JSXAttributeValue, JSXChild, JSXElement, JSXElementName, JSXExpression, JSXOpeningElement, ObjectExpression, StringLiteral, TemplateLiteral};
use oxc::ast_visit::{walk, Visit};

use super::catalog::*;
use super::roots::PANEL_ROOTS;
use super::Placement;
use crate::studio::transpile::Diagnostic;


pub(super) struct Lint<'s> {
    pub(super) source: &'s str,
    /// La page importe une librairie npm : elle peut lui donner un conteneur (`<div ref>`), les balises HTML n’y
    /// sont donc pas relevées.
    pub(super) uses_library: bool,
    /// Noms locaux importés de socle-ui (nom local → nom exporté).
    pub(super) socle: BTreeMap<String, String>,
    /// La page est placée dans les Réglages (`placement: { kind: "settings" }`).
    pub(super) settings: bool,
    /// Où la page est placée (zone principale, Réglages, panneau de droite).
    pub(super) placement: Placement,
    /// Éléments JSX qui entourent celui qu’on relit (nom Socle quand il vient de socle-ui).
    pub(super) stack: Vec<String>,
    /// Profondeur des attributs où un `Button` est à sa place (pied de `Modal`, action d’`EmptyState`…).
    pub(super) button_allowed: u32,
    /// Composants de socle-ui rendus par la page.
    pub(super) rendered: BTreeSet<String>,
    /// Un gabarit de la page montre le cadre de dépôt (`isDraggingFiles`).
    pub(super) drop_frame: bool,
    /// Noms locaux importés de `lucide-react` (nom local → nom exporté).
    pub(super) lucide: BTreeMap<String, String>,
    /// `client` du SDK : son nom dans le fichier, où il est importé, ses usages permis et s’il en a un autre.
    pub(super) client: Option<(String, u32)>,
    pub(super) client_listed: BTreeSet<u32>,
    pub(super) client_called: bool,
    /// Texte de chaque objet littéral et de chaque élément JSX qui entoure celui qu’on relit (pour un élément : sa
    /// balise ouvrante et son texte direct). Le dernier est l’action ou le bouton qui porte une icône.
    pub(super) contexts: Vec<String>,
    pub(super) found: Vec<Diagnostic>,
}

pub(super) fn element_name(name: &JSXElementName) -> Option<(String, bool)> {
    match name {
        JSXElementName::Identifier(identifier) => Some((identifier.name.to_string(), true)),
        JSXElementName::IdentifierReference(reference) => Some((reference.name.to_string(), false)),
        JSXElementName::MemberExpression(member) => Some((member.property.name.to_string(), false)),
        JSXElementName::NamespacedName(_) | JSXElementName::ThisExpression(_) => None,
    }
}

pub(super) fn attribute_name(attribute: &JSXAttribute) -> Option<String> {
    match &attribute.name {
        JSXAttributeName::Identifier(identifier) => Some(identifier.name.to_string()),
        JSXAttributeName::NamespacedName(_) => None,
    }
}

pub(super) fn attribute<'b, 'a>(opening: &'b JSXOpeningElement<'a>, wanted: &str) -> Option<&'b JSXAttribute<'a>> {
    opening.attributes.iter().find_map(|item| match item {
        JSXAttributeItem::Attribute(attribute) if attribute_name(attribute).as_deref() == Some(wanted) => {
            Some(&**attribute)
        }
        _ => None,
    })
}

/// Texte écrit dans un élément JSX (ses enfants texte et ses chaînes), pour juger son libellé.
pub(super) fn element_text(source: &str, element: &JSXElement) -> String {
    let mut text = String::new();
    for child in &element.children {
        match child {
            JSXChild::Text(found) => text.push_str(found.value.as_str()),
            JSXChild::ExpressionContainer(container) => {
                let span = container.span;
                text.push_str(source.get(span.start as usize..span.end as usize).unwrap_or_default().trim_matches(['{', '}', '"', '\'', '`', ' ']));
            }
            _ => {}
        }
    }
    if let Some(label) = attribute(&element.opening_element, "label") {
        if let Some(JSXAttributeValue::StringLiteral(value)) = &label.value {
            text.push_str(value.value.as_str());
        }
    }
    text
}

pub(super) fn is_color(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    if ["rgb(", "rgba(", "hsl(", "hsla(", "oklch(", "oklab(", "lab(", "lch(", "hwb("].iter().any(|f| lower.contains(f)) {
        return true;
    }
    let bytes = lower.as_bytes();
    let mut index = 0;
    while let Some(offset) = lower[index..].find('#') {
        let start = index + offset + 1;
        let digits = bytes[start..].iter().take_while(|byte| byte.is_ascii_hexdigit()).count();
        let after = bytes.get(start + digits).copied();
        let ends = after.is_none_or(|byte| !(byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_'));
        // Un fragment d’adresse (`#section`) n’est pas une couleur : seules 3, 4, 6 ou 8 chiffres hexadécimaux.
        if ends && matches!(digits, 3 | 4 | 6 | 8) && (start < 2 || bytes[start - 2] != b'&') {
            return true;
        }
        index = start;
    }
    false
}

impl Lint<'_> {
    pub(super) fn report(&mut self, offset: u32, message: String) {
        let offset = (offset as usize).min(self.source.len());
        let before = &self.source[..offset];
        let line = before.bytes().filter(|byte| *byte == b'\n').count() as u32 + 1;
        let column = before.rsplit('\n').next().map_or(0, |text| text.chars().count()) as u32 + 1;
        // Une même remarque à la même ligne n’est dite qu’une fois.
        if self.found.iter().any(|known| known.line == Some(line) && known.message == message) {
            return;
        }
        self.found.push(Diagnostic { message, line: Some(line), column: Some(column) });
    }

    fn socle_name(&self, local: &str) -> Option<&str> {
        self.socle.get(local).map(String::as_str)
    }

    fn check_element(&mut self, element: &JSXElement) {
        let opening = &element.opening_element;
        let Some((local, intrinsic)) = element_name(&opening.name) else { return };
        let start = opening.span.start;
        // Un composant Socle se reconnaît par son import, même renommé (`Button as B`).
        let name = self.socle_name(&local).map(str::to_string).unwrap_or_else(|| local.clone());
        let from_socle = self.socle.contains_key(&local);

        // Jamais de cartes (`coquille.json`, « interdits ») : `Card`, `StatusTiles`, une `PageSection` encadrée.
        if from_socle {
            if let Some(item) = crate::space::api::coquille::forbidden_component(&name) {
                self.report(
                    start,
                    format!(
                        "Jamais de cartes : `<{local}>` refusé. {}. À la place : {} (docs/alfred/guides/regles-page.md, « Jamais de cartes »).",
                        item.raison, item.a_la_place
                    ),
                );
            }
            for item in crate::space::api::coquille::get().interdits.options.iter().filter(|item| item.composant == name) {
                if let Some(found) = attribute(opening, &item.option) {
                    self.report(
                        found.span.start,
                        format!(
                            "Jamais de cartes : `{}` sur `<{local}>` refusé. {}. À la place : {}.",
                            item.option, item.raison, item.a_la_place
                        ),
                    );
                }
            }
        }

        for forbidden in ["style", "className"] {
            if let Some(found) = attribute(opening, forbidden) {
                let what = if from_socle { "un composant de socle-ui" } else { "une page" };
                self.report(
                    found.span.start,
                    format!(
                        "Style propre interdit : `{forbidden}` sur `<{local}>` ({what}). Régler les options du composant (`variant`, `size`, `tone`, `width`, `density`) ou composer avec `Stack` et `Row` de `@alfred/kit` (DESIGN.md, règle 5)."
                    ),
                );
            }
        }

        if intrinsic && !self.uses_library && !ALLOWED_TAGS.contains(&name.as_str()) {
            let instead = match name.as_str() {
                "div" | "section" | "header" | "footer" | "main" | "aside" | "nav" => {
                    "un gabarit (`Page` et `PageSection`, `ListPage`, `DetailPage`), ou `Stack` et `Row` de `@alfred/kit`"
                }
                "span" | "p" | "strong" | "em" | "small" | "b" | "i" | "label" => "`Text` de `@alfred/kit`",
                "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => "le `title` d’une `PageSection` (le nom de la page est dans la barre du haut)",
                "button" => "une `Action` passée au gabarit, ou `Button` / `IconButton` de `socle-ui`",
                "a" => "`Link` de `socle-ui`",
                "input" => "`TextInput`, `Checkbox`, `Toggle` ou `RadioButtonGroup` de `socle-ui`",
                "select" => "`Select` de `socle-ui`",
                "textarea" => "`TextArea` de `socle-ui`",
                "table" | "thead" | "tbody" | "tr" | "td" | "th" => "`Table` de `socle-ui`, ou `ListPage`",
                "ul" | "ol" | "li" => "`List` de `socle-ui`",
                "dl" | "dt" | "dd" => "les `fields` d’un `Drawer`",
                "hr" => "`Separator` de `socle-ui`",
                "pre" | "code" => "`Code` de `socle-ui` (un journal : `LogViewer` ; une console : `Terminal`)",
                "img" => "`DocumentViewer` de `socle-ui` (ou `Avatar` pour une personne)",
                "style" => "les tokens de socle-ui : une page n’a pas de feuille de style",
                _ => "un composant de `socle-ui`",
            };
            self.report(start, format!("Balise HTML `<{name}>` dans une page : utiliser {instead} (DESIGN.md, règle 5)."));
        }

        if !intrinsic {
            if let Some((_, instead)) = SHELL_PARTS.iter().find(|(part, _)| *part == name) {
                if from_socle {
                    self.report(start, format!("`<{name}>` n’a pas sa place dans une page : c’est {instead}."));
                }
            }
        }

        for (component, wanted, example) in NAMED {
            if name == component && from_socle && attribute(opening, wanted).is_none() {
                self.report(
                    start,
                    format!(
                        "`<{name}>` sans `{wanted}` : nommer ce qu’il montre ({example}), lu par les lecteurs d’écran (spec {name})."
                    ),
                );
            }
        }
        if name == "Terminal" && from_socle && attribute(opening, "engine").is_none() {
            self.report(
                start,
                "`<Terminal>` sans moteur : `engine={loadTerminal}` (de `@alfred/sdk`), puis `connection={{ send, subscribe }}` pour le brancher au programme (DESIGN.md, section 8).".to_string(),
            );
        }
        if name == "DiffView"
            && from_socle
            && attribute(opening, "patch").is_none()
            && (attribute(opening, "before").is_none() || attribute(opening, "after").is_none())
        {
            self.report(
                start,
                "`<DiffView>` sans contenu : `before` et `after` (deux textes) ou `patch` (le `text` de `git.diff`) (spec DiffView).".to_string(),
            );
        }
        if name == "DocumentViewer" && from_socle && attribute(opening, "loadPdf").is_none() {
            self.report(
                start,
                "`<DocumentViewer>` sans `loadPdf` : un PDF resterait en erreur. Passer `loadPdf={loadPdf}` (de `@alfred/sdk`) (DESIGN.md, section 8).".to_string(),
            );
        }

        // Dans Alfred, le système capte le glisser-déposer : le cadre d’une page ne reçoit jamais `onDropFiles`.
        if from_socle && DROP_TEMPLATES.contains(&name.as_str()) {
            if attribute(opening, "onDropFiles").is_some() {
                self.report(
                    start,
                    format!(
                        "`onDropFiles` de `<{name}>` ne reçoit rien dans Alfred : le système capte le dépôt, le cadre d’une page ne le voit pas. Écrire `const depot = useFileDrop({{ accept, onFiles }})` (de `@alfred/sdk`) et `isDraggingFiles={{depot.isDraggingFiles}}` sur le gabarit (SDK.md, section 9)."
                    ),
                );
            }
            if attribute(opening, "isDraggingFiles").is_some() {
                self.drop_frame = true;
            }
        }

        if from_socle {
            self.rendered.insert(name.clone());
        }

        // Une action d’arrêt a une icône pleine : le carré vide de lucide se lit comme une case à cocher (D-437).
        // Heuristique : un `Square` sans `fill` (ou `fill="none"`) dont l’action ou le bouton qui le porte (objet
        // littéral ou élément JSX le plus proche) parle d’arrêt. Un carré décoratif ou une case ne bloque pas.
        let lucide = self.lucide.get(&local).map(String::as_str);
        if lucide.is_some_and(|icon| EMPTY_SQUARES.contains(&icon)) {
            let filled = attribute(opening, "fill").is_some_and(|fill| match &fill.value {
                Some(JSXAttributeValue::StringLiteral(value)) => !matches!(value.value.as_str(), "none" | "transparent" | ""),
                _ => true,
            });
            let stops = self.contexts.last().is_some_and(|around| {
                let around = around.to_lowercase();
                STOP_WORDS.iter().any(|word| around.contains(word))
            });
            if !filled && stops {
                self.report(
                    start,
                    format!("Icône d’arrêt vide : refusée. `<{local}>` de lucide sans `fill` est un carré vide, qui se lit comme une case à cocher. Écrire `<{local} fill=\"currentColor\" />` ou prendre `CircleStop`, avec le libellé « Arrêter » en info-bulle et une confirmation (recette `TrackingBoard`, D-437)."),
                );
            }
        }

        // Une courbe porte sa dernière valeur et son unité, sinon elle décore sans informer (D-435).
        if name == "Sparkline" && from_socle && attribute(opening, "formatValue").is_none() {
            self.report(
                start,
                "`<Sparkline>` sans `formatValue` : refusée. Une courbe porte sa dernière valeur et son unité, sinon elle ne s’affiche pas. Passer `formatValue` (« 4 min », « 86 k€ »), et `fromZero` pour une durée, une taille ou un compte. Un chiffre clé avec sa courbe : `Card variant=\"metric\"` et `trend` (spec Chart, D-435).".to_string(),
            );
        }
        if name == "Button"
            && from_socle
            && !self.stack.is_empty()
            && self.button_allowed == 0
            && !self.stack.iter().any(|around| around == "Popover")
        {
            self.report(
                start,
                "`<Button>` posé dans le contenu de la page : refusé. Un bouton n’a sa place qu’au pied d’une `Modal`, dans l’action d’un `EmptyState`, au pied d’une section de `Drawer` ou dans un `Popover`. Ailleurs, décrire une `Action` (`{ id, label, icon, onPress, primary }`) et la passer au gabarit de sa zone : `actions` de `ListPage`, `DetailPage`, `Page` ou `PageSection`, `rowActions`, `header.actions` du `Drawer` (PLACEMENT.md, section 6 ; DESIGN.md, règle 2).".to_string(),
            );
        }
        if name == "Tabs" && from_socle {
            self.report(
                start,
                "`<Tabs>` dans le contenu de la page : refusé. Les onglets sont ceux de la barre du haut, dessinés par Alfred (spec Tabs, « Exclus » : pas d’onglets dans le contenu). Une vue de la section est un onglet fixe (`place_page` avec `{ \"kind\": \"tab\" }`), un élément ouvert un onglet fermable (`views.open`) ; un mode d’affichage ou une période, un `SegmentedControl` dans la `toolbar` de `Page` (PLACEMENT.md, section 5).".to_string(),
            );
        }

        // Zones strictes (PLACEMENT.md, section 2 ; layout-rules de socle-ui) : le contenu porte le gabarit, et rien
        // d’autre. Le retour, le changement de page et les vues sont dans la barre du haut, l’élément choisi au panneau.
        if from_socle
            && matches!(name.as_str(), "Button" | "IconButton" | "Link")
            && self.button_allowed == 0
            && !self.stack.iter().any(|around| matches!(around.as_str(), "Popover" | "Modal" | "Dialog" | "DropdownMenu"))
        {
            let press = attribute(opening, "onPress")
                .and_then(|found| self.source.get(found.span.start as usize..found.span.end as usize))
                .unwrap_or_default();
            let label = element_text(self.source, element);
            let navigates = ["navigate(", "views.close(", "views.open(", "history.back", "openWindow("]
                .iter()
                .any(|call| press.contains(call));
            let back = ["Retour", "Précédent", "Revenir", "←"].iter().any(|word| label.trim_start().starts_with(word));
            if navigates || back {
                self.report(
                    start,
                    format!(
                        "Navigation dans le contenu : refusée (`<{name}>` qui {}). Le retour et le changement de page sont dans la barre du haut : `back` de `DetailPage`, les onglets de vues (`views.open`, onglets fixes), les entrées du menu. Un élément s’ouvre par `onOpen` du gabarit, une autre page par une action du gabarit (à droite de son bandeau) (PLACEMENT.md, section 5).",
                        if back { "ramène en arrière" } else { "change de page ou de vue" }
                    ),
                );
            }
        }
        if from_socle && self.placement == Placement::Page {
            let inside = |names: &[&str]| self.stack.iter().any(|around| names.contains(&around.as_str()));
            let in_overlay = inside(&["Drawer", "Modal", "Dialog", "Popover"]);
            let in_block = inside(&["PageGrid", "PageSection", "Page"]);
            if name == "PropertyRow" && !in_overlay {
                self.report(
                    start,
                    "`<PropertyRow>` dans le contenu de la page : refusé. Les propriétés de l’élément choisi vont au panneau de droite (`Drawer`, `place_page` avec `{ \"kind\": \"panel\" }`), que la page nourrit par `shell.publish` (PLACEMENT.md, section 2 ; DESIGN.md, section 6).".to_string(),
                );
            }
            if matches!(name.as_str(), "DetailPage" | "ListPage") && in_block {
                self.report(
                    start,
                    format!(
                        "`<{name}>` posée dans un bloc : refusé. Une liste et la fiche d’un élément ne vont pas côte à côte dans le contenu : la liste prend toute la page (`ListPage`), la fiche de l’élément choisi va au panneau de droite, l’élément ouvert en entier dans un onglet (`views.open` puis `DetailPage`) (recette `ListDetail`, PLACEMENT.md, section 2)."
                    ),
                );
            }
        }

        if from_socle && matches!(name.as_str(), "Button" | "IconButton" | "Link") && attribute(opening, "onClick").is_some() {
            self.report(
                start,
                format!("`onClick` n’existe pas sur `<{name}>` de socle-ui : écrire `onPress` (spec {name})."),
            );
        }

        if ACTION_OWNERS.contains(&name.as_str()) || (PANEL_ROOTS.contains(&name.as_str()) && from_socle) {
            if let Some(actions) = attribute(opening, "actions") {
                let jsx = match &actions.value {
                    Some(JSXAttributeValue::Element(_) | JSXAttributeValue::Fragment(_)) => true,
                    Some(JSXAttributeValue::ExpressionContainer(container)) => matches!(
                        container.expression,
                        JSXExpression::JSXElement(_) | JSXExpression::JSXFragment(_)
                    ),
                    _ => false,
                };
                if jsx {
                    self.report(
                        actions.span.start,
                        format!(
                            "`actions` de `<{name}>` reçoit une liste d’`Action` (`{{ id, label, icon, onPress, primary, danger }}`), pas des boutons : le gabarit choisit icône, texte ou menu « … » (DESIGN.md, section 4)."
                        ),
                    );
                }
            }
        }

        if self.settings && from_socle {
            if name == "Page" {
                if let Some(width) = attribute(opening, "width") {
                    self.report(
                        width.span.start,
                        "Une page des Réglages prend toute la largeur de la rubrique : retirer `width` de `<Page>` (DESIGN.md, section 7).".to_string(),
                    );
                }
            }
            if name == "FormPage" {
                self.report(
                    start,
                    "Pas de `<FormPage>` dans les Réglages : un réglage s’applique tout de suite (`Toggle`, `Select`, `TextInput` qui enregistre à la sortie du champ) ; une saisie plus longue passe par `useOpenForm()` depuis un bouton (DESIGN.md, section 7).".to_string(),
                );
            }
        }
    }

    /// Un panneau de droite n’attend rien et ne configure rien : le détail n’existe qu’avec un élément choisi, les
    /// autres usages montrent leur contenu tout de suite.
    fn check_panel_wait(&mut self, offset: u32, text: &str) {
        if self.placement != Placement::Panel {
            return;
        }
        let lower = text.to_lowercase();
        if ["sélectionnez", "selectionnez", "aucun élément sélectionné", "configurer un compte", "cliquez sur"]
            .iter()
            .any(|wait| lower.contains(wait))
        {
            self.report(
                offset,
                format!("Texte d’attente dans le panneau de droite : refusé (« {} »). Un panneau de détail n’existe que quand un élément est choisi : Alfred ne l’affiche pas sans sélection. Un autre panneau (assistant, outils, aperçu, activité) montre son contenu tout de suite, ou l’état vide de son composant. La configuration d’un compte se fait dans la page (guides/page.md, « Le panneau de droite »).", text.trim()),
            );
        }
    }

    fn check_text(&mut self, offset: u32, text: &str) {
        if is_color(text) {
            self.report(
                offset,
                "Couleur en dur interdite : le sens passe par un ton (`tone` d’un `Badge`, statut d’une colonne), et une librairie reçoit les tokens Socle (`var(--fg)`, `var(--accent)`, `var(--line)`) (DESIGN.md, règle 5).".to_string(),
            );
        }
    }
}

impl<'a> Visit<'a> for Lint<'_> {
    fn visit_jsx_element(&mut self, element: &JSXElement<'a>) {
        self.check_element(element);
        let name = element_name(&element.opening_element.name)
            .map(|(local, _)| self.socle_name(&local).map(str::to_string).unwrap_or(local))
            .unwrap_or_default();
        self.stack.push(name);
        let opening = element.opening_element.span;
        let mut around = self.source.get(opening.start as usize..opening.end as usize).unwrap_or_default().to_string();
        around.push_str(&element_text(self.source, element));
        self.contexts.push(around);
        walk::walk_jsx_element(self, element);
        self.contexts.pop();
        self.stack.pop();
    }

    fn visit_object_expression(&mut self, object: &ObjectExpression<'a>) {
        let span = object.span;
        self.contexts.push(self.source.get(span.start as usize..span.end as usize).unwrap_or_default().to_string());
        walk::walk_object_expression(self, object);
        self.contexts.pop();
    }

    fn visit_jsx_attribute(&mut self, attribute: &JSXAttribute<'a>) {
        let owner = self.stack.last().map(String::as_str).unwrap_or_default();
        let slot = attribute_name(attribute)
            .is_some_and(|name| BUTTON_SLOTS.iter().any(|(element, wanted)| *element == owner && *wanted == name));
        if slot {
            self.button_allowed += 1;
        }
        walk::walk_jsx_attribute(self, attribute);
        if slot {
            self.button_allowed -= 1;
        }
    }

    fn visit_string_literal(&mut self, literal: &StringLiteral<'a>) {
        self.check_text(literal.span.start, literal.value.as_str());
        self.check_panel_wait(literal.span.start, literal.value.as_str());
    }

    fn visit_template_literal(&mut self, literal: &TemplateLiteral<'a>) {
        for quasi in &literal.quasis {
            self.check_text(quasi.span.start, quasi.value.raw.as_str());
            self.check_panel_wait(quasi.span.start, quasi.value.raw.as_str());
        }
        walk::walk_template_literal(self, literal);
    }

    /// Tout usage du `client` du SDK autre que `client(id).instances()`.
    fn visit_identifier_reference(&mut self, identifier: &oxc::ast::ast::IdentifierReference<'a>) {
        let is_client = self.client.as_ref().is_some_and(|(name, _)| name == identifier.name.as_str());
        if is_client && !self.client_listed.contains(&identifier.span.start) {
            self.client_called = true;
        }
    }

    /// Une valeur typée se formate par son `type` (colonne, champ, `FormattedValue`), pas par la page.
    fn visit_static_member_expression(&mut self, member: &oxc::ast::ast::StaticMemberExpression<'a>) {
        if let (Expression::CallExpression(call), "instances") = (&member.object, member.property.name.as_str()) {
            if let Expression::Identifier(callee) = &call.callee {
                if self.client.as_ref().is_some_and(|(name, _)| name == callee.name.as_str()) {
                    self.client_listed.insert(callee.span.start);
                }
            }
        }
        let name = member.property.name.as_str();
        if ["toLocaleDateString", "toLocaleTimeString", "toLocaleString", "DateTimeFormat", "NumberFormat", "RelativeTimeFormat"].contains(&name) {
            self.report(
                member.span.start,
                format!("Avertissement : la page formate une valeur elle-même (`{name}`). Une date, une durée, un montant ou un nombre passe brut avec son `type` : colonne de `ListPage` ou de `Table`, champ de `Drawer`, `meta` typée, ou `<FormattedValue type=\"relative\" value={{…}} />` (DESIGN.md, section 11)."),
            );
        }
        walk::walk_static_member_expression(self, member);
    }

    fn visit_jsx_child(&mut self, child: &JSXChild<'a>) {
        if let JSXChild::Text(text) = child {
            self.check_text(text.span.start, text.value.as_str());
        }
        walk::walk_jsx_child(self, child);
    }
}
