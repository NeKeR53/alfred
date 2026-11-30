# Règles pour construire une page

Condensé de DESIGN.md, SDK.md (1 à 3), PLACEMENT.md et guides/page.md. Ces règles sont déjà dans tes consignes : ne les relis pas, et ne lis pas les sections qu’elles résument. Les étapes et les commandes sont dans la marche à suivre (`alfred guide page`, `alfred guide reglages`) ; ces règles disent comment écrire la page.

## Où va la page

- « Dans les réglages », « dans les settings », « dans les paramètres » = les Réglages d'Alfred : `alfred place_page "<titre>" --placement '{"kind":"settings"}' --module <module>`. `module` est une option de `place_page`, pas un champ de `placement`.
- Nouveau domaine de travail : nouvelle entrée du menu, `{"kind":"menu","label":"…","icon":"…"}`. C'est le défaut quand l'utilisateur dit « page ».
- Autre vue d'une section existante, ou l'utilisateur dit « onglet » : `{"kind":"tab","section":"module/section"}`.
- Propriétés de l'élément sélectionné : panneau de droite, `{"kind":"panel","page":"module/page"}`. Seulement si la page publie une sélection.
- Un élément ouvert en entier : `views.open`, pas une nouvelle page.
- Deux places conviennent et la demande ne tranche pas : pose une question (`alfred-question`), ta recommandation en premier. N'invente jamais une place.
- Jamais d'entrée « Paramètres » ni d'onglet « Réglages » dans le module. Les comptes d'un service ne sont pas un réglage.

## Gabarit selon ce que la page montre

- Collection à chercher, filtrer, ouvrir : `ListPage` sur toute la page.
- Panneau de droite : `Drawer` déclaratif, seul à la racine. Il lit `useSelection()`.
- Questions et réponses : `ChatPage`.
- Tableau de bord, synthèse : `Page` + `PageGrid` + `PageSection`.
- Réglages : `Page` sans `width` + `PageSection`. Des `Toggle`, `Select`, `TextInput` appliqués tout de suite (un texte à la sortie du champ). Pas de bouton « Enregistrer », pas de toast. Ni `FormPage` ni `SettingsPage`.
- Élément ouvert en entier : `DetailPage` avec `back`.
- Saisie courte (six champs au plus) : `useOpenForm` appelé par une `Action`. Saisie longue : `FormPage`.
- Jamais une liste et un détail côte à côte. Jamais de `Tabs` dans le contenu.

## Ne lis pas

- Ni `docs/alfred/guides/page.md` ni `module-json.md` pour une page courante (liste, tableau de bord, Réglages) : ces règles suffisent.
- Ni les pages d’autres modules pour t’en inspirer : la recette et ces règles suffisent. Ouvre seulement les fichiers que tu modifies, et ceux qu’ils importent.

## Recette

- Pars de la recette la plus proche (`docs/alfred/socle/recipes/<recette>.md`). Ouvre sa capture `<recette>-clair.png`.
- Première ligne du fichier, obligatoire : `// Recette : <recette>`. Sans recette adaptée : `// Recette : aucune (raison)`.
- `check` refuse une page sans recette ou avec une recette inconnue.

## Composant d'après la donnée

- Statut : `Badge`, ou colonne `type: "status"` avec un `StatusMap` partagé dans `lib/`.
- Date, montant, durée, nombre : `type` de la colonne ou du champ, sinon `FormattedValue`. La page ne formate rien.
- Personne : `Avatar`. Avancement, quota : `ProgressBar`. Identifiant, commande : `Code`.
- Chiffre clé : `Card variant="metric"` avec `onPress`, dans une `PageGrid`. Quatre au plus.
- Jamais `Text`, `Stack` ou `Row` pour bâtir un bloc ou montrer une valeur typée.
- Chaque composant vient du catalogue de socle-ui. Ne lis sa spec (`docs/alfred/socle/specs/<composant>.md`) que pour une option que ces règles ne donnent pas.
- Options courantes, sans lire la spec :
  - `<Toggle isSelected={v} onChange={(v) => …} description="…">Libellé</Toggle>` ;
  - `<Select label="…" value={id} options={[{ id, label }]} onChange={(id) => …} />` ;
  - `<TextInput label="…" value={t} onChange={…} onBlur={enregistrer} />` (enregistre à la sortie du champ) ;
  - champs communs : `label`, `description`, `isRequired`, `error`, `isDisabled`, `width`.

## Règles absolues

- Ne modifie que les fichiers de ta tâche. Une page existante hors de ta tâche ne se touche pas, même si `check` la signale. Un service sans compte que ta tâche n’utilise pas ne se demande pas.
- Aucun `style`, `className`, balise HTML ni couleur en dur.
- Une action est une `Action` (`id`, `label`, `icon`, `onPress`) passée au gabarit. Une seule `primary` par zone. `danger` avec un `confirm` qui nomme l'objet.
- `onActionError={notifyActionError}` sur `ListPage`, `DetailPage` et `Drawer`.
- Imports permis : `react`, `lucide-react`, `socle-ui`, `socle-ui/markdown`, `socle-ui/markdown-editor`, `@alfred/sdk`, `@alfred/kit`, les librairies npm du module, `./…`.
- Le cadre est isolé : ni `fetch`, ni `localStorage`, ni `<a href>`, ni `alert`, ni `<input type="file">`.
- Textes en français, libellés à l'infinitif, sans point final.

