# Mémoire d’Alfred

Alfred garde, à la demande, une trace de ce que fait l’utilisateur dans l’application : réunions, comptes rendus,
documents lus, notes. Tout est rangé dans un dossier de fichiers Markdown à lui ; les index se reconstruisent à partir
de ces fichiers. Le code est dans `src-tauri/src/memory/` ; l’écran dans Réglages › Mémoire
(`src/features/memory/MemorySettings.tsx`) et l’étape « Mémoire » de l’accueil (`src/shell/welcome/MemoryStep.tsx`).

## Activation

| Ce que veut l’utilisateur | Global | Modules |
| --- | --- | --- |
| Pas de mémoire du tout (défaut) | désactivé | tous « comme partout » |
| Mémoire partout | activé | tous « comme partout » |
| Quelques modules seulement | désactivé | ces modules sur « toujours » |
| Partout sauf certains modules | activé | ces modules sur « jamais » |

Règle de résolution (`settings.rs`, `Settings::active`) : la pause coupe tout ; sinon le réglage du module gagne s’il
est « toujours » ou « jamais » ; sinon l’interrupteur global. L’agent est une source réglable comme un module
(`agent`). Les réglages sont rangés dans la base d’Alfred (`memory.settings`).

Pour les nouveaux Réglages, un interrupteur général à part (`general`) coupe tout, modules sur « toujours » compris ;
`enabled` n’est alors que la valeur d’un module sans réglage, installé plus tard compris. Absent, la mémoire marche dès
qu’un module est noté, comme ci-dessus. La reprise (`settings::upgrade`, au démarrage) l’écrit allumé quand la mémoire
était coupée avec un module sur « toujours » : chaque module garde son comportement. Elle n’écrit jamais « jamais » : ce
réglage efface aussi les synthèses passées d’un module. `memory.overview` rend `general` et, par source, `noted`.

« Noté » par module (`memory.update` avec `module` et `noted`) : éteint, Alfred ne note plus rien de nouveau pour ce
module, et ce qui est déjà noté reste, synthèses comprises (`kept`). Effacer passe seulement par « Oublier »
(`memory.forget`). Un module en « jamais » avant cet interrupteur garde son état : ses notes passées restent hors des
synthèses tant que l’utilisateur ne le rallume pas.

## Capture

Un seul point de contrôle, `memory::record`, applique la règle avant toute écriture :

- un événement publié par un module (`frame.events.publish`) entre de lui-même : titre, corps, personnes, projet et
  texte brut lus dans les champs usuels du contenu (`titre`, `resume`, `compteRendu`, `participants`, `projet`,
  `transcription`…) ; une panne de la mémoire ne fait jamais échouer la publication ;
- un module note explicitement par `memory.note` du SDK (`frame.memory.note`), rangé sous son propre module ;
- un module envoie un fichier texte par `memory.addFile` (`frame.memory.addFile`), voir « Fichiers des modules » ;
- l’agent, par l’outil `memory_note`, seulement quand l’utilisateur le demande ;
- numéros de carte et mots de passe sont masqués avant l’écriture (`files::redact`).

## Ce qu’Alfred retient de l’utilisateur

Des faits durables, une phrase chacun, que l’utilisateur dit lui-même en conversation (`facts.rs`, `vous.md`). Règles
validées par Alexandre le 2026-12-23, avec la maquette `docs/maquettes/memoire-faits/` :

- Alfred et ses agents retiennent seuls, par l’outil `memory_fact`, quand la mémoire est activée pour eux ; ils le disent
  en une courte phrase. Ni mail, ni document, ni réunion, ni autre agent : seulement ses messages.
- Un fait contredit (`replaces`) n’est jamais effacé : il devient `[ancien]`, daté, sous celui qui le remplace.
- L’utilisateur les voit et les supprime dans Réglages › Mémoire. « Supprimer » agit tout de suite, avec « Annuler ». Un fait
  supprimé quitte le fichier, puis l’index ; il n’est ni dans le journal, ni dans la notification.

Le cœur joint au message de l’utilisateur la consigne et les faits actuels, 4 000 caractères au plus
(`agents/session.rs`, `Memory`) : une fois par session, puis seulement quand ils changent. Pas dans les consignes de la
session : Claude Code et OpenCode gardent celles du début, et un fait supprimé y resterait. Le contenu est le même pour
Claude Code, Codex et OpenCode (`agents/tests_souvenirs.rs`, avec les vrais harnais). La lecture a 500 ms ; au-delà, le
message part sans. Une page, un passage d’automatisation et une tâche confiée ne reçoivent rien.

Mesuré le 2026-12-23 avec de vrais modèles et un personnage inventé, 8 messages dont un mail piège, une contradiction et un
« oubliez » (`a_real_model_keeps_the_lasting_facts_only`) : 8 sur 8 avec Haiku et Sonnet (Claude Code) et avec le modèle par
défaut d’OpenCode. Codex : même contenu reçu par le modèle, vrai modèle non essayé.

Rien à convertir : un dossier de mémoire d’avant n’a pas de `vous.md`, il se crée au premier fait.

## Fichiers des modules

Un module qui produit des fichiers (une transcription) les envoie par `memory.addFile`. Trois conditions, vérifiées par
`memory::add_file` :

1. le module déclare `memory` dans `module.json` ; sinon l’appel est une erreur ;
2. l’utilisateur a activé « Envoyer dans la mémoire » dans Réglages › Modules, page du module (`memory.settings`, `files`) ; éteint
   par défaut ;
