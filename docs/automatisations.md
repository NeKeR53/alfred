# Automatisations — décisions d’architecture

Décidé le 2026-11-25, sans questions à Alexandre (délégation). Chaque décision donne la raison. Code : `src-tauri/src/automations/` (cœur), `src/features/automations/AutomationsSettings.tsx` (page), `src/features/automations/agentRuns.ts` (passages agentiques), SDK : `automations.trigger`. Les actions (A-12 à A-17) ont été ajoutées le même jour, à la demande d’Alexandre.

## Ce qu’est une automatisation

Une automatisation exécute une **action** sans que l’utilisateur la lance lui-même. Elle a :

- un **nom** et un identifiant (tiré du nom) ;
- un **déclencheur** : planning cron, appel HTTP local, script, **un état qui change** (A-19), **en continu** (A-35), **une seule fois** (A-37) ou **selon l’agenda** (A-38) ;
- une **action**, parmi trois :
  - **déterministe** : une ou plusieurs étapes, dans l’ordre, chacune avec son entrée fixe et ses conditions : une fonction de n’importe quel module (avec son compte, `input.instance`), une capacité d’Alfred (A-22) ou une question (A-30) ;
  - **script** : une fonction de module ou un script gardé qui enchaîne les autres avec sa propre logique ;
  - l’action « agent » et l’étape agent sont **retirées** : un agent ne part que si le script le demande (`launch`, A-36) ;
- un état : **active**, **en pause**, ou **invalide** (fonction ou agent absent, planning illisible) ;
- un **historique** : chaque passage au Journal (type « Automatisation »).

## Décisions

### A-1. Un objet de l’utilisateur, à côté des planifications et webhooks des modules

Les planifications et webhooks déclarés par un module (`schedules.rs`, `webhooks.rs`) restent tels quels : ils font partie du module. L’automatisation est un objet **de l’utilisateur**, qui vise une fonction de n’importe quel module.

Raison : l’utilisateur veut faire tourner « ses » actions, pas modifier les modules ; un module installé depuis un marketplace est en lecture seule.

### A-2. Rangée dans la base d’Alfred, propre au poste

La définition, le secret et l’état vivent dans la base d’Alfred (table `automations`, par espace), jamais dans le dossier de l’espace.

Raisons :
- le dossier de l’espace est versionné par git et écrit par l’agent : le secret doit rester hors de sa portée (comme `webhook_secrets`) ;
- un espace partagé en équipe n’active rien chez un collègue : ce qui tourne sans personne se décide poste par poste.

Limite : une automatisation ne suit pas l’espace sur un autre ordinateur. Elle n’entre pas dans l’historique git (pas d’annulation par l’historique de l’espace).

### A-3. Créée = active, sans accord

Décision d’Alexandre du 2026-12-22 : « On ne valide pas une automatisation : si je l’ai demandé, c’est que je la veux. »
Elle remplace l’accord et l’empreinte d’avant, et prime sur tout « à valider » écrit plus bas dans ce fichier.

- Une automatisation enregistrée est active tout de suite, qu’elle vienne de la page, d’Alfred, de Builder, d’un agent,
  d’un délégué ou d’un passage, dans les trois modes d’autonomie.
- Une modification (action, déclencheur, code d’un script) prend effet tout de suite. Une automatisation que
  l’utilisateur a mise en pause reste en pause.
- Elle ne part pas seulement si elle est **en pause** ou **invalide**. Invalide : la raison est affichée ; elle part dès
  que la cause a disparu (par exemple, l’agent visé existe).
- « Exécuter maintenant » marche aussi en pause.
- L’agent ne lit pas le secret d’un webhook et ne supprime pas une automatisation de l’utilisateur.
- Une automatisation restée « à valider » avant ce changement est en pause : « Reprendre » la lance.

### A-4. Planning : cron à cinq champs, heure locale

- Format : `minute heure jour-du-mois mois jour-de-la-semaine` ; `*`, `n`, `a-b`, `*/pas`, `a-b/pas`, listes ; 0 et 7 = dimanche ; raccourcis `@hourly`, `@daily`, `@weekly`, `@monthly`, `@yearly`. Pas de noms (`MON`, `JAN`). Quand le jour du mois et le jour de la semaine sont tous deux restreints, l’un ou l’autre suffit (règle classique de cron).
- Résolution : la minute. La boucle se réveille toutes les 15 secondes ; une minute ne part qu’une fois.
- **Veille** : une heure passée pendant la veille part une fois au réveil (A-40).
- **Alfred fermé ou autre espace ouvert** : la minute est perdue. Le prochain passage est affiché.

Raison : cron est le format que l’on connaît et que l’agent écrit sans erreur. Alfred fermé, rien n’est rattrapé : un passage manqué rejoué plus tard peut doubler une action (envoi, paiement). Les planifications des modules gardent leur règle (une heure fixe manquée part au réveil, le jour même).

### A-5. Appel HTTP local : webhook ou autre processus

- Adresse : `http://127.0.0.1:<port>/automations/<id>`, `POST` (et `GET`), **uniquement sur 127.0.0.1**. Pour un service sur Internet, l’utilisateur branche le tunnel de son choix.
- Un **secret par automatisation** (64 caractères hexadécimaux), créé par Alfred, régénérable. Preuves acceptées, comme les webhooks des modules : en-tête `X-Alfred-Secret`, `Authorization: Bearer`, paramètre `?secret=`, ou signature HMAC-SHA256 du corps (`X-Hub-Signature-256`, `X-Alfred-Signature`).
- Réponses : 200 avec la sortie ; 202 si la fonction dure plus de 25 s (elle continue) ; 401 sans preuve ; 403 si elle est en pause ; 404 si elle n’existe pas ou ne se lance pas par HTTP ; 409 si le passage précédent tourne encore ; 500 si la fonction échoue (sans son message).
- La fonction reçoit l’appel dans `input.event` : `method`, `query`, `headers` (sans les en-têtes de preuve ni les cookies), `body`.
- Un **autre processus** du poste utilise la même adresse : la page donne une commande `curl` prête à copier.
- Port : fixe dans l’application publiée (**14732**, 14731 en développement), pour que l’adresse reste la même d’un lancement à l’autre. Si le port est pris, Alfred en prend un libre et la page montre la nouvelle adresse.

Raison : une seule voie d’entrée, déjà éprouvée par les webhooks des modules ; pas de nouvelle commande en ligne à installer.

### A-6. Script : par le SDK

Une automatisation au déclencheur « Script » se lance depuis une page, une fonction ou un script de l’espace : `automations.trigger(id, data)` (TypeScript), `alfred.automations.trigger(id, data)` (Python), `POST $ALFRED_SDK_URL/automations.trigger` (bash, PowerShell). L’appel attend la sortie. La fonction reçoit `input.event = { from: "module/fonction", data }`.

Raison : un script qui décide lui-même quand agir garde le même cadre : il ne lance que ce qui est actif.

### A-7. Entrée de la fonction

`input` = l’entrée fixe, plus `instance` (si un compte est choisi), plus `event` (ce qu’apporte le déclencheur). La clé `event` est réservée : une entrée fixe qui la contient est refusée.

Raison : le déclencheur ne peut jamais remplacer une valeur fixée par l’utilisateur (par exemple le compte visé).

### A-8. Un passage à la fois, tout au Journal

- Une automatisation ne tourne jamais deux fois en même temps ; un déclenchement pendant un passage est refusé et noté.
- Chaque passage écrit une ligne au Journal (type `automation`, sujet = identifiant) : déclencheur, fonction, durée, réussite ou échec, sortie (4 000 caractères au plus) ou message d’erreur. Les refus aussi (secret absent, en pause).
- La ligne de la page montre le dernier passage ; la section « Historique » lit le Journal.

### A-9. Ce qui marche quand Alfred est fermé

**Rien.** Ni planning, ni appel HTTP (connexion refusée), ni script. Les passages manqués Alfred fermé ne sont pas rattrapés (la veille, si : A-40 ; un « une fois » aussi : A-37). Seules les automatisations de l’**espace ouvert** tournent.

Raison : Alfred n’installe aucun service système. Un service macOS (launchd) ou une tâche Windows pourrait réveiller Alfred plus tard ; ce n’est pas fait.

### A-10. Agent

Commandes de la CLI `alfred` : `create_automation` (créer ou modifier ; active tout de suite, A-3), `list_automations`, `remove_automation` (seulement celles qu’il a créées). `read_journal` accepte `kind: "automation"`. Instructions : `docs/espace/AGENTS.md` (section 2).

### A-11. Interface

