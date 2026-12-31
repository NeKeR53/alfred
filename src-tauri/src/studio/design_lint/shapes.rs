//! Ce qu’une page ou une fonction écrit en clair, comparé aux types de socle-ui, de `@alfred/kit` et de `@alfred/sdk`
//! (`formes.json`, écrit par `scripts/gen-formes.mjs`) : une option qui n’existe pas, une valeur hors de sa liste, un
//! champ obligatoire absent, une fonction que le SDK n’a pas. React ignore une option inconnue et `check` ne contrôle
//! pas les types : la page s’affichait sans son filtre, et rien ne le disait. Seul l’écrit en clair se juge : objets,
//! listes, `.map((x) => ({ … }))` et constantes du fichier ; une valeur calculée passe.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use oxc::allocator::Allocator;
use oxc::ast::ast::{
    Argument, CallExpression, Expression, ImportDeclarationSpecifier, JSXAttributeItem,
    JSXAttributeName, JSXAttributeValue, JSXChild, JSXElement, JSXElementName, JSXMemberExpressionObject,
    ObjectExpression, ObjectPropertyKind, Program, PropertyKey, Statement, StaticMemberExpression, VariableDeclarator,
};
use oxc::ast_visit::{walk, Visit};
use oxc::parser::Parser;
use oxc::span::{GetSpan, SourceType};
use serde::Deserialize;
use serde_json::Value;

use super::bodies::{expression_body, Body, Returns};
use crate::kernel::edit_distance::distance;
use crate::studio::transpile::Diagnostic;

const SOURCE: &str = include_str!("../formes.json");

#[derive(Deserialize)]
struct Source {
    composants: BTreeMap<String, BTreeMap<String, usize>>,
    appels: BTreeMap<String, BTreeMap<String, Call>>,
    /// Objets du SDK et leurs membres (`db` : `query`, `execute`).
    objets: BTreeMap<String, Vec<String>>,
    formes: Vec<Shape>,
}

#[derive(Deserialize)]
struct Call {
    /// Forme de chaque argument.
    #[serde(default)]
    a: Vec<usize>,
    /// Arguments obligatoires.
    #[serde(default)]
    r: usize,
    /// La fonction rend une fonction (`useOpenForm`) : ses arguments à elle.
    rend: Option<Box<Call>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Shape {
    /// Tout est admis.
    #[serde(default)]
    x: u8,
    /// Textes (`s`), nombres (`n`), booléens (`b`).
    #[serde(default)]
    p: String,
    #[serde(default)]
    v: Vec<Value>,
    a: Option<usize>,
    #[serde(default)]
    o: Vec<Object>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Object {
    f: BTreeMap<String, usize>,
    #[serde(default)]
    r: Vec<String>,
    /// Admet d’autres champs.
    #[serde(default)]
    d: u8,
}

static ALL: LazyLock<Source> = LazyLock::new(|| serde_json::from_str(SOURCE).expect("formes.json, généré"));

fn shape(index: usize) -> &'static Shape {
    &ALL.formes[index]
}

/// Une remarque : où, et la phrase.
type Found = Vec<(u32, String)>;

/// Options que React, l’accessibilité ou une autre remarque de `check` couvrent déjà.
fn covered(option: &str) -> bool {
    matches!(option, "key" | "ref" | "children" | "id" | "slot" | "className" | "style" | "onClick" | "onDropFiles" | "framed")
        || option.starts_with("aria-")
        || option.starts_with("data-")
}

/// `description` d’un bloc et d’une liste, retirée par socle-ui 8 : les pages déjà écrites la gardent
/// (`src/runtime/socleCompat.tsx`).
fn kept(component: &str, option: &str) -> bool {
    option == "description" && matches!(component, "PageSection" | "ListPage" | "DetailPage.Section" | "Page.Section")
}

fn list<'t>(names: impl IntoIterator<Item = &'t str>) -> String {
    names.into_iter().map(|name| format!("`{name}`")).collect::<Vec<_>>().join(", ")
}

