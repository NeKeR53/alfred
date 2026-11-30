# Créer une page dans les Réglages
Quand : « dans les réglages », « settings », « paramètres », une préférence du module.

Les « Règles pour construire une page » de tes consignes s’appliquent. Une page des Réglages : `Page` sans `width`, des `PageSection`, des `Toggle`, `Select`, `TextInput` enregistrés tout de suite. Ni bouton « Enregistrer », ni toast, ni `FormPage`.

## Étapes

1. Annonce en 2 à 5 phrases, puis `alfred plan "Placer la page" "Écrire la table et la page" "Vérifier" --current 1`.
2. Place la page dans le module concerné. `--module` est une option, jamais un champ de `placement` :
   `alfred place_page "Jenkins" --description "Préférences d’affichage des builds" --placement '{"kind":"settings"}' --module jenkins`
3. Écris en un seul tour la migration d’une table clé-valeur `modules/<module>/migrations/<numéro suivant>_reglages.sql` (regarde les numéros déjà pris dans le « Dossier de la page » ou par une seule liste du dossier `migrations/`), puis le fichier `file`.
4. `alfred verify <module/page>` : `check`, capture, console. Corrige tout d’un coup, puis `alfred verify` une seconde et dernière fois s’il fallait corriger.
5. `alfred plan --done` et ton compte rendu : où le trouver (« Réglages → Jenkins ») et la phrase `report` de `verify`.

## Exemple complet

`modules/jenkins/migrations/0003_reglages.sql` :

```sql
CREATE TABLE jenkins_reglages (cle TEXT PRIMARY KEY, valeur TEXT NOT NULL);
```

`modules/jenkins/pages/reglages.tsx` (chemin donné par `file`) :

```tsx
// Recette : aucune (page des Réglages)
import { Stack } from "@alfred/kit";
import { db, notifyActionError, useAsync } from "@alfred/sdk";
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
    ecrire(cle, valeur).then(reglages.reload, (e) => notifyActionError({ label: "Enregistrer le réglage" }, e));
  return (
    <Page>
      <PageSection title="Builds" description="Ce que montrent les pages Jenkins."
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

## Seulement si besoin

- Une liste gérée (comptes, clés) dans une page des Réglages : `docs/alfred/sections/DESIGN-7.md`.
- Les comptes d’un service ne sont pas un réglage : l’utilisateur les ajoute dans Réglages → Modules.
