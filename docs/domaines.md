# Domaines du cœur

Le cœur (`src-tauri/src`) suit une architecture hexagonale. Le métier d’un domaine ne connaît ni les autres domaines, ni
la fenêtre : il parle à des contrats. On peut donc changer un domaine, ou faire tourner Alfred sans fenêtre, sans toucher
aux autres.

## La carte

Un dossier de `src-tauri/src` est un domaine. `src-tauri/domains/<domaine>.json` dit sa couche, son métier et les
domaines dont il se sert (`uses`). Restent à la
racine : `lib.rs`, `main.rs` et les essais qui relisent tout le cœur.

| Domaine | Son métier |
| --- | --- |
| `kernel` | Ce que tout le monde peut citer : erreurs, textes, base du poste, état, événements, ports. |
| `platform` | Outils du système sans métier : git, processus, exécution bloquante isolée, adresses, éditeur, images d’icône. |
| `entry` | Ce qui appelle les domaines : fenêtre, serveur local, outils et ligne de commande des agents, démarrage, assemblage. |
| `space` | L’espace de travail : ses modules, ses pages, son menu, sa base, ses photos et ses copies. |
| `functions` | Faire tourner un module : fonctions, scripts, états, tâches, événements, fichiers, recherche. |
| `studio` | Construire un module : recettes, relecture, maquettes, essais, librairies, droit de créer. |
| `accounts` | Joindre un service : clients, connexions, coffre, accords, dossiers du poste. |
| `documents` | Lire et produire un document ou une image. |
| `ai` | Capacités d’IA et décisions locales : services, modèles téléchargés, apprentissage. |
| `skills` | Skills des agents et Code Mode : dossiers, commandes, clés, scripts gardés. |
| `marketplace` | Partager et mettre à jour des modules. |
| `agents` | Les agents : harnais, fiches, conversations, missions, délégués. |
| `automations` | Déclencheurs, planning, passages. |
| `pill` | Ce qu’Alfred montre et demande hors de sa fenêtre. |
| `voice` | Micro, dictée, lecture à voix haute. |
| `meetings` | Enregistrer, transcrire et résumer une réunion. |
| `memory` | Ce qu’Alfred retient. |
| `desk` | Commandes de l’ordinateur sans agent : son, minuteurs, applications. |

## Qui peut citer qui

```
entry (fenêtre, serveur local, outils des agents, démarrage, assemblage)
  │ cite tout, n’est cité par personne
  ▼
domaines ──▶ contrats des autres domaines (`<domaine>::api`)
  │
  ▼
platform (git, processus, éditeur…) ──▶ kernel (erreurs, textes, état, événements, ports)
```

- Un domaine ne cite jamais le code d’un autre domaine. Il cite son contrat, `<domaine>::api`.
- Un contrat ne cite que le noyau et d’autres contrats.
- Aucun cercle entre domaines. Du plus bas au plus haut : `space`, `accounts`, `ai`, `documents`, `memory`, `functions`,
  `skills`, `studio`, `marketplace`, `voice`, `desk`, `agents`, `automations`, `meetings`, `pill`. Un domaine se sert de
  ceux d’en dessous.
- Un domaine a besoin d’un domaine d’au-dessus : il déclare ce besoin dans son propre `api.rs`, avec ses mots à lui, et
  l’autre le tient dans son `provide.rs`. Exemple : une automatisation doit poser une question ; elle ne connaît pas la
  pastille, elle connaît « quelqu’un qui demande à l’utilisateur ».
- Un contrat que presque tous demandent (parler à l’utilisateur, lancer une commande) vit dans le noyau, sans code.

## Le contrat d’un domaine

- `<domaine>/api.rs` : des traits courts, nommés par l’intention (« demander à l’utilisateur »), pas par le moyen
  (« ouvrir la pastille »), et les données échangées. Ni SQL, ni Tauri, ni HTTP, ni type d’une librairie.
- `<domaine>/provide.rs` : le domaine tient ses traits avec son propre code, et `register` les enregistre.
- `entry/assembly.rs` relie tous les domaines au démarrage.
- L’appelant : `state.port::<dyn agents::api::Roster>().agent_of(state, …)`. Un essai enregistre un faux à la place.
- Une règle qui n’a pas l’état d’Alfred en main (lecture d’un `module.json`) demande `space::api::plugs::held::<dyn X>()`.
  L’autre domaine tient ce contrat par `plugs().provide` dans son `provide.rs`. À réserver à ce cas.