Première version (l’écran d’aujourd’hui est décrit dans `docs/refonte-reglages.md`, lot A3) : rubrique **Automatisations**. Rubrique en sections, composants socle-ui seulement (`SettingsPage`, `Modal`, `TextInput`, `Select`, `RadioButtonGroup`, `TextArea`, `Checkbox`, `LogViewer`, `Alert`). `/design check` : tout est prévu par socle-ui 1.19.1 (le corps d’une `Modal` espace ses champs ; « Active » est une `Checkbox`, car elle fait partie d’un formulaire qu’on envoie) ; aucune pièce ajoutée à socle-ui.
1. **Automatisations** : une ligne par automatisation (nom, déclencheur, fonction, dernier et prochain passage ; état en étiquette) ; actions : Mettre en pause ou Activer, Exécuter maintenant, Modifier, Copier l’adresse, Copier la commande curl, Copier le secret, Régénérer le secret, Supprimer. Bouton de section « Nouvelle automatisation ».
2. **Historique** : le Journal des passages, filtré par automatisation.

Le formulaire (modale) : nom, fonction (groupée par module), compte (si la fonction utilise un client à plusieurs comptes), déclencheur, planning cron, entrée JSON, « Active dès l’enregistrement ».

### A-12. Action déterministe : des étapes, des références, une comparaison par condition

- Une action déterministe est une liste de 1 à 20 **étapes**. Chaque étape a une fonction, une entrée fixe (objet JSON), un compte facultatif, et trois réglages facultatifs.
- **Références** : dans l’entrée, un texte qui **est entièrement** une référence est remplacé par la valeur lue : `$prev` (sortie de l’étape précédente lancée), `$steps.N` (sortie de l’étape N, à partir de 1, déjà passée), `$event` (données du déclencheur), suivis d’un chemin `.cle.0.autre`. Une valeur absente vaut `null`. `$$…` garde un `$`. Pas d’interpolation dans un texte plus long.
- **`when`** (« Lancer seulement si ») : l’étape ne part que si la condition est vraie ; sinon elle est **passée** (sa sortie vaut `null`, `$prev` ne change pas).
- **`stopIf`** (« Arrêter ensuite si ») : après l’étape, le passage s’arrête, en réussite, si la condition est vraie. Elle peut lire la sortie de l’étape (`$prev`).
- **`onError: "continue"`** (« Continuer si elle échoue ») : l’étape suivante part ; `$prev` vaut `{ "error": "<message>" }`. Par défaut, un échec arrête le passage en échec.
- **Condition** : **une seule comparaison**, `<référence> <opérateur> [valeur]`. Opérateurs : `==` (ou `=`), `!=`, `>`, `>=`, `<`, `<=`, `contient` (texte, liste, clé d’un objet), `existe`, `vide`, `non-vide`. La valeur est du JSON (`3`, `"paiement"`, `true`), ou un mot nu lu comme texte. Un nombre et un texte numérique se comparent en nombres.
- Pas de `et`, `ou`, `sinon` ni de branche : deux étapes avec deux conditions suffisent. Au-delà, c’est un script.
- Tout est vérifié à l’enregistrement (fonction déclarée, référence vers une étape déjà passée, condition lisible), pas au passage.

Raison : Alexandre veut « pas de if/else/switch case, mais pas loin ». Une comparaison par étape couvre « ne relancer que s’il y a des impayés » et « s’arrêter quand il n’y a plus rien », sans langage à apprendre ni à sécuriser.

### A-13. Action script : une fonction de module

- Le script est une **fonction de module** ordinaire (TypeScript, Python avec `import alfred`, bash, PowerShell). Il reçoit `input.event` et appelle les autres fonctions par `functions.call`, avec la logique qu’il veut.
- « Nouveau script Python » et « Nouveau script TypeScript » créent un fichier modèle dans le module local **`automatisations`** (créé au besoin, sans page), sans jamais écraser un fichier. L’agent écrit ses scripts au même endroit (`declare_function`).
- Un script modifié, par l’utilisateur ou l’agent, tourne avec son nouveau code au passage suivant (A-3).
- Les appels à des fonctions d’**autres modules** suivent l’accord habituel des modules : il est demandé au premier appel. Faites un passage manuel (« Exécuter maintenant ») juste après la création, pour le donner devant l’écran.

Raison : réutiliser les fonctions évite un second moteur d’exécution (le cadre des fonctions TypeScript, le pont des scripts, l’environnement Python par module).

**Ajout (2026-12-22, AP-97) : le script gardé d’un agent.** `function` accepte aussi « <agent>/scripts/<nom>.ts », comme
action et comme étape. L’agent écrit « scripts/<nom>.ts » ; Alfred ajoute l’agent. Il n’y a pas de second moteur : le script
tourne en Code Mode (`agent_scripts.rs`, `code_mode::execute_for_agent`), avec la fiche de son agent. Détail : AP-97 de
`docs/agents-et-pastille.md`.

### A-14. Action agentique : une conversation neuve, lancée par la coquille

> **Remplacé par A-36 (2026-12-26).** Une automatisation ne lance plus un agent d’elle-même : son script le demande par `launch`. Le chemin décrit ici (conversation, périmètre, dossier) sert toujours à l’agent lancé.

- Rust prépare le passage : un identifiant de conversation neuf (`auto-…`), son **périmètre**, son dossier de travail (`.alfred/automations/<id>/` dans l’espace, hors git). Il demande ensuite à la coquille de la lancer (`automation:agent`) et attend son issue.
- Par défaut, la coquille crée une conversation neuve (pour une conversation existante choisie par l’utilisateur, voir A-18), titrée « <nom> · automatisation », avec l’origine « Depuis l’automatisation « <nom> » » en tête du relevé. Elle apparaît dans la liste des conversations de la page Agent.
- Message : la consigne fixe, suivie des règles du passage sans surveillance (A-15) ; les données du déclencheur partent en contexte (« Données du déclencheur »).
- Sa sortie : `{ conversation, message }` (le dernier message de l’agent).
- Une interface ouverte plus tard retrouve une demande en attente (`ui.waiting`). La fenêtre principale ou celle des agents lance ces conversations (jamais une fenêtre de page).
- Le harnais et le modèle sont ceux réglés par défaut pour l’agent. Le mode est celui d’Alfred, ou la limite posée par l’utilisateur sur le fil de l’agent (AP-68).

### A-15. Ce que l’agent fait sans demander, quand personne ne regarde

(Modifié par AP-68 : un agent à fiche garde ses skills, leurs commandes et ses dossiers, avec le mode de son fil. Le cœur répond aux demandes d’accord, `agents/unattended.rs`. Modifié par AP-93 : le passage a tous les outils `alfred` de son agent, mémoire en écriture et automatisations comprises ; ce qui suit sur « il ne peut pas » et la mémoire est l’historique.)

- **Il peut** : appeler toutes les fonctions de l’espace (`call_function` et leurs outils `fn__…`), attendre un événement (`wait_for_event`), lire et écrire dans son dossier de travail.
- **Il ne peut pas** : changer la structure de l’espace (pages, modules, clients, accords, automatisations), lire la base des modules. Le périmètre de la commande `alfred` le refuse (module `automatisation:<id>` qui ne correspond à aucun module). Le cœur refuse aussi un skill non coché, l’écriture dans un dossier en lecture seule et `modules/`.
- **Il lit aussi la mémoire et prévient** (AP-21) : `memory_search`, `memory_read` et `notify` (pour un agent à fiche, si sa fiche a la capacité `notifications`). Il n’écrit pas dans la mémoire.
- **Il ne pose pas de question** : la consigne le lui dit. Une question ou une demande d’accord restée sans réponse finit à la durée maximale.
- **Il peut déléguer** (AP-25), sans limite de nombre, à des délégués qui gardent ces limites, dans un sous-dossier de son dossier. Il les attend dans son tour (`task_status --wait`) ; ceux qui travaillent encore s’arrêtent à la fin du passage.
- **Il peut lancer des sous-agents de son harnais** (AP-87) : ils ont ses droits et s’arrêtent avec le passage, au plus tard
  à sa durée maximale.
- **Durée maximale** : 15 minutes par défaut, de 1 à 120. Au-delà, la coquille arrête la conversation ; le passage compte comme un échec.
- **Un passage à la fois** par automatisation (A-8) : chaque passage a sa propre conversation.
- Agent dont les consignes demandent l’accord avant un envoi : il les suit aussi pendant un passage, par `ask_user` (sa charte ; plus un contrôle du cœur depuis le 2026-12-22).

Raison : une fonction est le seul moyen d’agir que l’utilisateur a déjà jugé utile ; tout le reste demande sa présence.

### A-16. Journal : chaque étape, et le lien vers la conversation

- Une action à plusieurs étapes écrit une ligne par étape (« étape 2/3 module/fonction : réussie », « passée (« … » est faux) », « échec »), une ligne d’arrêt si `stopIf` est vrai, puis la ligne du passage (« planning → 3 étapes : … »). Une seule étape : la ligne du passage suffit.
- Un passage agentique porte l’identifiant de sa conversation (`detail.conversation`), même en échec. La ligne de l’automatisation garde la dernière conversation : l’action « Ouvrir la dernière conversation » l’ouvre dans la page Agent.

### A-17. Formulaire

