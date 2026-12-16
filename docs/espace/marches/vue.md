# Vue de conversation
Quand : « affiche le PowerPoint à droite », un aperçu en direct pendant la conversation.

Une **vue de conversation** est un panneau d’un module, que l’agent ouvre à droite d’une conversation d’Alfred : l’aperçu de son travail (présentation, devis), avec quelques actions. Sans entrée du menu, elle vit avec la conversation. L’utilisateur choisit le module sous la saisie ; l’agent a alors ses skills, ses fonctions et ses vues.

## Étapes

1. Après une maquette acceptée (`alfred mockup`) : `alfred place_page --title "Aperçu" --description "…" --module <module> --placement '{"kind":"conversation"}'` : rend le fichier `.tsx` à écrire.
2. Écris la vue : un `Drawer` de socle-ui, qui montre un seul élément, celui de `data`. Elle ne dessine jamais ses propres onglets : Alfred les met. `useConversationView()` (`@alfred/sdk`) rend `data`, les données de l’agent (`undefined` avant réception, `null` sans données), à jour à chaque envoi.
3. Actions, dans les `actions` du `Drawer` : un geste local (`files.open`, `files.export`), une fonction du module (`functions.call`) ou un message à l’agent au nom de l’utilisateur (`conversation.send("…")`).
4. Écris la fonction qui produit l’objet montré et rend son `id` : l’agent l’appelle, puis ouvre la vue.
5. Dans le skill du module, dis à l’agent quand ouvrir la vue. Un élément = un onglet = un `alfred view open <module>/<vue> --key <élément> --title "<nom>" --data '{…}'`, jamais une liste. La même clé met l’onglet à jour ; `alfred view close --key <élément>` le ferme.
6. `alfred check`, puis essaie dans une conversation liée au module : la vue doit s’ouvrir.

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

Dans la conversation, après la fonction `presentations/creer` (elle rend `{ "fichier": "f_…" }`) :

```
alfred view open presentations/apercu --data '{"fichier": "f_…"}' --key bilan-t4 --title "Bilan T4"
```

Compte rendu : « J’ai créé la présentation Bilan T4 ; elle est affichée à droite. »

Référence : `useConversationView` et `conversation.send` dans le SDK (section 8).
