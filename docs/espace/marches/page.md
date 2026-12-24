# Créer une page
Quand : « crée une page », « un écran pour… », « ajoute un onglet », « un panneau à droite ». Sur le travail d’un agent ou d’un skill : `alfred guide page-skill`.

## Étapes

1. Annonce en 2 à 5 phrases, puis pose le plan : `alfred plan "Placer la page" "L’écrire" "Vérifier" --current 1`.
2. Questions qui changent l’écran, maquette (`alfred mockup`), accord : `docs/alfred/sections/PLACEMENT-10.md`. L’utilisateur dit de faire au mieux, sans question ou sans maquette : passe à l’étape 3.
3. Place la page. Entrée du menu : `alfred place_page "Mémo" --description "Mes notes" --icon notebook-pen --placement '{"kind":"menu","label":"Mémo","icon":"notebook-pen"}'`
   Onglet d’une section : `--placement '{"kind":"tab","section":"<module>/<section>"}'`. Panneau de droite : `--placement '{"kind":"panel","page":"<module>/<page>","role":"detail"}'`.
   Sortie : `page` et `file` (à écrire).
4. Choisis la forme d’après ce que l’utilisateur vient faire (tableau ci-dessous) ; compose-la à ta façon. Un exemple entier : `alfred guide exemple <nom>`. Options, types de champs et de colonnes : `alfred guide ListPage useOpenForm` (les noms que tu prends).
5. Écris la migration s’il faut une table (`modules/<module>/migrations/0001_<nom>.sql`, tables préfixées `<module>_`), puis `file`.
6. `alfred verify <module/page>` (`--examples true` sans données). Corrige ce qu’il signale, regarde la capture (sans vision : `alfred page_snapshot <page>`), relance. Tout est juste : `alfred verify <module/page> --review '{…}'`, avec tes réponses à `selfReview.answer`. Obligatoire : sans « Vérifié », Alfred te relance.
7. `alfred plan --done`, puis ton compte rendu : ce qui est fait, où, la phrase `report` de `verify`, ce qui reste.

## Quelle forme

| L’utilisateur vient… | Formes possibles | Exemple |
|---|---|---|
| retrouver, filtrer, ajouter | `ListPage` (`layout="grid"` : images) ; saisie : `useOpenForm` | `liste`, `panneau` |
| voir où il en est | `Chart`, `BarList`, `UnitGrid`, `Breakdown`, `ProgressBar` dans une `PageGrid` | `chiffres` |
| répondre, décider | `DecisionList`, `DateScale` | `a-decider` |
| comprendre dans le temps | `EventTimeline`, `ScheduleGrid`, `DateScale` | `frise` |
| écrire, relire | `Workspace`, `MarkdownEditor`, `Markdown` | `ecrire` |
| lire un élément entier | `DetailPage`, `DocumentViewer` | |
| demander à un agent | page agent : `docs/alfred/guides/page.md`, « Conversation d’agent » | |

Une forme domine, le reste l’aide. Deux formes se combinent. Jamais de carte (`Card`), ni de tuiles de chiffres.

## Ce que `check` refuse

- Première ligne : `// Recette : <nom>` (`ListDetail`, `Catalog`…) ou `// Recette : aucune (ta composition, en une phrase)`.
- Ni balise HTML, ni `style`, ni `className`, ni couleur : composants de `socle-ui`, et `Stack`, `Row`, `Text` de `@alfred/kit`.
- Un bouton est une action du gabarit : `actions={[{ id, label, icon, onPress }]}`, une seule `primary`.
- La page se dessine sans attendre : pas de `if (x.loading) return` ; `state` sur chaque `PageSection`, `isLoading={x.refreshing}` sur une liste.
- La base du module se lit par `useAsync(() => db.query(…), [])` ; un service ou un autre module, par `useAlfredState` (`alfred guide service`).

## Exemple complet

`modules/memo/migrations/0001_notes.sql` : `CREATE TABLE memo_notes (id TEXT PRIMARY KEY, titre TEXT NOT NULL, cree_le TEXT NOT NULL DEFAULT (datetime('now')));`

```tsx
// Recette : Catalog
import { announceChange, db, notifyActionError, useAsync } from "@alfred/sdk";
import { Plus } from "lucide-react";
import { ListPage, useOpenForm } from "socle-ui";

interface Note { id: string; titre: string; cree_le: string }
const lister = () => db.query<Note>("SELECT * FROM memo_notes ORDER BY cree_le DESC");

export default function Memo() {
  const notes = useAsync(lister, []);
  const openForm = useOpenForm();
  const ajouter = () =>
    openForm({
      title: "Nouvelle note",
      fields: [{ type: "text", name: "titre", label: "Titre", isRequired: true }],
      submitLabel: "Créer",
      onSubmit: async (v) => {
        await db.execute("INSERT INTO memo_notes (id, titre) VALUES (?, ?)", [crypto.randomUUID(), v.titre as string]);
        notes.reload();
        void announceChange();
      },
    });
  return (
    <ListPage
      title="Mémo"
      rows={notes.data}
      columns={[{ id: "titre", label: "Titre" }, { id: "cree_le", label: "Créée", type: "date" }]}
      search
      actions={[{ id: "ajouter", label: "Nouvelle note", icon: <Plus size={16} />, primary: true, onPress: ajouter }]}
      empty={{ title: "Aucune note" }}
      isLoading={notes.refreshing}
      hasError={Boolean(notes.error)}
      onRetry={notes.reload}
      onActionError={notifyActionError}
    />
  );
}
```

Filtres, sélection et panneau : `alfred guide exemple liste`. Autre règle : `docs/alfred/guides/regles-page.md`.
