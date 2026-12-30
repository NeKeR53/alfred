//! La lecture et l’enregistrement des automatisations dans la base d’Alfred.

use super::*;

pub(super) fn space_key(space: &Space) -> String {
    space.root.to_string_lossy().to_string()
}

#[track_caller]

pub(super) fn lock_db(state: &AppState) -> AppResult<crate::held::Guard<'_, Connection>> {
    let db = state.app_db.lock().map_err(|_| AppError::new("La base d’Alfred est indisponible."))?;
    // Table créée au premier usage, dans la base d’Alfred : hors de portée d’une écriture dans l’espace.
    db.execute(
        "CREATE TABLE IF NOT EXISTS automations (
            space TEXT NOT NULL, id TEXT NOT NULL, name TEXT NOT NULL, function TEXT NOT NULL, input TEXT NOT NULL,
            instance TEXT, trigger TEXT NOT NULL, enabled INTEGER NOT NULL DEFAULT 0, validated TEXT,
            created_by TEXT NOT NULL, created_at TEXT NOT NULL, updated_at TEXT NOT NULL, secret TEXT,
            last_run_at TEXT, last_status TEXT, last_error TEXT, last_trigger TEXT,
            PRIMARY KEY (space, id))",
        [],
    )?;
    // Colonnes ajoutées avec les actions, puis la supervision (A-27 à A-32) : une table d’avant les reçoit.
    for column in ["action", "last_conversation", "owner", "supervision", "unseen_failure", "last_review", "done_at", "done_status", "armed_at", "target", "stuck", "missed_at"] {
        let present: i64 = db.query_row(
            "SELECT COUNT(*) FROM pragma_table_info('automations') WHERE name = ?1",
            params![column],
            |row| row.get(0),
        )?;
        if present == 0 {
            db.execute(&format!("ALTER TABLE automations ADD COLUMN {column} TEXT"), [])?;
        }
    }
    timed::tables(&db)?;
    Ok(db)
}

pub(super) const COLUMNS: &str = "id, name, function, input, instance, trigger, enabled, validated, created_by, created_at, secret, last_run_at, last_status, last_error, last_trigger, action, last_conversation, owner, supervision, unseen_failure, last_review, done_at, done_status, armed_at, target";

pub(super) fn from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Automation> {
    let input: String = row.get(3)?;
    let trigger: String = row.get(5)?;
    let action: Option<String> = row.get(15)?;
    // Une automatisation d’avant les actions : sa fonction seule, en une étape.
    let action = match action {
        Some(text) => serde_json::from_str(&text).unwrap_or(Action::Unreadable),
        None => match serde_json::from_str(&input) {
            Ok(input) => Action::Steps { steps: vec![Step::function(row.get(2)?, input, row.get(4)?)] },
            Err(_) => Action::Unreadable,
        },
    };
    Ok(Automation {
        id: row.get(0)?,
        name: row.get(1)?,
        action,
        trigger: serde_json::from_str(&trigger).unwrap_or(Trigger::Unreadable),
        enabled: row.get::<_, i64>(6)? != 0,
        validated: row.get(7)?,
        created_by: row.get(8)?,
        created_at: row.get(9)?,
        secret: row.get(10)?,
        last_run_at: row.get(11)?,
        last_status: row.get(12)?,
        last_error: row.get(13)?,
        last_trigger: row.get(14)?,
        last_conversation: row.get(16)?,
        owner: row.get(17)?,
        supervision: row.get::<_, Option<String>>(18)?.and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default(),
        unseen_failure: row.get::<_, Option<String>>(19)?.is_some_and(|flag| flag == "1"),
        last_review: row.get(20)?,
        done_at: row.get(21)?,
        done_status: row.get(22)?,
        armed_at: row.get(23)?,
        target: row.get(24)?,
    })
}

/// Automatisations de l’espace : `(id, nom)`, que la fiche d’un agent peut nommer (`triggers`, AP-6). Ce nom n’en
/// lance aucune (A-36) : il dit qui en répond.
pub fn agent_automations(state: &AppState) -> AppResult<Vec<(String, String)>> {
    let space = state.space()?;
    let db = lock_db(state)?;
    Ok(load_all(&db, &space_key(&space))?.into_iter().map(|automation| (automation.id, automation.name)).collect())
}

