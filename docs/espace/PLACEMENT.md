# Où va chaque chose : guide de placement

Lis ce guide **une seule fois par conversation**, avant le premier `place_page` d’une demande qui ajoute ou déplace quelque chose à l’écran : ensuite, il reste dans ton contexte, ne le relis pas. Pour corriger une page qui existe, ne le lis pas. Il dit où va chaque élément que l’utilisateur demande, et pourquoi. `DESIGN.md` dit ensuite comment écrire la page ; la spec du composant dit ses options.

Ce guide applique les règles de placement de socle-ui, le design system d’Alfred : `docs/alfred/socle/docs/layout-rules.md`, et les décisions citées ici (D-xxx), dans `docs/alfred/socle/docs/decisions.md`. Il ne les contredit jamais. En cas de doute, la règle de Socle gagne.

Chaque placement suit l’ordre de priorité d’`AGENTS.md` : (1) l’interface s’affiche tout de suite ; (2) la donnée affichée est juste, ou son âge est visible ; (3) les appels au service sont les plus légers possible.

Quatre principes :

1. **Tu ne crées aucune place.** Chaque élément va dans une zone qui existe déjà : le menu, la barre du haut, le gabarit de la page, le panneau de droite, une fenêtre, les Réglages. Une zone accepte certaines choses et en refuse d’autres (tableau de la section 2).
2. **Tu prends chaque élément dans Socle.** Un composant, un gabarit ou un motif de `socle-ui`, à la version installée : liste dans `DESIGN.md`, section 8, et spec dans `docs/alfred/socle/specs/<Composant>.md`. Jamais un composant inventé, jamais une imitation en HTML.
3. **Si tu ne sais pas, tu demandes.** Quand ce guide ne tranche pas, pose une question à l’utilisateur, avec ta recommandation (section 9). Tu n’inventes jamais un placement.
4. **Une zone, une responsabilité.** Chaque zone de l’écran fait une seule chose : l’entrée du menu mène à un domaine, un onglet fixe porte un usage, un onglet ouvert montre un élément, le contenu fait le travail de l’onglet, le panneau de droite sert ce que l’utilisateur fait à côté du contenu (le détail de l’élément choisi, un assistant, des outils, un aperçu, une activité), la barre du haut porte les onglets, le bandeau les filtres et les actions du contenu. Une demande qui réunit plusieurs tâches (envoyer des PDF, lister les documents, poser une question) les sépare dans ces zones : elle ne les empile pas dans une page (section 2, « Les zones de l’écran »).

## 1. Les mots

L’utilisateur, les outils d’Alfred et Socle ne disent pas toujours la même chose. Ce guide emploie les mots de la première colonne.

| Ce guide dit | L’utilisateur dit | Les outils d’Alfred | Socle |
|---|---|---|---|
| **Entrée du menu** : un domaine de travail, avec une icône et un libellé | « une page », « une rubrique » | section ; `place_page` avec `{ "kind": "menu" }` | élément de navigation de `Sidebar` (D-002) |
| **Onglet fixe** : une vue d’une entrée du menu | « un onglet », « une vue » | page de la section ; `{ "kind": "tab" }` | vue de la page, dans la barre du haut (D-021) |
| **Onglet ouvert** : un élément ouvert (un ticket, une facture), fermable | « ouvrir le ticket » | `views.open` | vue fermable (D-021) |
| **Sous-entrées** : des objets suivis, sous l’entrée du menu | « les produits dans le menu » | zone de la page ; `menu.setEntries` | sous-pages d’un élément, sur un niveau (D-056) |
| **Section du menu** : un titre repliable, créé par l’usage, avec des entrées dessous | « le projet Atlas dans le menu » | `menu.addSection` | `Sidebar.Section` (D-002, D-045) |
| **Contenu** : le gabarit de la page | « la page » | le fichier de la page | zone `main` |
| **Panneau de droite** : ce qui sert à côté du contenu, selon son usage : le détail de l’élément choisi, un assistant, des outils, un aperçu, une activité | « le détail », « le panneau », « à droite » | `{ "kind": "panel", "role": … }` | zone `detail`, zone droite du `Workspace`, `Drawer` (D-018, D-598) |
| **Vue de conversation** : un aperçu que l’agent ouvre à droite d’une conversation d’Alfred (la présentation en cours, un devis) | « l’aperçu à côté de la conversation » | `{ "kind": "conversation" }`, `alfred view open` | zone droite du `Workspace` de la page Agent, `Drawer` |
| **Fenêtre** : une modale sur la page | « une fenêtre », « un formulaire » | `useOpenForm`, `useConfirm`, `Modal` | `Modal` (D-124, D-197) |
| **Fenêtre à part** : une page seule, dans sa fenêtre du système | « à côté », « dans une autre fenêtre » | `shell.openWindow` | — |
| **Réglages** : les préférences du module | « les paramètres » | `{ "kind": "settings" }` | Réglages (D-015) |

Quand l’utilisateur dit « page », il parle d’une entrée du menu, sauf s’il dit « onglet ».

## 2. Les zones de l’écran

La coquille d’Alfred a neuf zones. Chacune a une responsabilité et une liste fermée d’éléments : tu remplis les zones, tu n’en crées aucune. Les tableaux de cette section sont générés depuis `coquille.json`, la description de la coquille que les tests confrontent au socle installé : ils disent toujours ce que fait la version d’Alfred que tu utilises.

```
┌──────────────┬──────────────────────────────────────────────────┬──────────────┐
│ Menu         │ Barre du haut : Titre [Onglet fixe|Ticket ×]  ⟳ 🔔 ▯ │              │
│ ▸ Entrée  3  ├──────────────────────────────────────────────────┤ Panneau      │
│   sous-entrée│ Bandeau : [Rechercher] [Filtre ˅]   ⋯ [Nouveau]  │ de droite    │
│ ▸ Entrée     ├──────────────────────────────────────────────────┤ (Drawer)     │
│ SECTION ˅    │ Contenu : un gabarit                             │ détail,      │
│   entrée     │ ListPage, DetailPage, ChatPage, FormPage ou Page │ assistant,   │
│ Agent        ├──────────────────────────────────────────────────┤ outils,      │
│ Espace ˅ ⚙   │ Zone du bas (Workspace de la page) : journaux    │ aperçu…      │
└──────────────┴──────────────────────────────────────────────────┴──────────────┘
```

