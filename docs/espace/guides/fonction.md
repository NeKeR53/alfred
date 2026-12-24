# Fonctions

Guide de l’espace de travail Alfred, partie à lire pour cette tâche. Le reste est dans `AGENTS.md`.

Une fonction sert une page ou un module qui existe. Pour un agent seul : un skill et un script gardé (AGENTS.md, section 2).

## Variantes

### Fonction

`declare_function` (`module` existant, `id`, `description`, schémas `input` et `output`, `effect`, `tests` ; pour une lecture d’un service, `state` ou `entity` ; pour une écriture d’un module à états, `touches` (les seuls états à relire) ou `entity`), écris le fichier renvoyé, `check` (qui lance ses tests de lecture), puis essaie une lecture avec `alfred run` (`--examples` pour ses données d’exemple). Une écriture qui ne fait qu’un brouillon chez le service, sans rien envoyer, déclare aussi `draft: true` (guide `module-json`). Redéclarer sans `effect`, sans `draft` ou sans `tests` garde ceux déjà déclarés.

### Fonction en script

Quand il faut le disque, une commande du poste ou une bibliothèque Python, ajoute `runtime` à `declare_function` : `bash` (`.sh`), `pwsh` (`.ps1`) ou `python` (`.py`). Le script lit l’entrée en JSON sur stdin et écrit sa sortie sur stdout (du JSON de préférence) ; il tourne avec les droits de l’utilisateur, dans le dossier du module. Il joint la base, les fichiers, les clients et les autres services du module par le pont du SDK (`ALFRED_SDK_URL`, `ALFRED_SDK_TOKEN`), jamais un secret. **En Python, écris `import alfred`** (rien à installer) : `alfred.db`, `alfred.client("jira").get(...)`, `alfred.files`, `alfred.secrets`, `alfred.events.publish`, `alfred.channels.open("nom")` pour la progression que la page lit avec `useChannel("<module>:nom")`, `alfred.notify`, `alfred.log`, erreurs `alfred.AlfredError`. Le code a les accès de son module, ni plus ni moins ; n’écris jamais `ALFRED_SDK_TOKEN` nulle part. Contrat complet, API et exemple Jira → base dans SDK.md, § 2 (« SDK Python »). Un interpréteur absent apparaît dans `check` : dis à l’utilisateur lequel installer.

### Python vivant (noyau du module)

Quand une page doit garder un état Python entre deux appels (un graphe chargé une fois, un modèle, un gros tableau qu’on filtre à chaque clic), écris des classes dans `modules/<module>/python/<fichier>.py` et appelle-les depuis la page : `const { object } = usePythonObject("analyse.Graphe", { source }, [source])`, puis `object.call("filtrer", { seuil: 3 })` ; une fonction libre par `python.run("analyse.resumer", args)`. Un objet JSON devient des arguments nommés. Le noyau démarre au premier appel, s’arrête après 10 minutes sans appel et redémarre quand un `.py` du module change : les objets sont alors perdus, la page les recrée (`isPythonObjectLost`, `recreate()`). Un calcul long annonce son avancement par `from alfred_kernel import progress` et la page le lit avec `start()` et `usePythonChannel`. `print` va au journal du module. Un appel à la fois par module ; délai 120 s par défaut (`timeout`). Pour un calcul sans état, garde une fonction en script. Une fonction `runtime: "python"` peut passer par le noyau avec `kernel: true` (`def main(input):` dans son fichier). Contrat et exemple complet dans SDK.md, § 19.

### Paquets Python

`pandas`, `openpyxl`, `requests`… : déclare-les dans `python.requirements` du `module.json` (`"python": { "requirements": ["pandas>=2.2"], "version": "3.12" }`, `version` facultative). N’écris jamais `pip install` dans un script, ne crée pas d’environnement toi-même, n’ajoute pas de `requirements.txt` : Alfred installe les paquets avec uv, dans un environnement propre au module (hors git), au premier appel d’une fonction Python, et le refait quand la liste change. Une ligne par paquet, sans option pip. `check` signale (dans `structure`) une déclaration à corriger et l’absence de uv ; le premier appel peut prendre une minute, les suivants sont immédiats, même hors ligne. Un échec d’installation est le message d’erreur de l’appel ; l’appel suivant recommence l’installation. Exemple dans SDK.md, § 2.

### Programme du poste

`ffmpeg`, `pandoc`, `git`… : depuis une page ou une fonction TypeScript : `commands.run("pandoc", ["--version"])`, sans shell (SDK.md, section 16) ; accorde le programme avec `grant_access` (`command`). Pour un enchaînement de commandes, une fonction en script.