pub(super) fn load_all(db: &Connection, space: &str) -> AppResult<Vec<Automation>> {
    let mut statement = db.prepare(&format!("SELECT {COLUMNS} FROM automations WHERE space = ?1 ORDER BY name, id"))?;
    let rows = statement.query_map(params![space], from_row)?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

pub(super) fn load(db: &Connection, space: &str, id: &str) -> AppResult<Option<Automation>> {
    Ok(db
        .query_row(&format!("SELECT {COLUMNS} FROM automations WHERE space = ?1 AND id = ?2"), params![space, id], from_row)
        .optional()?)
}

pub(super) fn existing(db: &Connection, space: &str, id: &str) -> AppResult<Automation> {
    load(db, space, id)?.ok_or_else(|| AppError::new(format!("L’automatisation « {id} » n’existe pas.")))
}

pub(super) fn store(db: &Connection, space: &str, automation: &Automation) -> AppResult<()> {
    db.execute(
        "INSERT INTO automations (space, id, name, function, input, instance, trigger, enabled, validated, created_by, created_at, updated_at, secret, action, owner, supervision)
         VALUES (?1, ?2, ?3, ?4, '{}', NULL, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)
         ON CONFLICT (space, id) DO UPDATE SET name = excluded.name,
           function = CASE WHEN ?15 THEN function ELSE excluded.function END,
           input = CASE WHEN ?15 THEN input ELSE '{}' END,
           instance = CASE WHEN ?15 THEN instance ELSE NULL END,
           trigger = CASE WHEN ?16 THEN trigger ELSE excluded.trigger END, enabled = excluded.enabled, validated = excluded.validated,
           updated_at = excluded.updated_at, secret = excluded.secret,
           action = CASE WHEN ?15 THEN action ELSE excluded.action END, owner = excluded.owner,
           supervision = excluded.supervision",
        params![
            space,
            automation.id,
            automation.name,
            automation.action.label(),
            serde_json::to_string(&automation.trigger)?,
            i64::from(automation.enabled),
            automation.validated,
            automation.created_by,
            automation.created_at,
            crate::app_db::now(),
            automation.secret,
            serde_json::to_string(&automation.action)?,
            automation.owner,
            serde_json::to_string(&automation.supervision)?,
            automation.action == Action::Unreadable,
            automation.trigger == Trigger::Unreadable,
        ],
    )?;
    Ok(())
}

pub(super) fn record_run(state: &AppState, space: &str, id: &str, status: &str, error: Option<&str>, origin: Option<&str>) {
    let Ok(db) = lock_db(state) else { return };
    let result = match origin {
        Some(origin) => db.execute(
            "UPDATE automations SET last_run_at = ?3, last_status = ?4, last_error = NULL, last_trigger = ?5 WHERE space = ?1 AND id = ?2",
            params![space, id, crate::app_db::now(), status, origin],
        ),
        None => db.execute(
            "UPDATE automations SET last_status = ?3, last_error = ?4 WHERE space = ?1 AND id = ?2",
            params![space, id, status, error],
        ),
    };
    if let Err(error) = result {
        log::warn!("passage de l’automatisation {id} non enregistré : {error}");
    }
}

pub(super) fn generate_secret() -> String {
    crate::hex::encode(&rand::random::<[u8; 32]>())
}

/// Identifiant tiré du nom : minuscules sans accents, chiffres et tirets. Ses sorties sont enregistrées : voir
/// `space::dashed` pour ce qui le distingue des deux autres `slug`.
pub(crate) fn slug(name: &str) -> String {
    let out = crate::space::dashed(name.to_lowercase().chars(), |c| {
        let c = match c {
            'à' | 'â' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' => 'i',
            'ô' | 'ö' => 'o',
            'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            other => other,
        };
        c.is_ascii_alphanumeric().then_some(c)
    });
    let out = out.trim_end_matches('-').chars().take(48).collect::<String>();
    if out.is_empty() {
        "automatisation".into()
    } else {
        out
    }
}