<!-- coquille:zones:début (généré par scripts/gen-coquille.mjs depuis docs/espace/coquille.json : ne pas modifier à la main) -->
| Zone | Sa responsabilité | On y met (catalogue) | Jamais | Socle |
|---|---|---|---|---|
| **Menu** | Les domaines de travail de l’espace, et les objets que l’utilisateur suit. Le menu est la carte de l’espace : une entrée par vue ou par élément le rendrait illisible. | `entree-menu`, `sous-entrees`, `section-menu`, `compteur` | Une vue d’un domaine (un onglet fixe), un élément de liste à parcourir, un réglage, du contenu de travail | `Sidebar` (zone `sidebar` d’AppShell) ; D-002, D-021, D-056 |
| **Barre du haut** | Le nom de l’entrée, ses onglets, l’action de l’app pour la vue. Les onglets et l’action de la vue sont toujours au même endroit, sans prendre de hauteur au contenu. | `onglet-fixe`, `onglet-ouvert`, `actualiser` | Recherche, filtres, résumé, état, actions du contenu (créer, importer, exporter), actions sur un élément précis | zone `topbar` d’AppShell, `TopBarActionsProvider` ; D-021, D-253, D-561, D-575 |
| **Bandeau gris** | Choisir ce que montre le contenu, et agir sur lui. Ce qui choisit ce qu’on voit et ce qui agit dessus se lisent d’un trait, juste au-dessus du contenu, sur toutes les pages. | `recherche-filtres`, `actions-contenu` | Une action entre deux filtres, un filtre à droite, les actions d’un élément précis | bandeau de `ListPage` et de `Page` sous `TopBarActionsProvider` (comme `contentBar` d’AppShell) ; D-533, D-553, D-575 |
| **Contenu** | Le travail de l’onglet, et lui seul : l’objet principal, sur toute la largeur. Une seule tâche prend toute la largeur ; le reste va dans les autres zones. | `liste`, `element-ouvert`, `conversation`, `synthese`, `formulaire-long`, `objet-et-assistant`, `etat-vide`, `etat-durable`, `depot-fichiers` | Un deuxième gabarit, une liste et une fiche côte à côte, des onglets ou des boutons accolés pour faire des vues, un bloc qui ne porte qu’une action, une carte, un bloc encadré, une rangée de tuiles de chiffres ou de pastilles d’état en haut de page (« Jamais de cartes ») | zone `main` d’AppShell, zone `center` d’un `Workspace` ; D-217, D-404, D-598 |
| **Panneau de droite** | Ce que l’utilisateur fait à côté du contenu : un seul usage, déclaré. Le contenu reste visible et garde la place principale ; le panneau le complète. | `panneau-detail`, `panneau-assistant`, `panneau-outils`, `panneau-apercu`, `panneau-activite`, `vue-conversation` | Le contenu principal, un formulaire, « Sélectionnez… », la configuration d’un compte, une action destructrice sans confirmation | zone `right` d’un `Workspace` (zone `detail` d’AppShell), `Drawer` ; D-018, D-598, D-648 |
| **Zone du bas** | Ce qui se surveille pendant le travail, sous le contenu. On surveille une sortie sans quitter le travail, et sans le pousser. | `journal-bas` | L’objet principal, des réglages | zone `bottom` d’un `Workspace` posé par la page ; D-598, D-605 |
| **Fenêtre** | Un geste court qui se termine, puis rend le travail tel quel. Elle passe devant le travail, puis le rend tel quel. | `saisie-courte`, `confirmation`, `apercu-modal`, `fenetre-a-part` | Une page entière, une navigation | `Modal`, `useOpenForm`, `useConfirm` ; D-124, D-197 |
| **Messages** | Prévenir sans occuper la page. L’information arrive sans occuper la page. | `resultat-action`, `evenement`, `compteur`, `etat-durable` | Un bandeau pleine largeur, un état ou un résumé dans la barre du haut | toasts et `NotificationCenter` (`createNotifications`), compteur de `Sidebar`, `Alert` ; D-085, D-154, D-156, D-159 |
| **Réglages** | Les préférences du module. Le travail de tous les jours n’en est pas encombré. | `preference` | Le travail de tous les jours, les comptes d’un service, une entrée « Paramètres » dans le menu | `SettingsPage` d’Alfred (une `Page` du module y est rangée) ; D-007, D-015 |
<!-- coquille:zones:fin -->

La coquille d’Alfred dessine le menu, la barre du haut, la cloche, le bouton du panneau et les Réglages. Une page ne les rend jamais. Le bandeau gris est dessiné par le gabarit (`ListPage`, `Page`) d’après ses options : la page ne le dessine pas non plus.

### Le catalogue : un élément par besoin

Pour chaque partie de la demande, prends la ligne de son besoin : elle dit l’élément, sa zone et l’outil. Déclare ces choix dans `layout_plan` (`zones`, guides/page.md, « Composer une page ») : Alfred refuse un élément posé hors de sa zone. Un besoin qui n’est dans aucune ligne se demande (section 9).

<!-- coquille:catalogue:début (généré par scripts/gen-coquille.mjs depuis docs/espace/coquille.json : ne pas modifier à la main) -->
**Menu**

| Élément (`id`) | Le besoin | Ce qu’on pose | Avec | Socle |
|---|---|---|---|---|
| `entree-menu` | Un nouveau domaine de travail que l’utilisateur rouvrira | Entrée du menu : une icône, un libellé | `place_page`, `{"kind":"menu"}` | D-002 |
| `sous-entrees` | Aller d’un clic à quelques objets suivis, toujours les mêmes | Sous-entrées, sans icône, sur un niveau | `menu.setEntries` | D-056 |
| `section-menu` | Retrouver sous son nom une notion créée par l’utilisateur, et ses éléments | Section du menu, repliable | `menu.addSection` | D-002, D-045 |
| `compteur` | Montrer ce qui attend l’utilisateur (non lus, échecs à reprendre) | Compteur de l’entrée du menu | `badge.set` | D-044 |

**Barre du haut**

| Élément (`id`) | Le besoin | Ce qu’on pose | Avec | Socle |
|---|---|---|---|---|
| `onglet-fixe` | Un autre usage du domaine, ou une autre façon de voir ses données | Onglet fixe : une page du module par vue (cinq au plus) | `place_page`, `{"kind":"tab"}` | D-021 |
| `onglet-ouvert` | Ouvrir un élément pour le lire ou le traiter en entier | Onglet fermable au nom de l’élément ; la page rend sa `DetailPage` | `views.open`, `usePageContext().view` | D-021, D-210 |
| `actualiser` | Relire des données qui changent hors d’Alfred | `Action` `kind: "refresh"` passée au gabarit, qui la monte dans la barre du haut | `actions` de `ListPage` ou de `Page` | D-575 |

**Bandeau gris**

| Élément (`id`) | Le besoin | Ce qu’on pose | Avec | Socle |
|---|---|---|---|---|
| `recherche-filtres` | Chercher, filtrer, choisir une période ou un mode d’affichage | À gauche du bandeau : `search` et `filters` de `ListPage` ; `SearchInput`, `Select`, `SegmentedControl` dans la `toolbar` de `Page` | options du gabarit | D-174, D-533, D-575 |
| `actions-contenu` | Créer, importer, exporter, tout replier : agir sur ce que montre le contenu | À droite du bandeau : des `Action` dans `actions` du gabarit, une seule `primary` | `actions` de `ListPage` ou de `Page` | D-111, D-220, D-575 |

**Contenu**