- Un contrat, ou une méthode, que personne ne demande se retire : l’enregistrement cache ce code mort au compilateur.
- Ce que presque tous les domaines demandent à ceux d’au-dessus est dans le noyau, `kernel/contracts/` : parler à
  l’utilisateur (`user`, tenu par `pill`) et ce que seule l’application sait faire (`app`, tenu par `entry`).
- La technique du noyau est dans `kernel/adapters/`. `atomic`, `best_effort` et `kept_json` servent aux adaptateurs de
  tous les domaines : le métier ne les cite pas.

## Le métier et la technique

```
<domaine>/
  api.rs, provide.rs   le contrat, et qui le tient
  <sujet>.rs           le métier : règles, enchaînements
  adapters/            la technique : base, disque, réseau, programmes, fenêtre, système
```

- Le métier décide. Il lit par un adaptateur, applique sa règle sur des données simples, puis écrit par un adaptateur.
- Un adaptateur exécute. Il ne demande aucun contrat, n’annonce aucun événement et ne choisit aucun texte pour
  l’utilisateur : il rend une cause, le métier choisit la phrase. Il peut connaître les types de son domaine.
- Le métier appelle la fonction de l’adaptateur directement. Un trait ne se justifie que par deux façons de faire (Mac et
  Windows, trois harnais, plusieurs services), ou par un faux dans un essai.
- Le métier passe la base à un adaptateur par `kernel::Base`, sans l’ouvrir. Il ne cite jamais `rusqlite`.
- `platform` offre la technique commune (git, programmes, exécution isolée). Seuls les adaptateurs et `entry` la citent.

La base : une règle n’écrit pas de SQL, elle appelle une fonction de stockage (`adapters/<sujet>_store.rs`). La règle
prend le verrou et la transaction ; le stockage ne décide rien. Une table est à un seul domaine : un autre domaine la lit
ou la change par le contrat de celui-ci, jamais par une requête.

## Des étages dans un domaine

Un fichier ne cite que plus bas que lui. Aucune boucle, même entre un parent et son enfant.

```
commandes, outils d’agent, service       l’enchaînement complet
  ▼
ce qui agit                              lancer, envoyer, publier, exécuter
  ▼
l’état et ses lectures
  ▼
les règles                               des données entrent, des données sortent
  ▼
les mots                                 types et constantes, un fichier par sujet
```

- `mod.rs` et un fichier parent déclarent et reprennent leurs enfants. Ce que les enfants partagent vit dans un fichier
  nommé, sous eux.
- Une boucle se coupe dans cet ordre : descendre la chose partagée ; faire rendre un résultat au bas, que le haut applique ;
  donner au bas la fonction à appeler, en paramètre. Un trait en dernier, s’il y a plusieurs façons de faire.
- Un contrat, un événement ou une variable globale entre deux fichiers d’un même domaine cache la boucle : c’est interdit.

## Une fonctionnalité a besoin d’un autre domaine

Dans cet ordre :

1. Le code est-il au bon endroit ? Une règle qui parle d’un autre domaine y déménage. Une aide sans métier va au noyau.
2. Est-ce un fait à annoncer ? Le domaine annonce ce qui s’est passé ; celui que cela concerne réagit.
3. Sinon, une question ou un ordre : une méthode dans le contrat du domaine qui répond.

Un nouveau module entre dans un domaine existant. Un nouveau domaine se justifie par un métier à part, et ajoute son
dossier, son fichier dans `domains/`, son `api.rs`, son `provide.rs` et sa ligne dans `entry/assembly.rs`.

## Ce qui le garde

`src-tauri/src/layering.rs` refuse un fichier hors d’un domaine ou de plus de 1 000 lignes, tout lien direct entre deux
domaines, un cercle, un contrat impur, jamais enregistré ou jamais demandé, la technique hors d’`adapters/`, un adaptateur
qui décide et un adaptateur qui choisit une phrase. Aucune exception, aucune liste d’attente.

