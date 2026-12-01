# Garder des données dans une table
Quand : « garde », « enregistre », « une liste de… » à conserver ici, une colonne à ajouter à une table.

## Étapes

1. Une table appartient à un module : son nom commence par l’identifiant du module, tirets changés en soulignés (`suivi-projets` → `suivi_projets_taches`).
2. Écris `modules/<module>/migrations/<numéro>_<nom>.sql` : `0001_…` pour la première, le numéro suivant ensuite. Ni `BEGIN` ni `COMMIT`. Une migration déjà appliquée ne se modifie jamais : ajoute la suivante.
3. `alfred check --module <module>` l’applique et signale une erreur dans `migrations`.
4. Vérifie si besoin : `alfred db_schema <module>`, `alfred db_query <module> "SELECT count(*) FROM <table>"`.
5. Dans une page : `db.query` pour lire, `db.execute` pour écrire, puis `reload()` et `announceChange()`.

## Exemple complet

`modules/memo/migrations/0002_urgente.sql` :

```sql
ALTER TABLE memo_notes ADD COLUMN urgente INTEGER NOT NULL DEFAULT 0;
```

`alfred check --module memo`, puis dans la page : `db.execute("UPDATE memo_notes SET urgente = ? WHERE id = ?", [on ? 1 : 0, note.id])`.

## Pour aller plus loin

- Partage en équipe, historique, recherche, fichiers, documents : `docs/alfred/guides/donnees.md`.
- Forme exacte de `db` : `docs/alfred/sections/SDK-4.md`.
- Autre besoin : l’index d’AGENTS.md, section 2.
