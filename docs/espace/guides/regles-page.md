# Règles pour construire une page

Condensé de DESIGN.md, SDK.md (1 à 3), PLACEMENT.md et `page.md`, pour une page courante (liste, tableau de bord, Réglages). Les étapes et les commandes sont dans la marche à suivre (`alfred guide page`, `alfred guide reglages`) ; ces règles disent comment écrire la page. Pour un cas qu’elles ne couvrent pas, l’index d’AGENTS.md (section 2) dit quel fichier lire.

## Composer une page

Avant d'écrire : choisis l'objet principal, puis dis-le par `alfred layout_plan --page <module/page> --main "…" --recipe "…"`. Chaque chose a sa zone (liste ci-dessous ; détail dans PLACEMENT.md, section 2). `--zones` vérifie en plus que chaque élément est dans la sienne.

<!-- coquille:court:début (généré par scripts/gen-coquille.mjs depuis docs/espace/coquille.json : ne pas modifier à la main) -->
- Menu : Un nouveau domaine de travail que l’utilisateur rouvrira (`entree-menu`) ; Aller d’un clic à quelques objets suivis, toujours les mêmes (`sous-entrees`) ; Retrouver sous son nom une notion créée par l’utilisateur, et ses éléments (`section-menu`) ; Montrer ce qui attend l’utilisateur (`compteur`). Jamais : une vue d’un domaine (un onglet fixe), un élément de liste à parcourir, un réglage, du contenu de travail.
- Barre du haut : Un autre usage du domaine, ou une autre façon de voir ses données (`onglet-fixe`) ; Ouvrir un élément pour le lire ou le traiter en entier (`onglet-ouvert`) ; Relire des données qui changent hors d’Alfred (`actualiser`). Jamais : recherche, filtres, résumé, état, actions du contenu (créer, importer, exporter), actions sur un élément précis.
- Bandeau gris : Chercher, filtrer, choisir une période ou un mode d’affichage (`recherche-filtres`) ; Créer, importer, exporter, tout replier : agir sur ce que montre le contenu (`actions-contenu`). Jamais : une action entre deux filtres, un filtre à droite, les actions d’un élément précis.
- Contenu : Des éléments de même nature à chercher, filtrer, ouvrir (`liste`) ; Lire ou traiter un élément en entier (`element-ouvert`) ; Poser des questions et lire des réponses (`conversation`) ; Une vue d’ensemble chiffrée, un tableau de bord, un éditeur, un graphique (`synthese`) ; Une saisie de plus de six champs, en sections (`formulaire-long`) ; Un objet produit avec son assistant, qui partagent l’état de la page (`objet-et-assistant`) ; Des exemples, l’aide au départ, l’action quand il n’y a rien (`etat-vide`) ; Un état durable de la page (`etat-durable`) ; Recevoir des fichiers glissés depuis le Finder (`depot-fichiers`). Jamais : un deuxième gabarit, une liste et une fiche côte à côte, des onglets ou des boutons accolés pour faire des vues, un bloc qui ne porte qu’une action, une carte, un bloc encadré, une rangée de tuiles de chiffres ou de pastilles d’état en haut de page (« Jamais de cartes »).
- Panneau de droite : Voir ou modifier les propriétés de l’élément choisi, sans quitter sa tâche (`panneau-detail`) ; Parler à un agent de ce que la page montre, l’objet restant l’essentiel (`panneau-assistant`) ; Régler l’objet affiché (`panneau-outils`) ; Voir à côté le rendu de ce que la page produit ou édite (`panneau-apercu`) ; Suivre l’historique, les commentaires, le journal de l’objet affiché (`panneau-activite`) ; Montrer l’aperçu du travail de l’agent à droite d’une conversation d’Alfred (`vue-conversation`). Jamais : le contenu principal, un formulaire, « Sélectionnez… », la configuration d’un compte, une action destructrice sans confirmation.
- Zone du bas : Garder sous les yeux des terminaux, des journaux, des sorties (`journal-bas`). Jamais : l’objet principal, des réglages.
- Fenêtre : Créer, renommer, inviter : six champs au plus (`saisie-courte`) ; Confirmer une action irréversible (`confirmation`) ; Voir un contenu ou faire un choix sans quitter la page (`apercu-modal`) ; Garder un élément à côté pendant un autre travail (`fenetre-a-part`). Jamais : une page entière, une navigation.
- Messages : Dire le résultat d’une action, quand il ne se voit pas à l’écran (`resultat-action`) ; Signaler un événement de fond (`evenement`) ; Montrer ce qui attend l’utilisateur (`compteur`) ; Un état durable de la page (`etat-durable`). Jamais : un bandeau pleine largeur, un état ou un résumé dans la barre du haut.
- Réglages : Une préférence du module, qui change rarement (`preference`). Jamais : le travail de tous les jours, les comptes d’un service, une entrée « Paramètres » dans le menu.
<!-- coquille:court:fin -->

