# Automatisations — décisions d’architecture

Décidé le 2026-11-25, sans questions à Alexandre (délégation). Chaque décision donne la raison. Code : `src-tauri/src/automations.rs` (cœur), `src/features/automations/AutomationsSettings.tsx` (page), `src/features/automations/agentRuns.ts` (passages agentiques), SDK : `automations.trigger`. Les actions (A-12 à A-17) ont été ajoutées le même jour, à la demande d’Alexandre.

## Ce qu’est une automatisation

Une automatisation exécute une **action** sans que l’utilisateur la lance lui-même. Elle a :

- un **nom** et un identifiant (tiré du nom) ;
- un **déclencheur** : planning cron, appel HTTP local, script, ou **un état qui change** (A-19) ;
- une **action**, parmi trois :
  - **déterministe** : une ou plusieurs étapes, dans l’ordre, chacune avec son entrée fixe et ses conditions : une fonction de n’importe quel module (avec son compte, `input.instance`), une capacité d’Alfred (A-22), et en dernier, si besoin, un agent (A-21) ;
  - **script** : une fonction de module qui enchaîne les autres avec sa propre logique ;
  - **agentique** : une conversation avec l’agent d’Alfred, ou avec l’agent d’une page (A-20) ;
- un état : **à valider**, **active**, **en pause**, ou **invalide** (fonction absente, planning illisible) ;
- un **historique** : chaque passage au Journal (type « Automatisation »).

## Décisions

### A-1. Un objet de l’utilisateur, à côté des planifications et webhooks des modules

Les planifications et webhooks déclarés par un module (`schedules.rs`, `webhooks.rs`) restent tels quels : ils font partie du module. L’automatisation est un objet **de l’utilisateur**, qui vise une fonction de n’importe quel module.

Raison : l’utilisateur veut faire tourner « ses » actions, pas modifier les modules ; un module installé depuis un marketplace est en lecture seule.

### A-2. Rangée dans la base d’Alfred, propre au poste

La définition, l’accord, le secret et l’état vivent dans la base d’Alfred (table `automations`, par espace), jamais dans le dossier de l’espace.

Raisons :
- le dossier de l’espace est versionné par git et écrit par l’agent : l’accord et le secret doivent rester hors de sa portée (comme `client_trust` et `webhook_secrets`) ;
- un espace partagé en équipe n’active rien chez un collègue : ce qui tourne sans personne se décide poste par poste.

Limite : une automatisation ne suit pas l’espace sur un autre ordinateur. Elle n’entre pas dans l’historique git (pas d’annulation par l’historique de l’espace).

### A-3. Accord : validée dans son état actuel, puis activée

Une automatisation ne part d’elle-même que si :
1. l’utilisateur l’a **validée** dans son état actuel ; l’empreinte couvre l’action (fonctions, entrées, comptes, conditions ; consigne et durée d’un agent ; code d’un script, A-13) et le déclencheur, pas le nom ;
2. elle est **active**.

- Créée ou modifiée par l’utilisateur dans la page : son geste vaut validation ; elle est active d’office à la création (interrupteur « Active » dans le formulaire).
- Créée ou modifiée par un agent (`create_automation`), pour une demande de l’utilisateur, une mission confiée ou un passage : active tout de suite (AP-44 et AP-93 de `docs/agents-et-pastille.md`). Un script dont le fichier change revient à valider ; l’agent le réactive en rappelant `create_automation`.
- En « Accord à chaque action » : « à valider » et en pause. L’utilisateur clique « Valider et activer ». Si l’agent renvoie la même définition, rien ne change.
- Proposée avec un agent (`propose_agent`, AP-20 de `docs/agents-et-pastille.md`) : la carte d’accord du cœur la montre (déclencheur, consigne) avec la fiche. L’« Autoriser » de l’utilisateur la valide et l’active dans l’état montré, si elle est nommée dans les `triggers` de la fiche ; changée entre la carte et la réponse, elle reste à valider. Une automatisation déjà active ou en pause n’est pas touchée.
- Hors de ce cas, l’agent n’a aucun outil pour valider, activer, lire le secret, ni supprimer une automatisation de l’utilisateur.
- « Exécuter maintenant » marche aussi en pause (geste de l’utilisateur), jamais sans validation.

Raison : même logique que les clients (empreinte, revalidation à chaque modification). Différence voulue : pour un client, l’agent peut valider ; ici non, car une automatisation exécute du code sans personne devant l’écran.

Limite : l’accord porte sur la cible, pas sur le **code** de la fonction. Si l’agent modifie la fonction ensuite, l’automatisation reste active (comme un client validé reste valide quand une page change).

### A-4. Planning : cron à cinq champs, heure locale, sans rattrapage

