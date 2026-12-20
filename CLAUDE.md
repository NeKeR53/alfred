# Alfred

Règles de performance (React Compiler, montage, build, WebView2, budgets) : @AGENTS.md

## Design system
- Package : socle-ui 3.19.0 (installé dans `.yalc/socle-ui` : par yalc depuis app-design sur le Mac, ou sur tout autre poste par `node scripts/socle-fetch.mjs`, au commit `SOCLE_UI_REF` de `.github/workflows/ci.yml`)
- Guide pour l'IA, à la version installée : node_modules/socle-ui/ai/AI.md
  (specs dans node_modules/socle-ui/ai/specs/, règles dans node_modules/socle-ui/ai/docs/,
  recettes de pages dans node_modules/socle-ui/ai/recipes/)
- Dépôt de référence, seulement pour faire évoluer le design : ../app-design/design-system
- Skill : /design

Règles :
- Avant d'écrire de l'UI, lire node_modules/socle-ui/ai/AI.md, puis la spec du composant utilisé.
- Avant d'écrire une page, partir de la recette la plus proche (node_modules/socle-ui/ai/recipes/).
- Toute UI utilise uniquement les composants, patterns et tokens de socle-ui.
- Ne jamais créer un composant qui en remplace un existant, ni surcharger son style.
- socle-ui s'applique tel qu'il est décrit : aucune règle CSS d'Alfred ne vise un composant socle-ui (ni `.socle-*`,
  ni `data-rac`, ni balise nue comme `input` ou `button`, ni correctif local). Un défaut de socle-ui se corrige dans
  socle-ui (`/design propose`).
- Toute demande d'UI passe d'abord par /design check.
- Si la spec ne prévoit pas ce qui est demandé : répondre « Hors design », ne rien
  implémenter localement, et proposer /design propose.
- Placer les informations selon node_modules/socle-ui/ai/docs/layout-rules.md.

## UI d'abord, asynchrone par défaut
S'applique sans demande à toute fonctionnalité, correction ou refonte qui lit ou écrit une donnée, dans le cœur
comme dans la coquille. Les modules suivent l'ordre de priorité de docs/espace/AGENTS.md, contrôlé par `check`.

- Afficher d'abord : l'écran répond tout de suite. Aucune attente de réseau, de git, de processus ou de disque ne
  bloque une page, un onglet ou une saisie.
- Charger par étapes : ce que l'utilisateur regarde d'abord ; le reste en arrière-plan, au fil de l'eau. Une donnée
  locale n'attend jamais le réseau, même pour savoir où elle se trouve.
- Garder l'affichage : un rafraîchissement ne vide pas l'écran, ne le déplace pas et n'écrase pas une saisie. La
  dernière valeur connue s'affiche, puis se met à jour.
- Écrire sans bloquer : effet visible immédiat, retour en arrière et message si le service refuse. Attendre la
  confirmation seulement si l'action est irréversible.
- Optimiser les requêtes pour la charge réseau et l'attente, pas pour leur nombre : champs et pages utiles, appels
  groupés, parallélisme borné, requêtes identiques partagées, annulation quand l'écran se ferme. Jamais une requête
  par ligne si un appel groupé existe.
- Réutiliser l'existant : états partagés et politique `refresh` (docs/lectures-partagees.md), `useAsync`,
  `client_reads.rs`, tâches de fond. Pas de cache, de minuterie ni d'appel réseau local qui les double.
- Une erreur n'est jamais une absence : ni cachée, ni gardée comme un résultat vide.
- Rust : disque, git, processus et réseau hors du fil principal (`async`, `spawn_blocking` pour le travail bloquant).
  JavaScript : calcul lourd dans un Worker ; longue liste virtualisée.
- Avant de coder, écrire le chemin de chargement : premier affichage, arrière-plan, requêtes, panne.
- Fini = vérifié avec un service lent, un service injoignable et un gros volume. Donner les mesures, et dire ce qui
  n'a pas été vérifié (vrai service, Windows).
- Une nouvelle page ou lecture externe de la coquille ajoute un test où le service ne répond jamais : la page
  s'affiche quand même. Ne jamais assouplir un test pour faire passer un changement.

## Git

- Commit et push sans demander : quand un travail est fini et vérifié, commite puis pousse la branche courante, sans demander de confirmation.
- Jamais de force-push ni de réécriture de l'historique déjà poussé sans demande explicite.
