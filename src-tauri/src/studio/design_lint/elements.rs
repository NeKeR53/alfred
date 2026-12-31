//! La lecture de l’arbre : nom d’un élément, ses attributs, les noms importés.

use std::collections::BTreeMap;

use oxc::ast::ast::{Expression, ImportDeclarationSpecifier, JSXAttribute, JSXAttributeItem, JSXAttributeName, JSXAttributeValue, JSXElementName, JSXOpeningElement, Program, Statement};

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

/// Noms importés d’une entrée (local → exporté).
pub(super) fn imported(program: &Program, from: &str) -> BTreeMap<String, String> {
    let mut names = BTreeMap::new();
    for statement in &program.body {
        let Statement::ImportDeclaration(import) = statement else { continue };
        if import.source.value.as_str() != from {
            continue;
        }
        for specifier in import.specifiers.iter().flatten() {
            if let ImportDeclarationSpecifier::ImportSpecifier(named) = specifier {
                names.insert(named.local.name.to_string(), named.imported.name().to_string());
            }
        }
    }
    names
}

/// Une valeur d’attribut écrite en texte : `"text"` ou `{"text"}`.
pub(super) fn literal(value: Option<&JSXAttributeValue>) -> Option<String> {
    match value? {
        JSXAttributeValue::StringLiteral(text) => Some(text.value.to_string()),
        JSXAttributeValue::ExpressionContainer(container) => match container.expression.as_expression()?.without_parentheses() {
            Expression::StringLiteral(text) => Some(text.value.to_string()),
            _ => None,
        },
        _ => None,
    }
}