| Élément (`id`) | Le besoin | Ce qu’on pose | Avec | Socle |
|---|---|---|---|---|
| `liste` | Des éléments de même nature à chercher, filtrer, ouvrir | `ListPage` sur toute la page, une ligne par élément | `ListPage` | D-173, D-646 |
| `element-ouvert` | Lire ou traiter un élément en entier (un ticket, un document) | `DetailPage` avec `back`, dans l’onglet ouvert | `DetailPage`, `DocumentViewer` | D-210 |
| `conversation` | Poser des questions et lire des réponses (à l’IA, sur des documents) | Page agent sans TSX, ou `ChatPage` | `place_page --agent`, `ChatPage`, `AgentConversation` | D-382 |
| `synthese` | Une vue d’ensemble chiffrée, un tableau de bord, un éditeur, un graphique | `Page` avec `PageGrid` et `PageSection` sans cadre : un tableau (`Table`), une liste (`List`) ou un graphique (`Chart`) ; jamais de tuiles de chiffres | `Page` | D-217, D-403, D-404 |
| `formulaire-long` | Une saisie de plus de six champs, en sections | `FormPage` | `FormPage` | D-022, D-190 |
| `objet-et-assistant` | Un objet produit avec son assistant, qui partagent l’état de la page (présentation, rapport) | `Workspace` de la page : l’objet ou la conversation au centre, l’autre à droite (recette `Atelier`) | `Workspace`, `ArtifactPreview`, `AgentConversation` | D-595, D-597, D-598 |
| `etat-vide` | Des exemples, l’aide au départ, l’action quand il n’y a rien | État vide de la zone (`empty`, `suggestions` de l’`EmptyState`, quatre au plus) | `empty` du gabarit | D-166, D-176 |
| `etat-durable` | Un état durable de la page (lecture seule, compte à relier, données d’exemple) | `Alert` en tête du contenu, ou du bloc concerné | `Alert` | D-085, D-253 |
| `depot-fichiers` | Recevoir des fichiers glissés depuis le Finder | Dépôt sur toute la page ; l’action « Ajouter… » dans le bandeau | `useFileDrop`, `isDraggingFiles` du gabarit, `files.pick` | D-416, D-418 |

**Panneau de droite**

| Élément (`id`) | Le besoin | Ce qu’on pose | Avec | Socle |
|---|---|---|---|---|
| `panneau-detail` | Voir ou modifier les propriétés de l’élément choisi, sans quitter sa tâche | Panneau `detail` : un `Drawer` (`header`, `sections`), affiché quand la page publie un élément choisi | `place_page`, `{"kind":"panel","role":"detail"}`, `shell.publish` | D-018, D-648 |
| `panneau-assistant` | Parler à un agent de ce que la page montre, l’objet restant l’essentiel | Panneau `assistant` : `AgentConversation` dans un `Drawer` | `place_page`, `{"kind":"panel","role":"assistant"}` | D-595, D-648 |
| `panneau-outils` | Régler l’objet affiché (inspecteur, calques, légende, options d’affichage) | Panneau `tools` : sections de `Drawer`, un réglage par ligne | `place_page`, `{"kind":"panel","role":"tools"}` | D-648 |
| `panneau-apercu` | Voir à côté le rendu de ce que la page produit ou édite | Panneau `preview` : `ArtifactPreview`, `DocumentViewer` ou `Markdown` dans un `Drawer` | `place_page`, `{"kind":"panel","role":"preview"}` | D-596, D-648 |
| `panneau-activite` | Suivre l’historique, les commentaires, le journal de l’objet affiché | Panneau `activity` : `EventTimeline`, `List` ou `LogViewer` dans un `Drawer` | `place_page`, `{"kind":"panel","role":"activity"}` | D-648 |
| `vue-conversation` | Montrer l’aperçu du travail de l’agent à droite d’une conversation d’Alfred | Vue de conversation : un `Drawer` du module | `place_page`, `{"kind":"conversation"}`, `alfred view open` | D-598 |

**Zone du bas**

| Élément (`id`) | Le besoin | Ce qu’on pose | Avec | Socle |
|---|---|---|---|---|
| `journal-bas` | Garder sous les yeux des terminaux, des journaux, des sorties | Zone `bottom` du `Workspace` de la page, un onglet chacun, `display="fixed"` | `Workspace.Zone placement="bottom"`, `Terminal`, `LogViewer` | D-598, D-605 |

**Fenêtre**

| Élément (`id`) | Le besoin | Ce qu’on pose | Avec | Socle |
|---|---|---|---|---|
| `saisie-courte` | Créer, renommer, inviter : six champs au plus | Fenêtre de formulaire, ouverte par une `Action` | `useOpenForm` | D-197, D-198 |
| `confirmation` | Confirmer une action irréversible | `Action` `danger` ou `confirm`, ou `useConfirm` | `useConfirm` | D-007, D-115 |
| `apercu-modal` | Voir un contenu ou faire un choix sans quitter la page | `Modal`, pied « Annuler » puis l’action | `Modal` | D-124 |
| `fenetre-a-part` | Garder un élément à côté pendant un autre travail (journal, console) | Une page seule, dans sa fenêtre du système | `shell.openWindow` | D-490 |

**Messages**

| Élément (`id`) | Le besoin | Ce qu’on pose | Avec | Socle |
|---|---|---|---|---|
| `resultat-action` | Dire le résultat d’une action, quand il ne se voit pas à l’écran | Toast, gardé au centre de notifications | `shell.notify`, `onActionError={notifyActionError}` | D-116, D-154 |
| `evenement` | Signaler un événement de fond (un import fini, un ticket assigné) | Notification, sous la cloche | `shell.notify` d’une fonction ou d’une page | D-156, D-157 |

**Réglages**

| Élément (`id`) | Le besoin | Ce qu’on pose | Avec | Socle |
|---|---|---|---|---|
| `preference` | Une préférence du module, qui change rarement | Page des Réglages : `Page` sans `width`, `PageSection`, réglages appliqués tout de suite | `place_page`, `{"kind":"settings"}` | D-007, D-200 |
<!-- coquille:catalogue:fin -->

### Jamais de cartes

<!-- coquille:interdits:début (généré par scripts/gen-coquille.mjs depuis docs/espace/coquille.json : ne pas modifier à la main) -->
**Jamais de cartes.** Décision d’Alexandre, 14 décembre 2026 : aucune carte, nulle part. Le contenu d’une page est un contenu, un tableau ou une liste ; pas de carrés bordés aux coins arrondis, pas de tuiles de chiffres en haut de page. `check` refuse :
- `Card` : Carré bordé aux coins de 12 px ; un chiffre clé se lit dans une ligne d’un tableau ou d’une liste. À la place : `Table`, `List` ou une ligne de `ListPage`.
- `StatusTiles` : Rangée de tuiles d’état : un tableau de bord en cartes. À la place : une colonne d’état (`type: "status"`) de `ListPage` ou de `Table`.
- `PageSection` avec `framed` : Bloc encadré aux coins de 12 px, comme une carte. À la place : `PageSection` sans cadre.
- la recette `Dashboard` : Rangée de `Card variant="metric"` en haut de page. À la place : `ListDetail`, ou `aucune (raison)` avec `Table` et `Chart`.
- la recette `TrackingBoard` : Grille de `PageSection framed`, un bloc par élément suivi. À la place : `ListDetail` : une ligne par élément suivi, son détail dans le panneau.
<!-- coquille:interdits:fin -->

## 3. L’arbre de décision

Pars de ce que l’utilisateur demande. Prends la première ligne qui convient.