/// Le nom le plus proche, s’il l’est assez pour être une faute de frappe ou un pluriel.
fn near<'t>(wanted: &str, known: impl Iterator<Item = &'t str>) -> Option<&'t str> {
    let lower = wanted.to_lowercase();
    known
        .map(|name| {
            let same = name.to_lowercase().contains(&lower) || lower.contains(&name.to_lowercase());
            (if same && name.len() > 2 { 1 } else { distance(wanted, name) }, name)
        })
        .filter(|(score, name)| *score <= (name.len().min(wanted.len()) / 3).max(1))
        .min_by_key(|(score, name)| (*score, name.len()))
        .map(|(_, name)| name)
}

/// Quoi écrire à la place d’un champ qu’aucun des objets admis n’a.
fn instead(admitted: &[Object], field: &str) -> String {
    let fields: BTreeMap<&str, usize> = admitted
        .iter()
        .flat_map(|object| object.f.iter().map(|(name, index)| (name.as_str(), *index)))
        .filter(|(name, _)| !matches!(*name, "framed" | "onDropFiles"))
        .collect();
    if let Some(near) = near(field, fields.keys().copied()) {
        return format!("Écrire `{near}`.");
    }
    // Le champ d’un objet voisin : `<Drawer title>` s’écrit dans `header`.
    let holds = |index: usize, required: bool| {
        shape(index).o.iter().any(|inner| if required { inner.r.iter().any(|name| name == field) } else { inner.f.contains_key(field) })
    };
    // Celui qui l’exige passe avant celui qui l’admet : `header` avant `forbidden`.
    let holder = fields.iter().find(|(_, index)| holds(**index, true)).or_else(|| fields.iter().find(|(_, index)| holds(**index, false)));
    if let Some((holder, _)) = holder {
        return format!("Il se met dans `{holder}` : `{holder}: {{ {field}: … }}`.");
    }
    format!("Champs : {}.", list(fields.keys().copied()))
}

fn unwrap<'b, 'a>(expression: &'b Expression<'a>) -> &'b Expression<'a> {
    match expression {
        Expression::ParenthesizedExpression(inner) => unwrap(&inner.expression),
        Expression::TSAsExpression(inner) => unwrap(&inner.expression),
        Expression::TSSatisfiesExpression(inner) => unwrap(&inner.expression),
        Expression::TSNonNullExpression(inner) => unwrap(&inner.expression),
        _ => expression,
    }
}

fn key_name(key: &PropertyKey) -> Option<String> {
    match key {
        PropertyKey::StaticIdentifier(name) => Some(name.name.to_string()),
        PropertyKey::StringLiteral(name) => Some(name.value.to_string()),
        _ => None,
    }
}

/// Champs écrits d’un objet : nom, place, valeur ; et si une partie se calcule (`...reste`, `[cle]`).
struct Written<'b, 'a> {
    fields: Vec<(String, u32, Option<&'b Expression<'a>>)>,
    partial: bool,
}

fn written<'b, 'a>(object: &'b ObjectExpression<'a>) -> Written<'b, 'a> {
    let mut found = Written { fields: Vec::new(), partial: false };
    for property in &object.properties {
        match property {
            ObjectPropertyKind::ObjectProperty(property) if !property.computed => match key_name(&property.key) {
                Some(name) => found.fields.push((name, property.span.start, (!property.method).then_some(&property.value))),
                None => found.partial = true,
            },
            _ => found.partial = true,
        }
    }
    found
}

struct Judge<'b, 'a> {
    /// Constantes du fichier, déclarées une seule fois.
    constants: BTreeMap<String, &'b Expression<'a>>,
}