Le formulaire choisit l’action (`RadioButtonGroup`) : les étapes en `Fieldset` (« Étape N » : fonction, compte, entrée JSON, « Lancer seulement si », « Arrêter ensuite si », « Continuer si elle échoue »), avec « Ajouter une étape » et « Retirer l’étape N » ; le script (choix de la fonction, « Nouveau script Python », « Nouveau script TypeScript », « Ouvrir le script ») ; l’agent (consigne en `TextArea`, durée maximale en `NumberField`). La modale passe en taille `lg`. `/design check` : tout est prévu par socle-ui 1.19.1. Limite connue : avec beaucoup d’étapes, le formulaire devient long pour une modale (la spec de `Modal` conseille une page pour un long formulaire) ; il reste dans la modale, comme la rubrique des Réglages.

### A-18. Action agentique dans une conversation existante

> **Remplacé par A-36 (2026-12-26).** Une automatisation ne lance plus un agent d’elle-même : son script le demande par `launch`. La conversation existante se choisit par `launch.conversation` ; son tour se passe comme ci-dessous.

Une action agentique vise soit **une nouvelle conversation à chaque passage** (A-14, par défaut), soit **une conversation existante**, choisie par l’utilisateur dans le formulaire (`action.conversation`).

- **Le message** : chaque passage ajoute à la conversation la consigne, les règles du passage sans surveillance et les données du déclencheur (en contexte). Il commence par « Depuis l’automatisation « <nom> » : », qui le distingue d’un message de l’utilisateur.
- **Son tour** : si l’agent y travaille, le message entre dans la **file de messages** et part à la fin du tour en cours, sans le couper. Il n’est **pas** glissé dans le tour en cours par le pilotage de Claude Code (steer) : ce tour est celui de l’utilisateur, sans les limites A-15, et un message glissé y serait traité avec ses droits. La file garde chaque tour à un seul demandeur. Comme pour tout message en file, il ne part qu’après un tour fini normalement ; après une erreur ou un arrêt, il attend l’utilisateur.
- **Quelle fenêtre** : la fenêtre principale et celle des agents ont chacune leur copie d’une conversation, et un tour ne tourne que dans l’une d’elles. La fenêtre où la conversation a un tour en cours ou une file réserve la demande tout de suite ; les autres attendent 1,5 s avant de la réserver. Sans cette règle, une autre fenêtre, qui croit la conversation au repos, lançait un tour à côté de celui de l’utilisateur et le faisait perdre (constaté à l’essai). Seul l’état vivant de la fenêtre compte : le dernier tour enregistré est « en cours » pour toutes. Les fenêtres de page ne reçoivent pas ces demandes.
- **Durée maximale** : elle compte l’attente du tour. Dépassée, le message sort de la file s’il y est encore, ou le tour de l’automatisation est arrêté ; le tour de l’utilisateur n’est jamais touché.
- **Limites A-15** : le périmètre (appeler les fonctions, rien d’autre) est posé au début du tour de l’automatisation et rendu à sa fin (`automations.agentScope`) : le périmètre d’avant revient, et l’utilisateur retrouve sa conversation telle qu’il l’avait. Un tour interrompu par la fermeture d’Alfred ne le laisse pas : il est retiré au démarrage. Le harnais garde le mode de la conversation (AP-68) : toute conversation peut être visée, sauf en mode **« Toujours demander »**, où personne ne répondrait (le formulaire la grise, le passage échoue). La conversation d’une page reste « Seulement dans son dossier ». Son dossier est alors celui de la conversation.
- **Échecs clairs** : conversation supprimée, archivée ou passée en « Toujours demander » : le passage n’envoie rien et échoue ; le Journal dit pourquoi (« Passage impossible : la conversation « … » est archivée. ») et porte l’identifiant de la conversation. La ligne de l’automatisation le montre aussi, avant tout passage.
- **Agent** : `create_automation` prend `action.conversation` ; l’agent ne vise une conversation existante que si l’utilisateur le demande.

Raison : l’utilisateur peut vouloir suivre au même endroit le fil d’une tâche récurrente (un suivi quotidien, une conversation de veille), sans qu’une automatisation n’écrive jamais dans une conversation qu’il n’a pas choisie.

### A-20. Action agentique avec l’agent d’une page

> **Remplacé par A-36 (2026-12-26).** Une automatisation ne lance plus un agent d’elle-même : son script le demande par `launch`. L’agent d’une page se choisit par `launch.page`.

Une action agentique peut viser **l’agent d’une page** (`action.page`, `{ reference: "module/page", document?: { id, title } }`) au lieu de l’agent d’Alfred. Formulaire : Action « Agent », puis « Quel agent » → « L’agent d’une page », la page, puis une conversation neuve (sur un document de la page, ou aucun) ou une conversation existante de cette page.

- **Quelles pages** : celles qui déclarent `agent` dans `module.json`, et celles qui placent leurs conversations (`AgentConversation`, `agents.create` du SDK) dès qu’elles en ont créé une. L’agent d’une page de ce second type est celui de sa dernière conversation : le cœur le fige pour la conversation du passage (`agent_page_specs`), comme `agents.create` le fait pour la page. Une page sans agent, absente ou à corriger rend l’automatisation « À corriger », avec la raison.
- **Réglée comme la page** : la conversation a l’origine d’une conversation de la page (`origin.reference`, `agent: true`, `document`). À chaque session, `agentPages.authorize` lui donne l’accord, le dossier, les fonctions et la consigne de la page, et les skills de son module ; son modèle est celui que la page prendrait (choix gardé pour la page, modèle réglé pour le module, modèle prévu par la page, puis « Dans les pages »). Un module secret n’a qu’un modèle secret : sinon le passage échoue avant d’ouvrir quoi que ce soit, et le cœur le refuserait aussi.
- **Sans surveillance** : elle tourne « Seulement dans son dossier » (le dossier de la page), et le message dit que personne ne regarde, sans offrir les autres fonctions de l’espace. Le document choisi lui est donné en contexte (titre et identifiant).
- **Où la retrouver** : dans la liste des conversations de la page, rangée avec son document ; le Journal et « Ouvrir la dernière conversation » y mènent aussi.
- **Conversation existante de la page** : comme A-18, sauf qu’elle doit être une conversation de cette page, et qu’elle garde le périmètre de sa page (aucun périmètre de l’automatisation n’est posé, `automations.agentScope` le refuse).

### A-19. Déclencheur « un état change »

Quatrième déclencheur : `{ "kind": "state", "state": "jira/tickets-du-filtre", "params": { "jql": "…" }, "instance": "acme" }` (`params` et `instance` facultatifs). Les états partagés sont décrits dans `docs/lectures-partagees.md`.

- **Départ** : quand le cœur range une nouvelle valeur de cet état, avec les mêmes paramètres normalisés (ordre indifférent) et le même compte (tout compte si `instance` est omis), l’automatisation part avec `event` = `{ state, params, instance }`. Une valeur identique ne change rien, donc ne déclenche rien. Les données d’exemple ne déclenchent jamais.
- **Abonnée** : active (non en pause), elle compte comme abonnée de l’état. Le module fournisseur le rafraîchit donc selon sa politique, dans le cœur, même sans aucune page ouverte. En pause ou supprimée, elle ne l’est plus : si c’était le dernier abonné, le rafraîchissement s’arrête.
- **Un passage à la fois** (A-8) : un changement qui arrive pendant un passage ne relance pas l’automatisation ; le changement suivant la relancera.
- **Contrôle** : `check` refuse un état non déclaré, ou un paramètre que l’état n’a pas.
- Rien ne tourne quand Alfred est fermé (A-9) : le fournisseur ne rafraîchit pas, et l’automatisation ne part pas.

Raison : réagir à une donnée d’un service (un nouveau ticket dans un filtre, un CI qui passe au rouge) sans planning qui relit le service de son côté : la lecture est faite une fois, par le fournisseur, pour tous ses abonnés.

### A-21. Étape agent : une action déterministe finit par un agent

> **Remplacé par A-36 (2026-12-26).** Une automatisation ne lance plus un agent d’elle-même : son script le demande par `launch`.

Décidé le 2026-12-20, par délégation (demande d’Alexandre : « toutes les 10 min, un script lit les mails ; s’il en trouve un important, l’agent Mails part avec ce mail »).

- Une étape peut lancer un agent au lieu d’une fonction : `{ "agent": { "id": "mails", "instruction": "…", "maxMinutes": 15, "conversation": "…", "page": { "reference": "module/page" } }, "input": {…}, "when": "…" }`.
  - **Quel agent** : `id` absent (ou `alfred`) : Alfred ; `id` : un agent à fiche ; `page` : l’agent d’une page (A-20). Builder est refusé : il construit, et personne ne regarde.
  - **Quelle conversation** : neuve à chaque passage, ou existante (`conversation`, comme A-18). Une conversation existante doit être celle de l’agent visé (la sienne, celle d’Alfred, ou une conversation de la page).
