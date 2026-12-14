# Montrer une vue à côté de la conversation
Quand : « affiche le PowerPoint pendant qu’on en parle », « un aperçu à droite de la conversation », « une vue liée à mon agent ».

Une **vue de conversation** est un panneau qu’un module fournit et que l’agent ouvre à droite d’une conversation d’Alfred : l’aperçu de ce qu’il est en train de faire (une présentation, un devis, un plan), avec quelques actions. Ce n’est pas une page : elle n’a pas d’entrée dans le menu, elle vit avec la conversation et revient quand on la rouvre. L’utilisateur choisit le module dans la saisie, sous « Module » ; l’agent a alors ses skills, ses fonctions et ses vues.

## Étapes

1. `alfred place_page --title "Aperçu" --description "…" --module <module> --placement '{"kind":"conversation"}'` : la vue est déclarée dans `module.json` (`"placement": { "kind": "conversation" }`) et le fichier `.tsx` à écrire est rendu.
2. Écris la vue : un `Drawer` de socle-ui, comme un panneau. `useConversationView()` (de `@alfred/sdk`) rend `data`, les données que l’agent lui passe (`undefined` avant réception, `null` sans données), à jour à chaque envoi. Les fichiers montrés sont ceux du module (`files.read`, `DocumentViewer` avec `loadOffice`).
3. Actions de la vue, dans les `actions` du `Drawer` : un geste local (`files.open`, `files.export`, changer de diapositive), une fonction du module (`functions.call`), ou un message à l’agent au nom de l’utilisateur (`conversation.send("Refais la diapositive 3")`), marqué « Depuis la vue ».
4. Écris la fonction qui produit l’objet montré (ici `documents.pptx`) et rends son `id` : l’agent l’appelle, puis ouvre la vue.
5. Dans le skill du module (ou la description de la fonction), dis à l’agent quand ouvrir la vue : `alfred view open <module>/<vue> --data '{…}'`. Rouvrir la même vue met ses données à jour ; `alfred view close` la ferme.
6. `alfred check`, puis essaie dans une conversation : choisis le module sous la saisie, demande l’objet, et vérifie que la vue s’ouvre.

## Exemple complet : une présentation PowerPoint

`modules/presentations/module.json` (extrait) :

```json
{ "id": "presentations", "name": "Présentations", "version": "0.1.0",
  "pages": [{ "id": "apercu", "title": "Aperçu", "description": "La présentation en cours, diapositive par diapositive.",
              "placement": { "kind": "conversation" } }],
  "functions": [{ "id": "creer", "description": "Crée ou remplace la présentation à partir de ses diapositives ; rend le fichier.",
                  "effect": "write",
                  "input": { "type": "object", "required": ["nom", "diapositives"], "properties": {
                    "nom": { "type": "string" },
                    "diapositives": { "type": "array", "items": { "type": "object" } } } } }] }
```

`modules/presentations/functions/creer.ts` :

```ts
import { documents } from "@alfred/sdk";

export default async function creer(input: { nom: string; diapositives: { title?: string; bullets?: string[]; notes?: string }[] }) {
  const fichier = await documents.pptx({ name: input.nom, title: input.nom, slides: input.diapositives });
  return { fichier: fichier.id, diapositives: input.diapositives.length };
}
```

`modules/presentations/pages/apercu.tsx` :

```tsx
// Recette : aucune (vue de conversation : un Drawer)
import { conversation, files, loadOffice, loadPdf, useAsync, useConversationView } from "@alfred/sdk";
import { DocumentViewer, Drawer, EmptyState } from "socle-ui";

export default function Apercu() {
  const { data } = useConversationView<{ fichier: string; diapositive?: number }>();
  const fichier = useAsync(() => (data?.fichier ? files.read(data.fichier) : Promise.resolve(null)), [data?.fichier]);
  if (!data?.fichier) return <EmptyState title="Aucune présentation" description="Demandez-en une à Alfred." size="compact" />;
  const octets = fichier.data ? Uint8Array.from(atob(fichier.data.data), (c) => c.charCodeAt(0)) : undefined;
  return (
    <Drawer
      title={fichier.data?.info.name ?? "Présentation"}
      isLoading={fichier.refreshing}
      actions={[
        { id: "ouvrir", label: "Ouvrir dans PowerPoint", primary: true, onPress: () => files.open(data.fichier) },
        { id: "enregistrer", label: "Enregistrer sous…", onPress: () => files.export(data.fichier) },
        { id: "refaire", label: "Proposer une autre version", onPress: () => conversation.send("Propose une autre version de cette présentation, plus courte.") },
      ]}
    >
      <Drawer.Section id="diapositives" title="Diapositives">
        {octets ? (
          <DocumentViewer label={fichier.data!.info.name} data={octets} name={fichier.data!.info.name}
            type={fichier.data!.info.mime} loadPdf={loadPdf} loadOffice={loadOffice} onDownload={() => files.export(data.fichier)} />
        ) : null}
      </Drawer.Section>
    </Drawer>
  );
}
```

Dans la conversation, après `alfred call presentations/creer --nom "Bilan T4" --diapositives '[…]'` (rend `{ "fichier": "f_…" }`) :

```
alfred view open presentations/apercu --data '{"fichier": "f_…"}'
```

Compte rendu : « J’ai créé la présentation Bilan T4 (6 diapositives) ; elle est affichée à droite. Vous pouvez l’ouvrir dans PowerPoint ou me demander des changements. »

## Pour aller plus loin

- Le pont : `useConversationView`, `conversation.send` et `usePageContext().conversation` dans la référence du SDK (section 8).
- Une vue n’a ni onglet, ni entrée du menu, ni réglage : elle ne remplace jamais une page.