## L'interface d'abord

- Jamais de retour anticipé sur un chargement (`if (x.loading) return …`, `loading ? <Spinner/> : …`).
- L'état va sur chaque `PageSection` : `state={x.loading ? "loading" : "ready"}`. Jamais `<Page state="loading">`.
- Relecture : `isLoading={x.refreshing}` sur `ListPage`, `Table`, `List`, `Drawer` ; `isRefreshing={x.refreshing}` sur `PageSection`, `Card`, `Page`, `DetailPage`.
- Échec : `hasError={Boolean(x.error)}`, jamais `&& !x.data`. `state="error"` seulement sans valeur ; sinon l'âge en `footer` (`FormattedValue type="relative" value={x.checkedAt}`).
- Aucun bandeau. Un état durable : `Alert` en tête du contenu ou du bloc.

## Données

- Donnée d'un service : état partagé, `useAlfredState("module/etat", { params, key })`. Jamais `functions.call` pour lire.
- Le module fournisseur déclare l'état avec un `maxAge` métier. Le consommateur déclare `requires`.
- `useAsync` seulement pour la base du module, les fichiers, la recherche. Après une écriture : `reload()`.
- Écriture en base : `announceChange()`. Écriture chez un service : la fonction déclare `touches` ou `entity`.
- Aucune fonction appelée à l'ouverture (`useEffect` ou `useAsync`). Une écriture est un geste (`onPress`).

## Vue d'ensemble

- Le contenu prend toute la largeur. Les informations clés tiennent sur un écran (1440 × 900, panneau ouvert).
- Blocs courts de même rang côte à côte dans une `PageGrid` (deux ou trois par rangée).
- Pas de pile de `PageSection`, sauf dans une page des Réglages.
- Pas de colonne étroite, sauf pour lire un texte (`width="text"`) ou converser.
- Un usage par onglet. Pas de bloc qui ne porte qu'une action. Les exemples vont dans l'état vide (`suggestions`).

## Ce que check refuse le plus souvent

- `Button` dans le contenu → une `Action` passée au gabarit.
- `onClick` → `onPress`.
- `Tabs` dans le contenu → un onglet fixe (`place_page`, `tab`) ou `views.open`.
- Liste et fiche côte à côte, `PropertyRow` hors du panneau → `Drawer` en panneau.
- Retour anticipé, `<Page state="loading">` → `state` sur la `PageSection`.
- `hasError={x.error && !x.data}` → `hasError={Boolean(x.error)}`.
- `functions.call` au montage ou pour lire → `useAlfredState`.
- Panneau dont le module ne publie rien, ou « Sélectionnez… » → `shell.publish(élément)`, `Drawer` vide sans texte.
- Librairie que socle-ui couvre (diff, Markdown, pdf.js, arbre, grille) → le composant nommé par la remarque.
- `Sparkline` sans `formatValue` → ajoute `formatValue`.
- Ancien nom (`Switch`, `TextField`, `Dialog`), un avertissement → le nom actuel (`Toggle`, `TextInput`, `Modal`).
- Écriture sans `touches` ni `entity` dans un module à états → déclare l'un des deux.

## Fin

- `alfred verify <module/page>` quand tous les fichiers sont écrits (check, capture, console), tout corrigé d’un coup (`designWarnings`, `review`, `selfReview` compris), puis un dernier `alfred verify`. Le compte rendu cite sa phrase `report`.

## Quand lire une section

Lis seulement la section du besoin, jamais DESIGN.md ni SDK.md en entier.

- `ListPage` : `docs/alfred/sections/DESIGN-5.md`
- Panneau de droite (`Drawer`) : `docs/alfred/sections/DESIGN-6.md`
- Page des Réglages, en détail : `docs/alfred/sections/DESIGN-7.md`
- Saisie, modale, `FormPage` : `docs/alfred/sections/DESIGN-9.md`
- Page composée, `DetailPage`, `ChatPage` : `docs/alfred/sections/DESIGN-10.md`
- Exemples complets : `docs/alfred/sections/DESIGN-14.md`
- Sélection, onglets ouverts, menu, barre du haut, notifications : `docs/alfred/sections/SDK-8.md`
- Base du module (`db`) : `docs/alfred/sections/SDK-4.md`
- Fichiers, dépôt (`useFileDrop`) : `docs/alfred/sections/SDK-9.md`
- Calcul Python et sa progression : `docs/alfred/sections/SDK-19.md`
- Table et migration : `docs/alfred/guides/donnees.md`