- **Une seule étape agent, en dernier.** Raisons : son passage dure des minutes ; sa sortie est un texte libre qu’aucune comparaison ne lit bien ; un passage garde une seule conversation, donc un seul lien au Journal et une seule activité dans la pastille. Après elle, il n’y a rien : `stopIf` et `onError: "continue"` y sont refusés. Le formulaire grise « Un agent » ailleurs qu’à la dernière étape, et une étape ajoutée vient avant l’agent.
- **`when`** comme les autres étapes : faux, l’étape est passée, aucune conversation ne s’ouvre, le passage réussit.
- **Données** : son `input` (références `$prev`, `$steps.N`, `$event` remplacées) part en contexte, sous « Données de l’automatisation », avec `event`. Une entrée vide donne la sortie de l’étape précédente (`prev`) : le cas courant marche sans référence. La consigne reste fixe (pas d’interpolation, comme A-12).
- **Même chemin que l’action agentique** (pas de second moteur) : Rust prépare le passage et la coquille le lance (`automation:agent`, A-14) ; mêmes limites sans surveillance (A-15, périmètre `automatisation:<id>`) ; même activité dans la pastille (AP-10) ; même Journal (A-16) : la ligne de l’étape et celle du passage portent `detail.conversation`, et « Ouvrir la dernière conversation » la retrouve. Un agent à fiche tient la conversation (`Conversation.agent`), avec sa charte et ses skills.
- **Vérifié à l’enregistrement** : agent inconnu ou illisible, étape agent qui n’est pas la dernière, référence vers une étape à venir, consigne vide, durée hors de 1 à 1440 minutes (24 h). Une fiche retirée ou illisible plus tard rend l’automatisation « À corriger », avec la raison ; au passage, l’étape échoue avec le même message.

### A-22. Étape capacité d’Alfred : sans script

- Une étape peut appeler une **capacité d’Alfred** au lieu d’une fonction : `{ "capability": "ai.decide", "input": { "text": "$prev.sujet", "question": "Important ?" } }`. La liste est courte et fermée (`CAPABILITIES`, `automations.rs`) :
  - `ai.decide` : oui ou non sur un texte (`text`, `question`, `type`, `choices`, `questions`, `preset`) ; rend `answer` et `probability`. Il remplace le script de tri le plus courant : l’étape suivante teste `$prev.answer == true`.
  - `ai.oneShot` : une réponse du modèle des pages, conforme à un schéma (`instruction`, `context`, `schema`).
  - `shell.notify` : Alfred le dit et le montre au nom du responsable (AP-51), et une notification reste dans la cloche
    (`title`, `description`, `tone`). `show` y joint un contenu : « Ouvrir » le montre en grand, jamais
    seul (AP-113).
- **Aucun double** : chacune appelle le service que le SDK appelle déjà. `ai.decide` passe par `frame.ai.decide` (cœur) ; `ai.oneShot` par l’appel unique de la coquille (`oneShot`, demande `automation:oneShot`), avec le modèle des pages, son relais et son journal ; `shell.notify` par la notification de la coquille, comme `alfred notify` (`agent:notify`). Seuls les champs de la capacité passent, comme par le pont du SDK : un `subject` glissé dans l’entrée est refusé.
- **Pourquoi celles-là** : ce sont les trois gestes qu’un script d’automatisation fait le plus (trier, rédiger ou extraire, prévenir), et aucune n’écrit chez un service. Écartées : la mémoire (une automatisation sans personne y écrirait des faits non relus), la voix (parler sans personne devant l’écran), les fichiers et les clients (ils appartiennent à un module : une fonction les porte, avec ses accords). Une capacité qui écrirait chez un service suivrait l’accord habituel des écritures (carte d’accord, A-13) ; aucune n’est dans la liste.
- **Vérifié à l’enregistrement** : capacité inconnue, champ requis absent (`text`, `instruction` et `schema`, `title`), champ que la capacité ne prend pas, ton inconnu, titre de plus de 120 caractères, schéma qui n’est pas un objet, compte (`instance`) sur une étape qui n’est pas une fonction. Une valeur lue par référence se vérifie au passage : un titre trop long est coupé, une valeur vide fait échouer l’étape avec sa raison.

### A-23. Accord des nouvelles étapes (remplacé)

Plus d’empreinte ni d’accord depuis le 2026-12-22 (A-3) : une étape agent ou capacité changée tourne au passage suivant.

### A-24. Module secret : ses données ne quittent pas un modèle secret

> **Complété par A-36.** Un passage dont le script a lu un module secret ne lance pas d’agent.

Règle des modèles secrets (`ai_secret.rs`) : les données d’un module secret ne passent que par un modèle secret. Une chaîne d’étapes pourrait la contourner : une fonction d’un module secret, puis une étape qui donne sa sortie à un modèle public.

- Dès qu’une fonction d’un module secret a tourné dans le passage, `ai.decide` part avec ce module pour sujet (un service public est écarté, comme pour le module lui-même) et `ai.oneShot` avec ce module (un modèle secret seulement ; le cœur le vérifie à l’ouverture de la session).
- Une étape agent qui suit refuse de partir : « Le module « … » est secret : ses données ne partent pas vers un agent depuis une automatisation. » Raison : le modèle de la conversation est choisi par la coquille au lancement ; le cœur ne peut pas garantir avant l’envoi qu’il est secret. Limite assumée : pour faire traiter des données secrètes par un agent, l’utilisateur passe par une action agentique simple ou une conversation sur un modèle secret.

### A-25. Une étape agent compte parmi les déclencheurs de son agent

> **Remplacé par A-36 (2026-12-26).** Une automatisation ne lance plus un agent d’elle-même : son script le demande par `launch`. Le panneau d’un agent montre celles dont il est responsable, rien d’autre (AP-140).

- Le panneau de droite d’un agent (AP-108) montre les automatisations de sa fiche (AP-6) **et** celles dont l’étape agent le vise. Pour Alfred : les actions agentiques qu’aucune fiche ne réclame, et les étapes agent sans `id`.
- La fiche n’est pas modifiée : son champ `triggers` reste la liste des actions agentiques qui la lancent (A-14). Une étape agent nomme son agent elle-même ; l’écrire aussi dans la fiche créerait deux sources pour le même lien. La liste des déclencheurs du formulaire de la fiche ne propose donc pas les automatisations à étape agent.

Raison : l’utilisateur cherche « ce qui lance cet agent » dans le panneau de l’agent ; peu importe que le lien soit écrit dans la fiche ou dans l’automatisation.

### A-26. Formulaire des étapes

- Chaque étape (`Fieldset` « Étape N ») commence par « Ce que lance l’étape » (`Select`) : « Une fonction », « Une capacité d’Alfred », « Un agent ». « Un agent » est grisé sauf à la dernière étape.
- Fonction : comme avant (fonction, compte). Capacité : son choix (`Select`), avec son aide ; une entrée encore vide reçoit l’exemple de la capacité, ses champs requis prêts à remplir. Agent : l’agent (`Select` : Alfred, les agents à fiche, les agents des pages), la consigne (`TextArea`), la durée maximale (`NumberField`), la conversation (`Select` : « Une nouvelle conversation à chaque passage », puis les conversations de cet agent ; une conversation en « Toujours demander » est grisée), puis « Données pour l’agent (JSON) ». « Arrêter ensuite si » et « Continuer si elle échoue » n’existent pas pour l’étape agent.
- L’action « Fonctions, dans l’ordre » devient « Étapes, dans l’ordre ».
- **Chargement** : le formulaire s’affiche tout de suite. Les agents (`roster.list`) et les conversations (`conversations.list`) ne se lisent qu’une fois une étape agent présente, en fond ; Alfred est connu d’avance, et un agent enregistré reste visible par son identifiant tant que la liste n’est pas lue. La liste des capacités est fixe : rien à lire. Un cœur muet laisse le formulaire en place et enregistrable.
- `/design check` : tout est prévu par socle-ui 4.1.2 (`Fieldset` contient des champs Socle : `Select`, `TextArea`, `NumberField`, `TextInput`, `Checkbox` ; `Select` accepte une option grisée). Rien de « Hors design ».

### A-27. Un agent responsable pour chaque automatisation

Décidé le 2026-12-20, par délégation (demande d’Alexandre : découper les agents par responsabilité, pas par source de
données ; superviser une automatisation sans être sur le chemin de chaque passage).

- Chaque automatisation a un **responsable** (`owner`). Choisi par l’utilisateur ou l’agent, sinon déduit : l’agent à
  fiche que l’étape agent lance, puis la fiche qui la prend pour déclencheur (AP-6), puis Alfred. Un agent qui
  n’existe plus rend la main à Alfred. Builder est refusé : il construit, il ne répond pas d’une automatisation.
- `owner` vide ou « alfred » vaut « aucun choix » : le formulaire envoie `null` tant que l’utilisateur ne choisit rien,
  et le choix « Responsable » suit l’agent de l’étape agent. Raison : l’agent qui agit est presque toujours celui qui
  en répond ; un responsable figé à Alfred le cacherait.