- **Un nouveau domaine de travail** (« gère mes factures », « suis mes tickets Jira ») → une **entrée du menu**, donc un nouveau module (`place_page`, `kind: "menu"`). Sa première page est sa vue principale.
- **Parler à un agent, poser des questions libres** (« un chat sur mes documents », « un agent pour ce dossier », « choisir le modèle ») → une conversation d’agent (guides/page.md) : **page agent** sans TSX si la page n’est que cela ; `AgentConversation` dans une colonne, le panneau de droite, une modale ou un onglet sinon. Une ou plusieurs, avec `AgentConversationList` pour les retrouver. Une réponse structurée sur l’élément affiché (résumer ce ticket, extraire des champs) reste `ai.oneShot` dans la page.
- **Une autre façon de voir le même domaine** (« une vue des factures en retard », « un tableau de bord des factures », « un planning ») → un **onglet fixe** de l’entrée existante (`kind: "tab"`).
- **Ouvrir un élément pour le lire ou le traiter en entier** (« ouvrir un ticket », « voir la facture ») → un **onglet ouvert** sur l’élément : `views.open` depuis `onOpen` de la liste, et une `DetailPage` dans cet onglet.
- **Voir et modifier les propriétés de l’élément choisi dans une liste** (état, priorité, responsable, dates) → le **panneau de droite** de la page, usage détail (`kind: "panel"`, `role: "detail"`), un `Drawer`.
- **Garder à côté du contenu un assistant, des outils, un aperçu ou l’activité de l’objet affiché** (« un chat à droite de mon tableau de bord », « les calques à droite », « le rendu à côté de l’éditeur », « l’historique à droite ») → le **panneau de droite** avec cet usage (`role` : `assistant`, `tools`, `preview`, `activity`), affiché sans sélection. Un objet et l’assistant qui le produit, liés par l’état de la page, restent dans la page (`Workspace`, recette `Atelier`).
- **Retrouver des objets précis dans le menu** (« mes cinq produits dans le menu », « chaque tableau suivi ») → des **sous-entrées** de l’entrée (`menu.setEntries`).
- **Une notion que l’utilisateur crée et nomme, dont il veut les éléments dans le menu** (un projet et ses lots, un client et ses contrats) → une **section du menu**, créée par l’usage (`menu.addSection`), avec ses entrées dessous.
- **Créer ou modifier un élément** → une **fenêtre** de formulaire (`useOpenForm`) jusqu’à six champs ; au-delà, une `FormPage` dans la page.
- **Confirmer une action irréversible** → l’action `danger` ou `confirm`, ou `useConfirm` (D-007, D-115).
- **Lancer une action** → une **`Action`**, dans la zone de ce qu’elle touche (section 6). Jamais un bouton posé dans la page.
- **Prévenir l’utilisateur** → un toast, une notification, un compteur ou un encart, selon le message (section 7).
- **Une préférence du module** (« rappel la veille ou le jour même ») → une page des **Réglages** (`kind: "settings"`).
- **Garder un élément à côté pendant le travail** (un journal, une console) → une **fenêtre à part** (`shell.openWindow`).
- **Rien de cela** → pose la question (section 9).

Ce qui n’est **pas** une entrée du menu : une vue (onglet fixe), un élément (onglet ouvert ou sous-entrée), un formulaire (fenêtre), un détail (panneau), une préférence (Réglages), une action. Un module a le plus souvent une seule entrée.

Une entrée du menu a de un à cinq onglets fixes. Le premier est la vue de tous les jours. Au-delà de cinq, le domaine est sans doute trop large : propose de le séparer en deux entrées (section 9).

## 4. Le menu : entrées, sous-entrées, sections

**Entrée du menu.** Elle ouvre son domaine sur son dernier onglet ouvert (D-021). Son libellé est un nom au pluriel ou un nom de service : « Factures », « Jira ». Son icône est une icône Lucide, ou le logo du service (AGENTS.md, « Icône de l’entrée »). Elle peut porter un compteur (`badge.set`) : ce qui attend l’utilisateur. La sidebar choisit l’entrée ; elle n’ouvre ni ne ferme d’onglet (D-021).

**Sous-entrées.** Elles se placent sous l’entrée, sur un seul niveau, sans icône (D-056). Prends-les quand l’utilisateur suit **en permanence** quelques objets et veut y aller d’un clic : ses produits, ses tableaux, ses boîtes. Une page, plusieurs sous-entrées : jamais une page par objet. Au-delà d’une dizaine d’objets, `visible` limite l’affichage (« Afficher plus », D-045). Pour une longue collection, garde la liste dans la page : le menu n’est pas une liste de données.

**Section du menu.** Un titre repliable, avec des entrées dessous (D-002). Elle naît de l’usage : quand l’utilisateur crée une notion qu’il nomme lui-même (« le projet Atlas ») et veut ses éléments dans le menu. La page la crée avec `menu.addSection` au moment où la notion est créée, la renomme avec le même `id`, la retire avec `menu.removeSection` quand la notion disparaît. Chaque entrée d’une section a une icône. Une section ne contient ni réglage ni contenu de travail (layout-rules).

Choisir entre les trois :

| L’utilisateur veut… | Place |
|---|---|
| Un domaine de travail | Entrée du menu |
| Aller d’un clic à quelques objets du domaine, toujours les mêmes | Sous-entrées de l’entrée |
| Retrouver dans le menu, sous son nom, une notion qu’il a créée, et ses éléments | Section du menu |
| Parcourir, chercher, filtrer beaucoup d’objets | Pas le menu : une `ListPage` |

## 5. La barre du haut et le contenu

**Onglets fixes.** Ils sont les vues d’une même entrée (D-021). Chaque onglet fixe est une page du module (`place_page`, `kind: "tab"`). Un onglet fixe ne se ferme pas. Prends-en un quand l’utilisateur passe souvent d’une vue à l’autre du même domaine : la liste, les relances, la synthèse. Jamais des `Tabs`, des `SegmentedControl` ni des boutons accolés dans le contenu pour faire des vues (spec Tabs, « Exclus »). Un `SegmentedControl` reste permis dans la barre d’outils d’une `Page` pour un mode d’affichage ou une période qui s’applique tout de suite (spec SegmentedControl).

**Onglets ouverts.** Ouvrir un élément ajoute un onglet fermable à son nom, après les onglets fixes, ou active celui qui le montre déjà (D-021) : `views.open({ id, label, params })` dans `onOpen` de la `ListPage` (double-clic ou Entrée). La même page lit `usePageContext()?.view` et rend la `DetailPage` de l’élément ; sans `view`, elle rend sa liste. Un onglet ouvert sert à lire ou traiter un élément en entier : son texte, ses commentaires, ses lignes. Pour seulement voir ses propriétés, le panneau suffit. Un élément qui n’a rien d’autre que ses propriétés (une facture de cinq champs) n’a pas d’onglet : pas d’`onOpen`, les propriétés au panneau, « Modifier » en action de ligne. N’utilise jamais `onOpen` pour ouvrir une fenêtre : dans Socle, ouvrir ajoute une vue (D-021).

**Le gabarit.** Le contenu rend un seul gabarit, choisi d’après ce que la page montre (DESIGN.md, section 2) :

| La page montre… | Gabarit | Règle de Socle |
|---|---|---|
| Des éléments de même nature à chercher, filtrer, ouvrir | `ListPage` | D-173 |
| Un élément ouvert en entier | `DetailPage`, avec `back` | D-210 à D-216 |
| Un formulaire long (plus de six champs, en sections) | `FormPage` | D-022, D-190 |
| Un échange de questions et de réponses | `ChatPage` | D-382 |
| Autre chose : tableau de bord, synthèse, éditeur, graphique | `Page`, `PageSection` et `PageGrid` | D-217, D-218, D-403 |

Une page ne met jamais une liste et un détail côte à côte : la liste dans le contenu, le détail dans le panneau de droite, l’élément entier dans un onglet ouvert. Une `DetailPage` ne montre pas les propriétés : elles vont dans le panneau (D-210).

