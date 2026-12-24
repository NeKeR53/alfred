# Ajouter une fonction
Quand : une page ou un module qui existe a besoin d’un calcul, d’une action, d’un script (bash, Python) ou d’un programme du poste.

Pour un agent seul, sans page : un skill et un script gardé, pas de fonction (AGENTS.md, section 2 ; `alfred guide agent`).

## Étapes

1. Le module : celui de la page, ou celui qui a les données (`alfred space_overview`). `place_page` crée celui d’une nouvelle page (`alfred guide page`).
2. `alfred declare_function --json -` : `module` (existant), `id` (minuscules et tirets), `description`, schémas `input` et `output`, `effect` (`read` ou `write`), `draft: true` pour une écriture qui ne crée ou ne modifie qu’un brouillon, au moins un test. Une lecture d’un service : `state` et `uses.clients` (`alfred guide service`). Un script : `runtime` (`bash`, `pwsh`, `python`).
3. Écris le fichier rendu par `file` : `export default async function (input) { … }` en TypeScript ; un script lit l’entrée JSON sur stdin et écrit sa sortie JSON sur stdout.
4. `alfred check --module <module>` : il lance les tests de lecture (`tests.failed`). Corrige jusqu’à ce qu’ils passent.
5. Lecture seulement : essaie-la une fois avec `alfred run - <<'EOF'` … `return await api.<module>.<fonction>({…})` … `EOF`. Une écriture ne s’essaie pas : l’utilisateur la teste sur la page Création, dans la page du module (« Tester »).

## Exemple complet

```
alfred declare_function --json - <<'EOF'
{"module": "memo", "id": "compter-notes", "description": "Compte les notes, et les urgentes.", "effect": "read",
 "input": {"type": "object", "properties": {}},
 "output": {"type": "object", "required": ["total", "urgentes"], "properties": {"total": {"type": "integer"}, "urgentes": {"type": "integer"}}},
 "tests": [{"name": "Compte les notes", "input": {}, "expect": {"has": ["total", "urgentes"]}}]}
EOF
```

`modules/memo/functions/compter-notes.ts` :

```ts
import { db } from "@alfred/sdk";

export default async function () {
  const [ligne] = await db.query<{ total: number; urgentes: number }>(
    "SELECT count(*) AS total, coalesce(sum(urgente), 0) AS urgentes FROM memo_notes",
  );
  return ligne;
}
```

Puis `alfred check --module memo`, et `alfred run - <<'EOF'` / `return await api.memo.compterNotes({})` / `EOF`.

## Pour aller plus loin

- Proposée à l’agent (`tool: true`), webhook, travail long, réaction à un autre module, Python vivant, paquets Python : `docs/alfred/guides/fonction.md`, « Variantes ».
- Contrat exact d’une fonction : `docs/alfred/sections/SDK-2.md`.
- Autre besoin : l’index d’AGENTS.md, section 2.