### Webhook

Déclare la fonction, puis `declare_webhook` (`module`, `id`, `description`, `function` : identifiant local de la fonction). L’outil renvoie l’adresse locale `http://127.0.0.1:<port>/hooks/<module>/<id>` ; le service l’appelle avec le secret du webhook, que tu ne vois jamais : l’utilisateur le lit sur la page Activité, dans le « … » du webhook. `remove_webhook` (`hook` : « module/id ») le retire.

### Travail long

Plus de 120 secondes : import complet, relevé de toutes les pages d’une API : une **tâche de fond**. Écris une fonction qui traite un lot par appel et rend son état (`{ state, progress, message }`, puis `{ done: true, result }`), et lance-la avec `jobs.start` (SDK.md, section 11). Ne boucle jamais toute une synchronisation dans une seule fonction.

### Réagir à un autre module

Quand un ticket est créé dans Support, créer une tâche : un **événement**. Le module source le déclare dans `events.publishes` et le publie avec `events.publish` ; le module qui réagit déclare `events.subscribes` avec une de ses fonctions (SDK.md, section 13). N’appelle pas la fonction de l’autre module à la place, et ne fais pas lire ses tables.

### Automatisation

Demandée par l’utilisateur : « lance X tous les matins », « exécute Y quand Z appelle » : `create_automation` avec `name`, `trigger` (`{ "kind": "cron", "cron": "0 8 * * 1-5" }`, `{ "kind": "webhook" }`, `{ "kind": "script" }`, `{ "kind": "continuous" }` (« Écoute en continu », plus bas), ou `{ "kind": "state", "state": "jira/tickets-du-filtre", "params": { "jql": "…" } }` quand un état partagé change : active, elle compte comme abonnée et le fournisseur rafraîchit l’état même sans page ouverte ; `event` vaut alors `{ state, params, instance }`) et une action :
- **étapes** (`{ "kind": "steps", "steps": [...] }`) : des fonctions dans l’ordre, de n’importe quel module, ou des scripts gardés de ton carnet (`"function": "scripts/<nom>.ts"`). Dans `input`, un texte `"$prev.total"`, `"$event.body.id"` ou `"$steps.1.items"` est remplacé par la valeur lue (`"$$…"` garde un `$`). `when` (l’étape ne part que si) et `stopIf` (arrêter après l’étape si) : **une seule comparaison**, « $prev.total > 0 », opérateurs `==` `!=` `>` `>=` `<` `<=` `contient` `existe` `vide` `non-vide`. `onError: "continue"` poursuit après un échec (`$prev` vaut alors `{ error }`). Une étape peut appeler une **capacité d’Alfred** au lieu d’une fonction : `{ "capability": "ai.decide", "input": { "text": "$prev.sujet", "question": "Important ?" } }` (rend `answer` et `probability`), `ai.oneShot` (`instruction`, `context`, `schema`) ou `shell.notify` (`title`, `description`, `tone` ; `show`, le contenu qu’« Ouvrir » montre en grand). La **dernière** étape peut lancer un **agent**, une seule fois : `{ "agent": { "id": "mails", "instruction": "…", "maxMinutes": 15 }, "input": { "mail": "$prev.mail" }, "when": "$prev.answer == true" }` ; `id` d’un agent à fiche validé (`alfred agents`), omis pour toi ; son `input` part en contexte (vide : la sortie de l’étape d’avant) ; `conversation` et `page` comme pour l’action agent. Une étape peut aussi **demander à l’utilisateur** : `{ "ask": { "question": "Je crée le ticket ?", "choices": ["Créer", "Ignorer"], "show": { "label": "Brouillon", "body": "$prev.brouillon" }, "maxMinutes": 60 } }` ; la carte de la pastille (question de 120 caractères, 4 choix de 20 caractères au plus, 2 avec `show`) ; sa sortie `{ answer, choice }` (`choice` : rang, à partir de 1) ; sans réponse à temps, le passage s’arrête, sans échec. Prends ceci quand la logique tient en conditions simples, même si elle finit par un jugement : « toutes les 10 min, lis les mails ; s’il y en a un important, l’agent Mails le traite » ;
- **script** (`{ "kind": "script", "function": "scripts/<nom>.ts" }`) : un **script gardé** de ton carnet, avec la logique voulue, sans module ni fonction à créer. Ce qu’il peut appeler, ses limites et un exemple entier : `alfred guide script`. Il tourne avec tes droits et tes skills, et rend par `return { … }` ce que lisent `$prev`, `when` et `stopIf`. Il montre un mail ou un document en grand par `await api.alfred.ask_user({ question, show })`, sans agent ni attente (`alfred guide automatiser`, « Relève puis montre »). Une fonction d’un module qui existe marche aussi (`"function": "module/fonction"`), comme celles du module `automatisations`, que la page Automatisations crée ;
- **agent** (`{ "kind": "agent", "instruction": "…", "maxMinutes": 15 }`) : une conversation avec toi, sans surveillance. Elle reçoit la consigne et les données du déclencheur, a les moyens de l’agent dans son fil (fonctions, skills, commandes, fichiers), sans changer ni page, ni module, ni réglage. Prends-la seulement quand il faut juger ou rédiger. Par défaut, chaque passage ouvre sa conversation ; avec `conversation` (identifiant d’une conversation existante ; celle d’une page doit être en mode « Seulement dans son dossier »), chaque passage y poste son message, qui attend son tour si l’agent y travaille. Ne vise une conversation existante que si l’utilisateur le demande. Avec `page` (`{ "reference": "module/page", "document": { "id": "…", "title": "…" } }`), c’est l’agent de cette page qui tient la conversation, réglé comme elle (consigne, fonctions, dossier, modèle, modèle secret du module, skills du module) ; la conversation se range dans la page, avec son document. Avec `page` et `conversation`, la conversation doit être de cette page.

