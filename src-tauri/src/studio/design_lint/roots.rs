//! La racine d’une page du panneau de droite.

use std::collections::BTreeMap;

use oxc::ast::ast::{Expression, Statement, JSXElementName};

use super::bodies::{components, Body, DefaultExport, Returns};
use super::catalog::PANEL_ROOTS;
use super::elements::element_name;

/// Ce que rend une expression, à sa racine : un élément JSX nommé, autre chose, ou rien (`null`).
fn root_problem<'b, 'a>(
    expression: &'b Expression<'a>,
    named: &BTreeMap<String, Body<'b, 'a>>,
    socle: &BTreeMap<String, String>,
    depth: usize,
) -> Option<(u32, String)> {
    let not_drawer = |offset: u32, what: String| {
        Some((
            offset,
            format!(
                "Une page placée en panneau (`placement: {{ kind: \"panel\" }}`) rend un `<Drawer>` de `socle-ui` à sa racine, pas {what} : un panneau de droite ne contient qu’un `Drawer` (sections, propriétés, actions) (DESIGN.md, section 6)."
            ),
        ))
    };
    match expression.without_parentheses() {
        Expression::NullLiteral(_) => None,
        Expression::ConditionalExpression(choice) => root_problem(&choice.consequent, named, socle, depth)
            .or_else(|| root_problem(&choice.alternate, named, socle, depth)),
        Expression::LogicalExpression(logical) => root_problem(&logical.right, named, socle, depth),
        Expression::JSXElement(element) => {
            let opening = &element.opening_element;
            let Some((local, intrinsic)) = element_name(&opening.name) else {
                return not_drawer(opening.span.start, "cet élément".to_string());
            };
            let member = matches!(opening.name, JSXElementName::MemberExpression(_));
            if !member && socle.get(&local).is_some_and(|imported| PANEL_ROOTS.contains(&imported.as_str())) {
                return None;
            }
            // Un composant du fichier qui rend lui-même le Drawer convient.
            if !member && !intrinsic && depth < 4 {
                if let Some(body) = named.get(&local) {
                    return panel_body_problem(body, named, socle, depth + 1)
                        .map(|(_, message)| (opening.span.start, message));
                }
            }
            not_drawer(opening.span.start, format!("`<{local}>`"))
        }
        Expression::JSXFragment(fragment) => not_drawer(fragment.span.start, "un fragment `<>…</>`".to_string()),
        other => not_drawer(oxc::span::GetSpan::span(other).start, "cette expression".to_string()),
    }
}

fn panel_body_problem<'b, 'a>(
    body: &Body<'b, 'a>,
    named: &BTreeMap<String, Body<'b, 'a>>,
    socle: &BTreeMap<String, String>,
    depth: usize,
) -> Option<(u32, String)> {
    let returns = Returns::of(body);
    // Un composant qui ne rend jamais que `null` n'a pas de Drawer.
    if returns.iter().all(|expression| matches!(expression.without_parentheses(), Expression::NullLiteral(_))) {
        return Some((
            0,
            "Une page placée en panneau rend un `<Drawer>` de `socle-ui` à sa racine (DESIGN.md, section 6).".to_string(),
        ));
    }
    returns.into_iter().find_map(|expression| root_problem(expression, named, socle, depth))
}

/// Une page placée en panneau rend un `Drawer` (ou l’ancien nom `DetailPanel`) de socle-ui à sa racine.
pub(super) fn panel_root_problem(body: &[Statement], socle: &BTreeMap<String, String>) -> Option<(u32, String)> {
    let (named, default) = components(body);
    let default = match &default {
        Some(DefaultExport::Body(body)) => Some(body),
        Some(DefaultExport::Named(name)) => named.get(name),
        None => None,
    };
    let Some(default) = default else {
        return Some((
            0,
            "Une page placée en panneau exporte par défaut un composant qui rend un `<Drawer>` de `socle-ui` (DESIGN.md, section 6).".to_string(),
        ));
    };
    panel_body_problem(default, &named, socle, 0)
}