**Vue d’ensemble d’abord** (layout-rules, D-404 ; DESIGN.md, section 2). Une zone, une responsabilité (section 2). Avant le gabarit, répartis la demande : un usage par onglet fixe, l’élément sélectionné au panneau, l’élément entier dans un onglet ouvert, les actions de la page dans `actions` du gabarit, que le gabarit range à droite du bandeau (seul Actualiser monte dans la barre du haut ; celles d’un élément ouvert vont dans l’en-tête de sa `DetailPage`). Le contenu garde le reste, sur toute la largeur, et tient ses informations clés sur un écran. Une page qui empile des blocs dans une colonne étroite (une question, des exemples, une zone de dépôt, une liste, une réponse) mélange plusieurs usages : sépare-les (exemple en section 11.4).

**L’ordre du contenu.** Chaque gabarit a ses zones (layout-rules, « Gabarits ») ; chaque spec a une partie « Contenu » qui dit quoi écrire et dans quel ordre. Lis-les avant de ranger les informations :

- `ListPage` : la première colonne est le nom de l’élément ; puis ce qui sert à choisir (état, échéance, responsable) ; le détail va au panneau. Trois filtres au plus (D-174).
- `DetailPage` : l’en-tête dit quoi (titre, statut, méta) ; les sections suivent l’ordre de lecture : le contenu principal d’abord, l’historique à la fin (D-210).
- `Drawer` : l’état et ce qui se modifie souvent en haut ; les blocs longs repliés (`defaultCollapsed`) ; l’ordre est fixe (D-185).
- `Page` composée : ce qui demande une action d’abord (en retard, à traiter), puis la synthèse, puis le reste (D-217) ; les blocs courts de même rang côte à côte dans une `PageGrid`, les informations clés sur un écran (D-403, D-404).
- `FormPage` et `useOpenForm` : les champs obligatoires d’abord, regroupés par sens (`Fieldset`, sections) ; la largeur du champ annonce la longueur attendue (D-133).

**Le panneau de droite.** Il sert ce que l’utilisateur fait à côté du contenu. Son usage se déclare (`role`) et se choisit d’après le besoin : le détail de l’élément choisi (`detail`), un assistant (`assistant`), les outils de l’objet affiché (`tools`), un aperçu (`preview`), l’activité (`activity`), ou pas de panneau (guides/page.md, « Le panneau de droite »). Un panneau de détail n’existe, avec son bouton, que quand la page a publié un élément choisi (`shell.publish`) ; les autres usages s’affichent dès l’ouverture de la page. Jamais de « Sélectionnez… » ni de configuration de compte dedans (`check` les refuse). Une page a un panneau au plus. Il rend un `Drawer` seul, à sa racine : pour le détail, l’en-tête de l’élément sélectionné, puis ses propriétés en sections ; pour un autre usage, son composant (`AgentConversation`, `TreeView`, `ArtifactPreview`, `EventTimeline`…) dans le `content` d’une section (DESIGN.md, section 6). Une source citée y montre son passage, puis son document (`DocumentViewer` dans le `content` d’une section). Une propriété se modifie par l’action de sa ligne : un menu de choix, un interrupteur (`Toggle`, D-137) ou une fenêtre (`useOpenForm`). Le panneau ne contient jamais une liste d’éléments à parcourir, un formulaire ni le contenu principal (layout-rules, `detail`).

## 6. Les actions

Une action est une **`Action`** (`id`, `label`, `icon`, `onPress`, `primary`, `danger`, `confirm`), passée au gabarit de la zone qu’elle touche. Le gabarit choisit sa forme : bouton à texte, icône ou entrée du menu « … » (D-111). Tu ne choisis jamais un bouton.

| L’action touche… | Elle va dans… | Zone (D-111) |
|---|---|---|
| Toute la collection : créer, importer, exporter, actualiser | `actions` de `ListPage` | bandeau gris de la page, à droite ; Actualiser (`kind: "refresh"`) monte dans la barre du haut ; la page n’a pas d’en-tête (socle-ui D-561, D-575) |
| Une ligne | `rowActions` de `ListPage` | `row` (une icône visible, le reste dans « … », D-114) |
| Les lignes cochées | `selectionActions` de `ListPage` (`selectionMode="multiple"`) | `toolbar` |
| L’élément ouvert dans un onglet | `actions` de `DetailPage` | `header` |
| L’élément sélectionné, dans le panneau | `header.actions` du `Drawer` | `section` |
| Une propriété de cet élément | `action` de sa ligne dans le `Drawer` | ligne (D-059) |
| Un groupe de propriétés | `actions` de la section du `Drawer` | `section` |
| Toute une `Page` composée | `actions` de `Page` | bandeau gris de la page, à droite, après les filtres de `toolbar` ; Actualiser (`kind: "refresh"`) monte dans la barre du haut (socle-ui D-561, D-575) |
| Un bloc d’une `Page` | `actions` de `PageSection` | `section` |
| Une zone vide | l’action `primary` de la `ListPage` revient seule ; `empty.action` d’une `PageSection` | `empty` |

- Une seule action `primary` par zone, un seul bouton plein par écran (D-220).
- Une action destructrice est `danger` : dans « … », en dernier, toujours confirmée (D-115).
- `Button` ne sert qu’au pied d’une `Modal`, à l’action d’un `EmptyState`, au pied d’une section de `Drawer` et dans un `Popover`. `check` refuse un `Button` ailleurs.
- Aller vers une autre page n’est pas une action de bouton : c’est le menu, un onglet ou un `Link` (spec Button).

## 7. Les fenêtres et les messages

**Fenêtres.**

| Besoin | Composant | Règle de Socle |
|---|---|---|
| Créer, renommer, inviter : six champs au plus | `useOpenForm()`, appelé par une `Action` | D-197, D-198 |
| Confirmer une action irréversible | Action `danger` ou `confirm`, ou `useConfirm()` | D-007, D-126 à D-128 |
| Voir un contenu sans quitter la page (aperçu, choix) | `Modal`, pied « Annuler » puis l’action | D-124 |
| Un contenu court sans voile (filtrer, partager, réglage rapide) | `Popover` | spec Popover |
| Garder un élément à côté (journal, console) | `shell.openWindow` | — |

**Messages.** Jamais de bandeau pleine largeur (D-159). Jamais d’état ni de résumé dans la barre du haut (D-253).

| Message | Place | Règle de Socle |
|---|---|---|
| Le résultat d’une action, quand il ne se voit pas à l’écran | Toast : `shell.notify({ title, tone: "success" })` ; il va aussi au centre de notifications | D-154, D-156 |
| L’échec d’une action | `onActionError={notifyActionError}` sur le gabarit | D-116 |
| Un événement de fond (un ticket assigné, un import fini) | Notification d’une fonction ou d’une page : `shell.notify`, au centre de notifications (la cloche) | D-156, D-157 |
| Ce qui attend l’utilisateur (non lus, demandes) | Compteur de l’entrée du menu : `badge.set` | D-044 |
| Un état durable de la page (lecture seule, compte à relier, données d’exemple) | `Alert` en tête du contenu | D-085, D-253 |
| Une information sur un bloc précis | `Alert` en tête de ce bloc | D-085 ; spec Alert |
| Une erreur de saisie | Sous le champ, par `validate` ou `errors` du formulaire | D-132 |
| Un bloc sans données | `empty` de `PageSection`, ou de `ListPage` | D-166, D-176 |

