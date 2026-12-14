# Langues et thèmes

Alfred suit socle-ui (2.12.0 et plus) : même liste de langues, mêmes thèmes. La doc de socle-ui est dans
`node_modules/socle-ui/ai/docs/themes-et-langues.md` (dépôt app-design : `design-system/docs/themes-et-langues.md`).

## Ce que l’utilisateur règle

Réglages › Apparence et menu › Apparence :

| Réglage | Clé de préférence (`settings.set`) | Portée |
| --- | --- | --- |
| Langue | `appearance.locale` (`fr`, `en`, `es`, `it`, `de`) | tous les espaces |
| Mode (clair, sombre, système) | `appearance.theme` | tous les espaces |
| Thème | `appearance.socleTheme` (nom du thème) | tous les espaces |
| Taille du texte | `appearance.textScale` (0,9 à 1,3) | tous les espaces |
| Densité, couleur d’accent | `alfred.json` de l’espace (`space.updateLayout`) | l’espace ouvert |

La couleur d’accent de l’espace passe avant celle du thème.

Le code :

- `src/shell/appearance.ts` : le store. Il lit les préférences au démarrage, garde une copie dans `localStorage`
  (`alfred.appearance`) pour le premier affichage et prévient les autres fenêtres.
- `src/main.tsx` : la racine passe `theme`, `locale` et `textScale` au `SocleProvider`.
- `src/shell/PageFrame.tsx` et `src/runtime/pageHost.tsx` : les pages des modules reçoivent les mêmes valeurs, dans
  l’adresse du cadre puis par l’événement `context`. Une page lit la langue dans `context.locale` (SDK).
- `src/features/space/AppearanceSettings.tsx` et `ThemeEditorModal.tsx` : l’écran des réglages et l’éditeur.
- `src-tauri/src/user_themes.rs` : les thèmes de l’utilisateur sur le disque.

## Ajouter un libellé

Les libellés sont rangés par rubrique (un écran ou un groupe d’écrans). Les premières rubriques (`common`,
`appearance`, `welcome`, `shell`, `settings`, `palette`, `shortcuts`, `space`, `backups`, `spaceActions`) sont dans le
fichier de la langue (`src/i18n/locales/fr.ts`). Les autres ont un fichier par langue :
`src/i18n/locales/<langue>/<rubrique>.ts` (`fr/aiModels.ts`, `en/aiModels.ts`…), inscrit dans `<langue>.ts`.

1. Écrire le texte en français dans la rubrique de l’écran (ou en créer une : un fichier `fr/<rubrique>.ts`, la même
   chose dans chaque langue, puis l’inscrire dans chaque `<langue>.ts`).
   - Un texte avec une valeur est une fonction : `deleteTitle: (name: string) => \`Supprimer « ${name} » ?\``.
   - Un pluriel s’écrit dans la fonction, selon la règle de la langue (`plural(count, "jour", "jours")`).
2. L’employer :
   - dans un composant : `const t = useT();` puis `t.rubrique.cle` ;
   - hors d’un composant (store, notification) : `messages().rubrique.cle`.
3. Dates et nombres : `src/i18n/format.ts` (`formatDate`, `formatNumber`, `formatList`, `localDateTime`…). Jamais
   `"fr-FR"` en dur.
4. Ajouter la même clé, avec les mêmes arguments, dans chaque autre langue (`en`, `es`, `it`, `de`).
   `src/i18n/locales.test.ts` échoue tant qu’une langue n’a pas exactement les clés et les arguments du français.

Si une langue n’a pas encore une clé, l’écran montre le texte français. Le test oblige quand même à la traduire avant
de fusionner.

## Ajouter une langue

Une langue d’Alfred est d’abord une langue de socle-ui : les composants (calendrier, tableaux, sélecteurs) ont leurs
propres libellés.

1. Dans socle-ui : ajouter la langue à `SOCLE_LOCALES` et ses libellés (voir sa doc), publier une version.
2. Dans Alfred : monter `SOCLE_UI_REF` (`.github/workflows/ci.yml`), puis `node scripts/socle-fetch.mjs && pnpm install`.
3. Copier `src/i18n/locales/en.ts` en `src/i18n/locales/<code>.ts` et le dossier `en/` en `<code>/`. Renommer la
   constante, corriger les imports. Mettre l’étiquette BCP 47 dans `locale` (par exemple `pt-PT`). Traduire chaque
   texte, en adaptant les fonctions de pluriel.
