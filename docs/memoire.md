# Mémoire d’Alfred

Alfred garde, d’office (AP-131), une trace de ce que fait l’utilisateur dans l’application : réunions, comptes rendus,
documents lus, notes. Tout est rangé dans un dossier de fichiers Markdown à lui ; les index se reconstruisent à partir
de ces fichiers. Le code est dans `src-tauri/src/memory/` ; l’écran dans Réglages › Mémoire
(`src/features/memory/MemorySettings.tsx`) et l’étape « Mémoire » de l’accueil (`src/shell/welcome/MemoryStep.tsx`).

## Activation

La mémoire est activée pour tout le monde, modules et agents ajoutés plus tard compris (AP-131, demande d’Alexandre du
2026-12-24).

| Ce que veut l’utilisateur | `general` | `enabled` | Modules |
| --- | --- | --- | --- |
| Mémoire partout (défaut) | allumé ou absent | vrai | tous « comme partout » |
| Partout sauf certains modules | allumé ou absent | vrai | ces modules sur « jamais » |
| Quelques modules seulement (accueil) | allumé ou absent | faux | ces modules sur « toujours » |
| Pas de mémoire du tout | éteint | peu importe | peu importe |

Règle de résolution (`settings.rs`, `Settings::active`) : la pause et l’interrupteur général (`general`) coupent tout ;
sinon le réglage du module gagne s’il est « toujours » ou « jamais » ; sinon la valeur commune (`enabled`), celle d’un
module sans réglage, installé plus tard compris. L’agent est une source réglable comme un module (`agent`). Un module
secret n’est jamais noté, quel que soit le réglage : `memory::record` le refuse. Les réglages sont rangés dans la base
d’Alfred (`memory.settings`) ; illisibles, la mémoire reste coupée et le journal le dit. `memory.overview` rend `general`
et, par source, `noted` et `secret`.

### Reprise des installations existantes

`settings::upgraded` s’applique dès la lecture, et `settings::upgrade` l’écrit une fois au démarrage (`revision`). Une
coupure faite ensuite reste coupée après un redémarrage.

| Réglages d’avant | Après |
| --- | --- |
| Aucun réglage écrit | activée partout, avec le message |
| Des sources en « toujours », `enabled: false` | elle marchait : la valeur commune passe à activée, avec le message |
| `enabled: true` | rien ne change, pas de message |
| Pause, module en « jamais » | respectés |
| `general: false` | reste coupée ; la rallumer note tout |
| `enabled: false`, sans source en « toujours » ni `general` | reste coupée, sans message : une coupure et un simple choix de dossier s’y ressemblent |

« Seulement certains modules », choisi à l’accueil d’avant, s’écrivait comme la deuxième ligne : ce choix devient donc
« partout », et le message le dit.

### Le message

Une notification qui reste jusqu’à sa fermeture, une seule fois (`announced`, `src/features/memory/announce.ts`) : ce qui
est noté, le dossier, où couper, avec « Régler la mémoire ». Le cœur la demande (`memory:announce`) à chaque passage de sa
boucle tant qu’aucune fenêtre ne l’a montrée. L’étape « Mémoire » de l’accueil et un premier réglage en tiennent lieu.

### Mémoire coupée : « retiens que… »

L’agent reçoit avec le message une consigne : la mémoire est coupée, ce n’est donc pas noté, voici où l’activer. Ses
outils `memory_note` et `memory_fact` rendent `saved: false`, la raison et un `hint`. Même contenu pour Claude Code, Codex
et OpenCode (`agents/tests_souvenirs.rs`).

### Ce que ça coûte

- Au démarrage : rien avant 45 s. Une mémoire vide ne crée pas son dossier et ne charge aucun modèle.
- Aucun téléchargement. Les vecteurs viennent d’un modèle local, seulement s’il est déjà installé.
- Aucun modèle en ligne, ni pour ranger ni pour les vecteurs, avant que l’utilisateur en choisisse un (`online`) : choix du
  modèle de la mémoire, ou du service de `_memoire`. Une mémoire qui marchait déjà avant la reprise garde les siens.
- Les agents reçoivent une courte consigne et les souvenirs, 4 000 caractères au plus, une fois par session.
- Mesuré le 2026-12-24 sur un Mac, version non optimisée, 2 000 notes inventées sur 90 jours, sans vecteurs
  (`memory::tests::what_memory_costs`) :

| Travail | Durée |
| --- | --- |
| Premier passage, mémoire vide | moins de 0,1 ms |
| Premier index des 2 000 notes | 371 ms |
| Passage sans rien de nouveau | 78 ms |
| Synthèses de 90 jours, sans modèle | 161 ms |
| Une note de plus | 186 ms |
| Une recherche | 17 ms |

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
- un module secret et des données d’exemple ne notent rien, par aucun de ces chemins ; les anciens échanges d’un modèle
  réservé aux modules secrets restent dehors aussi (`conversations/archives.rs`) ;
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

Le dossier d’office est `Documents/Alfred/Memoire`. Il se crée à la première note, pas avant. Si iCloud ou OneDrive
synchronise `Documents`, il synchronise aussi la mémoire ; le dossier se change dans Réglages › Mémoire › Avancé.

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
  « Automatique » (le modèle de langage d’Alfred) ou « Mon propre service » (adresse, modèle, clé au trousseau). Tant que
  l’utilisateur n’a rien choisi ici, aucun modèle ne sert.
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
| `memory.update` | `general`, `enabled`, `paused`, `announced`, `folder`, `rawDays`, ou `module` + `noted`, `mode` ou `files` |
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