- Format : `minute heure jour-du-mois mois jour-de-la-semaine` ; `*`, `n`, `a-b`, `*/pas`, `a-b/pas`, listes ; 0 et 7 = dimanche ; raccourcis `@hourly`, `@daily`, `@weekly`, `@monthly`, `@yearly`. Pas de noms (`MON`, `JAN`). Quand le jour du mois et le jour de la semaine sont tous deux restreints, l’un ou l’autre suffit (règle classique de cron).
- Résolution : la minute. La boucle se réveille toutes les 15 secondes ; une minute ne part qu’une fois.
- **Pas de rattrapage** : une minute passée Alfred fermé, ordinateur en veille ou autre espace ouvert est perdue. Le prochain passage est affiché.

Raison : cron est le format que l’on connaît et que l’agent écrit sans erreur ; rattraper des passages manqués peut doubler une action (envoi, paiement). Les planifications des modules gardent leur règle (une heure fixe manquée part au réveil, le jour même).

### A-5. Appel HTTP local : webhook ou autre processus

- Adresse : `http://127.0.0.1:<port>/automations/<id>`, `POST` (et `GET`), **uniquement sur 127.0.0.1**. Pour un service sur Internet, l’utilisateur branche le tunnel de son choix.
- Un **secret par automatisation** (64 caractères hexadécimaux), créé par Alfred, régénérable. Preuves acceptées, comme les webhooks des modules : en-tête `X-Alfred-Secret`, `Authorization: Bearer`, paramètre `?secret=`, ou signature HMAC-SHA256 du corps (`X-Hub-Signature-256`, `X-Alfred-Signature`).
- Réponses : 200 avec la sortie ; 202 si la fonction dure plus de 25 s (elle continue) ; 401 sans preuve ; 403 si elle est à valider ou en pause ; 404 si elle n’existe pas ou ne se lance pas par HTTP ; 409 si le passage précédent tourne encore ; 500 si la fonction échoue (sans son message).
- La fonction reçoit l’appel dans `input.event` : `method`, `query`, `headers` (sans les en-têtes de preuve ni les cookies), `body`.
- Un **autre processus** du poste utilise la même adresse : la page donne une commande `curl` prête à copier.
- Port : fixe dans l’application publiée (**14732**, 14731 en développement), pour que l’adresse reste la même d’un lancement à l’autre. Si le port est pris, Alfred en prend un libre et la page montre la nouvelle adresse.

Raison : une seule voie d’entrée, déjà éprouvée par les webhooks des modules ; pas de nouvelle commande en ligne à installer.

### A-6. Script : par le SDK

Une automatisation au déclencheur « Script » se lance depuis une page, une fonction ou un script de l’espace : `automations.trigger(id, data)` (TypeScript), `alfred.automations.trigger(id, data)` (Python), `POST $ALFRED_SDK_URL/automations.trigger` (bash, PowerShell). L’appel attend la sortie. La fonction reçoit `input.event = { from: "module/fonction", data }`.

Raison : un script qui décide lui-même quand agir garde le cadre d’accord : il ne lance que ce que l’utilisateur a validé et activé.

### A-7. Entrée de la fonction

`input` = l’entrée fixe, plus `instance` (si un compte est choisi), plus `event` (ce qu’apporte le déclencheur). La clé `event` est réservée : une entrée fixe qui la contient est refusée.

Raison : le déclencheur ne peut jamais remplacer une valeur fixée par l’utilisateur (par exemple le compte visé).

### A-8. Un passage à la fois, tout au Journal

- Une automatisation ne tourne jamais deux fois en même temps ; un déclenchement pendant un passage est refusé et noté.
- Chaque passage écrit une ligne au Journal (type `automation`, sujet = identifiant) : déclencheur, fonction, durée, réussite ou échec, sortie (4 000 caractères au plus) ou message d’erreur. Les refus aussi (secret absent, à valider, en pause).
- La ligne de la page montre le dernier passage ; la section « Historique » lit le Journal.

### A-9. Ce qui marche quand Alfred est fermé

**Rien.** Ni planning, ni appel HTTP (connexion refusée), ni script. Les passages manqués ne sont pas rattrapés. Seules les automatisations de l’**espace ouvert** tournent.

Raison : Alfred n’installe aucun service système. Un service macOS (launchd) ou une tâche Windows pourrait réveiller Alfred plus tard ; ce n’est pas fait.

### A-10. Agent

Commandes de la CLI `alfred` : `create_automation` (créer ou modifier ; active, sauf en « Accord à chaque action », A-3), `list_automations`, `remove_automation` (seulement celles qu’il a créées). Une création affiche une notification « Automatisation … à valider ». `read_journal` accepte `kind: "automation"`. Instructions : `docs/espace/AGENTS.md` (section 2).

