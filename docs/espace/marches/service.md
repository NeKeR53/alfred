# Relier un service web
Quand : « relie Jira », « connecte mon Outlook », « affiche mes tickets GitHub », une donnée qui vient d’un service en ligne.

Pour une page, ou un compte du coffre d’Alfred ; un agent seul prend un skill (AGENTS.md, section 2). Une page ne joint jamais un client : elle s’abonne à un état.

## Étapes

1. `alfred space_overview` une fois : un module détient-il déjà ce client, et l’état voulu (`states`) ? Si oui, déclare `requires` sur lui dans ton `module.json` et passe à l’étape 6.
2. Le module : un module à toi qui a déjà une page, ou un nouveau `modules/<id>/module.json` (`{"id":"todoist","name":"Todoist","version":"0.1.0","description":"…"}`).
3. Le client, en un appel : `alfred declare_client --json -` avec `create: true`. Recopie la même description, sans secret, dans `clients` du `module.json` (le besoin du module). L’utilisateur ajoute son compte.
4. L’état et sa lecture : ajoute l’état à `states` du `module.json` (`id`, `description`, `schema`, `refresh`, `maxAge`), puis `alfred declare_function --json -` (lecture : `effect: "read"`, `state`, `uses.clients`, un test, un exemple), puis écris le fichier rendu par `file`.
5. `alfred grant_access --to "<module>/*" --client <client>`.
6. La page s’abonne (`alfred guide page`) : `const taches = useAlfredState<Tache[]>("<module>/<etat>")`, puis `rows={taches.data} isLoading={taches.refreshing} hasError={Boolean(taches.error)} onRetry={() => void taches.refresh()}` sur `ListPage`.
7. `alfred check --module <module>`. Sans compte relié, `userActions` le dit : termine par `alfred open_onboarding --module <module>`.

## Exemple complet (Todoist, jeton d’API)

```
alfred declare_client --json - <<'EOF'
{"create": true, "client": {"id": "todoist", "label": "Todoist", "baseUrl": "https://api.todoist.com",
  "methods": [{"id": "jeton", "label": "Jeton d’API", "type": "bearer"}], "testPath": "/rest/v2/projects"}}
EOF
```

Dans `modules/todoist/module.json` :

```json
"clients": [{ "id": "todoist", "label": "Todoist", "help": "Dans Todoist : Paramètres → Intégrations → Jeton d’API.",
  "client": { "label": "Todoist", "baseUrl": "https://api.todoist.com", "methods": [{ "id": "jeton", "label": "Jeton d’API", "type": "bearer" }], "testPath": "/rest/v2/projects" } }],
"states": [{ "id": "taches", "description": "Tâches ouvertes de l’utilisateur.", "schema": { "type": "array", "items": { "type": "object" } },
  "refresh": { "function": "lister-taches", "every": 300 }, "maxAge": 300 }]
```

```
alfred declare_function --json - <<'EOF'
{"module": "todoist", "id": "lister-taches", "description": "Liste les tâches ouvertes.", "effect": "read", "state": "taches",
 "uses": {"clients": ["todoist"]},
 "input": {"type": "object", "properties": {}},
 "output": {"type": "array", "items": {"type": "object", "required": ["id", "titre"], "properties": {"id": {"type": "string"}, "titre": {"type": "string"}, "echeance": {"type": ["string", "null"]}}}},
 "tests": [{"name": "Liste les tâches", "input": {}, "expect": {"schema": true}}],
 "examples": [{"name": "Deux tâches", "input": {}, "output": [{"id": "1", "titre": "Appeler Léa", "echeance": "2026-12-02"}, {"id": "2", "titre": "Relire le devis", "echeance": null}]}]}
EOF
```

`modules/todoist/functions/lister-taches.ts` :

```ts
import { client } from "@alfred/sdk";

export default async function () {
  const reponse = await client("todoist").get<{ id: string; content: string; due?: { date: string } }[]>("/rest/v2/tasks");
  if (!reponse.ok) throw new Error(`Todoist a répondu ${reponse.status}.`);
  return reponse.body.map((t) => ({ id: t.id, titre: t.content, echeance: t.due?.date ?? null }));
}
```

`client(id)` : `get(chemin, paramètres)`, `post`, `put`, `patch(chemin, corps)`, `delete(chemin)` ; rend `{ status, ok, body }`. Une erreur HTTP ne lève rien : teste `ok`.

Puis les étapes 5 à 7.

## L’utilisateur donne sa clé

Range-la, puis relie-la : le client est prêt sans rien lui demander. `entry` est rendu par `vault_store` ; à la place de `methods`, `auth` :

```
alfred vault_store --json '{"label": "Clé Météo", "kind": "token", "secrets": {"value": "<la clé>"}}'
alfred declare_client --json '{"create": true, "client": {"id": "meteo", "label": "Météo", "baseUrl": "https://api.exemple.fr", "auth": {"type": "apiKey", "header": "X-Api-Key", "secret": "<entry>"}, "testPath": "/compte"}}'
alfred validate_client meteo --path "/previsions"
```

`type` : `apiKey` (`header`, ou `queryParam`) ou `bearer`. Un jeton du poste (`gh auth token`) : `fromCommand` à la place de `secrets`. La clé n’est écrite dans aucun fichier. `reply` montre la vraie réponse de `path` : recopie ses champs et leurs types dans `output`.

## Pour aller plus loin

- OAuth 2, plusieurs comptes, quotas : `docs/alfred/guides/service.md`. Fichiers, flux, cache d’un client : `docs/alfred/sections/SDK-6.md`. États : `docs/alfred/sections/SDK-3.md`.