Un réglage qui s’applique réussit en silence : pas de toast « Réglage enregistré » (D-007).

## 8. Les réglages d’un module

Une préférence du module (un rappel, un tri par défaut, un seuil) va dans une page des **Réglages** (`place_page`, `kind: "settings"`, avec `module`) : une `Page` sans `width`, des `PageSection`, des réglages qui s’appliquent tout de suite (DESIGN.md, section 7 ; D-007, D-200).

- Jamais une entrée du menu « Paramètres », ni un onglet « Réglages » dans l’entrée du module.
- Les comptes d’un service (adresse, identifiant, jeton) ne sont pas un réglage du module : Alfred les gère dans la fiche du module (Réglages → Modules).
- Un réglage d’un seul élément (« suivre ce ticket ») est une propriété : il va dans le panneau, en interrupteur de sa ligne.

## 9. Quand tu ne sais pas : demander

**Quand demander.** Avant de construire, pose une question si l’un de ces cas se présente :

- **Placement ambigu** : deux lignes de l’arbre (section 3) conviennent, et la demande ne les départage pas. Exemple : « ajoute les avoirs » alors qu’une entrée Factures existe (onglet de Factures, ou nouvelle entrée ?).
- **Aucun gabarit ni composant ne convient** : ce qui est demandé ne se range dans aucune zone, ou demande un composant que Socle n’a pas (une frise chronologique, un tableau croisé modifiable, un plan).
- **Demande hors Socle** : l’utilisateur demande une forme que Socle exclut (des onglets dans le contenu, une couleur propre, un bandeau, un bouton à un endroit interdit).
- **Domaine trop large** : plus de cinq onglets fixes, ou deux domaines mêlés dans une entrée.

Ne demande pas quand l’arbre de décision tranche, ni pour un détail qui se corrige en un instant. Une librairie npm pour un graphique, une carte, un calendrier ou un éditeur riche est déjà prévue (DESIGN.md, règle 9) : pas de question.

**Comment demander.** Une question à la fois, avec ta recommandation, à la fin de ta réponse, par le bloc que l’app montre en carte de choix au-dessus de la saisie :

````
J’hésite sur la place des avoirs.

```alfred-question
{"question":"Où dois-je mettre les avoirs ?","options":["Un onglet de Factures (recommandé)","Une nouvelle entrée du menu"]}
```
````

- La question nomme les deux places, en mots de l’utilisateur (« un onglet de Factures »), jamais en noms de composants.
- De deux à quatre options, la première est ta recommandation, marquée « (recommandé) ». Une option peut dire pourquoi elle convient : `{"label":"Un onglet de Factures (recommandé)","why":"Les avoirs se lisent avec les factures."}` ; la carte montre cette raison sous l’option. L’utilisateur peut aussi répondre autre chose.
- Une seule question par réponse, celle du bloc : pas d’autre question dans le texte. Une autre idée (une notification, une page de plus) attend la réponse, et se propose ensuite.
- Puis termine ton tour. Ne construis rien de ce qui dépend de la réponse.
- Dans une conversation lancée par une page ou dans une tâche déléguée, personne ne répond : prends ta recommandation, et écris la question et ton choix dans ta réponse (ou dans `questions` du contrat de retour).

**Ce que tu ne fais jamais.** Inventer une zone, un composant, une option d’un composant, ou une imitation en HTML de ce que Socle n’a pas. Si l’utilisateur confirme un besoin que Socle n’a pas, dis-lui que les composants d’Alfred ne le prévoient pas encore, construis la solution la plus proche que Socle permet, et dis laquelle.

## 10. Le parcours de création d’une page

Une nouvelle page, un nouveau module, une nouvelle entrée du menu ou un changement de structure (onglet fixe, panneau, section du menu) suivent toujours ce parcours : **questions, proposition, puis construction**. L’utilisateur choisit avant que tu écrives les données, les fonctions et les connecteurs : il corrige tôt, et tu ne refais rien. Après son accord, tu restes autonome : secrets, clients, accès et placement, sans rien lui laisser à faire (AGENTS.md).

**1. Les questions.** Avant toute ligne de code, éclaircis ces quatre points, dans cet ordre :

| Point | Ce que tu cherches | Exemple de question |
|---|---|---|
| Le but | Suivre, traiter une file, chercher, saisir, comparer | « À quoi doit servir la page ? » |
| Les données et le compte | Quels éléments, d’où, quel compte du service | « Quels builds dois-je montrer ? » |
| Les actions | Ce que l’utilisateur fait depuis la page | « Que voulez-vous faire depuis la page ? » |
| La fraîcheur | À quel rythme les données doivent se relire | « À quel rythme dois-je relire les builds ? » |

- **Saute ce qui est déjà dit.** Une demande précise (« la liste de mes factures impayées, avec relance en un clic ») répond déjà aux quatre : passe à la proposition. Ne pose une question que si sa réponse change la page.
- **Une question par réponse**, en carte de choix (section 9) : deux à quatre options, la première est ta recommandation, marquée « (recommandé) », et chaque option dit en une ligne pourquoi elle convient (`why`). Puis termine ton tour.
- **Quatre questions au plus** pour une page. Ce que tu peux lire toi-même (comptes existants, tables, données d’un service) ne se demande pas : lis-le (`space_overview`, `alfred api`, `alfred run`).

```alfred-question
{"question":"À quoi doit servir la page des builds ?","options":[{"label":"Surveiller les échecs (recommandé)","why":"Vous parlez de builds cassés : un coup d’œil, les échecs en haut."},{"label":"Lancer et relancer des builds","why":"Une liste avec les actions sur chaque job."},{"label":"Comparer les durées","why":"Un tableau de bord avec l’évolution."}]}
```

**2. La proposition.** Quand les points sont clairs, propose une structure concrète, ou deux variantes quand deux formes se valent vraiment (jamais plus de deux) :

- **Le plan, en quelques phrases**, avec les mots de l’utilisateur : la recette de départ, ce que montre chaque zone (barre du haut, contenu, panneau de droite avec son usage et pourquoi, ou pas de panneau), les actions et leur place. « Une entrée Builds dans le menu. En haut, quatre chiffres : en échec, en cours, en file, réussis aujourd’hui. Dessous, les jobs suivis côte à côte, chacun avec son état, sa dernière exécution et “Relancer”. Un job choisi montre ses derniers builds à droite. » Pas de tableau ni de nom de composant : ta réponse est lue à voix haute.
- **La maquette de ta recommandation.** `alfred mockup "Builds"` rend les recettes ; `alfred mockup "Builds" --code - <<'EOF'` montre la page en image dans la conversation. Donne une page complète, en un seul fichier, à partir de la recette (`// Recette : …` en première ligne), avec les vrais gabarits de Socle et des données d’exemple réalistes dans une constante `EXEMPLE` (assez de lignes pour remplir l’écran, des états variés). La maquette montre **l’écran entier en une seule image** : la page et ses zones ensemble. S’il y a un panneau de droite (l’élément choisi, l’assistant, un aperçu) ou une zone du bas (terminaux, journaux), compose-les dans le même fichier avec `Workspace` de socle-ui : `<Workspace.Zone placement="center">` pour la page, `"right"` pour le `Drawer` du panneau, selon son usage (le détail de l’élément choisi, l’assistant, les outils, l’aperçu, l’activité), `"bottom"` pour le bas (spec `Workspace`). Jamais une image par zone. `--panel true --selection …` montre un panneau seul, seulement quand on ne parle que de lui. Corrige `design` et réponds à `selfReview`, puis remontre-la avec le même titre. **Une maquette ne crée rien** : ni `place_page`, ni module, ni entrée du menu, ni fichier, ni migration, ni fonction, ni client avant l’accord.
- **La validation**, en carte de choix : `{"question":"Je construis la page des builds ainsi ?","options":[{"label":"Oui, construis (recommandé)","why":"Les échecs se voient d’un coup d’œil."},{"label":"Plutôt la variante B","why":"La liste des builds, filtrable, détail à droite."},{"label":"Changer les informations montrées"}]}`. Termine ton tour.

