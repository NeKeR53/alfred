# Alfred : règles pour les agents

Les règles du design system et de l'asynchrone sont dans CLAUDE.md. Ce fichier ajoute les règles de performance.
Elles visent d'abord Windows (WebView2), où Alfred rame plus que sur un Mac.

## Attendre un travail long

- Une compilation, une suite d’essais ou une construction part en arrière-plan. Le harnais prévient à sa fin : ni `sleep`,
  ni boucle d’attente.
- `node_modules/.bin/eslint src --cache --cache-strategy content --cache-location .cache/eslint/`,
  `node_modules/.bin/tsc -p tsconfig.app.json` et `node_modules/.bin/vitest run` gardent leur travail dans `.cache/`. En cas
  de doute sur un résultat, efface ce dossier et relance.

## Performance

Mesurer avant et après chaque changement de performance, avec le processeur ralenti 4 fois (CDP
`Emulation.setCPUThrottlingRate`). Le moniteur de performance s'ouvre par Ctrl+K, « Ouvrir le moniteur de
performance ». Il exporte un rapport JSON.

### React Compiler

- React Compiler (babel-plugin-react-compiler 1.0.0) compile tout `src/`, sauf `src/runtime`, `src/kit`, `src/sdk` et
  les fichiers de test (voir `reactCompiler.ts`). La règle ESLint `react-compiler/react-compiler` est en erreur dans
  `pnpm check`.
- Ne pas ajouter `useMemo`, `useCallback` ni `memo` à la main. Exception : une mesure montre un gain. Donner la mesure
  dans le commit.
- Pendant le rendu : ne pas lire `ref.current`, ne pas mesurer le DOM (`getBoundingClientRect`, `offsetWidth`...). Le
  faire dans un effet ou un gestionnaire d'événement.
- Ne jamais muter les props ni l'état. Créer une nouvelle valeur.
- Un hook garde le même nom et la même fonction à chaque rendu. Un store zustand choisi pendant le rendu se lit par
  `useStore(store.useStore, sélecteur)` de zustand.

### Rendus