- `automations.list` et `list_automations` donnent le responsable en vigueur (`owner`) et le choix (`ownerSet`).
- **Changer de responsable** prend effet tout de suite (A-3). « Me prévenir quand elle agit » : prévenir n’exécute rien.
- Le panneau de droite d’un agent (AP-108) montre celles dont il est responsable et celles qui le lancent (A-25) : les
  prochaines dans le suivi, toutes sur la fiche.

### A-28. Compte rendu de chaque passage, sans tour ; réveil seulement sur exception

- **Compte rendu** : chaque passage range un compte rendu chez son responsable, dans la base d’Alfred (table
  `automation_reports`, 200 gardés par automatisation) : déclencheur, chaque étape (réussie, passée et pourquoi, en
  échec, sans réponse ; sortie coupée à 600 caractères), arrêt par `stopIf`, décisions (sortie qui a `answer` et
  `confidence` ou `probability`, comme `ai.decide`), ce qui a été créé (champ `url`, `key`, `number`, `ticket` ou `id`
  d’une sortie de fonction, heuristique), la conversation de l’étape agent, l’erreur. Une version texte l’accompagne.
  La ligne du passage au Journal porte `detail.report`.
- **Aucun tour d’agent** pour le ranger. L’agent le lit quand il en a besoin : outil `automation_reports` (« pourquoi
  ce ticket ? », juger une automatisation). Un agent à fiche ne lit que les comptes rendus des automatisations dont il
  est responsable ; Alfred les lit tous. La charte commune des agents à fiche le dit ; un passage (A-15) a aussi
  l’outil. Raison : superviser sans payer un tour de modèle par passage.
- **Exceptions** (« Confier les exceptions à <responsable> », `supervision.exceptions`) : un échec, ou la condition
  d’exception (`exceptionIf`, une comparaison A-12 lue après le passage, sur toutes les étapes ; pour un script ou une
  action agent, sa sortie vaut `$prev` et `$steps.1`) lance le responsable avec le compte rendu. Le doute d’une
  décision (« $steps.1.confidence < 0.7 ») passe par là. Un passage normal ne lance rien. Une question restée sans
  réponse (A-30) n’est pas une exception.
- Le tour d’exception prend le chemin de l’étape agent (`run_agent`, demande `automation:agent`, `purpose:
  "exception"`) : conversation neuve, périmètre `automatisation:<id>` (A-15), 15 minutes, activité dans la pastille.
  Un seul à la fois par automatisation ; un second est noté au Journal (« exception non confiée : l’agent responsable
  s’en occupe déjà »). Une fiche illisible : le tour ne part pas, et le Journal le dit avec la raison. Il
  ne remplace pas la « dernière conversation » du passage. La consigne lui dit de faire ce qui manque sans refaire ce
  qui a réussi, et de signaler une automatisation à corriger sans la changer.

### A-29. Revue régulière : une correction appliquée

- `supervision.review` : `never` (défaut), `daily`, `weekly`. À 8 h 30, heure locale (le lundi pour `weekly`), la
  boucle du planning (A-4) lance la revue de chaque automatisation active, **seulement si elle a tourné** depuis la
  dernière revue (ou depuis un jour, une semaine). Une seule revue par minute prévue, même après un redémarrage
  (`last_review`). Raison : une heure fixe, connue, plutôt qu’un réglage de plus ; aucun tour quand rien n’a tourné.
- Le responsable reçoit la définition et au plus 50 comptes rendus, par le même chemin que l’exception (`purpose:
  "review"`), dans le périmètre `automatisation:<id>:revue` : les outils d’un passage, plus `create_automation`.
- Dans ce périmètre, `create_automation` ne crée rien : il **corrige** cette seule automatisation, avec `reason` (une
  phrase, 300 caractères au plus), vérifiée comme une création. La correction tourne tout de suite (2026-12-22, A-3),
  dans tous les modes. Le Journal garde la raison et la version d’avant.

### A-30. Étape « Demander à l’utilisateur »

- Une étape peut poser une question : `{ "ask": { "question": "…", "choices": ["Créer", "Ignorer"], "show": { "label":
  "…", "body": "$prev.brouillon" }, "maxMinutes": 60 } }`. La carte est celle de la pastille (AP-3), vérifiée par le
  même `questions::parse` qu’`ask_user` : question de 120 caractères, 1 à 4 choix de 20 caractères ; avec `show`
  (« Montre-moi », AP-4), 2 choix au plus. Le nom de l’automatisation sert de contexte s’il tient en 40 caractères.
  Une valeur qui est entièrement une référence est lue au passage ; une valeur fixe est vérifiée dès l’enregistrement.
- La réponse (libellé du choix, ou mots dits) est la sortie de l’étape : `{ answer, choice }` (`choice` : rang, à
  partir de 1). L’étape suivante teste « $prev.choice == 1 ».
- **Sans réponse** à `maxMinutes` (1 à 1 440, 60 par défaut) : la carte quitte la pastille, le passage s’arrête
  **sans échec**, le Journal dit « sans réponse après N min, passage arrêté » (`detail.unanswered`), le compte rendu
  dit « sans réponse ». Ni alerte d’échec, ni exception. Raison : l’utilisateur absent n’est pas une panne.
- Le formulaire ne propose pour elle ni entrée JSON, ni « Continuer si elle échoue ».
- La carte ne survit pas au passage : elle n’est pas gardée dans la base de la pastille, et ne compte pas parmi les
  questions des agents (compteur du menu).

### A-31. « Reprendre avec <agent> »

- Sur chaque automatisation de l’espace qui a tourné (page Activité, panneau de l’agent), dans l’Historique filtré
  sur une automatisation (action en haut : LogViewer n’a pas d’action par ligne, hors design), et dans l’alerte d’un
  passage. Le fil du responsable s’ouvre, avec le compte rendu du passage en contexte dans la saisie
  (`automations.report`) ; rien ne part sans l’utilisateur. Sans compte rendu (passage d’avant A-28), un résumé du
  dernier passage connu.

### A-32. Alertes : un échec prévient toujours

*Modifié par AP-63 (2026-12-21) : une panne qui dure prévient une fois, pas à chaque passage ; elle se montre sans voix.*

- Un passage en échec émet `automation:alert` : notification d’Alfred (« Ouvrir » → son Historique, dans le toast ;
  « Reprendre avec <agent> » en plus dans la cloche, Socle ne montrant qu’une action par toast, D-155) et du système. L’échec reste compté jusqu’à ce que l’utilisateur le voie (`unseen_failure`) : compteur
  sur l’entrée du responsable dans le menu (`alerts` de `roster.list`, ajouté aux questions). Ouvrir la page Activité
  les efface tous ; ouvrir l’agent ou « Reprendre avec » efface les siens. Aucun bandeau (D-253).
- « Me prévenir quand elle agit » (`supervision.notify`) : une notification quand la dernière étape a tourné (ni
  passée, ni coupée avant par `stopIf`, ni question sans réponse).

### A-33. Automatisation d’un agent pas encore créé

> **Remplacé par A-36 (2026-12-26).** Une automatisation ne lance plus un agent d’elle-même : son script le demande par `launch`. Un agent nommé par `launch` est vérifié au passage.

`create_automation` accepte une étape agent qui vise un agent pas encore créé. Elle est « À corriger » avec sa raison, et
part d’elle-même dès que l’agent existe. Plus de carte d’accord (2026-12-22, A-3).

### A-34. Formulaire : supervision et question

- « Ce que lance l’étape » gagne « Une question à l’utilisateur » : question, choix (un par ligne), titre et contenu
  à montrer (facultatifs), attente maximale. Pas d’entrée JSON.
- `Fieldset` « Agent responsable » : « Responsable » (`Select` : Alfred et les agents à fiche ; un
  responsable enregistré qui n’y est plus reste visible), « Confier les exceptions à <agent> » (`Checkbox`) et
  « Exception aussi si » (`TextInput`, montré une fois la case cochée), « Revue par l’agent » (`Select` : Jamais,
  Chaque jour, Chaque semaine), « Me prévenir quand elle agit » (`Checkbox`).
- **Chargement** : la liste des agents se lit à l’ouverture du formulaire, en fond (le responsable en a besoin).
  Tant qu’elle n’a pas répondu, les choix d’agent disent « Chargement des agents… » au lieu de ne montrer qu’Alfred ;
  le formulaire reste enregistrable.
- `/design check` : composants socle-ui seulement (`Fieldset`, `Select`, `Checkbox`, `TextInput`, `TextArea`,
  `NumberField` ; `Link` dans le détail d’une ligne du `Drawer` ; action de ligne avec confirmation). Hors design :
  une action par ligne du Journal (LogViewer), d’où l’action en haut de l’Historique filtré (A-31).

**Réalisé (A-27 à A-34, 2026-12-20).**