impl<'a> Judge<'_, 'a> {
    /// Compare une valeur à sa forme. `place` la nomme : « `columns` de `<ListPage>` ».
    fn value(&self, expression: &Expression<'a>, index: usize, place: &str, depth: u8, found: &mut Found) {
        let wanted = shape(index);
        if wanted.x == 1 || depth > 8 {
            return;
        }
        let start = expression.span().start;
        match unwrap(expression) {
            Expression::ConditionalExpression(choice) => {
                self.value(&choice.consequent, index, place, depth + 1, found);
                self.value(&choice.alternate, index, place, depth + 1, found);
            }
            Expression::LogicalExpression(both) => self.value(&both.right, index, place, depth + 1, found),
            Expression::Identifier(name) => {
                if let Some(constant) = self.constants.get(name.name.as_str()) {
                    self.value(constant, index, place, depth + 1, found);
                }
            }
            Expression::StringLiteral(text) => self.literal(Value::from(text.value.as_str()), 's', wanted, place, start, found),
            Expression::NumericLiteral(number) => {
                let value = if number.value.fract() == 0.0 { Value::from(number.value as i64) } else { Value::from(number.value) };
                self.literal(value, 'n', wanted, place, start, found);
            }
            Expression::BooleanLiteral(flag) => self.literal(Value::from(flag.value), 'b', wanted, place, start, found),
            Expression::ObjectExpression(object) => {
                if wanted.o.is_empty() {
                    found.push((start, format!("{place} attend {}, pas un objet.", describe(wanted))));
                } else {
                    self.object(&written(object), &wanted.o, place, start, depth, found);
                }
            }
            Expression::ArrayExpression(items) => {
                let Some(item) = wanted.a else {
                    found.push((start, format!("{place} attend {}, pas une liste.", describe(wanted))));
                    return;
                };
                for element in &items.elements {
                    if let Some(element) = element.as_expression() {
                        self.value(element, item, &format!("un élément de {place}"), depth + 1, found);
                    }
                }
            }
            // `lignes.map((ligne) => ({ … }))` : la liste se juge par l’objet que rend la flèche.
            Expression::CallExpression(call) => {
                let mapped = matches!(&call.callee, Expression::StaticMemberExpression(member) if member.property.name == "map");
                let (true, Some(item), Some(first)) = (mapped, wanted.a, call.arguments.first().and_then(Argument::as_expression)) else { return };
                let returned = match expression_body(first) {
                    Some(Body::Expression(value)) => vec![value],
                    Some(Body::Statements(body)) => {
                        let mut returns = Returns { found: Vec::new() };
                        body.statements.iter().for_each(|statement| returns.statement(statement));
                        returns.found
                    }
                    None => Vec::new(),
                };
                for value in returned {
                    self.value(value, item, &format!("un élément de {place}"), depth + 1, found);
                }
            }
            _ => {}
        }
    }

    fn literal(&self, value: Value, kind: char, wanted: &Shape, place: &str, start: u32, found: &mut Found) {
        if wanted.p.contains(kind) || wanted.v.contains(&value) {
            return;
        }
        let message = if wanted.v.is_empty() {
            format!("{place} attend {}, pas {value}.", describe(wanted))
        } else {
            let values: Vec<String> = wanted.v.iter().map(Value::to_string).collect();
            format!("{place} ne vaut pas {value}. Valeurs : {}.", list(values.iter().map(String::as_str)))
        };
        found.push((start, message));
    }

    /// Compare un objet à ceux que la place admet : celui dont les valeurs fixes (`type: "select"`) correspondent, puis
    /// celui qui laisse le moins de remarques.
    fn object(&self, written: &Written<'_, 'a>, admitted: &'static [Object], place: &str, start: u32, depth: u8, found: &mut Found) {
        let mut candidates: Vec<&Object> = admitted.iter().collect();
        for (name, offset, value) in &written.fields {
            let Some(Expression::StringLiteral(text)) = value.map(unwrap) else { continue };
            let text = Value::from(text.value.as_str());
            let fits = |object: &&Object| {
                object.f.get(name).is_none_or(|index| {
                    let shape = shape(*index);
                    shape.x == 1 || shape.v.is_empty() || shape.p.contains('s') || shape.v.contains(&text)
                })
            };
            let fitting: Vec<&Object> = candidates.iter().copied().filter(fits).collect();
            if !fitting.is_empty() {
                candidates = fitting;
                continue;
            }
            let values: BTreeSet<String> =
                candidates.iter().filter_map(|object| object.f.get(name)).flat_map(|index| &shape(*index).v).map(Value::to_string).collect();
            found.push((*offset, format!("`{name}` dans {place} ne vaut pas {text}. Valeurs : {}.", list(values.iter().map(String::as_str)))));
            return;
        }
        let best = candidates
            .into_iter()
            .map(|object| {
                let mut remarks = Vec::new();
                self.fields(written, object, admitted, place, start, depth, &mut remarks);
                remarks
            })
            .min_by_key(Vec::len);
        found.extend(best.unwrap_or_default());
    }

    #[allow(clippy::too_many_arguments)]
    fn fields(&self, written: &Written<'_, 'a>, object: &'static Object, admitted: &'static [Object], place: &str, start: u32, depth: u8, found: &mut Found) {
        for (name, offset, value) in &written.fields {
            match (object.f.get(name), value) {
                (Some(index), Some(value)) => self.value(value, *index, &format!("`{name}` dans {place}"), depth + 1, found),
                (None, _) if object.d == 0 => {
                    found.push((*offset, format!("`{name}` n’existe pas dans {place} : il est ignoré. {}", instead(admitted, name))));
                }
                _ => {}
            }
        }
        if !written.partial {
            let missing: Vec<&str> =
                object.r.iter().map(String::as_str).filter(|wanted| !written.fields.iter().any(|(name, ..)| name == wanted)).collect();
            if !missing.is_empty() {
                found.push((start, format!("Il manque {} dans {place}.", list(missing))));
            }
        }
    }
}

