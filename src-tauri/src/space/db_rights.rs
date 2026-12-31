//! Ce qu’un module a le droit de faire dans la base de l’espace : ses tables, et elles seules.

use super::table_prefix;

/// Préfixe des tables et des déclencheurs qu’Alfred gère lui-même dans la base de l’espace.
const ALFRED_PREFIX: &str = "_alfred_";

#[derive(Clone, Copy, PartialEq)]
pub(in crate::space) enum Scope {
    /// Lecture et écriture des lignes : ce qu’une page ou une fonction fait.
    Data,
    /// Structure comprise : réservé aux migrations.
    Schema,
}

/// Un geste qu’une requête demande à la base.
pub(in crate::space) enum Action<'a> {
    /// Choisir, parcourir, appeler une fonction SQL.
    Compute,
    Transaction,
    Savepoint,
    Read(&'a str),
    /// Ajouter, changer ou retirer des lignes.
    Write(&'a str),
    /// Créer, changer ou retirer une table, un index ; retirer un déclencheur.
    Shape(&'a str),
    CreateTrigger { name: &'a str, table: &'a str },
    /// Réindexer, analyser.
    Maintain,
    /// `PRAGMA data_version`, sans valeur.
    DataVersion,
    Other,
}

/// Limite un module à ses tables. Un module d’ajouts (`x-ajouts`) lit aussi les tables du module `x` qu’il complète,
/// sans pouvoir y écrire.
pub(in crate::space) struct Rights {
    own: String,
    base: Option<String>,
    longer: Vec<String>,
    scope: Scope,
}

impl Rights {
    /// `prefixes` : le préfixe des tables de chaque module de l’espace.
    pub(in crate::space) fn of(module: &str, prefixes: Vec<String>, scope: Scope) -> Self {
        let own = table_prefix(module);
        let base = module.strip_suffix("-ajouts").map(table_prefix);
        // Une table appartient au module dont le préfixe est le plus long : « suivi » ne possède pas celles de
        // « suivi-ajouts », dont le nom commence pourtant aussi par « suivi_ ».
        let shortest = base.as_deref().map_or(own.len(), str::len);
        let longer = prefixes.into_iter().filter(|prefix| prefix.len() > shortest).collect();
        Self { own, base, longer, scope }
    }

    fn claimed(&self, table: &str, prefix: &str) -> bool {
        table.starts_with(prefix)
            && !self.longer.iter().any(|other| other.len() > prefix.len() && other.starts_with(prefix) && table.starts_with(other.as_str()))
    }

    /// `accessor` : le déclencheur au nom duquel le geste est fait.
    pub(in crate::space) fn allows(&self, accessor: Option<&str>, action: Action<'_>) -> bool {
        let owned = |table: &str| self.claimed(table, &self.own);
        // Le module complété, et lui seul : pas les tables d’un autre module dont le nom prolonge le sien
        // (« suivi-prive » pour « suivi-ajouts »).
        let readable = |table: &str| owned(table) || self.base.as_deref().is_some_and(|prefix| self.claimed(table, prefix));
        let catalog = |table: &str| {
            // `sqlite_sequence` : renommer une table à AUTOINCREMENT y renomme son compteur.
            matches!(table, "sqlite_master" | "sqlite_schema" | "sqlite_temp_master" | "sqlite_temp_schema" | "sqlite_sequence")
        };
        // Index de recherche d’une table du module : FTS5 lit et écrit ses tables internes par des requêtes
        // compilées sur cette connexion. Ils ne contiennent que les données du module.
        let own_index = |table: &str| table.strip_prefix("_alfred_fts_").is_some_and(&owned);
        let schema = self.scope == Scope::Schema;
        // Les déclencheurs posés par Alfred (index de recherche, historique) écrivent dans ses propres tables :
        // ils agissent pour Alfred, pas pour le module, qui ne peut ni en créer ni en supprimer (plus bas).
        if accessor.is_some_and(|trigger| trigger.starts_with(ALFRED_PREFIX)) {
            return true;
        }
        match action {
            Action::Compute | Action::Savepoint => true,
            Action::Transaction => !schema,
            // Le catalogue décrit les tables de tous les modules : seule une migration le lit.
            Action::Read(table) => readable(table) || own_index(table) || (schema && catalog(table)),
            Action::Write(table) => owned(table) || own_index(table) || (schema && catalog(table)),
            Action::Shape(table) => schema && owned(table),
            // Un module ne crée pas de déclencheur au nom d’Alfred : il échapperait à ce contrôle. Il peut en
            // supprimer un avec sa table (une migration qui recrée la table) : Alfred le repose ensuite.
            Action::CreateTrigger { name, table } => schema && owned(table) && !name.starts_with(ALFRED_PREFIX),
            Action::Maintain => schema,
            // FTS5 lit ce compteur pour savoir si la base a changé ; il ne révèle rien d’un autre module.
            Action::DataVersion => true,
            // Pas de vue, de table virtuelle, de base attachée ni de PRAGMA : rien qui sorte du module.
            Action::Other => false,
        }
    }
}