- Cœur : `automations/supervision.rs` (exceptions, revue), `owners.rs` (responsable), `reports.rs` (comptes rendus),
  `correction.rs`, `unseen.rs` (échecs pas encore vus), `automations.rs` (champs `owner`, `supervision`, `proposal`, `unseen_failure`, `last_review` ;
  étape `ask` ; `Trace` du passage ; commandes `automations.report`, `seen`),
  `agent_tools/` (outil `automation_reports`, schéma de `create_automation`, périmètre de revue), `agent_roster.rs`
  (carte unique, compteur `alerts`, charte), `pill/` (question d’automatisation, `ask_and_wait`), `agents/session.rs`
  (`expect_own`). Textes du cœur dans les cinq langues.
- Coquille : `supervision.ts` (nouveau : « Reprendre avec », alertes), `AutomationForm.tsx`, `actions.tsx`,
  `ActivityPage.tsx`, `AgentDetails.tsx`, `agentZone.ts`, `AppShell.tsx`, `App.tsx` ; textes dans les cinq langues.
- Consigne d’Alfred : `docs/espace/AGENTS.md` (ligne des services), `docs/espace/marches/automatiser.md` (règle de
  découpage), `docs/espace/guides/fonction.md` (étape `ask`, responsable, supervision).
- Tests Rust : `automations::tests::the_owner_is_alfred_unless_another_agent_is_chosen`,
  `each_run_leaves_a_report_without_a_turn`, `a_report_reads_decisions_and_what_was_created`,
  `an_exception_wakes_the_owner_and_a_normal_run_does_not`, `a_review_applies_its_correction`,
  `an_ask_step_waits_for_the_answer_of_the_user` (oui, non, sans réponse), `a_failure_always_warns_until_seen` ;
  `agent_roster::tests::one_card_approves_the_agent_and_the_automations_that_launch_it_or_that_it_owns`.
- Vitest : `AutomationForm.test.tsx` (responsable, supervision, question ; défaut ; cœur muet), `agentDetails.test.tsx`
  (automatisations dont il répond, « Reprendre avec »), `supervision.test.ts` (« Reprendre avec », alertes, cœur
  muet), `agentEntries.test.tsx` (compteur d’échecs).

**Limites (A-27 à A-34).**

- Une question qui attend garde la place du passage (A-8) : un planning qui revient pendant l’attente est sauté.
- « Ce qui a été créé » est deviné d’après les noms de champs des sorties ; une fonction qui rend autre chose
  n’apparaît que par sa sortie.
- L’heure de la revue est fixe (8 h 30) ; une revue manquée (Alfred fermé) n’est pas rattrapée. A-40 ne concerne pas les revues.
- Non vérifié : un vrai harnais (Claude, Codex, OpenCode) qui lit les comptes rendus, traite une exception ou propose
  une correction ; la vraie application ; Windows ; un vrai module mail ou Jira.

### A-35. Déclencheur « En continu » : l’action repart dès qu’elle finit

Demandé par Alexandre le 2026-12-24 : un message reçoit sa réponse en moins d’une seconde, sans relevé toutes les minutes.
Fait pour l’attente longue : le service garde la connexion ouverte jusqu’à ce qu’il ait quelque chose.

- Forme : `{ "kind": "continuous" }`, sans réglage. Il marche avec un script gardé, une fonction ou des étapes. Un
  agent part par `launch` (A-36), et l’écoute attend sa fin.
- L’écoute part au lancement d’Alfred, à la création et à la reprise. Jamais deux passages à la fois (A-8).
- **Passage vide** : le script rend `{ idle: true }` (le booléen, rien d’autre). Le passage ne laisse alors aucune
  trace : ni Journal, ni Historique, ni exécution gardée, ni compte rendu, ni « dernier passage ». Dans des étapes, une étape vide arrête
  les suivantes. Les lignes du passage sont retenues en mémoire, puis écrites s’il a agi ou échoué, sinon jetées
  (`listening_pass.rs`). « Exécuter maintenant » en pause écrit toujours son passage.
- **Rythme** : 1 s au moins entre deux départs. Un passage de plus d’une seconde repart donc tout de suite. Une action qui
  échoue, ou qui rend `idle` en moins de 5 s, n’a pas attendu : les départs s’espacent (1, 2, 4… 60 s), puis reprennent leur
  rythme au premier passage normal. Plus de dix passages d’affilée qui agissent en moins d’une seconde ralentissent aussi,
  jusqu’à 5 s : un script qui oublie `idle` remplirait le Journal, et une discussion animée garde des réponses rapides. C’est un rythme, pas un refus.
- **Libération** : un passage qui n’avance plus est libéré et l’écoute remplacée (A-39).
- **Panne** : chaque cause s’écrit une fois au Journal et se voit sur la ligne. Après 60 s de panne, l’alerte
  habituelle part (A-32), une fois. La reprise s’écrit une fois ; elle prévient si la panne avait prévenu.
- **Arrêt** : pause, suppression, autre espace, fermeture d’Alfred et « Arrêter » coupent l’écoute et le programme qui
  attend, avec ce qu’il a lancé. Coupé en pleine attente, le passage ne s’écrit pas ; coupé après avoir agi, il
  s’écrit « arrêté ». « Arrêter » met l’automatisation en pause : sinon elle repartirait aussitôt.
- **Veille, réseau coupé** : un saut d’horloge de plus de 45 s relance l’essai tout de suite. Sinon, l’essai suivant vient
  en 60 s au plus.
- **Suite** : le script confie le travail par `tell_agent`, qui n’attend pas. L’écoute repart pendant que l’agent travaille.
- Un script gardé reste limité à 60 s : l’appel au service attend 50 s au plus. Une fonction a 120 s.
- Écran : « À l’écoute depuis 14:02 » à la place du planning. Pas de « Lancer » : elle tourne déjà. La pause l’arrête.
- Code : `automations/listening.rs` (boucle, rythme, panne), `listening_pass.rs` (passage retenu et arrêt des programmes).

**Mesures (2026-12-24, Mac, version de développement, faux service qui attend 50 s, 10 minutes au repos).**

| | Fonction bash | Script gardé (Code Mode) |
| --- | --- | --- |
| Trou entre deux attentes, médiane (plus long) | 20 ms (58 ms) | 131 ms (217 ms) |
| Processeur d’Alfred | 0,04 % | 0,10 % |
| Processeur des programmes lancés, en 10 minutes | 0,2 s | 1,0 s |
| Réveils | 10 par seconde | 0,3 par seconde (autant que sans écoute) |
| Mémoire | + 1 Mo | + 1 Mo |

Le script gardé tournait dans Node, qui remplace en essai le cadre invisible de la coquille.

**Limites (A-35).**

- Si Alfred est tué brutalement, le programme qui attend vit jusqu’à la fin de son attente (50 s environ). Une fermeture
  normale l’arrête.
- Un message qui arrive entre deux passages attend le départ suivant. Le service doit le garder (Telegram le fait).
- Rien n’écoute quand Alfred est fermé (A-9).
- Non vérifié : la vraie application, Windows (arrêt par `taskkill`), un vrai service, une vraie mise en veille.

### A-36. Le script décide, et lance l’agent

Demandé par Alexandre le 2026-12-26 : « Je n’ai pas envie qu’une automatisation lance un agent sur une tâche, je préfère
qu’elle lance obligatoirement un script. […] Il faut qu’il y ait un cas avéré. »

**La règle pour écrire un script : le script cherche le cas avéré et donne à l’agent ce qu’il a trouvé ; il n’appelle
jamais l’agent pour aller voir.**

#### La réponse du script

```js
return { why: "Aucun nouveau mail." };
```

```js
return {
  why: "3 nouveaux mails.",
  launch: { agent: "courrier", instruction: "Prépare les réponses.", context: { mails }, maxMinutes: 15 },
};
```

La forme est la même en bash, Python et PowerShell : la fonction écrit ce JSON sur sa sortie.

| Champ | Type | Obligatoire | Limite | Sans lui |
| --- | --- | --- | --- | --- |
| `why` | texte | avec `launch` | montré sur une ligne, coupé à 200 caractères | « Aucun agent lancé. » (sans `launch`) |
| `launch` | objet | non | — | aucun agent. `null` vaut l’absence |
| `launch.instruction` | texte | oui | 8 000 caractères | erreur |
| `launch.agent` | texte | non | identifiant d’un agent à fiche (pas `builder`) | Alfred (`"alfred"` vaut l’absence) |
| `launch.context` | JSON | non | 100 000 caractères de JSON compact | aucune donnée jointe |
| `launch.maxMinutes` | entier | non | 1 à 1440 | 15 |
| `launch.conversation` | texte | non | identifiant d’une conversation existante de cet agent | une conversation neuve |
| `launch.page` | `{ reference, document?: { id, title? } }` | non | exclut `agent` ; `document` exclut `conversation` | aucune page |