/// Ce qu’une forme admet, en clair.
fn describe(shape: &Shape) -> String {
    let mut kinds = Vec::new();
    for (kind, name) in [('s', "un texte"), ('n', "un nombre"), ('b', "`true` ou `false`")] {
        if shape.p.contains(kind) {
            kinds.push(name.to_string());
        }
    }
    if !shape.v.is_empty() {
        let values: Vec<String> = shape.v.iter().map(Value::to_string).collect();
        kinds.push(format!("une valeur parmi {}", list(values.iter().map(String::as_str))));
    }
    if let Some(item) = shape.a {
        kinds.push(match self::shape(item).o.first() {
            Some(object) => format!("une liste de `{{ {} }}`", signature(object)),
            None => "une liste".to_string(),
        });
    }
    if let Some(object) = shape.o.first() {
        kinds.push(format!("un objet `{{ {} }}`", signature(object)));
    }
    if kinds.is_empty() {
        return "autre chose".into();
    }
    kinds.join(" ou ")
}

fn signature(object: &Object) -> String {
    object.f.keys().map(|name| if object.r.contains(name) { name.clone() } else { format!("{name}?") }).collect::<Vec<_>>().join(", ")
}

/// Constantes du fichier : un nom déclaré deux fois ne se suit pas.
#[derive(Default)]
struct Constants<'b, 'a> {
    found: BTreeMap<String, Option<&'b Expression<'a>>>,
}

impl<'b, 'a> Constants<'b, 'a> {
    fn of(program: &'b Program<'a>) -> BTreeMap<String, &'b Expression<'a>> {
        let mut constants = Self::default();
        for statement in &program.body {
            if let Statement::VariableDeclaration(declaration) = statement {
                declaration.declarations.iter().for_each(|declarator| constants.add(declarator));
            }
        }
        constants.found.into_iter().filter_map(|(name, value)| Some((name, value?))).collect()
    }

    fn add(&mut self, declarator: &'b VariableDeclarator<'a>) {
        let (Some(id), Some(init)) = (declarator.id.get_binding_identifier(), &declarator.init) else { return };
        let twice = self.found.contains_key(id.name.as_str());
        self.found.insert(id.name.to_string(), (!twice).then_some(init));
    }
}