### A-11. Interface

Réglages → **Automatisations** (groupe Espace de travail, avant Journal). Rubrique en sections, composants socle-ui seulement (`SettingsPage`, `Modal`, `TextInput`, `Select`, `RadioButtonGroup`, `TextArea`, `Checkbox`, `LogViewer`, `Alert`). `/design check` : tout est prévu par socle-ui 1.19.1 (le corps d’une `Modal` espace ses champs ; « Active » est une `Checkbox`, car elle fait partie d’un formulaire qu’on envoie) ; aucune pièce ajoutée à socle-ui.
0. **À valider** (seulement s’il y en a) : celles que l’agent a préparées ou modifiées, avec « Valider et activer » (confirmation qui redit la fonction, le déclencheur, l’entrée et le compte). Elles n’ont pas « Exécuter maintenant ».
1. **Automatisations** : une ligne par automatisation (nom, déclencheur, fonction, dernier et prochain passage ; état en étiquette) ; actions : Valider et activer, Mettre en pause ou Activer, Exécuter maintenant, Modifier, Copier l’adresse, Copier la commande curl, Copier le secret, Régénérer le secret, Supprimer. Bouton de section « Nouvelle automatisation ».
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

### A-13. Action script : une fonction de module, son code dans l’accord

- Le script est une **fonction de module** ordinaire (TypeScript, Python avec `import alfred`, bash, PowerShell). Il reçoit `input.event` et appelle les autres fonctions par `functions.call`, avec la logique qu’il veut.
- « Nouveau script Python » et « Nouveau script TypeScript » créent un fichier modèle dans le module local **`automatisations`** (créé au besoin, sans page), sans jamais écraser un fichier. L’agent écrit ses scripts au même endroit (`declare_function`).
- L’empreinte validée contient le **code** du script : le fichier et sa déclaration (SHA-256). Toute modification, par l’utilisateur ou l’agent, remet l’automatisation « à valider » ; aucun passage ne part, même manuel.
- Les appels à des fonctions d’**autres modules** suivent l’accord habituel des modules : il est demandé au premier appel. Faites un passage manuel (« Exécuter maintenant ») juste après la validation, pour le donner devant l’écran.

Raison : réutiliser les fonctions évite un second moteur d’exécution (le cadre des fonctions TypeScript, le pont des scripts, l’environnement Python par module) ; l’accord porte enfin sur le code lui-même, ce que A-3 ne fait pas pour une simple fonction.

### A-14. Action agentique : une conversation neuve, lancée par la coquille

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
- **Il peut déléguer** (AP-25) : 5 tâches au plus par passage, à des délégués qui gardent ces limites, dans un sous-dossier de son dossier. Il les attend dans son tour (`task_status --wait`) ; ceux qui travaillent encore s’arrêtent à la fin du passage.
- **Il peut lancer des sous-agents de son harnais** (AP-87) : ils ont ses droits et s’arrêtent avec le passage, au plus tard
  à sa durée maximale. La limite de 5 tâches ne les compte pas.
- **Durée maximale** : 15 minutes par défaut, de 1 à 120. Au-delà, la coquille arrête la conversation ; le passage compte comme un échec.
- **Un passage à la fois** par automatisation (A-8) : chaque passage a sa propre conversation.
- Fiche avec la permission `brouillon` : ses écritures autres qu’un brouillon attendent l’accord, même pendant un passage (AP-32).

Raison : une fonction est le seul moyen d’agir que l’utilisateur a déjà jugé utile ; tout le reste demande sa présence.

### A-16. Journal : chaque étape, et le lien vers la conversation

- Une action à plusieurs étapes écrit une ligne par étape (« étape 2/3 module/fonction : réussie », « passée (« … » est faux) », « échec »), une ligne d’arrêt si `stopIf` est vrai, puis la ligne du passage (« planning → 3 étapes : … »). Une seule étape : la ligne du passage suffit.
- Un passage agentique porte l’identifiant de sa conversation (`detail.conversation`), même en échec. La ligne de l’automatisation garde la dernière conversation : l’action « Ouvrir la dernière conversation » l’ouvre dans la page Agent.

### A-17. Formulaire

Le formulaire choisit l’action (`RadioButtonGroup`) : les étapes en `Fieldset` (« Étape N » : fonction, compte, entrée JSON, « Lancer seulement si », « Arrêter ensuite si », « Continuer si elle échoue »), avec « Ajouter une étape » et « Retirer l’étape N » ; le script (choix de la fonction, « Nouveau script Python », « Nouveau script TypeScript », « Ouvrir le script ») ; l’agent (consigne en `TextArea`, durée maximale en `NumberField`). La modale passe en taille `lg`. `/design check` : tout est prévu par socle-ui 1.19.1. Limite connue : avec beaucoup d’étapes, le formulaire devient long pour une modale (la spec de `Modal` conseille une page pour un long formulaire) ; il reste dans la modale, comme la rubrique des Réglages.