- Un texte vide ou `null` vaut l’absence.
- Un champ inconnu dans `launch`, `page` ou `document` est une erreur. Un champ inconnu à côté de `why` et `launch` est
  libre : les étapes et la condition d’exception le lisent (`$prev`).
- `why` sans `launch` est conseillé, jamais exigé. Il ne compte pas comme « elle a agi ».
- `launch` se lit seulement dans la sortie de la **dernière étape lancée** d’une automatisation (une étape passée par
  `when`, ou après `stopIf`, ne compte pas). La sortie d’une capacité ou d’une question ne lance rien.
- Dans `alfred run`, un module ou une page, `launch` est une valeur rendue : rien ne part. `alfred run` ajoute alors
  `"hint": "Essai : l’agent part seulement dans une automatisation."`.
- Le script a ses limites de toujours (60 s pour un script gardé). `maxMinutes` compte à part, pour l’agent.

#### Ce que l’agent reçoit

La consigne, une ligne vide, puis les règles du passage sans surveillance (A-15). Dans une conversation existante, le
message commence par « Depuis l’automatisation « <nom> » : ». `context` suit, dans ce bloc exact (le titre suit la
langue de l’interface) :

```

<contexte titre="Données de l’automatisation">
{
  "mails": [ … ]
}
</contexte>
```

Le contenu est `JSON.stringify(context, null, 2)` ; un `context` texte part tel quel ; absent ou `null`, il n’y a pas de
bloc. Au-delà de 100 000 caractères de JSON compact, le passage échoue : rien n’est coupé. L’agent ne reçoit que
`context` : pour lui donner l’événement du déclencheur, le script le met dedans (`input.event`).

#### Ce qui reste pareil

L’agent part dans le même passage, par le chemin existant (`launch_agent`) : pastille, « Arrêter » (AP-66), durée
maximale, conversation du passage, compte rendu (A-28), alerte d’échec (A-32), limites sans surveillance (A-15),
délégués arrêtés avec le passage (AP-25). La sortie du passage est alors `{ conversation, message }` ; la condition
d’exception lit toujours la sortie du script. Un script qui a lu un module secret ne lance pas d’agent (A-24).

Chaque passage dit son sort, au Journal, au compte rendu et à l’historique : « Agent lancé (Courrier) : 3 nouveaux
mails. », « Agent non lancé : aucun nouveau mail. » ou « Aucun agent lancé. » Un passage vide d’une écoute
(`idle`, sans `launch`) n’écrit toujours rien.

#### Les erreurs exactes

Le passage échoue, aucun agent ne part.

- « `launch` sans `why` : dites le cas trouvé. Forme attendue : … »
- « `launch` : « launch » est un objet. » (aussi « page » et « page.document »)
- « `launch` : champ inconnu « model » dans « launch ». Champs possibles : agent, instruction, context, maxMinutes, conversation, page. »
- « `launch` : « instruction » est un texte. » (même forme pour les autres textes)
- « `launch` : « maxMinutes » est un nombre entier de 1 à 1440. »
- « `launch` : Donnez sa consigne à l’agent. » ; « `launch` : La consigne dépasse 8 000 caractères. »
- « `launch` : agent inconnu ; choisissez-en un dans la liste. » (identifiant mal formé)
- « `launch` : choisissez un agent à fiche ou l’agent d’une page, pas les deux. »
- « `launch` : « context » fait N caractères, 100000 au plus : donnez seulement ce que l’agent doit traiter. »
- « `launch` : « page » demande « reference » (« module/page »). »
- « `launch` : Conversation invalide : choisissez-en une dans la liste. » ; « `launch` : Document invalide : son
  identifiant va de 1 à 200 caractères. » ; « `launch` : Un document se choisit pour une conversation neuve : la
  conversation existante a déjà le sien. »
- « L’agent « x » n’existe pas : les agents se créent dans Réglages › Agents. » ; « La fiche de l’agent « x » est
  illisible : … » ; « Builder construit pages et modules : une automatisation lance Alfred ou un agent à fiche. »
- « la conversation « x » a été supprimée » (ou est archivée, n’est pas celle de cet agent ou de cette page, est dans un
  mode qui ne convient pas : A-18, A-20)
- « La page « module/page » n’est pas dans l’espace : choisissez une page de la liste. » ; « La page « x » n’a pas
  d’agent : … »
- « Le module « x » est secret : ses données ne partent pas vers un agent depuis une automatisation. Ne rendez pas
  `launch`, ou faites-les traiter par une capacité d’Alfred. »
- Au milieu d’étapes : « Étape N : `launch` se lit seulement dans la dernière étape lancée. Mettez cette étape en
  dernier, ou rendez `launch` depuis la dernière. »

#### Refus à l’enregistrement

Seule exception au « zéro garde-fou » demandée pour les automatisations (`docs/garde-fous.md`). Sont refusés : l’action
`agent`, une étape `agent`, et une première étape `ai.decide` ou `ai.oneShot`. Le message dit quoi faire et montre les
deux réponses. `shell.notify` et `ask` restent permis en premier. Une automatisation déjà enregistrée qui commence par
un appel au modèle, sans agent, continue ; le refus vaut si son action change.

#### Les anciennes automatisations

Elles se lisent, consigne comprise, mais ne partent plus : ni déclencheur, ni « Lancer » (un webhook répond 403). Elles
sont « À corriger » : « Elle lance un agent directement. Elle doit passer par un script. » Rien n’est effacé. Au premier
lancement, **une** notification les nomme et propose de les confier à Alfred.

`list_automations` donne la raison, l’ancienne `action` et la forme à écrire. La conversion se fait en deux temps : écrire
le script, puis un appel avec le même `id` :

```json
{ "id": "releve-gmail-et-agenda", "action": { "kind": "script", "function": "scripts/releve-gmail.ts", "input": {} } }
```

(ou `{ "kind": "steps", "steps": [ … ] }`, la dernière étape rendant `launch`). `scripts/x.ts` désigne le carnet de
**celui qui appelle**. Pour convertir l’automatisation d’un autre agent avec un script rangé chez lui, écrire
`<agent>/scripts/x.ts` (ex. `courrier/scripts/releve-gmail.ts`). Ne redonner **ni** `name`, **ni**
`trigger`, **ni** `owner`, **ni** `supervision` : ils restent, comme le secret du webhook, la pause, le Journal, les
comptes rendus et la dernière conversation. L’ancien responsable est gardé. Seul cas à part : si
`supervision.exceptionIf` lit un `$steps.N` qui n’existe plus, donner aussi `supervision`.

**Convertir après la mise à jour, pas avant.** Dans la version 0.1.11 ou 0.1.12, la conversion serait acceptée, mais
`launch` n’y lance rien : l’automatisation tournerait sans jamais faire partir l’agent.

Ce qui s’essaie déjà en 0.1.11 ou 0.1.12 : `alfred run scripts/x.ts` exécute la recherche du cas et rend `result`, avec
`why` et `launch` comme valeurs ordinaires (sans le `hint`). Vérifier là le cas trouvé, le `context` et sa taille : au-delà
de 20 000 caractères, `alfred run` coupe ce qu’il montre, pas ce qu’une automatisation recevra.

#### Ne pas repasser un élément, ne pas le perdre

Marquer un élément traité **après** l’agent, pas avant. Le script lit la marque et ne la pose pas ; l’agent lancé la pose
quand il a fini (sa consigne le dit). Si l’agent échoue, dépasse sa durée ou est arrêté, rien n’est marqué : le passage
suivant redonne les éléments. Une automatisation ne tourne jamais deux fois en même temps (A-8).

- La marque est dans le carnet de l’agent (`api.alfred.notebook_read` et `notebook_write` dans le script,
  `notebook_read` et `notebook_write` pour l’agent). Le script et l’agent lancé doivent être le même agent, pour lire le
  même carnet.
- Si un élément fait toujours échouer l’agent, compter les essais dans la même note et l’écarter après quelques-uns, en
  prévenant.
- Marquer avant seulement quand perdre l’élément est sans conséquence (une simple annonce).

### A-37. Une seule fois

Demandé par Alexandre le 2026-12-28 : un suivi « 10 minutes avant ceci », rangé chez l’agent qui en répond. Pas de
nouvelle page : le moteur des automatisations est étendu.

- Forme : `{ "kind": "once", "at": "2027-01-05T09:50", "lateMinutes": 30 }`. `at` : heure locale, ou avec un décalage
  explicite. Heure répétée (passage à l’heure d’hiver) : la première. Heure qui n’existe pas (passage à l’heure d’été) :
  une heure plus tard. Une date passée à la création est une erreur : « Cette heure est passée : donnez une nouvelle
  date. »
- La boucle `tick` (15 s) la lance dès que l’heure est atteinte. Le script tourne ; un agent part par `launch` (A-36).
- Le départ est écrit en base **avant** de lancer, en une seule écriture : ni double départ, ni départ après un
  redémarrage. Un passage coupé par une fermeture ne repart pas seul.