Forme courte : `function` (+ `input`, `instance`) pour une seule fonction. Chaque fonction reçoit `input`, plus `instance` et `event` (corps, en-têtes et paramètres de l’appel HTTP ; ou `{ from, data }` d’un script). L’automatisation est active tout de suite, dans tout mode ; modifiée, elle le reste. Suis `next`. Tu ne vois jamais son secret. **Responsable** (`owner`) : l’agent de la responsabilité (la décision, le service où il écrit) ; omis, l’agent que l’action lance, sinon toi. Il reçoit le compte rendu de chaque passage sans être lancé (`automation_reports` les lit). `supervision` : `exceptions` (un échec, ou `exceptionIf` vraie, « $steps.1.confidence < 0.7 », le lance avec le compte rendu), `review` (`daily` ou `weekly` : il relit les passages et peut corriger l’automatisation, `create_automation` avec `reason`), `notify` (prévenir l’utilisateur quand elle agit). Un échec prévient toujours l’utilisateur. `list_automations` donne leur état, leur responsable et leur dernier passage, `read_journal` (`kind: "automation"`) l’historique, étape par étape. Rien ne tourne quand Alfred est fermé : dis-le si l’utilisateur l’attend.

### Écoute en continu

`"trigger": { "kind": "continuous" }` : l’action repart dès que le passage d’avant finit, tant qu’Alfred est ouvert. Pour un service qui garde la connexion ouverte jusqu’à ce qu’il ait quelque chose (attente longue) : un message reçoit sa réponse en moins d’une seconde. Pas pour un relevé ordinaire, qui répond tout de suite : prends `cron` ou un état. Pas d’action `agent` : chaque passage lui coûterait un tour.

- Le script attend dans son appel au service, 50 s au plus (un script a 60 s, une fonction 120 s).
- Rien reçu : il rend `{ idle: true }`. Ce passage ne laisse aucune trace, et les étapes suivantes ne partent pas. Tout autre résultat s’écrit comme d’habitude.
- Service injoignable : il lève une erreur. Elle se voit une fois ; Alfred réessaie de plus en plus rarement (1 s à 60 s), puis dit que l’écoute a repris.
- Quelque chose est arrivé : il retient où il en est (`notebook_write`), confie le travail par `await api.alfred.tell_agent({ … })`, qui n’attend pas, et rend son résultat. L’écoute repart pendant que l’agent travaille.
- Alfred laisse 1 s au moins entre deux départs : un passage plus long repart tout de suite.

### Planification

Déclare la fonction, puis `declare_schedule` (`module`, `id`, `description`, `function`, `everyMinutes`, `everySeconds` **ou** `at`, `input`). `everySeconds` (au moins 5) sert aux relevés rapprochés, comme l’état d’une exécution en cours ; la fonction rend alors `{ nextInSeconds }` pour se rapprocher pendant l’exécution et s’espacer au repos (SDK.md, section 5). Elle ne tourne que pendant qu’Alfred est ouvert. `remove_schedule` (`schedule` : « module/id ») la retire.

## Tests d’une fonction

Écris les tests **avec** la fonction, dans `declare_function` (`tests`), au moins un par fonction :