### A-18. Action agentique dans une conversation existante

Une action agentique vise soit **une nouvelle conversation à chaque passage** (A-14, par défaut), soit **une conversation existante**, choisie par l’utilisateur dans le formulaire (`action.conversation`).

- **Le message** : chaque passage ajoute à la conversation la consigne, les règles du passage sans surveillance et les données du déclencheur (en contexte). Il commence par « Depuis l’automatisation « <nom> » : », qui le distingue d’un message de l’utilisateur.
- **Son tour** : si l’agent y travaille, le message entre dans la **file de messages** et part à la fin du tour en cours, sans le couper. Il n’est **pas** glissé dans le tour en cours par le pilotage de Claude Code (steer) : ce tour est celui de l’utilisateur, sans les limites A-15, et un message glissé y serait traité avec ses droits. La file garde chaque tour à un seul demandeur. Comme pour tout message en file, il ne part qu’après un tour fini normalement ; après une erreur ou un arrêt, il attend l’utilisateur.
- **Quelle fenêtre** : la fenêtre principale et celle des agents ont chacune leur copie d’une conversation, et un tour ne tourne que dans l’une d’elles. La fenêtre où la conversation a un tour en cours ou une file réserve la demande tout de suite ; les autres attendent 1,5 s avant de la réserver. Sans cette règle, une autre fenêtre, qui croit la conversation au repos, lançait un tour à côté de celui de l’utilisateur et le faisait perdre (constaté à l’essai). Seul l’état vivant de la fenêtre compte : le dernier tour enregistré est « en cours » pour toutes. Les fenêtres de page ne reçoivent pas ces demandes.
- **Durée maximale** : elle compte l’attente du tour. Dépassée, le message sort de la file s’il y est encore, ou le tour de l’automatisation est arrêté ; le tour de l’utilisateur n’est jamais touché.
- **Limites A-15** : le périmètre (appeler les fonctions, rien d’autre) est posé au début du tour de l’automatisation et rendu à sa fin (`automations.agentScope`) : le périmètre d’avant revient, et l’utilisateur retrouve sa conversation telle qu’il l’avait. Un tour interrompu par la fermeture d’Alfred ne le laisse pas : il est retiré au démarrage. Le harnais garde le mode de la conversation (AP-68) : toute conversation peut être visée, sauf en mode **« Toujours demander »**, où personne ne répondrait (le formulaire la grise, le passage échoue). La conversation d’une page reste « Seulement dans son dossier ». Son dossier est alors celui de la conversation.
- **Échecs clairs** : conversation supprimée, archivée ou passée en « Toujours demander » : le passage n’envoie rien et échoue ; le Journal dit pourquoi (« Passage impossible : la conversation « … » est archivée. ») et porte l’identifiant de la conversation. La ligne de l’automatisation le montre aussi, avant tout passage.
- **Accord** : la conversation visée fait partie de l’empreinte validée (elle est dans l’action). En changer remet l’automatisation « à valider ». Sans conversation visée, l’empreinte reste celle d’avant : les automatisations déjà validées le restent.
- **Agent** : `create_automation` prend `action.conversation` ; l’agent ne vise une conversation existante que si l’utilisateur le demande.

Raison : l’utilisateur peut vouloir suivre au même endroit le fil d’une tâche récurrente (un suivi quotidien, une conversation de veille), sans qu’une automatisation n’écrive jamais dans une conversation qu’il n’a pas choisie.

### A-20. Action agentique avec l’agent d’une page

Une action agentique peut viser **l’agent d’une page** (`action.page`, `{ reference: "module/page", document?: { id, title } }`) au lieu de l’agent d’Alfred. Formulaire : Action « Agent », puis « Quel agent » → « L’agent d’une page », la page, puis une conversation neuve (sur un document de la page, ou aucun) ou une conversation existante de cette page.

