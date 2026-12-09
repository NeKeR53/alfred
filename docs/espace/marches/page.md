# Créer une page
Quand : « crée une page », « un écran pour… », « ajoute un onglet », « un panneau à droite ».

Ce qu’il te faut pour écrire la page : les règles, `docs/alfred/guides/regles-page.md`, la recette que rend `place_page`, et l’exemple complet ci-dessous. La recette sert de modèle, plutôt que les pages existantes.

## Étapes

1. Annonce en 2 à 5 phrases, puis pose le plan : `alfred plan "Placer la page" "Écrire la table et la page" "Vérifier" --current 1`.
   Un agent, un chat, des questions libres, un choix de modèle : lis « Conversation d’agent dans une page » (`docs/alfred/guides/page.md`) avant de placer.
2. Maquette ou page à valider : `alfred mockup` d’abord, sans rien placer (`docs/alfred/PLACEMENT.md`, section 10).
   Après l’accord, place la page. Nouvelle entrée du menu (le défaut) :
   `alfred place_page "Mémo" --description "Mes notes et idées" --icon notebook-pen --placement '{"kind":"menu","label":"Mémo","icon":"notebook-pen"}'`
   Onglet d’une section : `--placement '{"kind":"tab","section":"<module>/<section>"}'`. Panneau de droite : `--placement '{"kind":"panel","page":"<module>/<page>"}'`.
   La sortie donne `page` (« module/page »), `file` (le fichier à écrire) et `recipes`.
3. Lis `docs/alfred/guides/regles-page.md` (d'abord « Composer une page ») et la recette la plus proche (`recipes`). Déclare le plan : `alfred layout_plan --page <module/page> --main "<objet principal, composant>" --recipe <recette> --components '[…]'`. Un composant manque (`missing`) : dis-le en une phrase, prends `closest`. Puis écris la migration `modules/<module>/migrations/0001_<nom>.sql` si la page garde des données, et le fichier `file`. Tables préfixées par le module (`memo_`).
4. `alfred verify <module/page>` (ajoute `--examples true` si la page n’a pas de données) : `check`, capture, essai de l'action principale, console. Il rend au mieux « Contrôlé ». Regarde la capture, juge chaque critère de `selfReview.answer`, corrige les « non » et ce qu’il signale.
5. Après tes corrections, relance `alfred verify <module/page>`. Quand tout est à oui : `alfred verify <module/page> --review '{"recette":{"ok":true,"pourquoi":"…"},…}'`. Il rend « Vérifié » seulement si tes réponses sont toutes à oui.
6. `alfred plan --done`, puis ton compte rendu : ce qui est fait, où le trouver (« Menu → Mémo »), la phrase `report` de `verify` telle quelle, ce qui reste.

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
import { Plus, Trash2 } from "lucide-react";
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
      rowActions={(n) => [
        { id: "supprimer", label: "Supprimer", icon: <Trash2 size={16} />, danger: true,
          confirm: { title: `Supprimer la note « ${n.titre} » ?` },
          onPress: async () => { await db.execute("DELETE FROM memo_notes WHERE id = ?", [n.id]); void announceChange(); } },
      ]}
      isLoading={notes.refreshing}
      hasError={Boolean(notes.error)}
      onRetry={notes.reload}
      onActionError={notifyActionError}
      onActionDone={notes.reload}
    />
  );
}
```

Puis `alfred verify memo/memo --examples true` → `controlled: true`, « Contrôlé : … ». La capture ouverte, chaque critère jugé : `alfred verify memo/memo --examples true --review '{…}'` → `verified: true` ; le compte rendu cite « Vérifié : `check` sans erreur ; capture prise, console sans erreur ; action principale « Nouvelle note » essayée sans erreur ; auto-revue : 9 critères à oui. »

## Pour aller plus loin

- Données d’un service web (Jira, Outlook…) : `alfred guide service`, puis `useAlfredState`.
- Panneau de droite, en détail : `docs/alfred/sections/DESIGN-6.md`. Tableau de bord : `DESIGN-10.md`. Autres exemples : `DESIGN-14.md`.
- Deux places possibles : `docs/alfred/PLACEMENT.md`, section 9.
- Logo d’une marque, notifications, recherche, menu, page riche : `docs/alfred/guides/page.md`.
- Autre besoin (liste, saisie, base, fichiers, IA) : l’index d’AGENTS.md, section 2.
