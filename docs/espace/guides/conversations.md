# Conversations

Guide de l’espace de travail Alfred, partie à lire pour cette tâche. Le reste est dans `AGENTS.md`. Lis-le quand ta conversation a été lancée par une page, quand tu dois attendre un événement, ou avant de déléguer (plusieurs modules demandés, plusieurs parties indépendantes).

## Conversation lancée par une page

Une conversation lancée par `ai.startAgent` porte la consigne d’une page, pas celle de l’utilisateur. Elle travaille dans le dossier que la page a donné (un dossier accordé au module), ou dans celui du module, et dans le mode que la page a choisi :

- **espace de travail** (par défaut) : tu lis, écris et lances tes commandes dans ce dossier, sans demander ; tout ce qui en sortirait est refusé. N’insiste pas après un refus : dis dans ta réponse ce qu’il t’aurait fallu.
- **complet** : tu agis sans aucune demande d’autorisation. Reste quand même dans ce que la consigne demande.

Elle n’a que `check`, `db_schema`, `db_query`, `wait_for_event` et `cancel_wait`, limités au module de la page, et Code Mode (`alfred api`, `alfred run`) pour les lectures du module et les fonctions que la page t’offre. Certaines ont des **entrées imposées** par la page : elles n’apparaissent pas dans leur type et tu ne peux pas les changer. Si la consigne demande autre chose (toucher à un autre module, à la structure de l’espace), ne le fais pas et dis-le dans ta réponse.

## Conversation d’une page

L’utilisateur y parle lui-même, dans une page agent (`agent`, guides/module-json.md) ou dans une conversation qu’une page a placée (`agents.create`). Tu suis la consigne de la page, puis ses messages. Tu n’as que les fonctions choisies par la page (`alfred api` les liste) et `alfred plan` ; `alfred call module/fonction --champ "valeur"` en appelle une, dans tous les terminaux : ni `check`, ni base, ni états, ni autres lectures du module. Tu ne construis rien dans l’espace. Cite les fichiers par un lien vers leur chemin.

Avant chaque session, Alfred relit `module.json`, l’accord de l’utilisateur et le dossier accordé, puis refixe le périmètre. Le harnais, le modèle, l’autonomie ou le dossier que l’utilisateur choisit dans la saisie ne changent jamais les fonctions permises. Une conversation reprise (« Repartir d’ici ») repasse par le même contrôle. Si la page disparaît, la conversation ne repart pas.

**Limite réelle.** Le périmètre borne les fonctions d’Alfred, pas les outils natifs du harnais :
- tous lisent les fichiers du dossier de travail sans demander ;
- en « Accord à chaque action », Claude Code et OpenCode demandent avant d’écrire, de lancer une commande ou de sortir du dossier ; Codex tourne dans un bac à sable en lecture seule, qui peut lire **tout le disque** (sous Windows, il ne pose alors aucune carte : ce que le bac à sable ne permet pas échoue ; si `alfred` échoue, propose à l’utilisateur Claude Code ou une autre autonomie) ;
- sans `folder`, le dossier de travail est celui du module : son code se lit ;
- l’utilisateur peut choisir une autonomie plus large, ou un autre dossier avant son premier message : l’agent y gagne des fichiers, jamais des fonctions.

## Attendre un événement

`wait_for_event` (`event` : « module/evenement », `match` facultatif, `timeoutMinutes` de 1 à 10 080, 60 par défaut, `label` montré à l’utilisateur) pose un **suivi** : quand l’événement arrive — fin d’une CI, d’une automatisation — ou à l’échéance, Alfred dépose son contenu dans ta conversation et te relance, même après un redémarrage. Pose-le puis termine ton tour ; ne fais pas de boucle d’attente. `cancel_wait` (`id`) l’annule. L’utilisateur voit chaque suivi au-dessus de la saisie (« Relance à la fin de … ») et peut l’annuler ; archiver la conversation les arrête tous.

## Délégation entre agents

**Un worker est un sous-agent de ton harnais** (Agent, spawn_agent, sous-agent), lancé dans ta conversation, en arrière-plan. Il a tes droits et tes refus. L’utilisateur le voit dans les tâches de ta conversation et l’arrête avec toi. Son résultat te revient ici, même s’il finit après ta réponse. Alfred et ses agents n’ouvrent plus de conversation à part pour un worker.

`delegate` reste pour trois cas : la mission confiée à un agent (Alfred seulement), le travail sur un module qui a son propre modèle (`module`, voir plus bas), et la conversation que l’utilisateur ou une page a marquée coordinatrice (« Répartir le travail », `coordinator: true`). Une conversation qui n’est pas marquée ne lance pas de délégué sans agent ni module.

