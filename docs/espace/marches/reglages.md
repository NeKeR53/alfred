# Créer une page dans les Réglages
Quand : « dans les réglages », « settings », « paramètres », une préférence du module.

Une page des Réglages : `Page` sans `width`, des `PageSection`, des `Toggle`, `Select`, `TextInput` enregistrés tout de suite. Ni bouton « Enregistrer », ni toast, ni `FormPage`. Elle n’a pas de recette (`// Recette : aucune (page des Réglages)`) et ne dépend pas des autres pages du module : sa table et l’exemple complet ci-dessous (lecture, écriture, `announceChange`, champs) suffisent. Un titre qui ne se comprend pas seul prend un `hint` (un « ? » avec info-bulle), jamais une phrase dessous. Les règles communes à toute page : `docs/alfred/guides/regles-page.md`.

## Étapes

1. Annonce en 2 à 5 phrases, puis `alfred plan "Placer la page" "Écrire la table et la page" "Vérifier" --current 1`.
2. Montre la maquette (`alfred mockup`) et attends l’accord, sauf si l’utilisateur te dit de faire au mieux. Puis place la page dans le module concerné. `--module` est une option, jamais un champ de `placement` :
   `alfred place_page "Jenkins" --description "Préférences d’affichage des builds" --placement '{"kind":"settings"}' --module jenkins`
3. Écris la migration d’une table clé-valeur `modules/<module>/migrations/<numéro suivant>_reglages.sql` (les numéros déjà pris : les noms de fichiers du dossier `migrations/`), puis le fichier `file`, d’après l’exemple.
4. `alfred verify <module/page>` : `check`, capture, console. Corrige ce qu’il signale, puis relance `alfred verify`.
5. `alfred plan --done` et ton compte rendu : où le trouver (« Réglages › Modules › Jenkins, « Pages de ce module » ») et la phrase `report` de `verify`.

## Exemple complet

`modules/jenkins/migrations/0003_reglages.sql` :

```sql
CREATE TABLE jenkins_reglages (cle TEXT PRIMARY KEY, valeur TEXT NOT NULL);
```

`modules/jenkins/pages/reglages.tsx` (chemin donné par `file`) :

```tsx
// Recette : aucune (page des Réglages)
import { Stack } from "@alfred/kit";
import { announceChange, db, notifyActionError, useAsync } from "@alfred/sdk";
import { useEffect, useState } from "react";
import { Page, PageSection, Select, TextInput, Toggle } from "socle-ui";

const lire = async () => {
  const lignes = await db.query<{ cle: string; valeur: string }>("SELECT cle, valeur FROM jenkins_reglages");
  return Object.fromEntries(lignes.map((l) => [l.cle, l.valeur])) as Record<string, string>;
};
const ecrire = (cle: string, valeur: string) =>
  db.execute("INSERT INTO jenkins_reglages (cle, valeur) VALUES (?, ?) ON CONFLICT(cle) DO UPDATE SET valeur = excluded.valeur", [cle, valeur]);

export default function ReglagesJenkins() {
  const reglages = useAsync(lire, []);
  const v = reglages.data;
  const [prefixe, setPrefixe] = useState("");
  useEffect(() => { if (v) setPrefixe(v.prefixe ?? ""); }, [v]);
  const enregistrer = (cle: string, valeur: string) =>
    ecrire(cle, valeur).then(() => { reglages.reload(); void announceChange(); }, (e) => notifyActionError({ label: "Enregistrer le réglage" }, e));
  return (
    <Page>
      <PageSection title="Builds"
        state={reglages.error ? "error" : v ? "ready" : "loading"} onRetry={reglages.reload}>
        <Stack gap="md">
          <Select label="Builds affichés" width="md" value={v?.nombre ?? "20"}
            options={[{ id: "10", label: "10" }, { id: "20", label: "20" }, { id: "50", label: "50" }]}
            onChange={(id) => enregistrer("nombre", String(id))} />
          <Toggle isSelected={v?.masquer_reussis === "1"} onChange={(on) => enregistrer("masquer_reussis", on ? "1" : "0")}
            description="Seuls les builds en échec ou en cours restent visibles.">
            Masquer les builds réussis
          </Toggle>
          <TextInput label="Préfixe des jobs suivis" width="lg" value={prefixe} onChange={setPrefixe}
            onBlur={() => enregistrer("prefixe", prefixe)} />
        </Stack>
      </PageSection>
    </Page>
  );
}
```

## Pour aller plus loin

- Une liste gérée (comptes, clés) dans une page des Réglages : `docs/alfred/sections/DESIGN-7.md`.
- Les comptes d’un service ne sont pas un réglage : l’utilisateur les ajoute dans Réglages › Comptes.
- Autre besoin : l’index d’AGENTS.md, section 2.