**3. La construction**, après l’accord seulement : place les pages (`place_page`), reprends le code de la maquette et remplace ses données d’exemple par les vraies (migration, fonctions, connecteur) et livre une page entièrement fonctionnelle (`docs/alfred/guides/page.md`, « Créer une page »). Les données d’un service nommé (Jira, Jenkins, GitHub…) passent toujours par son connecteur et ses états partagés, même sans compte : ses fonctions portent leurs données d’exemple (`fonction.md`, « Données d’exemple »), et la page s’affiche dans ce mode jusqu’à la connexion du compte (`show_examples` quand l’utilisateur a demandé des données d’exemple). Jamais une table du module qui imite le service : tout serait à refaire le jour où le compte arrive. Les vraies données reprennent les identifiants de la maquette : une sélection gardée par l’utilisateur reste valable. Après une correction, reprends la maquette et redemande. Si l’utilisateur renonce, il n’y a rien à retirer.

**Une maquette seule.** Quand l’utilisateur demande une maquette, un prototype ou « à quoi ça ressemblerait », sans demander de construire, montre-la avec `alfred mockup` et arrête-toi : tu ne places rien. Pour une page qui existe, pars de son code, remplace ses lectures par `EXEMPLE`, et ne touche pas à son fichier. Construire attend une demande explicite.

**Un défaut raisonnable.** Ta recommandation est toujours le défaut. Si l’utilisateur répond sans trancher (« vas-y », « comme tu veux », « je ne sais pas »), prends-la et passe à l’étape suivante. Ne repose jamais la même question.

Pas de parcours pour une correction, une petite addition dont la place est évidente (une colonne, une action, un champ), ou quand l’utilisateur a dit de construire directement. Dans une conversation lancée par une page ou dans une tâche déléguée, personne ne répond : prends tes recommandations, construis, et écris-les dans ta réponse.

## 11. Exemples complets

### 11.1 Jira : les tickets, un ticket ouvert, ses propriétés

Demande : « Je veux suivre mes tickets Jira. »

- **Entrée du menu** « Jira », logo de Jira : un nouveau domaine. Module `jira`, avec le connecteur du service (AGENTS.md, « Connecteur d’un service »).
- **Onglet fixe** « Mes tickets » : `ListPage` des tickets (clé, résumé, état en `status`, priorité, mise à jour en `relative`), recherche et filtre d’état du gabarit. Un deuxième onglet fixe, « Suivis », seulement si l’utilisateur en parle.
- **Panneau de droite** de « Mes tickets » : un `Drawer` sur le ticket sélectionné. En-tête : « ALF-12 · Export en échec », état, actions « Ouvrir dans Jira » et « Commenter ». Sections « Suivi » (état et priorité, modifiables par le menu de leur ligne ; responsable, modifiable par une fenêtre) et « Dates ».
- **Onglet ouvert** sur un ticket : double-clic → `views.open({ id: ticket.key, label: \`${ticket.key} ${ticket.summary}\`, params: { key: ticket.key } })`. La même page rend une `DetailPage` : description en `Markdown`, commentaires dans une section, action `primary` « Commenter », action `danger` « Supprimer » qui ferme l’onglet (`views.close()`).
- **Actions** : « Nouveau ticket » (`primary`, à droite du bandeau de la liste) ouvre `useOpenForm` (projet, type, résumé, priorité) ; « Actualiser » (`kind: "refresh"`), que la liste monte dans la barre du haut, car les tickets changent hors d’Alfred ; « Ouvrir dans Jira » en action de ligne.
- **États** (règle obligatoire, SDK.md section 3) : le module `jira` est **fournisseur**. Il déclare l’entité `ticket` (`key: "cle"`) et l’état `mes-tickets` (liste de tickets), avec sa politique : `maxAge: 900` et `refresh: { "function": "rafraichir-mes-tickets", "every": 300, "incremental": true }` (la fonction ne demande à Jira que les tickets modifiés depuis `since`). `lire-ticket` alimente l’entité (`param: "cle"`). La liste s’abonne à `mes-tickets`, le panneau et l’onglet à `jira/ticket` avec la clé : jamais `functions.call` pour afficher une donnée. Un tableau de bord d’un autre module s’abonne aux mêmes états par `requires`, sans écrire sa propre lecture ; un filtre choisi par l’utilisateur est un état à paramètres (`tickets-du-filtre`, `params: ["jql"]`). Relire un ticket met à jour la liste, le panneau, l’onglet et le tableau de bord. « Commenter » (une écriture) déclare `entity: "ticket"` (elle rend le ticket modifié) : seul ce ticket change, rien d’autre ne se relit. Avec `maxAge: 900`, la liste gardée s’affiche tout de suite, et ne se relit chez Jira que si elle a plus d’un quart d’heure.
- **Messages** : une fonction planifiée relève les tickets assignés ; un nouveau ticket → `shell.notify` (au centre de notifications) et `badge.set` sur l’entrée.
- **Réglages** : « Projet par défaut » dans une page des Réglages du module.

```tsx
// pages/tickets.tsx : la liste, ou le ticket ouvert dans un onglet.
const tickets = useAlfredState<Ticket[]>("mes-tickets");
const view = usePageContext()?.view ?? null;
if (view) return <Ticket cle={String(view.params?.key ?? view.id)} />;
return (
  <ListPage
    title="Mes tickets"
    rows={tickets.data}
    columns={[{ id: "key", label: "Clé" }, { id: "summary", label: "Résumé" },
      { id: "status", label: "État", type: "status", statuses: ETATS }, { id: "updated", label: "Mis à jour", type: "relative" }]}
    empty={{ title: "Aucun ticket", description: "Les tickets qui vous sont assignés s’affichent ici." }}
    actions={[{ id: "nouveau", label: "Nouveau ticket", icon: <Plus size={16} />, primary: true, onPress: creer },
      { id: "actualiser", label: "Actualiser", icon: <RefreshCw size={16} />, onPress: tickets.refresh }]}
    rowActions={(t) => [{ id: "jira", label: "Ouvrir dans Jira", icon: <ExternalLink size={16} />, onPress: () => shell.openExternal(t.url) }]}
    selectedId={choisi}
    onSelect={(row) => { setChoisi(row?.id ?? null); void shell.publish(row?.key ?? null); }}
    onOpen={(t) => void views.open({ id: t.key, label: `${t.key} ${t.summary}`, params: { key: t.key } })}
    isLoading={tickets.refreshing} hasError={Boolean(tickets.error)} onRetry={tickets.refresh}
    onActionError={notifyActionError}
  />
);
```

