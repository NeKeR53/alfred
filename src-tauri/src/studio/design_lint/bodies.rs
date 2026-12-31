//! Les composants du fichier et ce qu’ils rendent.

use std::collections::BTreeMap;

use oxc::ast::ast::{ArrowFunctionBody, ArrowFunctionExpression, Declaration, ExportDefaultDeclarationKind, Expression, Function, FunctionBody, ReturnStatement, Statement};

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
