//! Pose sur une connexion les droits décidés par `db_rights` : ce que SQLite demande, dit dans les mots du métier.

use rusqlite::hooks::{AuthAction, AuthContext, Authorization};
use rusqlite::Connection;

use crate::space::db_rights::Action;

pub(in crate::space) fn limit(db: &Connection, allows: impl Fn(Option<&str>, Action<'_>) -> bool + Send + 'static) {
    db.authorizer(Some(move |context: AuthContext<'_>| {
        let action = match context.action {
            AuthAction::Select | AuthAction::Recursive | AuthAction::Function { .. } => Action::Compute,
            AuthAction::Transaction { .. } => Action::Transaction,
            AuthAction::Savepoint { .. } => Action::Savepoint,
            AuthAction::Read { table_name, .. } => Action::Read(table_name),
            AuthAction::Insert { table_name } | AuthAction::Delete { table_name } | AuthAction::Update { table_name, .. } => {
                Action::Write(table_name)
            }
            AuthAction::CreateTable { table_name }
            | AuthAction::DropTable { table_name }
            | AuthAction::AlterTable { table_name, .. }
            | AuthAction::CreateIndex { table_name, .. }
            | AuthAction::DropIndex { table_name, .. }
            | AuthAction::DropTrigger { table_name, .. } => Action::Shape(table_name),
            AuthAction::CreateTrigger { trigger_name, table_name } => Action::CreateTrigger { name: trigger_name, table: table_name },
            AuthAction::Reindex { .. } | AuthAction::Analyze { .. } => Action::Maintain,
            AuthAction::Pragma { pragma_name: "data_version", pragma_value: None } => Action::DataVersion,
            _ => Action::Other,
        };
        if allows(context.accessor, action) {
            Authorization::Allow
        } else {
            Authorization::Deny
        }
    }));
}

/// Rend à la connexion tous ses droits.
pub(in crate::space) fn lift(db: &Connection) {
    db.authorizer(None::<fn(AuthContext<'_>) -> Authorization>);
}
