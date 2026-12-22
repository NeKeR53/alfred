# Règles métier d’un agent par-dessus un skill générique

Analyse du 2026-12-21. Aucun code n’est changé. Le code cité est celui de `main` à `64aa0fc`.

## Le besoin

Un skill reste générique. Exemple : `atls` sait lire et changer un ticket Jira, mais il ne sait pas comment Alexandre
gère ses tickets. Alexandre veut écrire sa façon de faire **au niveau de l’agent**, sans toucher au skill :

- « Je formate mes tickets ainsi. »
- « Un ticket fini passe à l’état *Done*, avec un commentaire qui résume le travail. »

Son idée : l’agent écrit et garde ses propres scripts. Chaque script enveloppe le skill avec ces règles. L’agent note
que, pour telle action, il appelle son script et pas le skill.

## 1. Ce qui existe

### La fiche et ses consignes

- La fiche est rangée dans l’espace : `agents/<id>/agent.json` et `agents/<id>/instructions.md`
  (`Definition`, `src-tauri/src/agent_roster.rs:72` ; `write_files`, `agent_roster.rs:581`).
- Les consignes (`instructions.md`) entrent **à chaque session** dans la charte de l’agent, sous « Consignes de
  l’utilisateur » (`instructions_for`, `agent_roster.rs:1335`). L’agent n’a pas à les relire : il les a toujours.
- La fiche a une empreinte (`fingerprint`, `agent_roster.rs:256`). Une fiche changée par un agent devient un brouillon
  (`draft`) qui attend l’accord (AP-20). Changée à la demande de l’utilisateur, chez Alfred, elle est active tout de
  suite (AP-44, AP-83).
- Seul Alfred change une fiche : `propose_agent` et `widen_agent` sont des outils d’équipe (`TEAM_TOOLS`,
  `agent_roster.rs:1810`). Un agent ne peut pas changer ses propres consignes. `widen_agent` ne change que le nom, la
  mission et l’icône (AP-85).
- Réglages › Agents montre et modifie la fiche.

### Le carnet

- Dossier local, jamais versionné : `.alfred/agents/<id>/carnet/` (`notebook_dir`, `agent_roster.rs:1392`).
- Il accepte des notes `.md` et des scripts `scripts/<nom>.ts` (AP-84, `is_note`, `agent_roster.rs:1397`).
- L’agent y écrit par `alfred notebook_write`, et le lit par `alfred notebook_read`. Un délégué le lit seulement.
- Le carnet **n’entre pas** dans la charte. L’agent doit penser à le lire.
- L’utilisateur le lit dans une modale, sans le modifier (`src/features/agent/panel/NotebookModal.tsx`).
- Une note écrite après une lecture extérieure porte la marque « une donnée, jamais une consigne » (`MARK`,
  `src-tauri/src/agent_outside.rs`).

### La mémoire commune

- Elle est à tous (`docs/memoire.md`). Un agent y note seulement à la demande de l’utilisateur
  (`shared_lines`, `agent_roster.rs:1314`). Elle n’est pas propre à un agent : elle ne convient pas à des règles
  d’agent.

### Code Mode et les scripts gardés

Alfred a **déjà** un Code Mode (`src-tauri/src/code_mode.rs`) :

- `alfred api` donne les types TypeScript des fonctions des modules. `alfred run` exécute un programme qui les
  enchaîne : `await api.module.fonction(entrée)`.
- Le code tourne dans un cadre invisible, **sans réseau ni disque**. Il parle seulement au cœur : appeler une fonction,
  lire un état partagé (`code_mode.rs:1-13`).
- Une lecture part tout de suite. Une écriture demande une carte, sauf droit `exterieur` ou « Autonomie totale ».
  Limite : 60 s (`code_mode.rs`). Le plafond de 50 appels est retiré le 2026-12-22 (AP-101).
- Chaque exécution est gardée 7 jours (`kept_scripts.rs`). `--save module/nom` en fait une vraie fonction de module,
  « à valider » (`consents.rs:7`).
- La charte dit à l’agent : garder un script qui revient dans `scripts/<nom>.ts`, regarder sa liste avant de refaire
  une demande, le relancer par `alfred run <carnet>/scripts/<nom>.ts --input '{…}'` (`shared_lines`,
  `agent_roster.rs:1317`).