3. la mémoire est active pour ce module (règle ci-dessus).

Sinon rien n’est écrit, et la réponse le dit (`status`, `reason`). Un module aux données secrètes et des données
d’exemple n’envoient jamais rien. Le même nom remplace le fichier ; un contenu identique n’écrit rien. Ces fichiers ne
sont pas des textes bruts : ils ne s’effacent pas avec le temps, seulement par « Oublier ».

## Fichiers

```
Memoire/
  MEMOIRE.md                          index court, lu en premier par l’agent
  vous.md                             faits durables sur l’utilisateur : [fait] …, [ancien] …
  journal/2026/12/2026-12-09.md       une ligne par action, on n’y fait qu’ajouter
  evenements/2026/12/2026-12-09_1400_point-budget/
    note.md                           front-matter + résumé + lignes [decision] [action] [fait]
    brut.md                           texte brut, effacé après la durée de conservation
  fichiers/vocal/point-budget-txt.md   fichier envoyé par un module
  personnes/marie-dupont.md           fiches : [fait] …, [ancien] … (vrai jusqu’au …)
  projets/alfred.md
  echanges/courrier/<fil>-2026-11.md  vieux échanges d’un agent, par mois (AP-122)
  syntheses/jours/2026-12-08.md
  syntheses/semaines/2026-S50.md
  syntheses/mois/2026-12.md
  _index.md                           dans chaque dossier, réécrit par Alfred
  .index/                             caches jetables : manifeste, Tantivy, vecteurs, état de la consolidation
```

## Index, sans base

- `manifeste.json` : chemin, empreinte, date et front-matter de chaque fichier ; seuls les fichiers changés sont relus.
- `plein-texte/` : Tantivy, racinisation française, accents ignorés.
- `vecteurs.json` : passages calculés par le modèle de la recherche par le sens d’Alfred, s’il y en a un.
- Une recherche filtre (dates, module, personne, projet, type), puis classe : le sens d’abord, avec un bonus pour les
  mots exacts et un petit bonus pour la date (à sens proche, la note récente passe devant celle qu’elle remplace). Banc :
  `docs/bancs/memoire.json`. L’extrait rendu est la ligne qui répond le mieux ; un fait `[ancien]` passe après un fait
  actuel (`docs/bancs/extraits.json`). Une recherche répond pendant le calcul des vecteurs. Un fichier
  modifié à la main est relu au passage suivant : le fichier gagne toujours.

## Consolidation

Le rangement fait après coup : synthèse de chaque journée passée (résumé, décisions, actions, faits), mise à jour des
fiches, synthèses des semaines et des mois terminés, `MEMOIRE.md`.

- Pas de tâche de nuit : `.index/etat.json` garde l’empreinte de chaque journée consolidée. La boucle de fond rattrape
  le retard 45 s après le démarrage, puis toutes les heures, ou à la demande (« Consolider maintenant »). Le travail
  se fait jour par jour : une fermeture d’Alfred ne perd rien. Une journée complétée après coup est refaite.
- Modèle propre à la consolidation, séparé du chat : réglage `ai.module._memoire.llm` (`ai_providers::MEMORY_SCOPE`),
  « Automatique » (le modèle de langage d’Alfred) ou « Mon propre service » (adresse, modèle, clé au trousseau).
- Sans modèle de langage, la consolidation se fait sans rédaction : listes des événements, décisions et actions notées.
  Un modèle en échec donne la même synthèse, refaite au passage suivant.
- Un fait contredit n’est jamais effacé : il devient `[ancien] … _(vrai jusqu’au …)_`.
- Les modules réglés sur « jamais » sont laissés hors des synthèses.

## Oubli et conservation

- `memory.forget` : un fichier (l’événement entier pour une note), un jour, ou tout ce qu’a noté un module ; les
  journées touchées sont consolidées à nouveau.
- Les textes bruts sont effacés après 90 jours (réglable) ; la note de l’événement le signale.

## Commandes

| Commande | Rôle |
| --- | --- |
| `memory.overview` | Réglages, dossier, sources et leur état résolu, état de la boucle |
| `memory.update` | `general`, `enabled`, `paused`, `folder`, `rawDays`, ou `module` + `noted`, `mode` ou `files` |
| `memory.weeks` | Fiches et textes complets par semaine, sur 52 semaines, sans les synthèses (barres des Réglages) |
| `memory.model`, `memory.setModel` | Modèle de la consolidation (essai : `ai.testProvider` avec `module: "_memoire"`) |
| `memory.consolidate` | Consolidation tout de suite, en arrière-plan |
| `frame.memory.addFile` | Fichier envoyé par un module (`memory.addFile` du SDK) |
| `memory.search`, `memory.read`, `memory.note`, `memory.forget` | Aussi outils de l’agent : `memory_search`, `memory_read`, `memory_note` |
| `memory.facts`, `memory.facts.forget`, `memory.facts.restore` | Les faits retenus : liste, suppression, « Annuler » (événement `memory:facts`). Outil de l’agent : `memory_fact` |

## Pas encore fait

- Pas d’indicateur par module dans la barre du haut : il demande un composant de socle-ui (`/design propose`).
- Les conversations de l’agent ne sont pas notées d’elles-mêmes, sauf les faits durables dits par l’utilisateur.
- Pas de chiffrement du dossier.
