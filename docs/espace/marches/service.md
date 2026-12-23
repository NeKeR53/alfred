# Relier un service web
Quand : « relie Jira », « connecte mon Outlook », « affiche mes tickets GitHub », une donnée qui vient d’un service en ligne.

Un service ne s’appelle que par les fonctions de son connecteur. Une page ne joint jamais un client : elle s’abonne à un état (`useAlfredState`).

## Étapes

1. `alfred space_overview` une fois : un module détient-il déjà ce client, et l’état voulu (`states`) ? Si oui, déclare `requires` sur lui dans ton `module.json` et passe à l’étape 6.
2. Le module : un module à toi qui a déjà une page, ou un nouveau `modules/<id>/module.json` (`{"id":"todoist","name":"Todoist","version":"0.1.0","description":"…"}`).
3. Le client, en un appel : `alfred declare_client --json -` avec `create: true`. Recopie la même description, sans secret, dans `clients` du `module.json` (le besoin du module). Tu décris l’adresse et la façon de se connecter (`methods`) ; l’utilisateur ajoute son compte.
4. L’état et sa lecture : ajoute l’état à `states` du `module.json` (`id`, `description`, `schema`, `refresh`, `maxAge`), puis `alfred declare_function --json -` (lecture : `effect: "read"`, `state`, `uses.clients`, un test, un exemple), puis écris le fichier rendu par `file`.
5. `alfred grant_access --to "<module>/*" --client <client>`.
6. La page s’abonne : `const taches = useAlfredState<Tache[]>("<module>/<etat>")` (`alfred guide page` pour la page).
7. `alfred check --module <module>`. Sans compte relié, `userActions` le dit : termine par `alfred open_onboarding --module <module>`, et dis à l’utilisateur ce qu’il trouvera dans le panneau.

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
  const { body } = await client("todoist").get<{ id: string; content: string; due?: { date: string } }[]>("/rest/v2/tasks");
  return body.map((t) => ({ id: t.id, titre: t.content, echeance: t.due?.date ?? null }));
}
```

Puis `alfred grant_access --to "todoist/*" --client todoist`, `alfred check --module todoist`, `alfred open_onboarding --module todoist`.

## L’utilisateur donne sa clé

Range-la, puis relie-la : le client est prêt sans rien lui demander. `entry` est rendu par `vault_store` ; à la place de `methods`, `auth` :

```
alfred vault_store --json '{"label": "Clé Météo", "kind": "token", "secrets": {"value": "<la clé>"}}'
alfred declare_client --json '{"create": true, "client": {"id": "meteo", "label": "Météo", "baseUrl": "https://api.exemple.fr", "auth": {"type": "apiKey", "header": "X-Api-Key", "secret": "<entry>"}, "testPath": "/compte"}}'
alfred validate_client meteo
```

`type` : `apiKey` (`header`, ou `queryParam`) ou `bearer`. Un jeton du poste (`gh auth token`) : `fromCommand` à la place de `secrets`. La clé n’est écrite dans aucun fichier.

## Pour aller plus loin

- OAuth 2, plusieurs comptes, quotas : `docs/alfred/guides/service.md`. `client(id)` : `docs/alfred/sections/SDK-6.md`. États : `docs/alfred/sections/SDK-3.md`.