<!-- coquille:interdits:début (généré par scripts/gen-coquille.mjs depuis docs/espace/coquille.json : ne pas modifier à la main) -->
**Jamais de cartes.** Décision d’Alexandre, 14 décembre 2026 : aucune carte, nulle part. Le contenu d’une page est un contenu, un tableau ou une liste ; pas de carrés bordés aux coins arrondis, pas de tuiles de chiffres en haut de page. `check` refuse :
- `Card` : Carré bordé aux coins de 12 px ; un chiffre clé se lit dans une ligne d’un tableau ou d’une liste. À la place : `Table`, `List` ou une ligne de `ListPage`.
- `StatusTiles` : Rangée de tuiles d’état : un tableau de bord en cartes. À la place : une colonne d’état (`type: "status"`) de `ListPage` ou de `Table`.
- `PageSection` avec `framed` : Bloc encadré aux coins de 12 px, comme une carte. À la place : `PageSection` sans cadre.
- la recette `Dashboard` : Rangée de `Card variant="metric"` en haut de page. À la place : `ListDetail`, ou `aucune (raison)` avec `Table` et `Chart`.
- la recette `TrackingBoard` : Grille de `PageSection framed`, un bloc par élément suivi. À la place : `ListDetail` : une ligne par élément suivi, son détail dans le panneau.
<!-- coquille:interdits:fin -->