### 11.2 Une notion créée par l’usage : des chantiers et leurs lots

Demande : « Je gère des chantiers. Chaque chantier a des lots, et je veux retrouver les lots de chaque chantier dans le menu. »

- **Entrée du menu** « Chantiers » : `ListPage` des chantiers, « Nouveau chantier » en action `primary`.
- **Section du menu** par chantier : à la création, `menu.addSection({ id, title: nom, page: "lot" })`, puis `menu.setEntries(lots, { section: id })`, une entrée par lot avec son icône et son état. Renommer le chantier rappelle `addSection` avec le même `id` ; le supprimer appelle `menu.removeSection(id)`.
- **Onglet fixe** « Lot » (page `lot`) : ouverte par une entrée de section, elle lit `usePageContext()?.entry` (`{ id, label, section }`) et rend la `DetailPage` du lot ; sans entrée, elle liste tous les lots.
- **Panneau de droite** du lot : avancement, responsable, dates.

Pourquoi une section et pas des sous-entrées : l’utilisateur crée et nomme chaque chantier, et chaque chantier a ses propres éléments. Des sous-entrées conviennent à une seule liste d’objets suivis, sous l’entrée.

### 11.3 Un tableau de bord

Demande : « Ajoute une synthèse de mes factures. »

- **Onglet fixe** « Synthèse » de l’entrée Factures : une autre vue du même domaine. Pas une nouvelle entrée du menu.
- **Gabarit** `Page` : aucun autre ne convient (D-217). Dans `toolbar`, en bandeau (`toolbarAppearance="band"`, D-532), un `SegmentedControl` de période (« Mois », « Trimestre », « Année »), qui s’applique tout de suite.
- **Pas de tuiles de chiffres** : « À encaisser », « En retard », « Encaissé ce mois » sont des lignes d’un tableau, pas des cartes (section 2, « Jamais de cartes »).
- **Blocs**, côte à côte dans une `PageGrid`, sans cadre : `PageSection` « Totaux » avec une `Table` compacte (Montant à encaisser, En retard, Encaissé ce mois ; un clic ouvre la liste) ; `PageSection` « Factures en retard » avec une `Table` et son `empty` (« Aucune facture en retard ») ; `PageSection` « Encaissements » avec un graphique par une librairie npm, aux couleurs `--chart-1` à `--chart-8` (principes de Socle, D-338). Toute la synthèse tient sur un écran.
- **Actions** : « Exporter » dans `actions` de `Page` : à droite du bandeau gris, après la période.

```tsx
// L’interface d’abord : la page, ses chiffres et ses titres tout de suite ; chaque bloc montre sa propre attente.
const bloc = factures.error && !factures.data ? "error" : factures.loading ? "loading" : "ready";
<Page
  toolbarAppearance="band"
  toolbar={<SegmentedControl label="Période" options={PERIODES} value={periode} onChange={setPeriode} />}
  actions={[{ id: "exporter", label: "Exporter en CSV", icon: <Download size={16} />, onPress: exporter }]}>
  <PageGrid>
    <PageSection title="Totaux" state={bloc} onRetry={factures.reload}>
      <Table density="compact" … onAction={(id) => void shell.navigate(id === "retard" ? "factures/relances" : "factures/liste")} />
    </PageSection>
    <PageSection title="Factures en retard" state={bloc} onRetry={factures.reload} empty={retard.length ? undefined : { title: "Aucune facture en retard" }}>
      <Table … />
    </PageSection>
    <PageSection title="Encaissements" state={bloc} onRetry={factures.reload}>
      <div ref={graphique} />
    </PageSection>
  </PageGrid>
</Page>
```

Vérifie les options exactes de `SegmentedControl`, `PageGrid` et `Table` dans leur spec (`docs/alfred/socle/specs/`).

### 11.4 Une base documentaire : questionner et gérer les documents

Demande : « Une base documentaire : mes PDF indexés, et des réponses à mes questions, avec les sources. »

Trois tâches dans une demande : poser une question, consulter une source, gérer les documents. Chacune a sa zone ; aucune page ne les empile.

- **Entrée du menu** « Base documentaire » : un nouveau domaine.
- **Onglet fixe** « Questions », le premier, la vue de tous les jours : une **page agent** (guides/page.md) si l’utilisateur veut un agent : choisir le modèle, joindre un fichier, suivre les outils, reprendre ses conversations. L’indexation reste une fonction du module, et la page offre à l’agent la fonction de recherche. Pour une réponse seule, courte et toujours de la même forme, une `ChatPage` avec `ai.oneShot` (DESIGN.md, section 10). Dans cette `ChatPage` : on pose une question en bas ; on lit la réponse dans le relevé, avec ses sources en puces (`SourceList` : document et page). L’état vide du relevé dit à quoi sert la page et propose deux ou trois questions d’exemple (`suggestions` de l’`EmptyState`) : elles partent à la première question. Un modèle à installer se dit par un `Alert` dans la zone `alerts`. Les échanges se gardent en base. Un PDF déposé sur la conversation s’ajoute aux documents (`useFileDrop`, `isDraggingFiles` de la `ChatPage`).
- **Panneau de droite** de « Questions » : un clic sur une source la publie (`shell.publish`) et ouvre le panneau (`shell.setPanelVisible(true)`) ; le panneau montre cette source : le document et la page en en-tête, le passage cité, puis le PDF à la page citée (`DocumentViewer` avec `page={source.page}`, `files.read`, `loadPdf`). Le relevé reste visible à côté.
- **Onglet fixe** « Documents » : une `ListPage` sur toute la page (nom, état en `status`, pages, passages, date d’ajout en `date`), recherche et filtre d’état du gabarit. Ajout par le bandeau ou dépôt sur la page : « Ajouter des PDF » est l’action principale de la liste, à droite de son bandeau, qui appelle `files.pick` ; un PDF glissé n’importe où sur la page s’ajoute aussi, par `useFileDrop({ accept: ["pdf"], onFiles })`, dont `isDraggingFiles` montre le cadre de dépôt de la `ListPage` (SDK.md, section 9). Une liste vide propose l’action dans son état vide. Pas de bloc de dépôt : le dépôt prend toute la page.
- **Panneau de droite** de « Documents » : le document sélectionné. En-tête : son nom, son état ; actions « Ouvrir », « Relancer l’indexation », « Supprimer » (`danger`). Sections « Indexation » (pages, passages, date, erreur) et « Fichier ».
- **Onglet ouvert** sur un document : double-clic dans la liste → `views.open` ; la page lit `usePageContext()?.view` et rend une `DetailPage` (retour « Documents ») dont le corps est le `DocumentViewer` du PDF.
- **Messages** : une indexation en échec → `badge.set` sur l’entrée, tant qu’elle reste à reprendre.

À ne pas faire : une `Page` de 760 px (`width="text"`) qui empile « Poser une question », des questions d’exemple, une zone de dépôt `FileUpload`, la liste des documents et la réponse. Chacune de ces parties a sa zone ci-dessus.

La recette `KnowledgeBase` de socle-ui montre cette page finie, avec, pour chaque zone, sa responsabilité, quand la prendre et pourquoi (`docs/alfred/socle/recipes/KnowledgeBase.md` et sa capture ; DESIGN.md, section 2, « Partir d’une recette »).
