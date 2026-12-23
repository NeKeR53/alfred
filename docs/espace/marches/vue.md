# Vue de conversation
Quand : « affiche le PowerPoint à droite », un aperçu en direct pendant la conversation.

Une **vue de conversation** est un panneau d’un module, ouvert à droite d’une conversation d’Alfred par l’agent ou par un lien de ses messages : l’aperçu de son travail, avec quelques actions, sans entrée du menu. L’utilisateur choisit le module sous la saisie ; l’agent a alors ses skills, ses fonctions et ses vues.

## Étapes

1. Après une maquette acceptée (`alfred mockup`) : `alfred place_page --title "Aperçu" --description "…" --module <module> --placement '{"kind":"conversation"}'` : rend le fichier `.tsx` à écrire.
2. Écris la vue : un `Drawer` de socle-ui, qui montre un seul élément, celui de `data`, sans onglets à elle. `useConversationView()` (`@alfred/sdk`) rend `data` (`undefined` avant réception, `null` sans données), à jour à chaque envoi.
3. Actions, dans les `actions` du `Drawer` : un geste local (`files.open`, `files.export`), une fonction du module (`functions.call`) ou un message à l’agent (`conversation.send("…")`).
4. Écris la fonction qui produit l’objet montré et rend son `id` : l’agent l’appelle, puis ouvre la vue.
5. La `description` de la vue dit quand l’ouvrir, avec clé, titre et `data` par sorte d’élément : l’agent la lit. Jamais dans un skill. Un élément = un onglet = un `alfred view open <module>/<vue> --key <élément> --title "<nom>" --data '{…}'`. La même clé met l’onglet à jour ; `alfred view close --key <élément>` le ferme.
6. Dans un message, un élément que la vue sait montrer est un **lien**, un par ligne d’une liste : `[<nom>](<vue:<module>/<vue>#<élément> {…}>)`, avec la clé et les données de `view open`, qui le rend tout fait (`link`). Un clic ouvre son onglet à droite, même fermé entre-temps.
7. `alfred check`, puis essaie dans une conversation liée au module : la vue s’ouvre, puis par son lien.

## Exemple complet : une présentation PowerPoint

`modules/presentations/module.json` (extrait) :

```json
{ "id": "presentations", "name": "Présentations", "version": "0.1.0",
  "pages": [{ "id": "apercu", "title": "Aperçu", "description": "Une présentation. `fichier` : celui que rend `creer`.",
              "placement": { "kind": "conversation" } }],
  "functions": [{ "id": "creer", "description": "Crée la présentation ; rend le fichier.",
                  "effect": "write",
                  "input": { "type": "object", "required": ["nom", "diapositives"], "properties": {
                    "nom": { "type": "string" },
                    "diapositives": { "type": "array", "items": { "type": "object" } } } } }] }
```

`modules/presentations/functions/creer.ts` :

```ts
import { documents } from "@alfred/sdk";

export default async function creer(input: { nom: string; diapositives: { title?: string; bullets?: string[] }[] }) {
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
      header={{
        title: fichier.data?.info.name ?? "Présentation",
        actions: [
          { id: "ouvrir", label: "Ouvrir dans PowerPoint", primary: true, onPress: () => files.open(data.fichier) },
          { id: "refaire", label: "Raccourcir", onPress: () => conversation.send("Raccourcis cette présentation.") },
        ],
      }}
      isLoading={fichier.refreshing}
      sections={octets && fichier.data ? [{ id: "diapositives", title: "Diapositives", content: (
        <DocumentViewer label={fichier.data.info.name} data={octets} name={fichier.data.info.name}
          type={fichier.data.info.mime} loadPdf={loadPdf} loadOffice={loadOffice} onDownload={() => files.export(data.fichier)} />
      ) }] : undefined}
    />
  );
}
```

Dans la conversation, après `presentations/creer` :

```
alfred view open presentations/apercu --data '{"fichier": "f_…"}' --key bilan-t4 --title "Bilan T4"
```

Compte rendu : « J’ai créé [Bilan T4](<vue:presentations/apercu#bilan-t4 {"fichier":"f_…"}>) ; elle est à droite. »

Référence : `useConversationView` et `conversation.send` dans le SDK (section 8).