- Veille ou Alfred fermé à l’heure dite : elle part en retard. Au-delà de `lateMinutes`, elle est abandonnée, et le
  Journal le dit. Sans `lateMinutes`, elle part toujours.
- Ensuite elle est « Faite » (`doneAt`, avec l’issue) : jamais relancée. Une nouvelle date future la réactive. La
  reprise d’une automatisation en pause dont l’heure est passée ne la lance pas.
- Le rappel ponctuel d’un agent passe par là. `wait_for_event` reste pour attendre un événement.

### A-38. Selon l’agenda

- Forme : `{ "kind": "calendar", "source": "<agent>/scripts/agenda.ts", "minutes": -10, "anchor": "start", "on": "time",
  "event": "…", "title": "…", "withGuests": true, "allDay": true, "lateMinutes": 5 }`. Seuls `source` et `minutes`
  comptent pour `on: "time"` ; `on: "change"` n’a besoin que de `source`.
- **La source est un script gardé.** Il reçoit `{ from, to }` et rend `{ events: [{ id, title, start, end, allDay?,
  cancelled?, guests?, place?, link? }] }`. Le moteur ne connaît aucun service : Google, Outlook ou autre, Mac et Windows
  pareils. Chaque occurrence a son `id`.
- **Une lecture partagée** par source : toutes les 5 minutes, de J−1 à J+8 (élargi par un long délai), au réveil, à la
  création (au passage suivant de la boucle) et avant un départ si la dernière a plus d’une minute. Aucune lecture sans
  automatisation active. Jamais deux lectures d’une source à la fois ; aucune ne retient la boucle.
- **Une erreur n’est jamais une absence** : la dernière lecture réussie reste. Un rendez-vous absent d’une lecture
  réussie est annulé. Une panne de plus de 30 minutes se voit, une fois.
- Rendez-vous déplacé : l’action suit, et repart si elle était déjà partie. Table durable (automatisation, rendez-vous,
  instant prévu), écrite avant de lancer, gardée 7 jours après la fin. Deux départs à la même minute passent l’un après
  l’autre.
- Après une veille : départ tant que le rendez-vous n’est pas fini ; 12 h au plus pour un départ après la fin ;
  `lateMinutes` resserre. Sinon, abandon écrit au Journal.
- `on: "change"` : la première lecture sert de repère. `$event` vaut `{ change: "added|moved|updated|cancelled", before,
  event }`. Un rendez-vous entré dans la fenêtre par le temps qui passe n’est pas un ajout.
- Avec `event`, l’automatisation est « Faite » quand son départ a eu lieu et que le rendez-vous est fini, ou annulé.
- **Responsable** : l’agent de la source, sauf `owner`. Chaque agent montre les siennes (AP-140).
- Code : `automations/timed.rs`.

**Limites (A-37, A-38).**

- Rien ne part quand Alfred est fermé (A-9).
- La fraîcheur dépend des 5 minutes et de la relecture avant départ. Si cette relecture échoue, l’action part sur la
  dernière lecture connue.
- Un rendez-vous disparu se cherche dans l’année à venir avant de compter comme annulé. Déplacé plus loin, il compte
  comme annulé.
- Vérifié le 2026-12-28 : un vrai agenda Google (agenda de test, sans invité), à l’heure réelle : rendez-vous fixe, déplacé,
  annulé ; la vraie application en copie isolée, fermée de force puis relancée. Non vérifié : Windows en marche, une vraie
  veille du Mac, un autre service qu’un agenda Google.

### A-39. Un passage qui n’avance plus est libéré (AP-185)

Chaque passage a une échéance, comptée en **temps d’éveil** : la veille ne compte pas. Elle recule à chaque chose que le
passage entreprend : la limite déjà appliquée, plus 5 minutes.

| Ce que fait le passage | Limite déjà appliquée | Libéré après (sans progrès) |
| --- | --- | --- |
| Fonction TypeScript | 3 min | 8 min |
| Fonction bash ou PowerShell | 2 min | 8 min |
| Fonction Python (installation des paquets comprise) | 15 + 2 min | 22 min |
| Script gardé (Code Mode, accords compris) | 17 min | 22 min |
| Étape capacité (décision, modèle, notification) | 10 min au plus | 15 min |
| Question à l’utilisateur | `maxMinutes` | `maxMinutes` + 5 min |
| Agent, revue et exception comprises | `maxMinutes` + 90 s | `maxMinutes` + 6 min 30 |
| Préparer le passage, écrire sa fin | aucune | 5 min |

- La boucle des plannings contrôle toutes les 15 s, sans toucher à la pastille (`automations/net.rs`).
- Libéré : `cut` et `stopped`, programmes arrêtés, agent arrêté, place rendue, « Passage interrompu : il n’avançait
  plus depuis N min » au Journal et au compte rendu. Le suivant part. Une écoute « En continu » est remplacée.
- Un passage libéré qui se réveille n’écrit ni état ni compte rendu, ne lance aucun agent et ne rend la place de personne.
- Une écoute dont le fil ne répond plus hors d’un passage est remplacée de même.
- **Alerte** (A-32) : un passage libéré, ou trois refus d’affilée « le passage précédent n’est pas fini » (un « Lancer » à
  la main ne compte pas). Une fois, puis « a repris » au premier passage réussi. Les refus pendant qu’un agent
  travaille ne comptent pas : il a sa propre durée, puis son échéance.
- **Veille** : un passage d’écoute qui échoue après que le poste a dormi n’écrit rien, et le suivant part tout de suite :
  la veille avait coupé sa connexion. Une vraie panne échoue encore au suivant, et se dit. S’il avait agi avant la
  coupure, ses lignes ne sont pas gardées non plus.

**Limites (A-39).** Une fonction Python dans son noyau ne s’arrête pas avec le passage. Un fil arrêté sur un verrou
reste là jusqu’au redémarrage (`watchman.rs`, AP-185).

### A-40. Une heure de planning manquée pendant la veille part une fois

Décision d’Alexandre du 2026-12-29. Avant, l’heure était perdue : le relevé, la liste de 7 h 30 ou le point de 20 h
manquaient après une nuit de veille.

**Règle.** Au réveil, chaque automatisation `cron` active dont une heure est passée pendant la veille part **une seule
fois**, même après dix passages manqués. Code : `automations/catch_up.rs`.

- **Trouver.** La boucle du planning garde l’instant de son dernier tour. Des minutes sautées : elle retient la dernière
  minute prévue entre les deux, lue à l’heure locale de chaque instant. Une heure sautée au passage à l’heure d’été ou
  une horloge reculée ne créent rien. Un poste figé sans dormir compte pareil.
- **Retenir.** Une heure par automatisation (colonne `missed_at`). Une plus récente la remplace. Elle survit à un
  redémarrage d’Alfred.
- **Attendre.** Elle part après 2 minutes d’éveil sans coupure de la boucle. Raison : macOS réveille le Mac des dizaines
  de fois par nuit pour son entretien (51 la nuit du 2026-12-28, 10 à 60 s), souvent sans réseau.
- **Ne pas doubler.** L’heure est abandonnée, sans rien lancer, si : l’automatisation a tourné depuis (à la main
  compris) ; elle est en pause, supprimée ou reprise ; son planning a changé ; son prochain passage normal est à
  5 minutes ou moins.
- **Une fois.** `missed_at` est effacé, en une instruction, avant de lancer. Si l’automatisation est occupée, l’heure
  reste, sans refus au Journal.
- **Se dire.** Le déclencheur s’appelle « rattrapage de 7 h 30 » (« rattrapage du 28/12 à 20 h 00 » pour un autre
  jour) : Journal, historique et ligne. Aucune notification en plus.
- **Le script reçoit** `input.event = { "missed": "2026-12-29T07:30:00+01:00" }` (étapes : `$event.missed`). Un passage
  normal n’a pas d’`event`.

**Ne change pas** : « En continu », « une fois » (A-37), agenda (A-38), planifications des modules, revues (A-29).

**Limites.**

- Une heure passée Alfred fermé reste perdue. Une heure déjà retenue avant la fermeture part à la réouverture, même
  plusieurs jours après.
- Un passage coupé par la veille n’est pas relancé : il a commencé.
- Les heures plus anciennes que la dernière sont perdues : un script qui traite « l’heure prévue » n’en voit qu’une.
- Un poste qui ne reste jamais éveillé 2 minutes ne rattrape rien.
- Non vérifié : une vraie veille du Mac, ses réveils d’entretien, Windows en marche (veille connectée comprise).

## Suites possibles (non faites)

- Les planifications déclarées par un module tournent dès leur déclaration, sans accord de l’utilisateur. Les faire passer par le même accord qu’une automatisation.
- Réveil d’Alfred par le système (launchd, Planificateur de tâches) pour un planning quand l’app est fermée.
- Accord étendu au code des fonctions d’une action déterministe (c’est fait pour un script, A-13).
- Choisir le harnais et le modèle d’un passage agentique.