/// Noms du fichier qui cachent une constante ou un import : paramètres et variables des fonctions.
#[derive(Default)]
struct Locals {
    names: BTreeSet<String>,
    depth: u32,
    /// `const openForm = useOpenForm()` : le nom et la fonction appelée.
    made: Vec<(String, String)>,
}

impl<'a> Visit<'a> for Locals {
    fn visit_binding_identifier(&mut self, identifier: &oxc::ast::ast::BindingIdentifier<'a>) {
        if self.depth > 0 {
            self.names.insert(identifier.name.to_string());
        }
    }

    fn visit_function_body(&mut self, body: &oxc::ast::ast::FunctionBody<'a>) {
        self.depth += 1;
        walk::walk_function_body(self, body);
        self.depth -= 1;
    }

    fn visit_formal_parameters(&mut self, parameters: &oxc::ast::ast::FormalParameters<'a>) {
        self.depth += 1;
        walk::walk_formal_parameters(self, parameters);
        self.depth -= 1;
    }

    fn visit_variable_declarator(&mut self, declarator: &VariableDeclarator<'a>) {
        if let (Some(id), Some(Expression::CallExpression(call))) = (declarator.id.get_binding_identifier(), &declarator.init) {
            if let Expression::Identifier(callee) = &call.callee {
                self.made.push((id.name.to_string(), callee.name.to_string()));
            }
        }
        walk::walk_variable_declarator(self, declarator);
    }
}

struct Reader<'b, 'a> {
    judge: Judge<'b, 'a>,
    /// Nom local → (origine, nom exporté).
    imports: BTreeMap<String, (String, String)>,
    /// Fonctions rendues par un hook : nom local → sa déclaration.
    made: BTreeMap<String, &'static Call>,
    found: Found,
}

/// Compare aux types tout ce que le fichier écrit en clair.
pub(super) fn check(program: &Program) -> Found {
    let mut imports = BTreeMap::new();
    for statement in &program.body {
        let Statement::ImportDeclaration(import) = statement else { continue };
        for specifier in import.specifiers.iter().flatten() {
            if let ImportDeclarationSpecifier::ImportSpecifier(named) = specifier {
                imports.insert(named.local.name.to_string(), (import.source.value.to_string(), named.imported.name().to_string()));
            }
        }
    }
    let mut locals = Locals::default();
    locals.visit_program(program);
    imports.retain(|name, _| !locals.names.contains(name));
    let mut constants = Constants::of(program);
    constants.retain(|name, _| !locals.names.contains(name));
    let mut made = BTreeMap::new();
    for (name, callee) in &locals.made {
        let call = imports.get(callee).and_then(|(entry, exported)| ALL.appels.get(entry)?.get(exported)?.rend.as_deref());
        if let Some(call) = call {
            made.insert(name.clone(), call);
        }
    }
    let mut reader = Reader { judge: Judge { constants }, imports, made, found: Vec::new() };
    reader.visit_program(program);
    reader.found
}

/// Remarques sur un fichier qui n’est pas une page : une fonction, un fichier partagé du module.
pub fn check_source(source: &str) -> Vec<Diagnostic> {
    let allocator = Allocator::default();
    let parsed = Parser::new(&allocator, source, SourceType::tsx()).parse();
    if parsed.fatal_error || !parsed.diagnostics.is_empty() {
        return Vec::new();
    }
    let mut found: Vec<Diagnostic> = check(&parsed.program)
        .into_iter()
        .map(|(offset, message)| {
            let before = &source[..(offset as usize).min(source.len())];
            Diagnostic {
                message,
                line: Some(before.matches('\n').count() as u32 + 1),
                column: Some(before.rsplit('\n').next().map_or(0, |text| text.chars().count()) as u32 + 1),
            }
        })
        .collect();
    found.dedup_by(|left, right| left.line == right.line && left.message == right.message);
    found
}

impl<'a> Visit<'a> for Reader<'_, 'a> {
    fn visit_jsx_element(&mut self, element: &JSXElement<'a>) {
        self.element(element);
        walk::walk_jsx_element(self, element);
    }