4. L’inscrire dans `src/i18n/locales/index.ts` (`ALFRED_LOCALES`).
5. `npx vitest run src/i18n` : le test vérifie que chaque langue de socle-ui est inscrite et complète.
6. Le cœur : copier `src-tauri/locales/en.json` en `<code>.json`, le traduire, l’ajouter à `LANGUAGES` dans
   `src-tauri/src/i18n.rs`. `cargo test i18n` vérifie qu’il est complet.

## Textes du cœur (Rust)

Les messages que le cœur montre à l’utilisateur (erreurs surtout) s’écrivent en français dans le code, comme avant :
`AppError::new(format!("Le module « {id} » est introuvable."))`. Un texte montré hors d’une erreur (état d’une page,
notification) passe par `crate::i18n::tr(…)`. Un texte qui doit rester français à l’écriture (gardé sur le disque,
ou traduit plus loin) se marque par `crate::i18n::fr(…)` : il est relevé, mais pas traduit sur place.

- `src-tauri/locales/fr.json` : la liste de ces textes, relevée dans le code. Un `{}` sans nom devient `{0}`, `{1}`…
- `src-tauri/locales/<langue>.json` : pour chaque texte français, sa traduction, avec les mêmes valeurs entre
  accolades (leur place peut changer). `{{` et `}}` sont des accolades du texte.
- La traduction se fait au dernier moment : quand une erreur part vers l’interface ou une page (`AppError` sérialisée),
  ou par `tr`. Dans le cœur (journaux, tests), le message reste en français. Un message composé est reconnu à son
  gabarit ; une valeur qui est elle-même un message connu (une erreur imbriquée) est traduite aussi. Un texte absent
  d’une langue reste en français.
- Un texte gardé sur le disque (journal des automatisations, des webhooks, des relevés planifiés, des fonctions,
  résultat d’un test de client, avis d’une réunion) est écrit en français et traduit à la lecture : `translate` sur
  le texte, ou `translate_fields(valeur, &["label", "message", …])` sur une réponse entière. Un résumé « A → B » se
  traduit côté par côté.
- Une erreur que l’interface doit reconnaître porte un code stable dans `detail.code` (par exemple `notASpace` pour
  `space.open`), jamais son texte. Le dernier test d’un client donne sa raison (`lastTest.reason`).
- La langue est celle de l’interface (`appearance.locale`) : lue au démarrage du cœur, changée par `settings.set`.

Après avoir ajouté ou changé un message dans le code :

1. `node scripts/rust-messages.mjs` : met `fr.json` à jour (`pnpm check` échoue tant qu’il ne l’est pas).
2. `node scripts/rust-messages.mjs --missing en` : les textes que l’anglais n’a pas encore ; les traduire dans
   `en.json`, puis de même pour `es`, `it`, `de`.
3. `cargo test i18n` : chaque langue a exactement les textes de `fr.json`, avec les mêmes valeurs.

Ne sont pas relevés, et restent en français : les journaux (`log::…`, `eprintln!`), les messages des tests, les
consignes écrites pour l’agent (prompts), le `detail` technique d’une erreur.

La langue apparaît alors dans Réglages › Apparence et dans la palette de commandes (« Langue : … »). Son nom vient de
socle-ui (`SOCLE_LOCALES[].label`).

## Ajouter un thème

### Un thème à soi (sans code)

Réglages › Apparence et menu › Thèmes › Créer un thème. L’éditeur part du thème en cours, montre un aperçu clair et
sombre, et refuse un thème illisible (contrastes). Enregistrer écrit un fichier JSON dans le dossier des thèmes
(`<données d’Alfred>/themes/<nom>.json`). « Afficher le dossier des thèmes » l’ouvre.

- Partager un thème : Exporter, puis Importer sur l’autre poste. Ou copier le fichier dans le dossier.
- Un fichier modifié à la main est relu à l’ouverture des réglages. Les valeurs invalides sont ignorées et signalées
  (« valeurs ignorées »).
- Un thème de l’utilisateur ne peut pas porter le nom d’un thème prêt.

### Un thème demandé à l’agent