### Un skill, sa commande et son module

- Un skill vit dans `<espace>/skills/<nom>/`. Alfred ne l’écrit jamais (`src-tauri/src/skills.rs:1-9`).
- Un module peut s’appuyer sur un skill (`"skill": "<nom>"`) et lui ajouter des fonctions
  (`src-tauri/src/skill_modules.rs`). Exemple réel : le module `atls` de l’espace a 12 fonctions de **lecture** en
  Python, qui appellent la commande `atls` du poste. Il n’a aucune fonction d’écriture.
- Un agent lance la commande d’un skill de sa fiche **dans son shell**, seule dans la ligne, hors du bac à sable
  (AP-59, AP-67 ; `src-tauri/src/harness_commands.rs`). Un script écrit par l’agent, ou une commande enchaînée, suit
  le mode de la conversation (`docs/audit-agents.md`, section 6).
- Après une lecture extérieure, le cœur refuse un envoi par la commande d’un skill que l’ordre ne demande pas (AP-86).

### Ce qui manque pour le besoin

| Manque | Effet |
| --- | --- |
| Un script de Code Mode **ne peut pas lancer une commande de skill** (`atls`) : pas de disque, pas de processus. | Le script enveloppe de l’exemple (« passer un ticket à *Done* ») est impossible aujourd’hui. Il ne peut appeler que des fonctions de module. |
| Le module `atls` n’offre aucune écriture. | Même par une fonction, la transition d’un ticket n’existe pas. |
| Le carnet n’est pas dans la charte. | L’agent peut oublier son script et appeler `atls` en direct. Rien ne l’en empêche. |
| Un agent ne peut pas changer ses consignes. | Quand Alexandre dit une règle dans le fil de l’agent, l’agent ne peut que l’écrire dans son carnet. |

## 2. Ce que « code mode » veut dire ailleurs