- **Quelles pages** : celles qui déclarent `agent` dans `module.json`, et celles qui placent leurs conversations (`AgentConversation`, `agents.create` du SDK) dès qu’elles en ont créé une. L’agent d’une page de ce second type est celui de sa dernière conversation : le cœur le fige pour la conversation du passage (`agent_page_specs`), comme `agents.create` le fait pour la page. Une page sans agent, absente ou à corriger rend l’automatisation « À corriger », avec la raison.
- **Réglée comme la page** : la conversation a l’origine d’une conversation de la page (`origin.reference`, `agent: true`, `document`). À chaque session, `agentPages.authorize` lui donne l’accord, le dossier, les fonctions et la consigne de la page, et les skills de son module ; son modèle est celui que la page prendrait (choix gardé pour la page, modèle réglé pour le module, modèle prévu par la page, puis « Dans les pages »). Un module secret n’a qu’un modèle secret : sinon le passage échoue avant d’ouvrir quoi que ce soit, et le cœur le refuserait aussi.
- **Sans surveillance** : elle tourne « Seulement dans son dossier » (le dossier de la page), et le message dit que personne ne regarde, sans offrir les autres fonctions de l’espace. Le document choisi lui est donné en contexte (titre et identifiant).
- **Où la retrouver** : dans la liste des conversations de la page, rangée avec son document ; le Journal et « Ouvrir la dernière conversation » y mènent aussi.
- **Conversation existante de la page** : comme A-18, sauf qu’elle doit être une conversation de cette page, et qu’elle garde le périmètre de sa page (aucun périmètre de l’automatisation n’est posé, `automations.agentScope` le refuse).
- **Accord** : la page et le document sont dans l’action, donc dans l’empreinte validée.

### A-19. Déclencheur « un état change »

Quatrième déclencheur : `{ "kind": "state", "state": "jira/tickets-du-filtre", "params": { "jql": "…" }, "instance": "acme" }` (`params` et `instance` facultatifs). Les états partagés sont décrits dans `docs/lectures-partagees.md`.

- **Départ** : quand le cœur range une nouvelle valeur de cet état, avec les mêmes paramètres normalisés (ordre indifférent) et le même compte (tout compte si `instance` est omis), l’automatisation part avec `event` = `{ state, params, instance }`. Une valeur identique ne change rien, donc ne déclenche rien. Les données d’exemple ne déclenchent jamais.
- **Abonnée** : active (validée et non en pause), elle compte comme abonnée de l’état. Le module fournisseur le rafraîchit donc selon sa politique, dans le cœur, même sans aucune page ouverte. En pause ou supprimée, elle ne l’est plus : si c’était le dernier abonné, le rafraîchissement s’arrête.
- **Un passage à la fois** (A-8) : un changement qui arrive pendant un passage ne relance pas l’automatisation ; le changement suivant la relancera.
- **Accord** : l’état, ses paramètres et le compte font partie de l’empreinte validée (ils sont dans le déclencheur). `check` refuse un état non déclaré, ou un paramètre que l’état n’a pas.
- Rien ne tourne quand Alfred est fermé (A-9) : le fournisseur ne rafraîchit pas, et l’automatisation ne part pas.

Raison : réagir à une donnée d’un service (un nouveau ticket dans un filtre, un CI qui passe au rouge) sans planning qui relit le service de son côté : la lecture est faite une fois, par le fournisseur, pour tous ses abonnés.

### A-21. Étape agent : une action déterministe finit par un agent

Décidé le 2026-12-20, par délégation (demande d’Alexandre : « toutes les 10 min, un script lit les mails ; s’il en trouve un important, l’agent Mails part avec ce mail »).

- Une étape peut lancer un agent au lieu d’une fonction : `{ "agent": { "id": "mails", "instruction": "…", "maxMinutes": 15, "conversation": "…", "page": { "reference": "module/page" } }, "input": {…}, "when": "…" }`.
  - **Quel agent** : `id` absent (ou `alfred`) : Alfred ; `id` : un agent à fiche, validé dans son état actuel ; `page` : l’agent d’une page (A-20). Builder est refusé : il construit, et personne ne regarde.
  - **Quelle conversation** : neuve à chaque passage, ou existante (`conversation`, comme A-18). Une conversation existante doit être celle de l’agent visé (la sienne, celle d’Alfred, ou une conversation de la page).