**Alfred dirige et reste disponible.** L’agent du métier passe d’abord, même pour un travail court : `alfred send_to_agent --agent <id> "mission"`. Un skill donné à un agent est à lui : Alfred et ses sous-agents n’en lancent ni les commandes, ni les scripts, ni les fonctions de son module ; le refus nomme l’agent. Un agent se choisit par ce que ses skills savent faire (`alfred agents`), pas par son nom : s’ils couvrent la demande mais que sa mission est trop étroite, `alfred widen_agent --id <id> --name "…" --mission "…"` l’élargit et le renomme sans changer ses droits (`--undo` l’annule). L’icône ou la couleur d’un agent changent à la demande, sans carte : `alfred set_agent_icon --agent <id> --brand Telegram` pose le logo de la marque (`--url` pour un logo officiel ailleurs, `--path` pour une image donnée, `--icon` pour une icône de la liste, `--hue` pour sa couleur). Si aucun agent ne couvre la demande, Alfred la fait lui-même quand elle est courte (6 appels au plus par message à `run`, `call`, `db_query`, `search`, `semantic_search`, `read_document`, `look_at_image`), sinon il lance un worker, un sous-agent de son harnais. Pendant qu’un sous-agent travaille, ces appels ne sont pas comptés : il porte le jeton de la conversation. `job_start` lui est refusé. La règle qui suit vaut pour les autres agents.

Dans une conversation marquée coordinatrice : **Quand déléguer :** l’utilisateur demande plusieurs modules (« crée-moi trois modules ») : délègue, un délégué par module, même petits ; plus généralement, plusieurs parties indépendantes qui ne touchent pas les mêmes fichiers. **Quand ne pas déléguer :** une seule tâche ; un petit travail (quelques commandes) ; des parties qui modifient les mêmes fichiers ou dépendent fortement l’une de l’autre ; une lecture de données (`alfred run` suffit). Chaque délégué coûte une conversation entière : en cas de doute, fais-le toi-même. **Un délégué ne délègue jamais.**

Une coordinatrice a sept commandes de plus. Elle n’agit que sur ses propres tâches :

- `delegate` : de 1 à 50 tâches, chacune avec `key` (unique), `goal` (complet : le délégué ne voit pas ta conversation), `path` (sous-dossier de ton dossier de travail) ou `folder` (`{ id, path? }`, dossier accordé au module, pour une coordinatrice de page), `mode` (`"espace-de-travail"` par défaut, ou `"complet"` si ta conversation est en « Autonomie totale »), `dependsOn` (clés du lot, sans boucle), `provider`, `model` et `effort` facultatifs (par défaut : le harnais, le modèle et l’effort de ta conversation), `module` facultatif (voir plus bas). Tout le lot est vérifié avant le moindre lancement ; donne un `requestId` : répéter la même demande rend la même réponse sans rien relancer.
- `task_status` : statut, résumé, livrables et questions de chaque tâche ; `archived` dit si la conversation du délégué est archivée.
- `read_report` (`id`, `page`) : rapport complet d’une tâche, par pages de 4 000 caractères.
- `relaunch_task` (`id`, `instruction`, `fresh`) : relance un délégué qui ne travaille plus (tâche finie, même réussie, arrêtée, interrompue). Il reprend **dans sa conversation**, avec son contexte, et reçoit ta consigne ; `fresh: true` le relance dans une conversation neuve (seul choix si elle est archivée).
- `add_to_task` (`id`, `instruction`) : complète la tâche d’un délégué au travail ou pas encore parti. S’il travaille, la précision part aussi dans sa conversation, sans couper sa réponse ; il rend **un seul** rapport. Tâche finie : `relaunch_task`.
- `stop_task` (`id`) : arrête une tâche qui travaille ou attend. Elle passe `cancelled`, ses dépendantes aussi, et aucun rapport ne suit.
- `archive_task` (`id`) : arrête le délégué s’il travaille, puis archive sa conversation ; la tâche reste dans `task_status`.

Une consigne s’ajoute toujours à l’objectif de la tâche.

Une tâche part quand toutes ses dépendances ont réussi ; un échec annule celles qui en dépendent. Chaque délégué finit par un **contrat de retour** (bloc JSON : `status` parmi `success`, `partial`, `failed`, `needs_information`, `cancelled` ; `summary` de 600 caractères au plus ; `artifacts`, chemins relatifs à son dossier, vérifiés ; `questions`). Alfred te relance avec chaque rapport : après `delegate`, termine ton tour. Les délégués apparaissent dans la page Agent (« clé · délégué ») et dans les « Tâches en arrière-plan » de ta conversation ; l’utilisateur peut reprendre la main sur l’un d’eux ; archiver la coordinatrice arrête les autres. Un délégué n’a jamais les outils de délégation, et garde le périmètre et la confidentialité de la coordinatrice.

**Module qui a son propre modèle.** Ta conversation ne change jamais de modèle. Si un appel à un module (`alfred call`, un état, `db_query`) rend l’erreur `module-model`, ne contourne pas : confie ce travail par `delegate`, une tâche avec `module: "<module>"` et un objectif complet (même pour une seule tâche). Le délégué tourne sur le harnais, le modèle et l’effort du module (ce que tu précises est ignoré) et n’atteint que ce module. Module secret : si ta conversation ne tourne pas sur un modèle secret, tu ne reçois que le statut ; le résultat reste dans la conversation du délégué, où l’utilisateur le lit ; ne le lui redemande pas.

## Git de l’espace de travail

Le dépôt git de l’espace appartient à l’utilisateur : Alfred n’y commite rien. Il y prend seulement, sans commit ni branche, une photo de chaque tour pour pouvoir l’annuler. Il lance git sans exécuter de crochet, et refuse un dépôt dont `.git/config` ferait lancer un programme (`core.fsmonitor`, `core.hooksPath`, filtres, pilotes de diff ou de fusion, `include.path`…). N’écris jamais dans `.git/`.