- **Cloudflare Code Mode** (septembre 2025, <https://blog.cloudflare.com/code-mode/>). Les outils MCP deviennent une
  API TypeScript. Le modèle écrit du code qui appelle cette API. Le code tourne dans un isolat V8 sans réseau. Il
  joint les services par des liaisons (*bindings*) ; les secrets restent hors du code. Raison : un modèle écrit mieux
  du code qu’il n’enchaîne des appels d’outils.
- **Anthropic, *Code execution with MCP*** (novembre 2025,
  <https://www.anthropic.com/engineering/code-execution-with-mcp>). Chaque outil MCP devient un fichier de code
  (`servers/<serveur>/<outil>.ts`). L’agent lit seulement ce dont il a besoin. Les données intermédiaires restent dans
  le bac à sable. L’agent **garde le code qui marche** dans un dossier `skills/`, avec un `SKILL.md`, et le réutilise.

Ce qui s’applique ici :

- Alfred a déjà la partie Cloudflare : `alfred api`, `alfred run`, un cadre isolé, des appels passés par le cœur.
- Alfred a déjà la partie « garder le code qui marche » : `scripts/<nom>.ts` et `--save`.
- Il manque la liaison vers les **commandes de skill**. Chez Cloudflare, tout passe par une liaison du cœur, jamais par
  un processus lancé du code. Il faut faire pareil : le cœur lance la commande, pas le script.
- Une règle métier n’est pas du code. Chez Anthropic, le code gardé a un `SKILL.md` qui dit quand s’en servir. Ici, ce
  rôle revient aux consignes de l’agent.

## 3. Les options

### (a) Règles écrites seulement (consignes ou carnet)

L’agent garde la règle en prose et appelle le skill en direct, en suivant la règle.

- **Créer, mettre à jour.** Dans le carnet : l’agent écrit `regles/jira.md` par `notebook_write`, tout de suite. Dans
  les consignes : il faut Alfred (`propose_agent` avec `instructions`), ou Alexandre dans Réglages › Agents.
- **Visible, modifiable.** Consignes : visibles et modifiables dans Réglages › Agents, versionnées avec l’espace.
  Carnet : visible en lecture seule, local au poste.
- **Trois harnais.** Pareil partout : c’est du texte dans la charte.
- **Fragile.** Le modèle applique la règle « de tête » à chaque fois. Il peut oublier un champ ou le bon état. Une
  règle dans le carnet est oubliée plus souvent : l’agent doit d’abord le lire.

### (b) Scripts enveloppes dans le carnet

L’agent écrit `scripts/jira-fini.ts`. Le script applique la règle, puis appelle le skill. La charte lui dit de
préférer ses scripts.

- **Créer, mettre à jour.** L’agent essaie par `alfred run`, puis garde le script qui a marché (déjà permis, AP-84).
- **Visible, modifiable.** Lecture seule dans la modale du carnet. Seul l’agent le change.
- **Trois harnais.** `alfred run` passe par le cœur : pareil partout.
- **Bloquant aujourd’hui.** Le script ne peut pas lancer `atls`. Il ne marche que si un module expose la fonction.
  Pour `atls`, aucune écriture n’existe.
- **Fragile.** Le modèle doit penser à regarder sa liste. Rien ne l’empêche d’appeler `atls` en direct.

Variante (b′) : un script shell (`scripts/jira-fini.sh`) qui appelle `atls`. Rejetée. Le carnet refuse tout sauf
`.ts`. Un script écrit par l’agent suit le mode, sans les gardes d’une commande de skill. Le cœur ne voit pas ce qu’il
lance (AP-86, « ce que fait un programme une fois lancé »). Les trois shells (zsh, PowerShell, cmd) diffèrent.

### (c) Vrai Code Mode des skills : une liaison du cœur vers la commande du skill

On ajoute à Code Mode une liaison vers les commandes des skills de la fiche, par exemple
`await api.skills.atls(["jira", "issue", "transition", cle, "Done"])`. Le script ne lance rien lui-même. Le cœur reçoit
la demande, vérifie, puis lance la commande. Les règles métier vivent dans un script du carnet qui appelle cette
liaison. Les consignes portent l’index : « pour finir un ticket, `scripts/jira-fini.ts` ».

- **Créer, mettre à jour.** L’agent écrit le script, l’essaie, le garde. Il ajoute la ligne d’index à ses consignes
  (voir étape 2 du plan).
- **Visible, modifiable.** Script dans le carnet, index dans les consignes, chaque appel au Journal (comme tout appel
  de Code Mode).
- **Trois harnais.** La liaison passe par le cœur : même chemin pour Claude Code, Codex et OpenCode, sous macOS et
  Windows. Elle évite aussi les guillemets et les shells : la commande part en tableau d’arguments, sans shell.
- **Gardes.** Les mêmes qu’une commande de skill dans le shell : skill de la fiche seulement (`Granted`), refus
  d’AP-86 après une lecture, accord avant une écriture (`Outside`). Ce que la commande lit ou écrit, le cœur ne le
  sait pas : toute commande compte comme une écriture, sauf déclaration contraire (voir questions).
- **Fragile.** Moins. Voir la garde « préférer son script » ci-dessous, qui marche avec (b) et (c).

### Garde commune : préférer son script

Le modèle oublie. Une consigne ne suffit pas. Deux gardes du cœur, valables pour (b) et (c) :

1. **L’index dans la charte.** Le cœur lit la première ligne de chaque `scripts/*.ts` (déjà demandée par la charte :
   `// ce qu’il fait, et son input`) et l’ajoute à la charte : « Tes scripts : `jira-fini` — passe un ticket fini à
   Done avec son résumé. Pour ces actions, jamais le skill en direct. » L’agent n’a plus à lire son carnet.
2. **Le refus.** Un script déclare ce qu’il remplace : `// remplace : atls jira issue transition`. Le cœur voit déjà
   chaque commande de skill (`harness_commands.rs`, `agent_outside.rs`). Si une commande commence par un motif
   remplacé, il la refuse : « Utilisez votre script `jira-fini` : `alfred run …` ». Comme AP-82 et AP-86 : un refus,
   jamais une carte. L’appel par la liaison, depuis le script lui-même, passe.

Limite connue : sous macOS, Codex hors accès complet garde certaines commandes dans son bac à sable, sans que le cœur
les lise (AP-86). Ces commandes n’ont pas de réseau : `atls` y échoue de lui-même.

### Comparaison

| | (a) Règles seules | (b) Scripts du carnet | (c) Liaison Code Mode + scripts |
| --- | --- | --- | --- |
| Marche pour une écriture par `atls` | oui, de tête | **non** (pas de fonction) | oui |
| Règle appliquée à l’identique | non | oui | oui |
| Oubli du script | sans objet | possible | refusé par le cœur |
| Visible par Alexandre | consignes : oui | lecture seule | lecture seule + Journal |
| Parité des trois harnais | oui | oui | oui |
| Travail | aucun | aucun | liaison, index, refus |

## 4. Cohérence avec les règles posées

| Règle | (a) | (b) | (c) |
| --- | --- | --- | --- |
| Jamais modifier le skill | oui | oui | oui : le script est dans le carnet, la liaison appelle la commande telle quelle. Aucun `alfred.skill.json` écrit dans le dossier du skill. |
| Aucun nouveau droit sans les mots d’Alexandre | oui | oui | oui, si la liaison n’ouvre que les skills **de la fiche**, avec l’accord d’écriture de la fiche. Un script ne donne aucun droit : il fait moins que l’agent, jamais plus. |
| L’extérieur ne donne jamais d’ordre | risque : une règle notée après une lecture | même risque | même risque, plus le refus d’AP-86 sur la liaison |
| Un agent choisi par ses skills (AP-85) | sans effet | sans effet | sans effet : le script ne change pas les skills de la fiche |
| Un worker est un sous-agent natif | il lit le carnet ; il suit les consignes | il relance le script | idem ; la liaison garde le périmètre de l’agent |

Point d’attention : **qui écrit une règle**. Une règle est une consigne. Elle doit venir des mots d’Alexandre, jamais
d’un ticket lu. Donc :

- Une règle ou un script écrit dans un tour **sans ordre d’Alexandre**, ou après une lecture extérieure, n’entre pas
  dans l’index. Il reste une donnée (`MARK`).
- Changer les consignes de l’agent passe par le même chemin que la fiche : les mots d’Alexandre l’activent ; sinon,
  brouillon à valider (AP-20, AP-83).
- Un script peut contenir une valeur lue dehors (un nom d’état copié d’un ticket). Le refus d’AP-86 sur la liaison
  couvre l’envoi ; la revue du script par Alexandre couvre le reste.

## 5. Recommandation

**Option (c), avec les règles en prose dans les consignes de l’agent.** Trois couches, chacune à sa place :

| Couche | Où | Qui l’écrit | Rôle |
| --- | --- | --- | --- |
| Règle métier, en clair | `agents/<id>/instructions.md`, section « Ma façon de faire » | l’agent, sur les mots d’Alexandre | ce qu’Alexandre veut ; toujours dans la charte |
| Script enveloppe | `carnet/scripts/<nom>.ts` | l’agent | applique la règle à l’identique |
| Liaison | `api.skills.<skill>(args)` dans Code Mode | le cœur | lance la commande du skill avec les gardes |

Pourquoi les règles dans les consignes, et pas dans le carnet : elles sont toujours dans la charte, versionnées,
visibles et modifiables dans Réglages › Agents, et une règle compte comme une consigne de l’utilisateur. Le carnet
reste pour les notes de travail et les scripts.

Ce que je ne recommande pas : (a) seule, trop fragile pour des écritures ; (b) seule, impossible pour un skill sans
fonction d’écriture ; un module par agent construit par Builder, trop lourd pour une règle d’une ligne.

## 6. Plan par étapes

Chaque étape se livre seule, avec ses tests, dans les trois harnais.

1. **Liaison Code Mode vers les commandes de skill.** `api.skills.<nom>(args, { stdin? })` dans `code_mode.rs`. Le
   cœur résout le programme du skill de la fiche, lance la commande sans shell, hors du fil principal
   (`spawn_blocking`), avec délai et sortie bornée. Gardes : skill de la fiche, AP-86, accord d’écriture de la fiche.
   Journal. Entrée au catalogue (`features.json`) et sort pour les agents (`agent_capabilities.rs`), selon `AGENTS.md`.
   Tests : un faux `atls` sous macOS et Windows ; une commande refusée après une lecture ; une écriture qui attend sa
   carte.
2. **Consignes changées par l’agent, sur les mots d’Alexandre.** Un outil d’agent, par exemple `alfred my_rules`,
   écrit la section « Ma façon de faire » de `instructions.md`, et rien d’autre de la fiche. Mots d’Alexandre dans le
   tour : actif tout de suite, avec avis, Journal et `--undo` (comme `widen_agent`). Sinon : brouillon à valider
   (AP-20). Après une lecture extérieure sans ordre : refusé (AP-86).
3. **Index des scripts dans la charte.** Le cœur lit l’en-tête de chaque `scripts/*.ts` (`// ce qu’il fait`,
   `// remplace : …`) et l’ajoute à la charte. Un script écrit hors d’un ordre d’Alexandre n’y entre pas.
4. **Refus « utilise ton script ».** Une commande de skill qui commence par un motif `remplace` est refusée, avec la
   commande `alfred run` à lancer. Tests dans les trois harnais, comme les tests `*_mail_piege` d’AP-86.
5. **Charte.** Une phrase dans `shared_lines` : quand Alexandre dit une façon de faire, l’écrire par `my_rules` ; si
   elle s’applique à une action répétée, écrire le script, l’essayer, le garder avec son en-tête.
6. **Essai réel.** Agent Jira avec `atls` : Alexandre dit sa règle, l’agent écrit la consigne et le script, puis
   « ce ticket est fini » passe par le script. Avec Claude Code, Codex et OpenCode, sous macOS. Windows : par la CI
   (`ci-windows-branche-temporaire`), puis sur le poste d’Alexandre.

### Ce qui demande une maquette

Rien de visuel ne se code sans maquette validée.

- Les étapes 1 à 5 n’ont pas d’interface nouvelle. La section « Ma façon de faire » s’affiche dans l’éditeur de
  consignes qui existe déjà.
- **Maquette à faire** si Alexandre veut voir ou modifier les scripts d’un agent ailleurs que dans la modale du
  carnet (liste des scripts, ce qu’ils remplacent, bouton « Modifier »). Aujourd’hui la modale est en lecture seule.
- **Maquette à faire** si l’avis « règle ajoutée » doit avoir une forme propre dans le fil de l’agent ou la pastille.

## 7. Questions pour Alexandre

1. Les règles vont-elles dans les consignes de l’agent (versionnées, partagées avec l’espace) ? Ou dans le carnet
   (local au poste, privé) ?
2. Quand vous dites une règle dans le fil de l’agent, l’agent l’active-t-il tout de suite, avec un avis ? Ou voulez-vous
   la valider d’abord ?
3. Une commande de skill lancée par un script compte-t-elle toujours comme une écriture (carte, sauf droit
   `exterieur`) ? Ou l’agent peut-il marquer une commande « lecture » dans l’en-tête du script ?
4. Le refus « utilisez votre script » vous convient-il ? Ou préférez-vous un simple rappel, sans refus ?
5. Voulez-vous modifier un script vous-même dans Alfred ? Si oui, il faut une maquette.

## 8. Réponses d’Alexandre et réalisation (AP-88)

Réponses du 2026-12-21 :

1. L’endroit est libre, mais Alfred **et** l’agent écrivent les règles. L’agent les garde lui-même.
2. Une règle d’Alexandre est active tout de suite, avec un avis et une annulation. Une règle tirée d’un contenu extérieur
   n’est jamais une règle.
3. Une écriture par un script suit les règles de la même commande lancée par l’agent. Aucune carte de plus.
4. Aucun refus « utilise ton script ». L’index des scripts et un rappel doux seulement.
5. Pas d’édition de script par Alexandre dans Alfred. Rien de visuel.

Ce qui change par rapport à la section 5 :

- Les règles vont dans `regles.md` du **carnet**, pas dans `instructions.md`. Raison : un agent qui écrit sa fiche
  change son empreinte, et la fiche repasse à valider. Le carnet est déjà l’endroit de l’agent. Le cœur met `regles.md`
  dans la charte à chaque démarrage, et la modale du carnet le montre déjà. Seul `agent_rules` l’écrit.
- La garde « refus » (étape 4 du plan) est abandonnée. L’index des scripts reste, avec un rappel qui ne bloque rien.
- Le détail est dans `docs/agents-et-pastille.md`, AP-88.
