# Montrer dans une page ce que fait déjà un agent
Quand : « ajoute une page sur ce que fait l’agent X », « montre-moi ça dans une page », une page sur un skill, un script gardé ou une automatisation qui tourne déjà.

Rien ne se refait. Avant : agent → skill. Après : page → module → skill, et agent → module → skill. Un seul code, un seul historique.

## Étapes

1. Lis l’existant : `alfred agents` (skills, consignes), `alfred list_automations`, le `SKILL.md`, et le script gardé, `.alfred/agents/<agent>/carnet/scripts/<nom>.ts`.
2. Maquette (`alfred guide page`), puis `alfred place_page … --skill <skill>` : la page va dans le module bâti sur ce skill, créé au besoin. Les scripts du skill y sont déjà des fonctions (`alfred api <module>`) : n’en recopie aucun. Un skill absent de `skills/` s’installe d’abord (Plugins → Skills).
3. Reprends le script gardé : `(await api.skills.<script>([…])).json` devient `await api.<module>.<script>({ args: […] })`, qui rend la sortie et s’arrête si le script échoue. `alfred run <fichier> --save <module>/<fonction>` le lance et en fait une fonction. Une ligne `api.alfred…` n’y va pas : une étape de l’automatisation la remplace.
4. La fonction range ce qu’elle relève dans une table du module : migration, puis `db.execute` dans son fichier. Pas de `states` ici : `check` demanderait `touches` à chaque script du skill, qui ne peut pas le dire.
5. Écris la page, qui lit la table, puis `alfred verify <module/page>`.
6. Branche l’agent sur le module : `alfred propose_agent` avec son `id`, `skills` sans ce skill, `modules` avec le module, et ses consignes entières, à jour. Puis l’automatisation : `alfred create_automation` avec son `id`, le même déclencheur, `owner` (l’agent), et la fonction à la place du script. Sans cette étape, le travail n’est pas fini : `place_page` et `verify` la rappellent (`hint`).
7. Prouve la chaîne : `alfred call <module>/<fonction>`, puis `alfred read_journal --kind function` montre la fonction et le script du skill.

## Exemple complet

L’agent Colis lance `skills/colis/scripts/suivre.py` par `scripts/releve.ts`, chaque matin. « Je veux voir mes colis dans une page. »

```
alfred place_page "Colis" --skill colis --description "Vos colis suivis." --icon package
```

`.alfred/tmp/relever.ts` :

```ts
const colis = await api.colis.suivre({ args: ["--jours", String(input.jours)] });
let nouveaux = 0;
return { total: colis.length, nouveaux };
```

```
alfred run .alfred/tmp/relever.ts --input '{"jours": 7}' --save colis/relever --description "Relève les colis suivis." --params '[{"id":"jours","description":"Jours à relire","default":7}]'
```

`modules/colis/migrations/0001_colis.sql` : `CREATE TABLE colis_colis (numero TEXT PRIMARY KEY, etat TEXT NOT NULL);`

Dans `modules/colis/functions/relever.ts`, `import { db } from "@alfred/sdk";` en tête, et avant `return` :

```ts
for (const { numero, etat } of colis) {
  nouveaux += (await db.execute("INSERT OR IGNORE INTO colis_colis (numero, etat) VALUES (?, ?)", [numero, etat])).changes;
  await db.execute("UPDATE colis_colis SET etat = ? WHERE numero = ?", [etat, numero]);
}
```

`modules/colis/pages/colis.tsx` :

```tsx
// Recette : Catalog
import { db, functions, notifyActionError, useAsync } from "@alfred/sdk";
import { RefreshCw } from "lucide-react";
import { ListPage } from "socle-ui";

const lister = () => db.query<{ numero: string; etat: string }>("SELECT numero, etat FROM colis_colis");

export default function Colis() {
  const colis = useAsync(lister, []);
  const relever = () => functions.call("colis/relever", {}).then(colis.reload);
  return (
    <ListPage
      title="Colis"
      rows={colis.data?.map((un) => ({ id: un.numero, ...un }))}
      columns={[{ id: "numero", label: "Numéro" }, { id: "etat", label: "État" }]}
      actions={[{ id: "relever", label: "Relever", icon: <RefreshCw size={16} />, primary: true, onPress: relever }]}
      empty={{ title: "Aucun colis" }}
      isLoading={colis.refreshing}
      hasError={Boolean(colis.error)}
      onRetry={colis.reload}
      onActionError={notifyActionError}
    />
  );
}
```

`.alfred/tmp/agent-colis.json` :

```json
{"id": "colis", "name": "Colis", "mission": "Suit les colis.", "skills": [], "modules": ["colis"],
 "instructions": "Relève les colis par `alfred call colis/relever`, puis dis ce qui a changé."}
```

```
alfred propose_agent --json "@.alfred/tmp/agent-colis.json"
```

`.alfred/tmp/releve-colis.json` :

```json
{"id": "releve-des-colis", "name": "Relevé des colis", "owner": "colis", "trigger": {"kind": "cron", "cron": "0 8 * * *"},
 "action": {"kind": "steps", "steps": [{"function": "colis/relever", "input": {}},
  {"capability": "shell.notify", "when": "$prev.nouveaux > 0", "input": {"title": "Nouveaux colis"}}]}}
```

```
alfred create_automation --json "@.alfred/tmp/releve-colis.json"
```