- Passer aux composants socle-ui des props stables : pas d'objet, de tableau ni de fonction recréés à chaque rendu
  quand le compilateur ne peut pas les garder (valeur construite hors d'un composant compilé).
- Découper un contexte qui change souvent. Un composant ne lit que la partie dont il a besoin.
- Grouper les réponses : un seul changement d'état par réponse, pas un par champ.
- Les mises à jour non urgentes (filtre, tri, liste longue) passent par `startTransition` ou `useDeferredValue`.

### Données

- Le démarrage s'affiche avec le dernier espace connu (`alfred.start`, `src/shell/store.ts`), puis la réponse du cœur
  le remplace. Les commandes de l'espace attendent sa réouverture (`holdUntilSpaceReopened`, `src/lib/native.ts`).
- Ce qu'un écran lit par élément (préférences, fichiers, modules) se lit en une commande groupée : `settings.getMany`,
  `files.statMany`, `teamSync.statuses`. Jamais un appel par ligne si une commande groupée existe ; en créer une côté
  Rust quand il en manque. Exception : une lecture qui peut rester sans réponse (partage réseau) reste isolée, pour
  ne pas retenir les autres.

### Montage

- Pages et gros composants en `lazy()`, avec `Suspense`. Le bundle principal ne grossit pas pour une page.
- Ne jamais monter ce qui est caché : onglet inactif, modale, palette et menu fermés, panneau replié. Le monter à
  l'ouverture.
- Une longue liste est virtualisée (socle-ui le fait pour ses tables et listes).

### Build et WebView2

- La release charge le React de production. Jamais le React de profilage. Le profilage est seulement dans la build de
  diagnostic : `pnpm tauri:diagnostic` (`src-tauri/tauri.diagnostic.conf.json`).
- WebView2 dessine toujours par la carte graphique : `--enable-gpu-rasterization --ignore-gpu-blocklist` dans
  `additionalBrowserArgs` de chaque fenêtre (`tauri.conf.json`, `tauri.windows.conf.json`). Les fenêtres de page et
  d'agents reprennent ces arguments. Le test Rust `windows_webview_draws_with_the_gpu` les garde.

### Budgets

- Les budgets de performance (composants montés et rendus par page, cliquets de chargement) ne montent jamais. Un
  changement qui les dépasse est corrigé, pas le budget. Une baseline ne se relève jamais à la main.

### Pas de CSS maison

- Aucune feuille, aucune classe ni aucun style en ligne d'Alfred. Tout besoin visuel passe par un composant, un
  pattern ou un token de socle-ui. S'il manque : « Hors design », puis `/design propose`.
- Ni balise HTML brute en JSX (`div`, `span`, `section`… : `Stack` et `Text` de socle-ui, avec `as`, `role`,
  `aria-label`, `data-test`), ni style posé sur le DOM, ni librairie de style, ni couleur en dur. Seul `form` reste,
  pour l'envoi par Entrée.
- `tests/noHouseCss.test.ts` relit `src/` et `index.html` et échoue au premier écart. Ses exceptions (moteur de
  capture, sonde de contraste, accent hexadécimal) disent chacune pourquoi le socle ne peut pas les porter ; n'en
  ajouter aucune sans demande au socle.

## Architecture hexagonale

Règle d’Alexandre (2026-12-30, étendue le 2026-12-31 : « 100 % », puis le 2027-01-01 : « Corrige tout ») : elle s’applique sans demande à tout ajout et à
toute correction. Détail et carte : `docs/domaines.md`.

Entre les domaines :

- Le cœur est découpé en domaines : un dossier de `src-tauri/src`, sa fiche dans `src-tauri/domains/`. Avant de coder,
  dire à quel domaine appartient le besoin.
- Un domaine ne cite jamais le code d’un autre. Il passe par son contrat : `state.port::<dyn <domaine>::api::X>()`.
- Un contrat (`<domaine>/api.rs`) dit une intention avec des données simples : ni SQL, ni Tauri, ni HTTP. Il s’enregistre
  dans `<domaine>/provide.rs`. Un contrat que personne ne demande se retire.
- Aucun cercle : un domaine ne se sert que des domaines de son `uses` (sa fiche), jamais de ceux qui se servent de lui.
  Besoin inverse : il déclare le contrat dans son propre `api.rs`, et l’autre domaine le tient dans son `provide.rs`.
- Un lien vers un autre domaine se règle dans cet ordre : déplacer le code au bon endroit, annoncer un fait, puis
  seulement ajouter une méthode au contrat.

Dans un domaine :

- Le métier décide, `<domaine>/adapters/` exécute. Base, disque, réseau, programme, fenêtre, micro, API du système et
  variable d’environnement ne s’écrivent que dans `adapters/`.
- Le métier appelle un adaptateur par une fonction qui dit l’intention (`cards::save(…)`), pas le moyen (`write_file`).
- Un adaptateur ne décide rien : aucun contrat demandé, aucun événement annoncé, aucun texte choisi pour l’utilisateur.
  Il rend une cause (`Failure::Disk`) ; le métier choisit la phrase.
  Déplacer un fichier mêlé entier dans `adapters/` ne règle rien : la règle en sort d’abord.
- Une règle se prouve sans disque ni réseau : une fonction qui reçoit des données et en rend.
- Un trait seulement s’il y a deux façons de faire (Mac et Windows, trois harnais, plusieurs services) ou un faux pour un
  essai. Pas de trait pour un seul usage.
- Un fichier porte un sujet et reste sous 1 000 lignes, hors essais.
- Aucune boucle entre fichiers, parent et enfant compris : un fichier ne cite que plus bas que lui. Les mots (types,
  constantes) en bas, puis les règles, puis l’état, puis ce qui agit ; commandes et outils tout en haut. `mod.rs` déclare
  et reprend ses enfants : aucun enfant ne s’en sert.
- Pour couper une boucle : descendre ce qui est partagé ; sinon, le bas rend un résultat et le haut agit. Jamais par un
  contrat, un événement ou une variable globale dans le même domaine : la boucle serait cachée, pas partie.

L’interface suit les mêmes règles : `core.ts` est l’adaptateur d’une fonctionnalité, `api.ts` son contrat.

`src-tauri/src/layering.rs`, `src-tauri/src/circle_tests.rs` et `tests/domains.test.ts` le contrôlent. Ne jamais y ajouter
une exception ni un plafond : tout le code suit la règle depuis le 2027-01-01, il n’y a plus de liste d’attente.

## Fonctionnalités des modules

- Toute nouvelle fonctionnalité offerte aux modules (SDK, `module.json`, capacité d’IA, service du cœur) ajoute son
  entrée au catalogue des fonctionnalités : `src/features/modules/page/creation/features.json`. L’entrée donne la
  détection (`calls`, `manifest`), le groupe et le réglage s’il existe. Libellé, aide « ? » et demande du « + » vont
  dans les cinq langues (`creation.features.items`), l’icône dans `featureIcons.ts`.
- Ce catalogue est la seule source : la page Création le lit, la détection Rust (`module_features.rs`) aussi.
- Ce qui n’est pas une fonctionnalité (outil de page, plomberie du SDK) va dans `excluded`, avec sa raison.
- `tests/moduleFeatures.test.ts` le contrôle : il échoue pour toute fonction du SDK, tout champ de `module.json` ou
  toute capacité d’IA sans entrée ni écart.
- Toute nouvelle capacité dit aussi son sort pour les agents (AP-14) : `agent` (les outils d’agent ou commandes
  `alfred …` qui la portent, écrits dans `agent_capabilities.rs` en appelant le service du cœur déjà appelé par le SDK,
  jamais un double) ou `agentExcluded` (sa raison : seulement dans une page, déjà
  fait par le harnais, construction). `tests/agentCapabilities.test.ts` échoue pour une capacité sans l’un ni l’autre.

## Zéro garde-fou pour les agents

Règle d’Alexandre (2026-12-22) : « Zéro garde-fou ! C’est le harnais qui décide, pas Alfred. »

- Alfred ne refuse, ne plafonne, ne retient ni ne relance rien de ce que fait un agent, un délégué, un script ou une
  automatisation. Le bac à sable et le mode du harnais (Claude Code, Codex, OpenCode) décident seuls.
- La fiche règle le harnais (AP-102) : skills, dossiers et permissions deviennent sa configuration native
  (`agent_native_skills.rs`, options de lancement, bac à sable). Le harnais donne ce qui est coché, retire le reste et
  refuse avec son propre message. C’est permis et voulu ; un contrôle fait par Alfred (hook, CLI `alfred`, carte) ne
  l’est pas. Un réglage qu’un des trois harnais ne sait pas appliquer n’est pas mis en place.
- Un rôle, un métier ou un bon usage s’écrit en consigne, ou en `hint` joint à une réponse réussie. Jamais en erreur.
- Une erreur dit un fait technique : fichier absent, JSON illisible, programme introuvable, durée dépassée. Jamais un droit.
- Seules exceptions : les cartes d’« Accord à chaque action », la carte de `request_folder`, la case « Accès au micro » pour le
  micro. Ce qui protège autre chose que l’agent (coffre, secrets, module secret, isolation d’une page) est listé dans
  `docs/garde-fous.md`. N’en ajouter aucune sans demande d’Alexandre.
  Une de plus, demandée le 2026-12-26 (A-36) : une automatisation lance un script, jamais un agent directement ni un
  modèle en première étape. L’enregistrement la refuse.
- `src-tauri/src/agents/tests_sans_garde_fou.rs` essaie chaque outil, la CLI et un script gardé en « Ne jamais demander »,
  dans un fil, un délégué, un passage et une revue. Un nouvel outil y ajoute son essai ; il échoue si Alfred refuse.