    fn visit_call_expression(&mut self, call: &CallExpression<'a>) {
        self.call(call);
        walk::walk_call_expression(self, call);
    }

    fn visit_static_member_expression(&mut self, member: &StaticMemberExpression<'a>) {
        self.member(member);
        walk::walk_static_member_expression(self, member);
    }
}

impl<'a> Reader<'_, 'a> {
    fn element(&mut self, element: &JSXElement<'a>) {
        let opening = &element.opening_element;
        let (local, part) = match &opening.name {
            JSXElementName::IdentifierReference(name) => (name.name.as_str(), None),
            JSXElementName::MemberExpression(member) => match &member.object {
                JSXMemberExpressionObject::IdentifierReference(name) => (name.name.as_str(), Some(member.property.name.as_str())),
                _ => return,
            },
            _ => return,
        };
        let Some((entry, exported)) = self.imports.get(local) else { return };
        let name = part.map_or_else(|| exported.clone(), |part| format!("{exported}.{part}"));
        let Some(index) = ALL.composants.get(entry).and_then(|known| known.get(&name)) else { return };
        let mut fields = Vec::new();
        let mut flags = Vec::new();
        let mut partial = false;
        for item in &opening.attributes {
            let JSXAttributeItem::Attribute(attribute) = item else {
                partial = true;
                continue;
            };
            let JSXAttributeName::Identifier(option) = &attribute.name else { continue };
            let option = option.name.as_str();
            if covered(option) || kept(&name, option) {
                // Reste écrit : une option obligatoire donnée n’est pas dite absente.
                fields.push((option.to_string(), attribute.span.start, None));
                continue;
            }
            match &attribute.value {
                None => flags.push((option.to_string(), attribute.span.start)),
                Some(JSXAttributeValue::StringLiteral(text)) => {
                    let shape_of = shape(*index).o.iter().filter_map(|object| object.f.get(option)).next();
                    // Une seule variante : la valeur se juge ici, un attribut n’étant pas une expression.
                    if let (Some(value), 1) = (shape_of, shape(*index).o.len()) {
                        let place = format!("`{option}` de `<{name}>`");
                        if shape(*value).x == 0 {
                            self.judge.literal(Value::from(text.value.as_str()), 's', shape(*value), &place, attribute.span.start, &mut self.found);
                        }
                    }
                    fields.push((option.to_string(), attribute.span.start, None));
                }
                Some(JSXAttributeValue::ExpressionContainer(container)) => {
                    fields.push((option.to_string(), attribute.span.start, container.expression.as_expression()));
                }
                Some(_) => fields.push((option.to_string(), attribute.span.start, None)),
            }
        }
        for (option, start) in flags {
            fields.push((option, start, None));
        }
        let filled = element.children.iter().any(|child| !matches!(child, JSXChild::Text(text) if text.value.trim().is_empty()));
        if filled {
            fields.push(("children".into(), opening.span.start, None));
        }
        // Les options couvertes ailleurs ne sont ni inconnues ni manquantes.
        let known: Vec<_> = fields
            .into_iter()
            .map(|(option, start, value)| {
                let skip = value.is_none() && (covered(&option) || kept(&name, &option));
                (option, start, value, skip)
            })
            .collect();
        let place = format!("`<{name}>`");
        let written = Written {
            fields: known.iter().filter(|(.., skip)| !skip).map(|(option, start, value, _)| (option.clone(), *start, *value)).collect(),
            partial: true,
        };
        self.judge.object(&written, &shape(*index).o, &place, opening.span.start, 0, &mut self.found);
        // Une option obligatoire absente ; un nom accessible absent a déjà sa remarque (`NAMED`).
        let told = super::catalog::NAMED.iter().any(|(component, ..)| *component == name);
        if let ([object], false, false) = (shape(*index).o.as_slice(), partial, told) {
            let missing: Vec<&str> =
                object.r.iter().map(String::as_str).filter(|wanted| !known.iter().any(|(option, ..)| option == wanted)).collect();
            if !missing.is_empty() {
                self.found.push((opening.span.start, format!("Il manque {} à {place}.", list(missing))));
            }
        }
    }

    fn call(&mut self, call: &CallExpression<'a>) {
        let (name, declared) = match &call.callee {
            Expression::Identifier(callee) => {
                let name = callee.name.as_str();
                let own = self.made.get(name).copied().or_else(|| {
                    let (entry, exported) = self.imports.get(name)?;
                    ALL.appels.get(entry)?.get(exported)
                });
                (name.to_string(), own)
            }
            Expression::StaticMemberExpression(member) => {
                let Expression::Identifier(object) = &member.object else { return };
                let Some((entry, exported)) = self.imports.get(object.name.as_str()) else { return };
                let name = format!("{exported}.{}", member.property.name);
                let own = ALL.appels.get(entry).and_then(|known| known.get(&name));
                (name, own)
            }
            _ => return,
        };
        let Some(declared) = declared else { return };
        let spread = call.arguments.iter().any(|argument| matches!(argument, Argument::SpreadElement(_)));
        if !spread && call.arguments.len() < declared.r {
            self.found.push((call.span.start, format!("`{name}` attend {} argument(s), {} écrit(s).", declared.r, call.arguments.len())));
        }
        for (argument, index) in call.arguments.iter().map_while(Argument::as_expression).zip(&declared.a) {
            self.judge.value(argument, *index, &format!("`{name}(…)`"), 0, &mut self.found);
        }
    }

    /// `db.run` : le SDK n’a pas ce membre, l’appel échouera.
    fn member(&mut self, member: &StaticMemberExpression<'a>) {
        let Expression::Identifier(object) = &member.object else { return };
        let Some((entry, exported)) = self.imports.get(object.name.as_str()) else { return };
        let Some(known) = (entry == "@alfred/sdk").then(|| ALL.objets.get(exported)).flatten() else { return };
        let wanted = member.property.name.as_str();
        if !known.iter().any(|name| name == wanted) {
            self.found.push((
                member.span.start,
                format!("`{exported}.{wanted}` n’existe pas dans `@alfred/sdk` : l’appel échouera. `{exported}` a : {}.", list(known.iter().map(String::as_str))),
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(body: &str) -> Vec<String> {
        let source = format!(
            "import {{ db, shell, useAsync }} from \"@alfred/sdk\";\nimport {{ Stack }} from \"@alfred/kit\";\nimport {{ Badge, Drawer, ListPage, PageSection, useOpenForm, Workspace }} from \"socle-ui\";\n{body}"
        );
        check_source(&source).into_iter().map(|found| format!("{}: {}", found.line.unwrap(), found.message)).collect()
    }

    #[test]
    fn une_option_inventee_dit_sa_ligne_et_la_bonne() {
        let near = said("const a = <Badge tones=\"info\">x</Badge>;");
        assert!(near[0].starts_with("4: ") && near[0].contains("Écrire `tone`"), "{near:?}");
        let held = said("const a = <Drawer title=\"Fiche\" />;");
        assert!(held[0].contains("dans `header`"), "{held:?}");
        let value = said("const a = <Badge tone=\"rouge\">x</Badge>;");
        assert!(value[0].contains("\"danger\""), "{value:?}");
        let kit = said("const a = <Stack gap={8}>x</Stack>;");
        assert!(kit[0].contains("\"sm\""), "{kit:?}");
        let zone = said("const a = <Workspace id=\"a\"><Workspace.Zone position=\"right\" label=\"A\" /></Workspace>;");
        assert!(zone.iter().any(|one| one.contains("`position` n’existe pas dans `<Workspace.Zone>`")), "{zone:?}");
        assert!(zone.iter().any(|one| one.contains("Il manque `placement`")), "{zone:?}");
    }

    #[test]
    fn les_objets_les_listes_et_les_constantes_se_jugent() {
        let page = "const COLONNES = [{ id: \"nom\", title: \"Nom\" }];\nconst a = <ListPage title=\"A\" rows={[]} columns={COLONNES} empty={{ title: \"Rien\" }}\n search={{ placeholder: \"Nom\" }} filters={[{ id: \"etat\", label: \"État\", options: etats.map((etat) => ({ value: etat, label: etat })) }]} />;";
        let found = said(page);
        assert!(found.iter().any(|one| one.starts_with("4: ") && one.contains("`title` n’existe pas dans un élément de `columns` dans `<ListPage>`")), "{found:#?}");
        assert!(found.iter().any(|one| one.contains("`placeholder` n’existe pas dans `search`")), "{found:#?}");
        assert!(found.iter().any(|one| one.contains("Il manque `allLabel`")), "{found:#?}");
        assert!(found.iter().any(|one| one.contains("`value` n’existe pas dans un élément de `options`")), "{found:#?}");
    }

    #[test]
    fn un_formulaire_et_un_appel_du_sdk_se_jugent() {
        let form = said("function Page() {\n const openForm = useOpenForm();\n return () => openForm({ title: \"Prêt\", submitLabel: \"Ajouter\", fields: [{ type: \"date\", name: \"jour\", label: \"Jour\" }] });\n}");
        assert!(form[0].starts_with("6: ") && form[0].contains("ne vaut pas \"date\"") && form[0].contains("\"number\""), "{form:?}");
        let sdk = said("export default async function f() { await db.run(\"SELECT 1\"); await shell.notify({ message: \"Fini\" }); }");
        assert!(sdk.iter().any(|one| one.contains("`db.run` n’existe pas") && one.contains("`execute`")), "{sdk:?}");
        assert!(sdk.iter().any(|one| one.contains("`message` n’existe pas dans `shell.notify(…)`")), "{sdk:?}");
        assert!(sdk.iter().any(|one| one.contains("Il manque `title`")), "{sdk:?}");
    }

    #[test]
    fn ce_qui_est_juste_calcule_ou_garde_ne_dit_rien() {
        for juste in [
            "const a = <ListPage key=\"a\" title=\"A\" description=\"Ancien texte\" rows={lignes} columns={[{ id: \"a\", label: \"A\", type: \"date\" }]} empty={{ title: \"Rien\" }} search />;",
            "const a = <PageSection label=\"Bloc\" {...reste}>x</PageSection>;",
            "const a = <Badge tone={ton}>x</Badge>;",
            "function P({ db }) { return db.run(\"x\"); }",
            "function P() { const lire = useAsync(() => db.query<{ a: string }>(\"SELECT 1\", [1]), []); return lire; }",
            "const a = <Inconnu truc=\"x\" />;",
        ] {
            assert_eq!(said(juste), Vec::<String>::new(), "{juste}");
        }
    }

    /// Les exemples que l’agent recopie sont compilés par `tests/guideExamples.test.ts` : ici, aucune fausse alerte.
    #[test]
    fn les_exemples_des_guides_passent() {
        for (name, source) in crate::space::docs::EXAMPLES {
            let found: Vec<String> = check_source(source).into_iter().map(|found| format!("{:?} {}", found.line, found.message)).collect();
            assert!(found.is_empty(), "{name} : {found:#?}");
            // Et aucune autre remarque de `check` : le modèle recopie ce qu’il lit.
            let remarks = crate::studio::design_lint::lint(source, crate::studio::design_lint::Placement::Page);
            assert!(remarks.is_empty(), "{name} : {remarks:#?}");
            // Un panneau de droite n’a pas de recette.
            assert!(name == "panneau" || crate::studio::page_recipes::problem(source).is_none(), "{name}");
        }
        // La page de la marche « page », et celle d’« autre-module ».
        for (name, march) in crate::space::docs::MARCHES {
            for page in march.split("```tsx\n").skip(1).filter_map(|rest| rest.split("\n```").next()) {
                let remarks = crate::studio::design_lint::lint(page, crate::studio::design_lint::Placement::Page);
                assert!(remarks.is_empty() || name == "vue", "{name} : {remarks:#?}");
            }
        }
    }
}
