# Se servir des données d’un autre module
Quand : « à partir de mon module Contacts », « avec les données de Stock », une page ou un module qui dépend d’un autre.

Les données restent dans leur module. Une page s’abonne à un **état** de ce module : elle ne recopie rien, ne lit pas ses tables et n’appelle pas sa fonction pour afficher (`check` le refuse).

## Étapes

1. `alfred space_overview` : le module qui a les données, ses fonctions (`functions`) et ses états (`states`).
2. L’état voulu existe : passe à l’étape 3. Sinon ajoute-le au `module.json` de ce module, sur sa fonction de lecture : l’état dans `states`, et `"state": "<état>"` dans la fonction. Un module importé (`readOnly`) ne se change pas : demande à l’utilisateur.
3. Place ta page (`alfred guide page`), puis écris `"requires": [{ "module": "<module>" }]` dans **ton** `module.json`.
4. Dans la page : `useAlfredState<Ligne[]>("<module>/<état>")`. Filtre et trie dans la page.
5. `alfred verify <module/page>`.

## Exemple complet

« Une page Réassort avec les articles presque épuisés de mon module Stock. » La fonction `stock/lister-articles` existe, sans état.

`modules/stock/module.json` (ajouts) :

```json
"states": [{ "id": "articles", "description": "Tous les articles et leur quantité.",
  "schema": { "type": "array", "items": { "type": "object" } }, "maxAge": 60 }],
"functions": [{ "id": "lister-articles", "state": "articles", "effect": "read", "…": "le reste ne change pas" }]
```

`modules/reassort/module.json` (ajout) : `"requires": [{ "module": "stock" }]`

`modules/reassort/pages/reassort.tsx` :

```tsx
// Recette : aucune (une seule question : quoi racheter, du plus urgent au moins urgent)
import { useAlfredState } from "@alfred/sdk";
import { BarList, Page, PageSection } from "socle-ui";

interface Article { id: string; nom: string; quantite: number }

export default function Reassort() {
  const articles = useAlfredState<Article[]>("stock/articles");
  const bas = (articles.data ?? []).filter((un) => un.quantite < 10).sort((a, b) => a.quantite - b.quantite);
  return (
    <Page>
      <PageSection
        title="À racheter"
        state={articles.data ? "ready" : articles.error ? "error" : "loading"}
        onRetry={() => void articles.refresh()}
        {...(articles.data && !bas.length ? { empty: { title: "Rien à racheter" } } : {})}
      >
        <BarList label="Articles presque épuisés" items={bas.map((un) => ({ id: un.id, label: un.nom, value: un.quantite }))} />
      </PageSection>
    </Page>
  );
}
```

## Pour aller plus loin

- États, paramètres, fraîcheur : `docs/alfred/sections/SDK-3.md`. Une écriture chez l’autre module : `functions.call("stock/ajouter", …)` dans un `onPress`.
