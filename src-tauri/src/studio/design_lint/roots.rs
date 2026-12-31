//! Les composants du fichier, ce qu’ils rendent, et la racine d’une page du panneau de droite.

use std::collections::BTreeMap;

use oxc::ast::ast::{ArrowFunctionBody, ArrowFunctionExpression, Declaration, ExportDefaultDeclarationKind, Expression, Function, FunctionBody, ReturnStatement, Statement, JSXElementName};

use super::element_rules::element_name;

pub(super) enum Body<'b, 'a> {
    Statements(&'b FunctionBody<'a>),
    Expression(&'b Expression<'a>),
}

pub(super) fn function_body<'b, 'a>(function: &'b Function<'a>) -> Option<Body<'b, 'a>> {
    function.body.as_deref().map(Body::Statements)
}

pub(super) fn arrow_body<'b, 'a>(arrow: &'b ArrowFunctionExpression<'a>) -> Option<Body<'b, 'a>> {
    match &arrow.body {
        ArrowFunctionBody::FunctionBody(body) => Some(Body::Statements(body)),
        other => other.as_expression().map(Body::Expression),
    }
}

pub(super) fn expression_body<'b, 'a>(expression: &'b Expression<'a>) -> Option<Body<'b, 'a>> {
    match expression.without_parentheses() {
        Expression::ArrowFunctionExpression(arrow) => arrow_body(arrow),
        Expression::FunctionExpression(function) => function_body(function),
        _ => None,
    }
}

/// Expressions rendues par un corps, sans entrer dans les fonctions qu’il déclare.
#[derive(Default)]
pub(super) struct Returns<'b, 'a> {
    pub(super) found: Vec<&'b Expression<'a>>,
}

impl<'b, 'a> Returns<'b, 'a> {
    pub(super) fn of(body: &Body<'b, 'a>) -> Vec<&'b Expression<'a>> {
        match body {
            Body::Expression(expression) => vec![*expression],
            Body::Statements(body) => {
                let mut returns = Returns::default();
                for statement in &body.statements {
                    returns.statement(statement);
                }
                returns.found
            }
        }
    }

    pub(super) fn statement(&mut self, statement: &'b Statement<'a>) {
        match statement {
            Statement::ReturnStatement(ret) => self.ret(ret),
            Statement::BlockStatement(block) => block.body.iter().for_each(|inner| self.statement(inner)),
            Statement::IfStatement(branch) => {
                self.statement(&branch.consequent);
                if let Some(alternate) = &branch.alternate {
                    self.statement(alternate);
                }
            }
            Statement::TryStatement(attempt) => {
                attempt.block.body.iter().for_each(|inner| self.statement(inner));
                if let Some(handler) = &attempt.handler {
                    handler.body.body.iter().for_each(|inner| self.statement(inner));
                }
                if let Some(finalizer) = &attempt.finalizer {
                    finalizer.body.iter().for_each(|inner| self.statement(inner));
                }
            }
            Statement::SwitchStatement(switch) => {
                switch.cases.iter().flat_map(|case| &case.consequent).for_each(|inner| self.statement(inner));
            }
            _ => {}
        }
    }

    fn ret(&mut self, ret: &'b ReturnStatement<'a>) {
        if let Some(argument) = &ret.argument {
            self.found.push(argument);
        }
    }
}

pub(super) fn register<'b, 'a>(declaration: &'b Declaration<'a>, named: &mut BTreeMap<String, Body<'b, 'a>>) {
    match declaration {
        Declaration::FunctionDeclaration(function) => {
            if let (Some(id), Some(body)) = (&function.id, function_body(function)) {
                named.insert(id.name.to_string(), body);
            }
        }
        Declaration::VariableDeclaration(variables) => {
            for declarator in &variables.declarations {
                let (Some(id), Some(init)) = (declarator.id.get_binding_identifier(), &declarator.init) else { continue };
                if let Some(body) = expression_body(init) {
                    named.insert(id.name.to_string(), body);
                }
            }
        }
        _ => {}
    }
}

/// Composant exporté par défaut : son corps, ou le nom du composant du fichier qu’il désigne.
pub(super) enum DefaultExport<'b, 'a> {
    Body(Body<'b, 'a>),
    Named(String),
}

/// Composants déclarés au premier niveau du fichier (nom → corps), et le composant exporté par défaut.
pub(super) fn components<'b, 'a>(body: &'b [Statement<'a>]) -> (BTreeMap<String, Body<'b, 'a>>, Option<DefaultExport<'b, 'a>>) {
    let mut named = BTreeMap::new();
    let mut default = None;
    for statement in body {
        if let Some(declaration) = statement.as_declaration() {
            register(declaration, &mut named);
            continue;
        }
        match statement {
            Statement::ExportDeclaration(export) => register(&export.declaration, &mut named),
            Statement::ExportDefaultDeclaration(export) => {
                default = match &export.declaration {
                    ExportDefaultDeclarationKind::FunctionDeclaration(function) => {
                        if let (Some(id), Some(body)) = (&function.id, function_body(function)) {
                            named.insert(id.name.to_string(), body);
                        }
                        function_body(function).map(DefaultExport::Body)
                    }
                    ExportDefaultDeclarationKind::Identifier(reference) => Some(DefaultExport::Named(reference.name.to_string())),
                    kind => kind.as_expression().and_then(expression_body).map(DefaultExport::Body),
                };
            }
            _ => {}
        }
    }
    (named, default)
}

pub(super) const PANEL_ROOTS: [&str; 2] = ["Drawer", "DetailPanel"];

/// Ce que rend une expression, à sa racine : un élément JSX nommé, autre chose, ou rien (`null`).
pub(super) fn root_problem<'b, 'a>(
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

pub(super) fn panel_body_problem<'b, 'a>(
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