`src-tauri/src/circle_tests.rs` refuse les fichiers d’un domaine qui se citent en rond, quelle que soit l’écriture du lien
(`crate::`, `super::`, `self::`, module enfant, `use … as`, `*`). Une reprise n’est pas un lien : elle mène au fichier qui
définit le nom. Les adaptateurs n’en font pas partie : ils connaissent les types de leur domaine, et le métier les appelle.

## L’interface

`src/` suit le même découpage. `tests/domains.json` range chaque dossier ; `tests/domains.test.ts` le contrôle.

```
assemblage (main.tsx, App.tsx, app/)   cite tout, par les contrats par habitude ; aucune fonctionnalité ne le cite
  ▼
fonctionnalités (features/<nom>)  ──▶  contrat d’une autre (features/<autre>/api.ts, light.ts)
  ▼
shell (états partagés, navigation)  ──▶  runtime, sdk, kit  ──▶  lib, i18n
```

| Domaine (du plus bas au plus haut) | Fonctionnalités |
| --- | --- |
| `space` | navigation, space |
| `accounts` | clients, vault |
| `ai` | aiModels |
| `memory`, `functions`, `skills` | memory ; functions, jobs, journal, schedules, states, teamSync, webhooks ; scripts, skills |
| `studio` | moduleStore, profile, setup |
| `voice` | voice |
| `agents` | agent, agentSettings, roster |
| `automations`, `meetings`, `pill` | la fonctionnalité du même nom |
| `entry` (écrans qui rassemblent) | access, activity, agentPanel, background, modules, palette, settings |

- Une fonctionnalité ne cite que son domaine et ceux d’au-dessus d’elle dans ce tableau (`order`), et jamais en rond.
  Quand le besoin va dans l’autre sens : la chose est mal placée (elle descend dans la fonctionnalité la plus basse,
  `shell` ou `lib`), c’est un fait à annoncer, ou la fonctionnalité du dessous déclare une prise dans
  `features/<nom>/slots.ts`, remplie par `app/register.ts`. La fenêtre de la pastille ne remplit aucune prise : elle
  ne monte aucun écran qui en a besoin. Un essai qui rend un tel écran seul importe `app/register`.
- `api.ts` est le contrat : il ne fait que reprendre ce que les autres citent. Une page s’offre par un chargeur
  (`loadX = () => import(…)`), jamais par un ré-export : elle reste hors du premier chargement.
- Rollup ne garde d’un contrat que ce qui sert (`featureTreeShakingPlugin`, `vite.config.ts`). Un module d’une
  fonctionnalité n’est donc jamais importé pour son seul effet.
- `light.ts` est le contrat de la fenêtre de la pastille, qui a son propre paquet : rien de lourd n’y entre.
- `core.ts` est l’adaptateur : commandes et événements du cœur, Tauri, navigateur. Une fonctionnalité a le sien, la
  fenêtre principale a `app/core.ts`, la coquille en a un par sujet dans `shell/core/`. Une fonction par intention. Il
  ne décide rien : une règle vit dans un fichier à côté et se prouve sans le cœur.
- `lib` est l’adaptateur commun : `lib/native.ts` (le cœur), `lib/localStore.ts` (ce qui reste d’un lancement à
  l’autre ou le temps de la fenêtre), `lib/clipboard.ts` (presse-papiers).
- Aucun `invoke`, `onNativeEvent`, API de Tauri, `localStorage`, `sessionStorage`, `fetch(`, `navigator.clipboard`,
  `Worker` ni `Audio*` hors d’un `core.ts` ou de `lib`.
- Permis partout, pris à `lib/native` : les choix de fichier et de dossier, `openExternal`, `inTauri`, `AlfredError`
  et les types.
- `sdk`, `kit` et `runtime` sont à part : ils tournent dans la page d’un module, un document isolé qui ne parle qu’à
  sa fenêtre hôte.
- `shell` ne cite aucune fonctionnalité. Ce qu’il leur demande passe par `shell/slots.ts`, rempli par
  `app/register.ts`.
- Un fichier porte un sujet et reste sous 1 000 lignes, hors essais. `sdk/index.ts` ne fait que reprendre ce que ses
  fichiers offrent.