L’utilisateur le demande en mots (« un thème bleu nuit, bien arrondi ») : l’agent suit `alfred guide theme`
(`docs/espace/marches/theme.md`, détail dans `docs/espace/guides/theme.md`, déposés dans l’espace sous `docs/alfred/`).
Sa commande : `alfred theme list|read|check|save|use` (`save` avec `use` l’active ; `use` prend aussi `textScale`
et `accent`). Le cœur les passe à l’interface (`agent:theme`, `src/shell/agentThemes.ts`) :
elle seule lit un thème (`parseTheme`) et en calcule les contrastes. Un thème de l’agent passe les règles de l’éditeur
(`themeEditorIssues`), plus deux : clair et sombre complets (les 15 couleurs d’un thème prêt, en hexadécimal), et
chaque texte à 4,5:1 sur chaque fond où il se pose. Un refus nomme la paire et son rapport ; rien n’est écrit.
Activé, le thème passe par le store de l’apparence : l’écran change tout de suite, les autres fenêtres suivent, et la
réponse donne le thème d’avant (`undo`).

### Un thème prêt pour tout le monde

Les thèmes prêts viennent de socle-ui (`SOCLE_THEMES`). Pour en ajouter un : l’ajouter dans socle-ui, publier, monter
`SOCLE_UI_REF`. Son nom traduit vient de socle-ui (`themePresetNames` de ses messages) : Alfred le montre par
`themeDisplayName(theme, socleMessages(locale))` dans Réglages › Apparence, la liste des thèmes, l’éditeur et la palette
(« Thème : … »). Un thème de l’utilisateur garde son `label`.

## Ce qui reste en français

Tous les écrans d’Alfred passent par `useT()`, et les textes du cœur Rust par `src-tauri/locales/`. Ce qui reste en
français est listé ci-dessous.

### Écrans traduits

- Coquille : menu de gauche, barre du haut, pages et sections, conversations, état « aucun agent », fenêtres de page.
- Palette de commandes, raccourcis clavier.
- Réglages : tous les onglets (Général, Apparence et menu, Agent, Modèles d’IA, Mémoire, Voix, Raccourcis, Accès).
- Accueil et premier lancement (les cinq étapes et l’écran « Quel espace ouvrir ? »).
- Panneau de l’agent : fil, saisie, tâches, choix du harnais, conversations archivées.
- Activité (Suivi, Historique), automatisations, tâches de fond, relevés planifiés, webhooks, états.
- Modules et marketplaces, compétences, clients et leurs instances, configuration d’un module, mises à jour, partage
  d’équipe, coffre des secrets.
- Moniteur de performance.
- Textes du cœur Rust montrés à l’utilisateur : messages d’erreur (`AppError`), erreurs des tâches de fond et des tests
  de relevés, libellés d’état des modules, messages d’attente du menu, clients, coffre, OAuth, fichiers de modèles,
  marketplaces, automatisations, voix, réunions (1 351 textes).
- Dates et nombres de toute l’application : ils suivent la langue choisie.

### Encore en français

- Les données de l’espace : noms des modules, des pages et des sections, pages de réglages d’un module
  (« Préférences du suivi »). Elles appartiennent à l’espace, pas à Alfred.
- Les noms par défaut d’Alfred sont traduits à l’affichage (« Réunion du … », « Import … ») ; un nom changé par
  l’utilisateur ne l’est pas.
- Un ancien test de client, gardé avant l’ajout de sa raison, n’est reconnu que par son code HTTP (401, 403, 404,
  405) ; sinon la configuration montre un échec générique. Le test suivant donne la raison.
- La liste insérée dans « « {} » demande … » (accès demandés par une page) n’est traduite qu’en partie : les noms des
  éléments restent ceux de l’espace.
- Voix : les noms propres des modèles et des voix (Parakeet, Whisper, Kokoro, voix du système) ; le texte de
  l’enregistrement de la voix d’Alfred (`ALFRED_REFERENCE_TEXT`), qui doit rester celui de l’enregistrement. La phrase
  d’essai, elle, est dans chaque langue.
- Messages pour les auteurs de pages et de fonctions (`frameBridge.ts`, SDK) : ce sont des messages pour les
  développeurs. Les messages du transport vus par l’utilisateur (cœur injoignable, fenêtre de page hors de
  l’application) et les libellés TLS de `git_network.rs` sont traduits.
- Volontairement en français : journaux techniques, messages pour les développeurs, textes envoyés à l’agent
  (`agent_*.rs`, `design_lint.rs`, `page_review`, `page_brief`, `docs.rs`, consignes de `skills.rs`, délégation, mode
  code), `detail` technique d’une erreur.