- Objet principal (ce que l'utilisateur regarde 80 % du temps) → zone dominante : toute la page ou la colonne principale.
- Assistant ou outils qui servent l'objet → zones d'un `Workspace` (socle-ui 2) : le centre, une zone à droite, une zone en bas, chacune avec ses onglets et ses actions. Dans le cadre d'une page, pas de bouton d'affichage : zones `display="fixed"`, ou ouvertes par `useWorkspace().open`. `PageGrid columns="main-side"` reste accepté.
- Une zone en ouvre une autre : `useWorkspace().open("right")` (une pièce jointe de la conversation ouvre l'aperçu à droite). Des terminaux, des journaux → zone du bas, un onglet chacun.
- Panneau de droite → son usage d'après le besoin, jamais le détail par défaut (page.md, « Le panneau de droite ») :
  - `detail` : l'utilisateur choisit un élément et veut ses propriétés. Affiché seulement si la page publie une sélection ;
  - `assistant` : une conversation sur ce que la page montre (`AgentConversation`) ;
  - `tools` : les outils ou réglages de l'objet affiché (inspecteur, calques, options d'affichage) ;
  - `preview` : le rendu de ce que la page produit ou édite (`ArtifactPreview`, `DocumentViewer`, `Markdown`) ;
  - `activity` : l'historique, les commentaires, le journal (`EventTimeline`, `List`, `LogViewer`) ;
  - aucun : rien ne sert à côté du contenu (lecture, formulaire, tableau de bord sans élément à choisir).
  Hors `detail`, le panneau s'affiche sans sélection. Plan : `--panel <usage ou none> --panel-reason "…"`.
- Actions sur l'objet → `actions` du gabarit, une seule `primary` : à droite du bandeau gris ; Actualiser (`kind: "refresh"`) monte seul dans la barre du haut.
- Recette par archétype : collection → `ListDetail` ou `Catalog` ; synthèse → `aucune (ta composition)` avec les formes qui expliquent (`Chart`, `BarList`, `Breakdown`, `UnitGrid`, `DateScale`, `Table`) ; suivi → `ListDetail` ; file à traiter → `TriageQueue` ; articles → `KnowledgeBase` ; objet produit et son assistant (présentation, rapport, HTML) → `Atelier`.
- Un objet et son assistant = un seul usage, une seule page.
- Composant absent (`missing`) : une phrase à l'utilisateur, puis le plus proche (`closest`).

## Organiser le panneau et les zones

Aucun choix par défaut. La demande ne tranche pas : demande.

- Plusieurs éléments ouverts à la fois : des onglets, un par élément.
- Un élément à la fois : un panneau, que le choix suivant remplace.
- Panneau utile pour chaque élément : toujours affiché. Utile parfois : masquable.
- Ce qui défile (terminal, journal) : une zone en bas.
- Un titre s’écrit une seule fois : pas dans le tableau, l’onglet et le panneau.
- Les actions d’un élément sont ensemble, en haut, visibles.
- Pas de barre ni de titre en trop, pas d’onglets pour découper un même élément.

## Où va la page

- « Dans les réglages », « dans les settings », « dans les paramètres » = les Réglages d'Alfred : `alfred place_page "<titre>" --placement '{"kind":"settings"}' --module <module>`. `module` est une option de `place_page`, pas un champ de `placement`.
- Une maquette n'a pas de place : `alfred mockup` la montre dans la conversation, sans module ni entrée du menu. `place_page` vient après l'accord de l'utilisateur, ou tout de suite s'il dit de faire au mieux.
- Nouveau domaine de travail : nouvelle entrée du menu, `{"kind":"menu","label":"…","icon":"…"}`. C'est le défaut quand l'utilisateur dit « page ».
- Autre vue d'une section existante, ou l'utilisateur dit « onglet » : `{"kind":"tab","section":"module/section"}`.
- Ce qui sert à côté du contenu : panneau de droite, `{"kind":"panel","page":"module/page","role":"<usage>"}` (`detail`, `assistant`, `tools`, `preview`, `activity`). `detail` seulement si la page publie une sélection.
- Un élément ouvert en entier : `views.open`, pas une nouvelle page.
- Deux places conviennent et la demande ne tranche pas : pose une question (`alfred-question`), ta recommandation en premier. N'invente jamais une place.
- Jamais d'entrée « Paramètres » ni d'onglet « Réglages » dans le module. Les comptes d'un service ne sont pas un réglage.

## Gabarit selon ce que la page montre

- Collection à chercher, filtrer, ouvrir : `ListPage` sur toute la page, une ligne par élément (pas d'en-tête : son titre est celui de la barre du haut).
- Panneau de droite : `Drawer` déclaratif, seul à la racine. Détail : `header` et `fields` de l'élément lu par `useSelection()`. Autre usage : son composant dans le `content` d'une section.
- Questions et réponses : `ChatPage`.
- Tableau de bord, synthèse : `Page` + `PageGrid` + `PageSection`. Un visuel avant un texte.
- Réglages : `Page` sans `width` + `PageSection`. Des `Toggle`, `Select`, `TextInput` appliqués tout de suite (un texte à la sortie du champ). Pas de bouton « Enregistrer », pas de toast. Ni `FormPage` ni `SettingsPage`.
- Élément ouvert en entier : `DetailPage` avec `back`.
- Saisie courte (six champs au plus) : `useOpenForm` appelé par une `Action`. Saisie longue : `FormPage`.
- Jamais une liste et un détail côte à côte. Jamais de `Tabs` dans le contenu.

## Recette

- Pars de la recette la plus proche (`docs/alfred/socle/recipes/<recette>.md`). Regarde sa capture `<recette>-clair.png` avec ton outil de lecture d’image (jamais `open`).
- Première ligne du fichier, obligatoire : `// Recette : <recette>`. Sans recette adaptée : `// Recette : aucune (raison)`.
- `check` refuse une page sans recette ou avec une recette inconnue.

## Composant d'après la donnée

- Statut : `Badge`, ou colonne `type: "status"` avec un `StatusMap` partagé dans `lib/`.
- Date, montant, durée, nombre : `type` de la colonne ou du champ, sinon `FormattedValue`. La page ne formate rien.
- Personne : `Avatar`. Avancement, quota : `ProgressBar`. Identifiant, commande : `Code`.
- Un nom s'écrit une fois : pas de phrase sous un titre. `PageSection` et `DetailPage.Section` : `title` court, ou `label` seul quand le bloc se comprend ; `meta`, un fait court (« 7 jours ») ; `hint`, une explication dans l'info-bulle d'un « ? ». La plupart n'ont ni l'un ni l'autre.
- Évolution : `Chart` avec `figure` (une série). Classement : `BarList`. Part d'un tout : `UnitGrid`. Composition d'un total : `Breakdown`. Entre deux dates : `DateScale`. États d'une collection : `states` de `ListPage`, ou `StateBar`. Réponse attendue : `DecisionList`. Création par une question : `StartPrompt`.
- `ListPage` jusqu'à quatre colonnes claires : pas d'en-têtes (`headers="auto"`, le défaut). Une petite `Table` qui se comprend seule : `headers="hidden"`.
- Chiffre clé : une ligne d’un tableau ou d’une liste, avec ce qu’il compte à l’ouverture ; jamais une tuile.
- Jamais `Text`, `Stack` ou `Row` pour bâtir un bloc ou montrer une valeur typée.
- Chaque composant vient du catalogue de socle-ui. Ses options : sa spec, `docs/alfred/socle/specs/<composant>.md`.
- Options courantes :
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
- Relecture : `isLoading={x.refreshing}` sur `ListPage`, `Table`, `List`, `Drawer` ; `isRefreshing={x.refreshing}` sur `PageSection`, `Page`, `DetailPage`.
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
- Pas de colonne étroite, sauf pour lire un texte (`width="text"`), ou pour l'assistant en colonne latérale à côté de l'objet principal (`columns="main-side"`).
- Un usage par onglet. Pas de bloc qui ne porte qu'une action. Les exemples vont dans l'état vide (`suggestions`).

## Ce que check refuse le plus souvent

- `Button` dans le contenu → une `Action` passée au gabarit.
- `onClick` → `onPress`.
- `Tabs` dans le contenu → un onglet fixe (`place_page`, `tab`) ou `views.open`.
- Liste et fiche côte à côte, `PropertyRow` hors du panneau → `Drawer` en panneau.
- Retour anticipé, `<Page state="loading">` → `state` sur la `PageSection`.
- `hasError={x.error && !x.data}` → `hasError={Boolean(x.error)}`.
- `functions.call` au montage ou pour lire → `useAlfredState`.
- Panneau de détail dont le module ne publie rien → `shell.publish(élément)` ; ou, si le panneau sert à autre chose, son vrai `role` (`assistant`, `tools`, `preview`, `activity`).
- « Sélectionnez… » dans un panneau → `Drawer` vide sans texte.
- Librairie que socle-ui couvre (diff, Markdown, pdf.js, arbre, grille) → le composant nommé par la remarque.
- `description` d’une `PageSection`, d’une `DetailPage.Section` ou d’une `ListPage` : retirée du socle 8. Alfred la passe encore en `hint` (ou au pied de la liste) et l’écrit dans la console → retire-la, ou écris `hint` ou `meta`.
- `Sparkline` sans `formatValue` → ajoute `formatValue`.
- Ancien nom (`Switch`, `TextField`, `Dialog`), un avertissement → le nom actuel (`Toggle`, `TextInput`, `Modal`).
- Écriture sans `touches` ni `entity` dans un module à états → déclare l'un des deux.

## Fin

- `alfred verify <module/page>` quand tous les fichiers sont écrits : il lance `check`, prend la capture, essaie l'action principale et lit la console. Il rend « Contrôlé ». Corrige ce qu’il signale (`designWarnings`, `review`, `selfReview` compris), puis relance-le.
- Regarde la capture et juge chaque critère de `selfReview.answer`, `objet-principal` compris. Tout à oui : `alfred verify <module/page> --review '{…}'`. « Vérifié » seulement alors.
- Le compte rendu cite la phrase `report` telle quelle : « Contrôlé » n'est jamais « vérifié ».
- `verify` est obligatoire : un tour qui modifie une page ne se termine pas sans « Vérifié » sur son code actuel. Sinon l’utilisateur voit « Non vérifié » dans la conversation ; une page qui ne peut pas être vérifiée se dit dans le compte rendu, « Non vérifié : … » et pourquoi.