- **Une seule étape agent, en dernier.** Raisons : son passage dure des minutes ; sa sortie est un texte libre qu’aucune comparaison ne lit bien ; un passage garde une seule conversation, donc un seul lien au Journal et une seule activité dans la pastille. Après elle, il n’y a rien : `stopIf` et `onError: "continue"` y sont refusés. Le formulaire grise « Un agent » ailleurs qu’à la dernière étape, et une étape ajoutée vient avant l’agent.
- **`when`** comme les autres étapes : faux, l’étape est passée, aucune conversation ne s’ouvre, le passage réussit.
- **Données** : son `input` (références `$prev`, `$steps.N`, `$event` remplacées) part en contexte, sous « Données de l’automatisation », avec `event`. Une entrée vide donne la sortie de l’étape précédente (`prev`) : le cas courant marche sans référence. La consigne reste fixe (pas d’interpolation, comme A-12).
- **Même chemin que l’action agentique** (pas de second moteur) : Rust prépare le passage et la coquille le lance (`automation:agent`, A-14) ; mêmes limites sans surveillance (A-15, périmètre `automatisation:<id>`) ; même activité dans la pastille (AP-10) ; même Journal (A-16) : la ligne de l’étape et celle du passage portent `detail.conversation`, et « Ouvrir la dernière conversation » la retrouve. Un agent à fiche tient la conversation (`Conversation.agent`), avec sa charte et ses skills.
- **Vérifié à l’enregistrement** : agent inconnu, illisible ou à valider (« L’agent « … » attend votre accord dans Réglages › Agent. »), Builder, étape agent qui n’est pas la dernière, référence vers une étape à venir, consigne vide, durée hors de 1 à 120 minutes. Une fiche qui repasse « à valider » plus tard rend l’automatisation « À corriger », avec la raison ; au passage, l’étape échoue avec le même message.

### A-22. Étape capacité d’Alfred : sans script

- Une étape peut appeler une **capacité d’Alfred** au lieu d’une fonction : `{ "capability": "ai.decide", "input": { "text": "$prev.sujet", "question": "Important ?" } }`. La liste est courte et fermée (`CAPABILITIES`, `automations.rs`) :
  - `ai.decide` : oui ou non sur un texte (`text`, `question`, `type`, `choices`, `questions`, `preset`) ; rend `answer` et `probability`. Il remplace le script de tri le plus courant : l’étape suivante teste `$prev.answer == true`.
  - `ai.oneShot` : une réponse du modèle des pages, conforme à un schéma (`instruction`, `context`, `schema`).
  - `shell.notify` : Alfred le dit et le montre au nom du responsable (AP-51), et une notification reste dans la cloche
    (`title`, `description`, `tone`).
- **Aucun double** : chacune appelle le service que le SDK appelle déjà. `ai.decide` passe par `frame.ai.decide` (cœur) ; `ai.oneShot` par l’appel unique de la coquille (`oneShot`, demande `automation:oneShot`), avec le modèle des pages, son relais et son journal ; `shell.notify` par la notification de la coquille, comme `alfred notify` (`agent:notify`). Seuls les champs de la capacité passent, comme par le pont du SDK : un `subject` glissé dans l’entrée est refusé.
- **Pourquoi celles-là** : ce sont les trois gestes qu’un script d’automatisation fait le plus (trier, rédiger ou extraire, prévenir), et aucune n’écrit chez un service. Écartées : la mémoire (une automatisation sans personne y écrirait des faits non relus), la voix (parler sans personne devant l’écran), les fichiers et les clients (ils appartiennent à un module : une fonction les porte, avec ses accords). Une capacité qui écrirait chez un service suivrait l’accord habituel des écritures (carte d’accord, A-13) ; aucune n’est dans la liste.
- **Vérifié à l’enregistrement** : capacité inconnue, champ requis absent (`text`, `instruction` et `schema`, `title`), champ que la capacité ne prend pas, ton inconnu, titre de plus de 120 caractères, schéma qui n’est pas un objet, compte (`instance`) sur une étape qui n’est pas une fonction. Une valeur lue par référence se vérifie au passage : un titre trop long est coupé, une valeur vide fait échouer l’étape avec sa raison.

### A-23. Accord : l’empreinte couvre les nouvelles étapes

- L’empreinte validée (A-3) est l’action entière : pour une étape agent, l’agent, la page, la consigne, la durée, la conversation et l’entrée ; pour une capacité, son nom et son entrée. Changer l’un d’eux remet l’automatisation « à valider ».
- Une étape unique sans condition gardait la forme des premières automatisations (fonction, entrée, compte) ; une étape capacité ou agent prend toujours la forme complète, sinon la capacité ou l’agent sortiraient de l’empreinte. Les automatisations déjà validées gardent leur empreinte : une étape fonction se range comme avant (les champs nouveaux sont omis).
- Créée ou modifiée par l’agent (`create_automation`) : « à valider » et en pause, comme toujours. L’accord d’une fiche reste celui de la fiche (AP-6) : il n’entre pas dans l’empreinte de l’automatisation, mais une fiche à valider bloque le passage (A-21).

### A-24. Module secret : ses données ne quittent pas un modèle secret

Règle des modèles secrets (`ai_secret.rs`) : les données d’un module secret ne passent que par un modèle secret. Une chaîne d’étapes pourrait la contourner : une fonction d’un module secret, puis une étape qui donne sa sortie à un modèle public.

