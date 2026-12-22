# Créer une page
Quand : « crée une page », « un écran pour… », « ajoute un onglet », « un panneau à droite ».

Pour le code : l’exemple ci-dessous et les recettes, plutôt que les pages existantes.

## Étapes

1. Annonce en 2 à 5 phrases, puis pose le plan : `alfred plan "Montrer la maquette" "Écrire la page" "Vérifier" --current 1`.
   Un agent ou un chat dans la page : lis d’abord « Conversation d’agent dans une page » (`docs/alfred/guides/page.md`).
2. Questions (écran, fonctions), maquette (`alfred mockup`), puis accord : `docs/alfred/PLACEMENT.md`, section 10. N’appelle pas `place_page` avant l’accord. Puis place la page. Entrée du menu :
   `alfred place_page "Mémo" --description "Mes notes et idées" --icon notebook-pen --placement '{"kind":"menu","label":"Mémo","icon":"notebook-pen"}'`
   Onglet d’une section : `--placement '{"kind":"tab","section":"<module>/<section>"}'`. Panneau de droite : `--placement '{"kind":"panel","page":"<module>/<page>","role":"<usage>"}'`.
   Page tirée d’un skill : `--skill <nom>` (module de ce skill).
   Sortie : `page`, `file` (à écrire), `recipes`.
3. Lis `docs/alfred/guides/regles-page.md` (« Composer une page ») et la recette la plus proche (`recipes`). Déclare le plan : `alfred layout_plan --page <module/page> --main "<objet principal, composant>" --zones '{…}' --panel <usage> --panel-reason "…" --recipe <recette> --components '[…]'`. `zones` : zone → éléments du catalogue. Composant manquant (`missing`) : dis-le, prends `closest`. Puis écris la migration (`modules/<module>/migrations/0001_<nom>.sql`, tables préfixées : `memo_`) si la page garde des données, puis `file`.
4. `alfred verify <module/page>` (`--examples true` sans données) : `check`, capture, action principale, console ; au mieux « Contrôlé ». Regarde la capture, juge chaque critère de `selfReview.answer`, corrige. Obligatoire : sans « Vérifié », Alfred te relance.
5. Relance `alfred verify <module/page>`. Tout à oui : `alfred verify <module/page> --review '{"recette":{"ok":true,"pourquoi":"…"},…}'` rend « Vérifié ».
6. `alfred plan --done`, puis ton compte rendu : ce qui est fait, où (« Menu → Mémo »), la phrase `report` de `verify` telle quelle, ce qui reste.

## Exemple complet

`alfred place_page "Mémo" …` a rendu `page: memo/memo` et `file: modules/memo/pages/memo.tsx`.

`modules/memo/migrations/0001_notes.sql` :

```sql
CREATE TABLE memo_notes (
  id TEXT PRIMARY KEY,
  titre TEXT NOT NULL,
  texte TEXT NOT NULL DEFAULT '',
  cree_le TEXT NOT NULL DEFAULT (datetime('now'))
);
```

`modules/memo/pages/memo.tsx` :

```tsx
// Recette : Catalog
import { announceChange, db, notifyActionError, useAsync } from "@alfred/sdk";
import { Plus } from "lucide-react";
import { ListPage, useOpenForm } from "socle-ui";

interface Note { id: string; titre: string; texte: string; cree_le: string }

const lister = () => db.query<Note>("SELECT * FROM memo_notes ORDER BY cree_le DESC");

export default function Memo() {
  const notes = useAsync(lister, []);
  const openForm = useOpenForm();
  const ajouter = () =>
    openForm({
      title: "Nouvelle note",
      fields: [
        { type: "text", name: "titre", label: "Titre", isRequired: true },
        { type: "textarea", name: "texte", label: "Texte" },
      ],
      submitLabel: "Créer",
      onSubmit: async (v) => {
        await db.execute("INSERT INTO memo_notes (id, titre, texte) VALUES (?, ?, ?)", [
          crypto.randomUUID(), v.titre as string, (v.texte as string) || "",
        ]);
        notes.reload();
        void announceChange();
      },
    });
  return (
    <ListPage
      title="Mémo"
      rows={notes.data}
      columns={[
        { id: "titre", label: "Titre" },
        { id: "texte", label: "Texte" },
        { id: "cree_le", label: "Créée", type: "date" },
      ]}
      empty={{ title: "Aucune note", description: "Notez votre première idée." }}
      actions={[{ id: "ajouter", label: "Nouvelle note", icon: <Plus size={16} />, primary: true, onPress: ajouter }]}
      isLoading={notes.refreshing}
      hasError={Boolean(notes.error)}
      onRetry={notes.reload}
      onActionError={notifyActionError}
      onActionDone={notes.reload}
    />
  );
}
```

Puis `alfred verify memo/memo --examples true` → « Contrôlé : … ». Chaque critère jugé : `alfred verify memo/memo --examples true --review '{…}'` → `verified: true`, et sa phrase `report` dans le compte rendu.

## Pour aller plus loin

- Données d’un service web (Jira, Outlook…) : `alfred guide service`, puis `useAlfredState`.
- Panneau de droite : `docs/alfred/sections/DESIGN-6.md`. Tableau de bord : `DESIGN-10.md`. Exemples : `DESIGN-14.md`. Deux places possibles : `docs/alfred/PLACEMENT.md`, section 9.
- Logo, notifications, recherche, menu, page riche : `docs/alfred/guides/page.md`.
- Autre besoin (liste, saisie, base, fichiers, IA) : l’index d’AGENTS.md, section 2.