- `name` : ce que vérifie le test, en mots simples (« Liste les tickets ouverts ») ;
- `input` : une entrée réaliste, qui marche sur le compte de l’utilisateur (un projet, une boîte qui existent : demande-les-lui, ou lis-les avec une fonction de liste) ;
- `expect` : `schema` (la sortie suit le schéma `output`, vrai par défaut), `has` (chemins présents, `issues.0.key`), `nonEmpty` (liste, texte ou objet non vide ; `""` désigne la sortie elle-même), `equals` (valeur attendue par chemin) ;
- test d’écriture : `target` (`field` : chemin dans l’entrée, `label` : « Ticket de test », `hint`) ; l’utilisateur saisit la cible au moment de lancer le test, et elle remplace `input[field]`.

Les tests d’une fonction `effect: "read"` se lancent d’office : `check` lance ceux qui ne sont pas réussis dans l’état actuel de la fonction et les rapporte dans `tests.failed`, avec la sortie reçue. **Ne rends pas la main avec un test de lecture en échec** : corrige la fonction (ou le test, s’il attend à tort). Ceux d’une écriture (ou d’une fonction sans `effect`) ne se lancent jamais d’office ni en boucle : seul l’utilisateur les lance, sur la page Création, dans la page du module, « Tester », sur la cible de test qu’il choisit. Dis-lui qu’il peut le faire. Modifier une fonction (déclaration ou fichier) la remet « à vérifier ».

Les tests vérifient la fonction **contre le vrai service** ; les données d’exemple (plus bas) servent à afficher ses pages **sans** lui. Les deux s’écrivent ensemble, mais ne se remplacent pas : tant que le module est en mode « données d’exemple », ses tests ne se lancent pas (`skipped`).

## Données d’exemple

Toute fonction de connecteur (qui déclare un service dans `uses.clients`) reçoit, **dès son écriture**, deux ou trois réponses d’exemple dans `declare_function` (`examples`) : `name` (ce que montre l’exemple, « Trois tickets ouverts »), `input` (l’entrée à laquelle il répond), `output` (la sortie rendue). Elles permettent de voir et de développer les pages d’un module **sans pouvoir se connecter** au service.

- **Réalistes et au format exact du service** : la sortie est celle que la fonction rendrait vraiment (mêmes champs, mêmes types, valeurs plausibles : clés `ALF-12`, dates ISO, noms crédibles), conforme au schéma `output` ; `check` vérifie chaque sortie d’exemple contre ce schéma et signale une fonction de connecteur sans exemple.
- **Cohérentes entre elles** : mêmes identifiants d’une fonction à l’autre, pour qu’une liste et son détail s’enchaînent (le ticket `ALF-12` de `lister-tickets` a son exemple dans `lire-ticket` avec `input: { "cle": "ALF-12" }`).
- **Variées** : un cas courant, un cas vide ou limite (aucun ticket), un cas chargé si la page doit le supporter.
- Pour une écriture (`effect: "write"`), l’exemple rend ce que le service répondrait (le ticket créé) : rien n’est créé nulle part.

En mode exemple, l’appel d’une fonction de connecteur rend l’exemple dont l’`input` est identique à l’appel, sinon celui qui partage le plus de champs fournis (même valeur), sinon le premier ; sans exemple, l’appel échoue (« Cette fonction n’a pas encore de données d’exemple »). Une fonction qui n’utilise aucun service s’exécute normalement, mais ce qu’elle appelle passe aussi par les exemples, et **aucune requête ne part vers un service** : `client(id)` échoue avec une erreur claire. Les dépendances (`requires`) suivent le même mode quand le module les appelle. Les écritures dans la base du module (`db.execute`), elles, restent réelles. Tant que le mode est actif, tout ce qui appelle les fonctions du module (agent, webhook, planification, tâche de fond) reçoit aussi les exemples.

Le mode se règle module par module, par l’utilisateur : bouton « Voir avec des données d’exemple » de la page d’attente d’une page à qui il manque un compte, ou interrupteur « Montrer des données d’exemple » de la page du module (Réglages › Modules) ; une pastille « Exemple » le rappelle dans la barre du haut de la page, et son menu le quitte. **Quand l’utilisateur ne peut pas se connecter** (pas encore de compte, accès en attente, service indisponible), propose-le-lui. S’il a demandé lui-même des données d’exemple, active le mode à la livraison avec `show_examples` (`module`) : il voit sa page remplie sans rien faire, et la pastille « Exemple » le quitte. Toi, vérifie la page dans ce mode avec `page_screenshot` ou `page_snapshot` et `--examples` (la page se charge alors même sans compte), et essaie une lecture avec `alfred run --examples` : aucune ne joint le service.