- Dès qu’une fonction d’un module secret a tourné dans le passage, `ai.decide` part avec ce module pour sujet (un service public est écarté, comme pour le module lui-même) et `ai.oneShot` avec ce module (un modèle secret seulement ; le cœur le vérifie à l’ouverture de la session).
- Une étape agent qui suit refuse de partir : « Le module « … » est secret : ses données ne partent pas vers un agent depuis une automatisation. » Raison : le modèle de la conversation est choisi par la coquille au lancement ; le cœur ne peut pas garantir avant l’envoi qu’il est secret. Limite assumée : pour faire traiter des données secrètes par un agent, l’utilisateur passe par une action agentique simple ou une conversation sur un modèle secret.

### A-25. Une étape agent compte parmi les déclencheurs de son agent

- Le panneau de droite d’un agent (AP-17, section « Déclencheurs », devenue « Automatisations » en A-27) montre les automatisations de sa fiche (AP-6) **et** celles dont l’étape agent le vise. Pour Alfred : les actions agentiques qu’aucune fiche ne réclame, et les étapes agent sans `id`.
- La fiche n’est pas modifiée : son champ `triggers` reste la liste des actions agentiques qui la lancent (A-14). Une étape agent nomme son agent elle-même ; l’écrire aussi dans la fiche créerait deux sources pour le même lien. La liste des déclencheurs du formulaire de la fiche ne propose donc pas les automatisations à étape agent.

Raison : l’utilisateur cherche « ce qui lance cet agent » dans le panneau de l’agent ; peu importe que le lien soit écrit dans la fiche ou dans l’automatisation.

### A-26. Formulaire des étapes

- Chaque étape (`Fieldset` « Étape N ») commence par « Ce que lance l’étape » (`Select`) : « Une fonction », « Une capacité d’Alfred », « Un agent ». « Un agent » est grisé sauf à la dernière étape.
- Fonction : comme avant (fonction, compte). Capacité : son choix (`Select`), avec son aide ; une entrée encore vide reçoit l’exemple de la capacité, ses champs requis prêts à remplir. Agent : l’agent (`Select` : Alfred, les agents à fiche validés, les agents des pages), la consigne (`TextArea`), la durée maximale (`NumberField`), la conversation (`Select` : « Une nouvelle conversation à chaque passage », puis les conversations de cet agent ; une conversation en « Toujours demander » est grisée), puis « Données pour l’agent (JSON) ». « Arrêter ensuite si » et « Continuer si elle échoue » n’existent pas pour l’étape agent.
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
- **Accord** : le responsable n’entre dans l’empreinte (A-3) que s’il tourne pour elle (exceptions confiées ou revue,
  A-28, A-29). Sans supervision, changer de responsable ne remet rien « à valider » : il ne fait que recevoir des
  comptes rendus. « Me prévenir quand elle agit » n’entre pas non plus dans l’empreinte : prévenir n’exécute rien.
  Une automatisation déjà validée garde son empreinte (le bloc `supervision` n’y entre que s’il réveille l’agent).
- Le panneau de droite d’un agent (AP-17) montre, dans « Automatisations » (ex-« Déclencheurs »), celles dont il est
  responsable et celles qui le lancent (A-25) ; « Responsable : X » quand c’est un autre agent (AP-28).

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
  s’en occupe déjà »). Une fiche à valider ou illisible : le tour ne part pas, et le Journal le dit avec la raison. Il
  ne remplace pas la « dernière conversation » du passage. La consigne lui dit de faire ce qui manque sans refaire ce
  qui a réussi, et de signaler une automatisation à corriger sans la changer.

### A-29. Revue régulière : une correction proposée, à valider

- `supervision.review` : `never` (défaut), `daily`, `weekly`. À 8 h 30, heure locale (le lundi pour `weekly`), la
  boucle du planning (A-4) lance la revue de chaque automatisation active, **seulement si elle a tourné** depuis la
  dernière revue (ou depuis un jour, une semaine). Une seule revue par minute prévue, même après un redémarrage
  (`last_review`). Raison : une heure fixe, connue, plutôt qu’un réglage de plus ; aucun tour quand rien n’a tourné.
- Le responsable reçoit la définition et au plus 50 comptes rendus, par le même chemin que l’exception (`purpose:
  "review"`), dans le périmètre `automatisation:<id>:revue` : les outils d’un passage, plus `create_automation`.
- Dans ce périmètre, `create_automation` ne crée rien : il **propose une correction** de cette seule automatisation,
  avec `reason` (une phrase, 300 caractères au plus), vérifiée comme une création. Elle est rangée à côté (`proposal`)
  ; la version validée **continue de tourner**. Raison : comme l’extension d’un agent (AP-20), couper une
  automatisation qui marche le temps d’un accord ferait perdre des passages.
- L’utilisateur la voit dans la page Activité (étiquette « Correction proposée », notification, ligne du Journal) :
  « Appliquer la correction » (confirmation avec la raison et la nouvelle action ; enregistrée comme par lui, donc
  validée) ou « Refuser la correction ». Enregistrer l’automatisation soi-même écarte la proposition.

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

### A-33. Carte d’accord unique : les automatisations qui lancent l’agent proposé

- La carte de `propose_agent` (AP-20) montre aussi les automatisations à valider dont l’étape agent vise l’agent
  proposé, ou dont il est responsable. Un « Autoriser » valide la fiche puis elles. Ferme la limite d’AP-18 à AP-21.
- Pour cela, `create_automation` (agent) accepte une étape agent qui vise un agent à fiche pas encore validé, ou pas
  encore proposé : elle naît « à valider », et `next` dit de passer par `propose_agent`. Une étape qui vise un autre
  agent inconnu reste invalide et hors de la carte. L’enregistrement par l’utilisateur refuse toujours un agent
  inconnu ou à valider (A-21).

### A-34. Formulaire : supervision et question

- « Ce que lance l’étape » gagne « Une question à l’utilisateur » : question, choix (un par ligne), titre et contenu
  à montrer (facultatifs), attente maximale. Pas d’entrée JSON.
- `Fieldset` « Agent responsable » : « Responsable » (`Select` : Alfred et les agents à fiche validés ; un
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

- Cœur : `automation_supervision.rs` (nouveau : responsable, comptes rendus, exceptions, revue, correction, échecs
  pas encore vus), `automations.rs` (champs `owner`, `supervision`, `proposal`, `unseen_failure`, `last_review` ;
  étape `ask` ; `Trace` du passage ; commandes `automations.applyProposal`, `declineProposal`, `report`, `seen`),
  `agent_tools.rs` (outil `automation_reports`, schéma de `create_automation`, périmètre de revue), `agent_roster.rs`
  (carte unique, compteur `alerts`, charte), `pill/` (question d’automatisation, `ask_and_wait`), `agents/session.rs`
  (`expect_own`). Textes du cœur dans les cinq langues.
- Coquille : `supervision.ts` (nouveau : « Reprendre avec », alertes), `AutomationForm.tsx`, `actions.tsx`,
  `ActivityPage.tsx`, `AgentDetails.tsx`, `agentZone.ts`, `AppShell.tsx`, `App.tsx` ; textes dans les cinq langues.
- Consigne d’Alfred : `docs/espace/AGENTS.md` (ligne des services), `docs/espace/marches/automatiser.md` (règle de
  découpage), `docs/espace/guides/fonction.md` (étape `ask`, responsable, supervision).
- Tests Rust : `automations::tests::the_owner_is_alfred_unless_another_agent_is_chosen`,
  `each_run_leaves_a_report_without_a_turn`, `a_report_reads_decisions_and_what_was_created`,
  `an_exception_wakes_the_owner_and_a_normal_run_does_not`, `a_review_proposes_a_correction_to_validate`,
  `an_ask_step_waits_for_the_answer_of_the_user` (oui, non, sans réponse), `a_failure_always_warns_until_seen` ;
  `agent_roster::tests::one_card_approves_the_agent_and_the_automations_that_launch_it_or_that_it_owns`.
- Vitest : `AutomationForm.test.tsx` (responsable, supervision, question ; défaut ; cœur muet), `agentDetails.test.tsx`
  (automatisations dont il répond, « Reprendre avec »), `supervision.test.ts` (« Reprendre avec », alertes, cœur
  muet), `agentEntries.test.tsx` (compteur d’échecs).

**Limites (A-27 à A-34).**

- Une question qui attend garde la place du passage (A-8) : un planning qui revient pendant l’attente est sauté.
- « Ce qui a été créé » est deviné d’après les noms de champs des sorties ; une fonction qui rend autre chose
  n’apparaît que par sa sortie.
- L’heure de la revue est fixe (8 h 30) ; une revue manquée (Alfred fermé) n’est pas rattrapée, comme un planning (A-4).
- Non vérifié : un vrai harnais (Claude, Codex, OpenCode) qui lit les comptes rendus, traite une exception ou propose
  une correction ; la vraie application ; Windows ; un vrai module mail ou Jira.

## Suites possibles (non faites)

- Les planifications déclarées par un module tournent dès leur déclaration, sans accord de l’utilisateur. Les faire passer par le même accord qu’une automatisation.
- Réveil d’Alfred par le système (launchd, Planificateur de tâches) pour un planning quand l’app est fermée.
- Accord étendu au code des fonctions d’une action déterministe (c’est fait pour un script, A-13).
- Choisir le harnais et le modèle d’un passage agentique.
