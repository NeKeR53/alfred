# Agents et pastille — décisions

Décidé le 2026-12-19 avec Alexandre, puis délégué sans autre question. Chaque décision donne sa raison. Modèle inspiré
d’Argos (`~/Workspace/Argos`, Assistant / Agents / Workers), sans son visuel. Maquette validée :
`docs/maquettes/pastille.html`.

Les maquettes, captures et analyses citées ici sont retirées du dépôt depuis le 2026-12-30. Elles se relisent dans
l’historique : `git show ff57969:docs/maquettes/pastille.html`.

## Le modèle : trois couches, un seul socle

| Couche | Rôle |
| --- | --- |
| Capacités (skills et CLI) | Les mains. Un skill installé expose ses fonctions à tout le monde. |
| Pages (modules) | Les yeux. Une page croise plusieurs sources pour une tâche ; elle ne recopie pas un service. |
| Agents | La tête. Ils lisent, préparent et proposent. |

Les trois couches partagent les mêmes fonctions et la même mémoire.

## Qui fait quoi (résumé en vigueur, 2026-12-22)

Ce résumé dit la règle actuelle. Une décision plus ancienne qui dit autre chose est remplacée. L’audit et la matrice des
droits sont dans `docs/audit-agents.md`.

| Rôle | Ce qu’il fait | Ce qui le borne | Décisions |
| --- | --- | --- | --- |
| Alfred | Il dirige. Dans l’ordre : l’agent dont le métier **ou les skills** couvrent la demande ; sinon une petite tâche, lui-même ; sinon un worker. Si le besoin peut revenir, il propose un agent. | Un rappel après six appels par message, sans refus. Jamais le skill d’un agent. Il ne construit pas : c’est Builder. | AP-35, AP-82, AP-85 |
| Agent | Tout ce que ses skills et ses accès permettent, dans son fil comme en automatisation, avec le mode d’Alfred. | Sa fiche, et le mode que l’utilisateur pose sur son fil. | AP-44, AP-67, AP-68 |
| Worker | Un sous-agent natif du harnais, lancé dans la conversation : le travail confié, avec ses droits. | Les refus de sa conversation. Il s’arrête avec elle. | AP-87 |
| Délégué | Conversation à part, seulement pour une page, une conversation marquée, un passage ou un module à son modèle. | Les outils de sa coordinatrice, sauf déléguer encore. | AP-22, AP-25, AP-68, AP-87, AP-93 |

- **Choisir.** Par ce que les skills savent faire, pas par le nom de l’agent. Une fiche trop étroite s’élargit et se
  renomme, sans doublon et sans nouveau droit (AP-85).
- **Donner un ordre.** L’utilisateur le fait : son message, la mission qu’Alfred ou un agent transmet, l’automatisation
  qu’il a validée. Une mission confiée vaut demande de l’utilisateur. Alfred ne renvoie jamais l’utilisateur vers un
  agent : il confie et rend compte. (AP-86 est retiré le 2026-12-22.)
- **Donner un droit, créer un agent ou une automatisation.** Toute demande le fait : l’utilisateur, une mission
  confiée, un passage. Seule l’autonomie « Accord à chaque action » montre une carte (AP-93).
- **Garde-fous.** La frontière d’un agent est son dossier et les permissions de sa fiche. Dedans, ce qui est demandé
  se fait ; dehors, un refus dit ce qui manque. Le bac à sable reste. Builder fait aussi l’automatisation ou l’agent
  qu’on lui demande. La liste de ce qui refuse encore, et pourquoi : `docs/garde-fous.md`.
- **Arrêter.** « Arrêter » coupe tout ce qui a été lancé (AP-80, AP-81).
- **Envoyer.** L’accord avant un envoi s’écrit dans les consignes ou les règles de l’agent (AP-95).

## Décisions

### AP-1. Alfred vit en arrière-plan

- Fermer la fenêtre principale ne quitte pas Alfred : la fenêtre se cache. Une icône reste dans la barre des menus
  (macOS) ou la zone de notification (Windows), avec un menu : Ouvrir Alfred, Parler à Alfred, Quitter.
- « Quitter » (menu de l’icône, Cmd+Q) arrête vraiment Alfred.
- Réglage « Quand l’ordinateur démarre : Alfred démarre aussi » (plugin autostart), éteint par défaut ; au démarrage automatique,
  Alfred part caché.
- Réglage « Quand je ferme la fenêtre : Alfred reste là », allumé par défaut.

Raison : les automatisations, la pastille et les propositions n’ont de sens que si Alfred tourne sans sa fenêtre. Un
démon séparé (comme Argos) coûterait cher : le cœur Rust vit déjà dans le processus Tauri. On le fera seulement si un
vrai besoin apparaît.

**Réalisé (2026-12-19).**

- Icône : `src-tauri/src/entry/background.rs`, fonction `tray-icon` de Tauri 2. Menu Ouvrir Alfred, Parler à Alfred,
  Quitter Alfred, dans les cinq langues (`src-tauri/locales`), refait quand la langue change. Un smoking en une
  couleur, le même sous Windows et macOS ; clic gauche : Alfred parle, clic droit : le menu (AP-103).
- « Parler à Alfred » émet l’événement `alfred:talk` vers toutes les fenêtres, puis montre la fenêtre principale. La
  pastille (AP-2) l’écoutera.
- Fermeture : `CloseRequested` de la fenêtre principale → `prevent_close` + `hide`, si le réglage est allumé
  (`background::on_close`, valeur gardée en mémoire : la croix ne lit pas la base). L’interface le sait par
  `alfred_close_hides` (`src/shell/windowClose.ts`) : elle enregistre les conversations, sans arrêter les CLI
  d’agents ni détruire la fenêtre. Un enregistrement en échec va dans les notifications d’Alfred. Réglage éteint :
  fermeture comme avant (enregistrer, arrêter les agents, fermer les fenêtres de page, quitter).
- Les fenêtres de page et la fenêtre Agent détachée se ferment toujours normalement. Fenêtre principale cachée,
  elles restent ouvertes.
- Réaffichage : menu de l’icône, clic sur l’icône du Dock (`RunEvent::Reopen`), second lancement (single-instance),
  `alfred_show_main_window` (déjà là).
- Quitter : « Quitter Alfred » appelle `app.exit(0)` ; Cmd+Q passe par le menu d’application de macOS. Les deux
  passent par `RunEvent::Exit` (arrêt des agents et des noyaux Python).
- Démarrage caché : la fenêtre principale est créée `visible: false` (deux configurations) et `setup` la montre, sauf
  avec `--hidden`. `tauri-plugin-window-state` ne garde plus la visibilité : sinon, cachée puis quittée, elle
  reviendrait cachée.
- Ouverture de session : `tauri-plugin-autostart` 2 (agent de lancement `~/Library/LaunchAgents` sous macOS, clé Run
  sous Windows), avec l’argument `--hidden`. L’état vient du système à chaque lecture : un retrait dans les réglages
  du système se voit.
- Réglages › Vous › Arrière-plan (nouvelle rubrique : la rubrique « Général » n’existe plus depuis les îlots) : deux
  interrupteurs socle-ui. Commandes `background.settings` et `background.set`. Effet immédiat ; si le cœur refuse,
  l’interrupteur revient et un message le dit. Un état du système illisible est dit dans un encart, avec Réessayer ;
  l’interrupteur reste inactif au lieu de se montrer éteint.
- Fenêtre cachée, rien ne s’arrête : les boucles du cœur (planifications, automatisations, tâches, mémoire) ne
  dépendent d’aucune fenêtre ; la webview principale reste vivante (cachée, pas détruite, `backgroundThrottling`
  désactivé), donc les suivis d’agents et la délégation, qui y tournent, continuent. La capture d’une page dans une
  fenêtre cachée était déjà bornée (`withinHidden`). Les notifications partent au système quand aucune fenêtre n’a
  le focus.
- Tests : décision fermer ou cacher, réglage par défaut, argument `--hidden`, fenêtre créée cachée, icône monochrome
  (Rust) ; rubrique avec un service qui ne répond jamais, refus, panne, état illisible, et fermeture en arrière-plan
  (vitest).

**Limites.**

- Rien n’a été essayé dans la vraie application : ni l’icône, ni le menu, ni Cmd+Q, ni le Dock, ni l’ouverture de
  session (consigne : ne pas lancer Alfred sur ce Mac). L’interface a été essayée avec le faux cœur dans le
  navigateur.
- Windows n’est pas vérifié : WebView2 pourrait ralentir les minuteries d’une fenêtre cachée malgré
  `backgroundThrottling` ; à mesurer.
- macOS avant 14 : WebKit peut ralentir les minuteries d’une fenêtre cachée ; à mesurer.
- Une fenêtre en plein écran cachée par la croix peut laisser un espace vide sous macOS : non traité.
- Le Dock garde l’icône d’Alfred quand la fenêtre est cachée (comportement standard de macOS).
- Une version de développement inscrite à l’ouverture de session lance son propre exécutable de développement.
- « Quitter Alfred » et Cmd+Q ne passent pas par l’enregistrement final de la croix (`flush`), comme Cmd+Q avant.

### AP-2. La pastille, à la manière de Handy

- Raccourci global maintenu (défaut : Alt+Espace, réglable) : une pastille apparaît en bas au centre de l’écran actif
  et montre le flux de la voix. Relâcher envoie la dictée à Alfred.
- Après un appui court (sans maintien), le micro reste ouvert ; un second appui envoie (AP-71).
- La pastille est une fenêtre à part : transparente, sans bordure, toujours au premier plan, sans icône dans le Dock
  ni la barre des tâches, et elle ne vole pas le focus pendant la dictée.
- *Remplacé par AP-103 : au repos, il ne reste que l’icône près de l’heure.*
- Ce que tu dis part dans une conversation « Pastille » de l’agent Alfred, visible ensuite dans la page Agent.

Raison : parler à Alfred sans quitter ce qu’on fait, sans ouvrir la grande fenêtre.

**Réalisé (2026-12-19, AP-2 à AP-5 ensemble).**

- Raccourci : `tauri-plugin-global-shortcut` 2 (`src-tauri/src/pill/shortcut.rs`). Défaut Alt+Espace, gardé sous
  `pill.shortcut` au format de socle-ui (« Mod+Shift+K ») ; vide = coupé, illisible = défaut. Appui : la dictée
  commence tout de suite (la voix d’Alfred, propriétaire « la pastille »). Relâché après 350 ms : la dictée part.
  Relâché avant : le micro reste ouvert (AP-41). Une répétition du clavier est ignorée.
- Réglages › Raccourcis › Pastille et voix (déplacé par AP-34, avant dans Arrière-plan) : réglage `shortcut` de socle-ui, effet immédiat, « Rétablir » remet Alt+Espace.
  Un raccourci déjà pris par une action d’Alfred est refusé en la nommant ; un raccourci que le système refuse est dit
  dans un encart (« Le raccourci n’est pas actif »), avec la raison.
- Fenêtres (`src-tauri/src/pill/adapters/`) : « pastille » et « calque », créées à l’ouverture et détruites quand
  rien n’attend. Transparentes (`macOSPrivateApi`), sans décor, au premier plan, hors barre des tâches, sur tous les
  bureaux, `focused(false)` pendant la dictée, `accept_first_mouse` sous macOS. Elles reprennent les arguments GPU de
  la fenêtre principale. La pastille se pose en bas au centre de l’écran du pointeur, à 16 px du bas ; sa taille suit
  son contenu (mesure par `ResizeObserver`, commande `pill.resize`, bornée à l’écran), ancrée par le bas.
- Interface : entrée à part `pill.html` → `src/features/pill/main.tsx`, sans la coquille. `FloatingPill` (écoute avec
  les 7 barres du micro et la transcription en direct, saisie, réflexion, fait, demande) et `FloatingCard` de
  socle-ui. L’état vit dans le cœur (`src-tauri/src/pill/mod.rs`, commande `pill.state`, événement `pill:state`) : une
  fenêtre qui charge encore ne perd rien.
- Conversation « Pastille » : la coquille la tient (`src/features/pill/agentBridge.ts`, demande `pill:agent`, comme
  les automatisations). C’est une conversation de l’agent Alfred, sans autre agent ; supprimée ou archivée, elle est
  recréée et le cœur garde son nouvel identifiant. Listée mais illisible, elle n’est jamais remplacée : la panne est
  dite dans la pastille. Les messages entre agents restent dans « Échanges avec … ».
- Réponse : 140 caractères au plus dans la pastille (6 s, puis fermeture) ; plus longue, « Alfred a répondu dans la
  conversation » avec « Ouvrir ». Une panne est dite, avec « Ouvrir » si la conversation existe.
- « Parler à Alfred » (menu de l’icône) ouvre la pastille en saisie au lieu de la fenêtre principale.

### AP-3. Alfred pose des questions dans la pastille

- Outil d’agent `ask_user` : une question, puis au choix des **éléments numérotés** (titre, détail, étiquette d’état)
  ou des **choix courts**, et des boutons d’action.
- Limites, vérifiées par l’outil : question ≤ 120 caractères, titre d’élément ≤ 50, détail ≤ 70, 4 éléments au plus,
  4 choix au plus, 3 boutons au plus, 20 caractères par bouton ou choix. Un dépassement est **refusé** avec la raison ;
  l’agent reformule. Jamais de troncature : une phrase coupée peut changer de sens. Le détail va dans « Montre-moi ».
- Une question à la fois ; les suivantes attendent (« +2 » dans la pastille).
- Réponse à la voix (« le premier », « montre-moi le 2 ») ou au clic. La réponse revient à l’agent comme un message.
- Sans réponse, la question reste en attente ; elle ne disparaît pas. Elle se retrouve dans la conversation.

Raison : la pastille doit se lire d’un coup d’œil. Les numéros servent la voix.

**Réalisé.**

- Outil `ask_user` (`src-tauri/src/pill/questions.rs`), offert aux conversations ouvertes par l’utilisateur, pas aux
  tâches déléguées (elles rendent `needs_information`). Chaque limite est vérifiée et refusée avec la raison et le
  texte fautif, jamais coupée : question 120, contexte 40, titre 50, détail 70, 4 éléments, 4 choix, 3 boutons dont
  « Montre-moi », 20 caractères par bouton ou choix, un seul bouton principal. Éléments ou choix, pas les deux.
- File : 20 questions au plus, 5 par conversation ; « +n » sur la carte. Les questions sont gardées dans la base
  (`pill.questions`) et reviennent au lancement suivant, carte repliée.
- Réponse au clic, aux touches 1 à 9 (dans la carte), ou à la voix pendant que la carte est ouverte : « le premier »,
  « le 2 », « montre-moi le 2 », un bouton par son nom ; sinon la phrase part telle quelle. La réponse revient à
  l’agent comme un message, avec la question et l’élément choisis. Si l’envoi échoue, la question revient en tête.
- Les cartes d’accord d’Alfred sont doublées dans la pastille quand la fenêtre d’Alfred n’a
  pas le focus : Autoriser, Refuser, Voir (« Toujours ici » reste dans la conversation) ; ou « autorise » à la voix.
- `ask_user` n’est ni une fonction du SDK, ni un champ de `module.json`, ni une capacité d’IA : il n’entre pas dans
  `features.json`. Il est décrit par le schéma de l’outil, que l’agent reçoit ; `docs/espace/AGENTS.md` est à sa
  taille maximale (24 000 octets, test `docs`) et n’en dit rien.

### AP-4. « Montre-moi » : le calque flouté

(Les boutons du calque et la place de la pastille sont remplacés par AP-90.)

- Un élément peut porter un contenu à montrer (un mail préparé, un texte, un ticket). « Montre-moi » ouvre un calque
  plein écran sur l’écran actif : tout ce qui est derrière est flouté par l’effet du système (macOS : vibrancy ;
  Windows : flou de composition, AP-124), le contenu s’affiche au centre, avec ses sources reprises de la mémoire.
- Actions dans la pastille : Envoyer (ou l’action de l’élément), Modifier, Annuler ; ou à la voix (« envoie »).
- Après l’action, le calque et la pastille se ferment. Une action qui s’annule garde 5 secondes « Annuler » ; une
  action irréversible attend un « Envoie » explicite.

Raison : voir avant d’agir, sans perdre ce qu’on faisait.

**Réalisé.**

- Un élément porte `show` : nom, champs (8), corps (20 000 caractères), passages surlignés repris d’une source (12,
  chacun présent mot pour mot dans le corps), sources (6), et `action` (libellé, `irreversible`, message `done`).
- Calque : fenêtre plein écran sur l’écran actif, effet du système (macOS `HudWindow`, Windows `Acrylic`),
  `PreviewOverlay` et `Mark` de socle-ui, et `FloatingPill` en demande : l’action, Modifier, Annuler. À la voix :
  « envoie » (le nom de l’action), « annule », « modifie : … ». Échap revient à la carte.
- Action annulable : la pastille montre le message fait et « Annuler · 5 s » ; le minuteur est tenu par le cœur.
  L’accord ne part vers l’agent qu’à la fin du délai ; « Annuler » envoie un refus. Action irréversible : l’accord
  part au clic ou au mot explicite, sans délai.
- Modifier : la pastille passe en saisie ; le texte part à l’agent comme une demande de changement de cet élément.

### AP-5. Une action vers l’extérieur attend l’accord

*Remplacé par AP-93 et AP-95 : plus de carte hors d’« Accord à chaque action » ; l’accord avant un envoi est une consigne.*

L’agent lit et prépare librement. Tout envoi ou changement chez un service (mail, ticket, message) passe par une
proposition (`ask_user` avec l’action) et attend ton accord, sauf réglage contraire de l’agent.

Raison : même logique que les automatisations (A-3) et les clients.

**Réalisé.**

- Charte d’un agent sans « agir chez un service » : il propose l’action par `ask_user` (élément avec `show` et son
  `action`) et attend la réponse « Accord : … ».
- La permission est appliquée par le cœur (`agent_roster::acts_outside_freely`, `code_mode::write_without_card`) :
  sans elle, toute écriture d’une fonction de l’espace attend la carte d’accord, même en « Autonomie totale » ; avec
  elle, l’écriture passe et le Journal le note. Alfred et Builder suivent l’autonomie de la conversation, comme avant.

**Limites (AP-2 à AP-5).**

- Rien n’a été essayé dans la vraie application, ni sous Windows : raccourci global, fenêtres flottantes, flou natif,
  position sur plusieurs écrans, micro. Vérifié : tests Rust et vitest, et l’interface des deux fenêtres dans le
  navigateur avec le faux cœur.
- macOS : Tauri n’offre pas de fenêtre non activante (`NSPanel`). La pastille s’ouvre sans prendre le focus, mais un
  clic dedans active Alfred. Échap et les touches 1 à 9 ne marchent que si la pastille a le focus (saisie, clic).
- Alt+Espace se saisit depuis socle-ui 4.2.0 (AP-34). Sous Windows, Alt+Espace ouvre aussi le menu système des fenêtres : à vérifier.
- L’accord d’AP-5 couvre les fonctions de l’espace (`alfred run`). Un agent qui lance lui-même une CLI ou un skill
  chez un service ne passe que par l’accord de son harnais.
- La réponse vocale à une question n’est comprise qu’en français et en anglais (rangs de 1 à 9).

### AP-6. Des agents à la place des conversations à gauche

- Un **agent** : un nom, une mission en une phrase, des consignes, les skills autorisés (de l’espace ou du poste, AP-40), le
  modèle, des déclencheurs facultatifs (rattachés aux automatisations existantes) et ce qu’il peut faire sans demander.
- La page Agent montre à gauche la liste des agents ; sous chaque agent, ses conversations. *Remplacé par AP-15 : plus
  aucune conversation dans le menu, un fil par agent.*
- **Alfred** est fourni d’office : l’agent principal, qui répond à la pastille et confie les grosses tâches.
- **Builder** est fourni d’office pour les profils créateurs : il construit pages et modules, connaît le SDK et peut
  piloter Alfred (les outils d’agent de page actuels).
- Définition des agents dans l’espace (`agents/<id>/agent.json` + `instructions.md`), comme le reste de l’espace ;
  accord et réglages propres au poste dans la base d’Alfred.

Raison : une conversation sans mission ne peut pas être proactive. Un agent a une charte durable.

### AP-7. Créer un agent : deux chemins, une fiche

1. On le demande à Alfred : il prépare la fiche et la propose (AP-3) ; rien n’est créé avant l’accord.
2. Formulaire dans Réglages › Agents.

Raison : Argos ne permet que le premier chemin ; il manque un contrôle direct.

### AP-8. Entre agents : demandes asynchrones

(Les conversations d’échanges n’existent plus : un message arrive dans le fil unique de l’agent, AP-46 et AP-83.)

Alfred confie une mission à un agent ; l’agent rend compte plus tard, comme un message. Entre agents, seulement des
questions et des informations, jamais d’ordres, avec un plafond de messages par paire. Chaque niveau pilote seulement
celui du dessous.

Raison : repris d’Argos (D13, D40), qui l’a éprouvé. *Complété par AP-16 : un agent demande une mission à Alfred
(`request_mission`), qui la confie, la refuse ou la pose à l’utilisateur.*

### AP-9. Mémoire : commune, plus un carnet par agent

- La mémoire d’Alfred est commune : tous les agents la lisent ; chaque écriture porte le nom de l’agent.
- Chaque agent a un carnet privé pour son métier.
- Chaque agent est une source réglable dans Réglages › Mémoire, comme l’est déjà « agent ».

Raison : un assistant personnel ne doit pas faire redire les mêmes faits à chaque agent.

**AP-6 à AP-9 réalisés (2026-12-19).**

- Fiche : `src-tauri/src/agents/agent_roster.rs`. `agents/<id>/agent.json` (id, nom, mission, skills, harnais, modèle,
  effort, `withoutAsking`, déclencheurs) et `agents/<id>/instructions.md` dans l’espace. L’accord vit dans la base
  d’Alfred (`agent_roster`), avec l’empreinte de la fiche, comme les automatisations : une fiche changée à la main
  ou par un agent repasse « à valider ». Créée ou modifiée dans les Réglages : validée par ce geste.
- Vérifications à l’enregistrement : nom (60 caractères), mission en une phrase (240), identifiant non réservé,
  consignes (20 000), skills installés dans l’espace, harnais connu, `withoutAsking` parmi `espace` et `exterieur`,
  déclencheurs parmi les automatisations agentiques de l’espace (sans page).
- Alfred et Builder sont virtuels : pas de fichier. Alfred garde son comportement et ses outils ; il apprend seulement
  quels autres agents existent. Builder prend les mêmes consignes de construction, avec son identité ; il n’existe
  que pour le profil créateur (Réglages, menu, palette, `usable` côté cœur). Un agent de l’espace n’a pas les outils
  de construction (`creator_access::CREATION_TOOLS`) ; il reçoit sa charte (mission, consignes, skills avec le chemin
  de leur `SKILL.md`, règle AP-5, carnet, mémoire, autres agents).
- Conversation : `Conversation.agent` (absent = Alfred). Le cœur garde le lien conversation → agent
  (`agent_bindings`, `roster.bind` à l’ouverture de la session) : la mémoire signe et les outils se filtrent par
  conversation. Les conversations existantes restent à Alfred, sans migration.
- Menu de gauche : une entrée par agent, toujours visible, même sans conversation (complété le 2026-12-20, voir
  « Entrée par agent et skills imposés » plus bas). Une conversation d’un agent retiré ou à valider revient sous
  Alfred. Fenêtre Agent détachée : la liste groupe par agent.
- Nouvelle conversation avec un agent : le choix « Agent » sous la saisie (affiché seulement quand l’espace a au
  moins une fiche, pour ne rien monter de plus au démarrage : budget gardé), le « + » de sa section, ou la palette
  (« Nouvelle conversation avec Builder »). Le choix prend le harnais et l’autonomie de la fiche.
- Création : Réglages › Agent › « Vos agents » (`src/features/roster/RosterSettings.tsx`, `AgentForm.tsx`) ; la fiche
  s’affiche tout de suite, skills et automatisations arrivent ensuite. Outil `propose_agent` : la fiche est écrite
  « à valider », une notification le dit ; « Valider » la met au travail.
- Outils (groupe `agents` de l’aide courte) : `agents`, `propose_agent`, `notebook_read`, `notebook_write`,
  `send_to_agent` (Alfred seulement), `ask_agent` et `tell_agent` (agents de l’espace et Builder, pas un délégué).
- `send_to_agent` passe par la délégation (`agents/delegation.rs`, colonne `agent` des tâches) : la conversation du
  délégué est celle de l’agent, avec son harnais ; le rapport revient comme un message dans la conversation d’Alfred.
- `ask_agent` et `tell_agent` : questions et informations seulement, 4 000 caractères. Aucun plafond (AP-101) :
  au-delà de 20 messages par paire en 10 minutes, la réponse le signale (`hint`) et le message part. La file est dans
  `_alfred_agent_lateral`, dans la base de l’espace. La coquille dépose le message (`src/features/roster/lateral.ts`) :
  une réponse dans la conversation qui a posé la question, le reste dans le fil de l’agent visé (AP-15).
- Livraison : `roster.lateral.claim` lit les messages en attente par pages de 50, sans rien changer.
  `roster.lateral.delivered` retire un message, une fois écrit dans la conversation. Un dépôt raté reste en attente, se
  notifie une fois et repart au signal ou au lancement suivant. Un message déjà dans la conversation (Alfred fermé
  avant la confirmation) est confirmé sans être redonné. Les anciens fils de l’agent ne sont relus que si cette
  confirmation a pu manquer : première lecture après le lancement, ou message déjà essayé. Fil à la file pleine : le message attend, puis part dès qu’une
  place se libère. Un signal reçu pendant un dépôt fait relire la file : un seul dépôt à la fois, dans l’ordre (les
  suivis font de même, `watches.tsx`).
- Souvenirs : `memory_fact` retient un fait durable que l’utilisateur dit lui-même (`docs/memoire.md`).
- Mémoire : `memory_note` signe avec la source de l’agent (`agent` pour Alfred, `agent:<id>` sinon) ; chaque agent
  est une source réglable dans Réglages › Mémoire. Carnet privé : `<espace>/.alfred/agents/<id>/carnet/*.md` (local,
  jamais versionné), 200 Ko par note.
- Déclencheurs : une automatisation agentique nommée dans une fiche validée lance la conversation avec cet agent.
- Tests : 8 tests Rust (fiche, accord, Builder, lien et charte, carnet, plafond, mission, signature) ; Vitest :
  sections par agent, Builder caché hors profil créateur, Réglages avec un service muet, fiche qui s’enregistre sans
  skills ni automatisations, dépôt d’un message entre agents. Essai dans le navigateur avec le faux cœur : choix
  d’agent, section du menu, validation, création, service muet, palette.

**Limites (AP-6 à AP-9).**

- Les skills autorisés sont imposés par le harnais depuis le 2026-12-20, avec des limites par harnais (voir
  « Entrée par agent et skills imposés » plus bas).
- Un message entre agents est marqué remis quand la coquille le prend : un dépôt en échec est notifié, pas rejoué.
- `exterieur` : appliqué depuis AP-5 (voir plus haut) ; `brouillon`, le niveau d’en dessous, depuis AP-31.
- Supprimer une fiche garde son carnet ; ses conversations reviennent à Alfred.
- Non vérifié : la vraie application, Windows, un vrai harnais (charte reçue, outils filtrés, rapports).

**Entrée par agent et skills imposés (AP-6, 2026-12-20).**

- Menu de gauche : chaque agent qui travaille ici a son entrée, toujours visible, même sans conversation. Alfred
  d’abord, Builder pour un créateur, puis les fiches validées. L’entrée est une section d’entité de socle-ui
  (`Sidebar.Section` avec `avatar`, D-692) : avatar (icône d’Alfred ou de Builder, sinon initiales ; teinte tirée de
  l’identifiant, visible en couleurs teintées), nom, puis le nombre de questions `ask_user` qui attendent
  l’utilisateur, ou le point « En cours » tant qu’une de ses conversations travaille. Ses conversations sont dessous,
  repliables. Le « + » (au survol ou au focus) démarre une conversation avec l’agent ; Alfred garde « Trier » dès
  qu’il a des conversations. Les entrées voisines partagent un arbre et défilent ensemble (D-693).
- Questions en attente : la vue de la pastille donne la conversation de chaque question (`pill.state`, champ
  `waiting`) ; `pillViewStore` (`src/features/pill/waiting.ts`) la relit à chaque `pill:state`, regroupé. Les
  entrées s’affichent sans attendre : Alfred et Builder sont connus sans le cœur, les fiches arrivent avec
  `roster.list`, le compte avec `pill.state`. Un service muet laisse les entrées et la page en place.
- Budgets de rendu : deux entrées de plus coûtaient près de 100 composants par page. socle-ui 3.16.0 (D-693) monte
  bulles, menus, liste des vues et notifications à leur première ouverture, met les entrées voisines dans un arbre et
  garde le contexte du menu stable. Mesure (faux cœur, parcours des budgets) : démarrage 324 montés / 1335 rendus
  (budget 392 / 1569), Suivi 270 / 350 (295 / 523), Activité 297 / 390 (302 / 523), Réglages fermés 307 / 191
  (308 / 191), Marketplaces 378 / 249 (405 / 279). Aucun budget relevé.
- *Remplacé par AP-102 (2026-12-22) : le harnais donne les skills cochés et retire les autres. Ce qui suit dit l’état d’avant.*
- Skills imposés : à chaque ouverture de session d’un agent à fiche, le cœur calcule sa clôture
  (`src-tauri/src/agents/agent_skill_fence.rs`). Racines de skills : `skills/` de l’espace, skills installés par APM, ceux
  des modules et ceux des plugins (`~/.claude/plugins`, `CODEX_HOME/plugins`). Une racine sans skill permis est
  refusée en entier, sinon chaque skill non permis ; les scripts et les fonctions des modules des skills permis
  restent ouverts. Alfred garde tous les skills ; Builder garde les siens (pas de clôture).
  - Claude : `--disable-slash-commands`, outil `Skill` refusé, `Read`, `Glob`, `Grep` et `Edit` refusés sur chaque
    dossier refusé (`--disallowedTools`, qui passe avant les autorisations), seuls les scripts des skills permis
    autorisés. En « Espace de travail », le bac à sable de Claude Code reprend ces refus pour les commandes.
  - Codex : un profil de permissions (`default_permissions`, `permissions.alfred_skills.filesystem` : lecture
    partout, écriture dans les dossiers de travail, réseau ouvert), seulement si la fiche accorde des dossiers, passé par `-c`
    au serveur d’app ; Alfred n’envoie plus de `sandboxPolicy`, qui remplacerait le profil. Vérifié avec Codex
    0.178. Depuis AP-96, les skills non cochés ne sont plus fermés avec Codex : ils ne sont pas proposés.
  - OpenCode : règles de session refaites sur le vrai OpenCode 2.5.1 (`read`, `edit` et `external_directory` refusés
    sur chaque dossier refusé, en chemin relatif au dossier de la session et en absolu ; outil `skill` retiré), et bac
    à sable du serveur de l’agent dans tous les modes (voir « OpenCode à parité » plus bas).
- Limites : en « Autonomie totale », Claude et Codex n’ont pas de bac à sable : une commande du shell peut lire un
  skill refusé (les outils de lecture restent refusés). En mode Demander, Claude demande l’accord pour toute commande
  hors liste ; Codex sous Windows en mode Demander n’a pas de profil. OpenCode a son bac à sable dans tous les modes
  (Seatbelt, bubblewrap, jeton restreint sous Windows). La fiche le dit dans un encart (Codex sans « espace » dans
  « sans demander » ; OpenCode : bubblewrap sous Linux, PowerShell et dossiers non accordables sous Windows). Un skill retiré
  est refusé dès la session suivante ; une session ouverte garde la clôture de son ouverture, et les consignes de sa
  première session (Claude) peuvent encore citer l’ancienne liste.
- Fiche dans Réglages : les skills en cases à cocher (une liste à recherche depuis AP-40),
  avec la règle « seuls ces skills sont permis ».
- Tests : Rust, `an_agent_sees_only_its_permitted_skill`, `an_agent_with_one_permitted_skill_is_fenced_by_the_rules`
  (Claude), `..._by_a_permission_profile` (Codex), `a_page_conversation_denies_every_opencode_skill` et les tests de
  `agents/opencode/enclosure.rs` (OpenCode),
  `one_question_at_a_time_the_others_wait` (`waiting`) ; Vitest, `tests/agentEntries.test.tsx` (entrée sans
  conversation, avatar, « + », questions qui suivent la pastille, service muet) et `roster.test.tsx` (état d’une
  entrée).
- Non vérifié : la vraie application, Windows sur un vrai poste, un vrai harnais Claude avec la clôture.

**OpenCode à parité (AP-6, 2026-12-20).** *Les refus de lecture des skills sont retirés par AP-101 ; le bac à sable reste.*

Alexandre tient à OpenCode autant qu’à Claude Code et Codex. Un agent à fiche sous OpenCode est maintenant clos par
le système, et plus seulement par les règles d’OpenCode.

| Ce qui est imposé | Claude Code | Codex | OpenCode |
|---|---|---|---|
| Skills du harnais | `--disable-slash-commands`, outil `Skill` refusé | skills de Codex refusés par le profil | outil `skill` refusé : OpenCode 2.5.1 le retire de la liste des outils |
| Outils de fichiers sur un dossier refusé | `Read`, `Glob`, `Grep`, `Edit` refusés (`--disallowedTools`) | ouverts depuis AP-96 | `read`, `edit`, `external_directory` refusés (relatif et absolu) ; `glob` et `grep` bornés par le bac à sable seul |
| Commandes du shell | bac à sable en « Espace de travail » seulement | profil, sauf Autonomie totale et Windows en mode Demander | bac à sable dans tous les modes, Autonomie totale comprise |
| Écriture | dossier de travail (bac à sable) | dossiers de travail | dossier de travail, dossiers accordés en écriture, échanges, dossiers d’OpenCode |
| Bac à sable | Seatbelt (macOS), bubblewrap (Linux) | celui de Codex | Seatbelt (macOS), bubblewrap (Linux), jeton restreint au SID de l’agent (Windows) |
| Vérifié avec le vrai harnais | non | Codex 0.178 | OpenCode 2.5.1 sur ce Mac ; Windows : CI (OpenCode 2.5.1 dans le job Windows, Administrateurs désactivé) |

- Constat sur le vrai binaire (banc : faux modèle qui appelle les outils, vrai `opencode serve`) : les règles
  d’avant ne refusaient rien dans l’espace. Dans OpenCode 2.5.1, la ressource de `read` et `edit` est le chemin
  relatif au dossier de la session quand le fichier y est, absolu sinon ; `write` demande `edit` ; il n’y a pas
  d’outil `list` ; `glob` et `grep` portent leur motif, pas leur dossier. La dernière règle qui correspond gagne.
- Règles (`src-tauri/src/agents/opencode/enclosure.rs`) : `denied_rules` refuse `read`, `edit` et
  `external_directory` sur chaque dossier refusé, en relatif et en absolu, en dernier. Hors du dossier de la
  session, OpenCode résout le chemin avant la règle : c’est alors le bac à sable qui refuse (« Unable to read »).
- Bac à sable : le serveur `opencode serve` d’un agent à fiche, et tout ce qu’il lance (shell, sous-agents, MCP),
  tourne clos. Lecture et écriture refusées dans les dossiers refusés ; écriture permise seulement dans le dossier de
  travail, les dossiers accordés en écriture, le dossier des échanges, les dossiers d’OpenCode (données, réglages,
  état, cache) et un dossier temporaire à lui (`TMPDIR`, `TEMP`, `TMP`). Tout le reste se lit, comme avec Claude Code
  et Codex. Le réseau reste ouvert : le serveur joint le modèle, la CLI `alfred` le cœur. Aucune demande d’accord.
  - macOS : profil Seatbelt généré, `sandbox-exec -p` ; les refus viennent après les permissions (la dernière règle
    gagne).
  - Linux : bubblewrap (système en lecture seule, dossiers d’écriture montés, dossier vide à la place de chaque
    dossier refusé). Sans `bwrap`, la session ne s’ouvre pas et le dit : jamais de repli silencieux sans clôture.
  - Windows : jeton restreint (`enclosure_windows.rs`), sans droits d’administrateur, sans fenêtre UAC ni demande.
    Alfred tire de l’agent un SID fixe (`S-1-9-1446-…`, `agent_sid`), pose ses accès avec les droits de
    l’utilisateur, puis lance le serveur avec un jeton restreint : le jeton de l’utilisateur sans privilège,
    Administrateurs en refus seulement, restreint au SID de l’agent, à Utilisateurs, à Tout le monde et à
    RESTRICTED. Un fichier ne s’ouvre que si sa liste d’accès le permet aussi à l’un d’eux : le système et les
    programmes, oui ; le profil de l’utilisateur, seulement par les accès du SID.
    - Accès posés (`acl_plan`) : modification sur les dossiers d’écriture ; lecture et exécution sur les dossiers
      accordés en lecture et sur les programmes (OpenCode, Alfred, la CLI `alfred`) ; traversée seule sur les
      dossiers au-dessus, dans le profil. Un dossier refusé sous un dossier accordé perd l’héritage et les accès du
      SID ; sa liste d’origine est gardée (`enclos/<SID>.refus.json` dans le dossier du serveur) et rendue quand
      la clôture change.
    - La station et le bureau de la session s’ouvrent au SID, et la liste d’accès par défaut du jeton lui donne tout :
      sans eux, le processus meurt à l’initialisation (0xC0000142).
    - Les commandes passent par PowerShell (`SHELL`) : Git Bash (msys) ne démarre pas sous un jeton restreint.
    - Un dossier qui ne peut pas être accordé arrête la session et le dit : « Ce dossier ne peut pas être accordé à
      un agent limité : … ». *Modifié par AP-123 et AP-128 : un dossier de la fiche n’arrête plus rien.* Jamais d’élévation, jamais de
      repli sans clôture.
    - Pourquoi pas un AppContainer, essayé d’abord : mesuré dans la CI, OpenCode n’y démarre pas. Bun y échoue en
      EPERM sur `realpath` (`GetFinalPathNameByHandle` refusé, même sur `C:\Windows`) ; Windows y force `TEMP` et
      `LOCALAPPDATA` vers le profil du conteneur ; PowerShell n’y charge pas ses modules ; cmd n’y lance aucun
      enfant ; Git Bash échoue ; ni une autorisation de refus pour le SID du conteneur ni une étiquette d’intégrité ne
      refusent la lecture. Le jeton restreint à un SID dédié est le repli prévu par la consigne.
- Un serveur par clôture : l’empreinte de la clôture (agent, dossier de travail, dossiers accordés et refusés) entre
  dans la clé du pool. Les conversations d’un même agent partagent son serveur ; Alfred, Builder et les pages gardent
  le serveur partagé, sans bac à sable.
- Dossiers par agent (préparé pour AP-16) : `AgentFolder { path, writable }` (`agent_skill_fence.rs`),
  `SkillFence.folders` et `StartOptions.agent_folders`. `enclosure::folder_rules` les traduit en règles
  (`external_directory` permis ; `edit` permis en lecture-écriture, refusé en lecture seule), et la clôture les met
  dans le bac à sable (écriture ouverte ou fermée ; ACE de modification ou de lecture sous Windows). Le dossier d’un
  skill permis suit déjà ce chemin en lecture seule, le dossier des échanges en lecture-écriture : l’essai réel les
  vérifie. AP-16 n’a qu’à remplir `SkillFence.folders` depuis la fiche.
- Vérifié avec le vrai OpenCode 2.5.1 sur ce Mac (essai d’alors ; depuis AP-101, `an_enclosed_agent_reads_every_skill_and_writes_only_in_its_folders`, vraie fiche, Autonomie
  totale, faux modèle) : le skill permis se lit ; l’autre skill de l’espace est refusé par la règle ; un skill
  personnel et un skill d’OpenCode (`~/.config/opencode/skills`) le sont par le bac à sable ; `cat` par le shell :
  « Operation not permitted » ; `grep` ne trouve que le skill permis ; l’outil `skill` n’est pas proposé au modèle ;
  écriture dans le dossier de travail et les échanges, refusée dans le skill permis et hors des dossiers. Alfred, sur
  le serveur partagé, lit tout. Commande :
  `cargo test --lib agents::tests_opencode -- --ignored --nocapture --test-threads=1`.
- Coût mesuré (Mac, faux modèle) : ouverture d’une conversation avec un serveur clos neuf 1 050 ms (serveur partagé
  neuf 456 ms) ; conversation suivante du même agent 8 ms (serveur repris) ; mémoire résidente du serveur clos
  661 Mo après l’essai, contre 399 Mo pour le serveur partagé. Chaque agent à fiche ouvert sous OpenCode ajoute un
  serveur ; le pool l’arrête quand plus aucune conversation ne l’emprunte.
- Limites : les noms des dossiers refusés restent visibles dans la liste de leur dossier parent (leur contenu, non) ;
  une session ouverte garde la clôture de son ouverture ; sous Windows, pas de Git Bash pour un agent clos (PowerShell à la place) ; un dossier hors
  du profil qui s’ouvre déjà à Utilisateurs ou à Tout le monde (un disque `D:\` par exemple) reste lisible ; les accès
  du SID d’un agent supprimé restent posés, sans effet (plus aucun processus ne porte ce SID) ; un dossier refusé perd
  l’héritage de son parent tant qu’il est refusé ; la boucle locale reste ouverte (le serveur joint Alfred, comme sous
  Claude Code et Codex) ; le HTTPS de Windows (Schannel) est refusé sous le jeton (`SEC_E_NO_CREDENTIALS`) : une
  commande `curl` ou `Invoke-WebRequest` de l’agent n’atteint pas un site en HTTPS. OpenCode joint le modèle et le web
  par son propre client (Bun), qui passe.
- Vérifié sous Windows (CI, `windows-latest`, job « Bac à sable des agents », test
  `a_standard_user_encloses_an_agent` qui se relance sous un jeton sans Administrateurs) : accès
  posés sans administrateur ; lecture et écriture dans le dossier accordé ; lecture permise et écriture refusée en
  lecture seule ; lecture refusée dans le dossier refusé et ailleurs dans le profil, par cmd, par un shell enfant et
  par PowerShell ; OpenCode 2.5.1 `--version` ; son client HTTPS (Bun) joint internet ; `opencode serve` démarré en
  343 à 841 ms et joint par Alfred sur la boucle locale ; accès retirés au nettoyage. Le script
  `scripts/windows/essai-bac-a-sable.ps1` refait l’essai sous PowerShell 5.1 et 7, tout vert.

**Essai du bac à sable Windows sur un poste.** Pour un poste d’entreprise (AppLocker, WDAC, EDR), le script
autonome `scripts/windows/essai-bac-a-sable.ps1` fait ce qu’Alfred fait pour un agent OpenCode limité, sans Alfred
et sans droits d’administrateur.

1. Copier le script sur le poste, par exemple dans Téléchargements.
2. Ouvrir un PowerShell ordinaire, jamais « en tant qu’administrateur ».
3. Lancer : `powershell -NoProfile -ExecutionPolicy Bypass -File .\essai-bac-a-sable.ps1`.
4. Renvoyer le tableau affiché, ou le fichier `%TEMP%\essai-bac-a-sable-<date>.txt` dont le chemin s’affiche à la
   fin. Rien n’est envoyé ailleurs ; le script nettoie ses dossiers et ses accès.

Le tableau dit OK ou ÉCHEC pour : lancement sans administrateur, accès posés, station et bureau, jeton restreint,
lectures et écritures (accordé, lecture seule, refusé, hors des dossiers), shell enfant, PowerShell, OpenCode
`--version`, son client HTTPS et son serveur joint (si `opencode` est dans le PATH), nettoyage. Les lignes « Internet
par curl » et « par PowerShell » sont des mesures (REFUSÉ attendu en HTTPS, voir les limites). Lecture des échecs :

- « bloqué par une stratégie (AppLocker / WDAC) » (erreur 1260) : la stratégie du poste refuse le programme lancé.
- « accès refusé au lancement (stratégie ou EDR ?) » (erreur 5) : un EDR ou une stratégie bloque le jeton restreint.
- Autorisations non posées : le dossier personnel n’accepte pas de nouvel accès (stratégie de groupe).
- OpenCode en échec, le reste OK : son dossier d’installation, ou un antivirus qui bloque Bun.

### AP-10. Activités en arrière-plan dans la pastille

Demande (2026-12-20) : « Quand je le lance à faire quelque chose en arrière-plan, genre écouter une conversation,
j’aimerais le voir dans la pastille. […] Il crée à la volée des états en fonction de ce qu’il fait. Et on peut avoir
X états. »

- Une **activité** : un libellé court créé à la volée (40 caractères au plus, refusé au-delà, jamais coupé), un genre
  qui choisit le signe (écoute, lecture, écriture, recherche, attente, travail), une précision et un avancement
  facultatifs, un propriétaire, une heure de début, et « Arrêter » / « Ouvrir ».
- Trois sources : l’agent (outils `activity_start`, `activity_update`, `activity_end`, 8 au plus par agent), le cœur
  (réunion enregistrée, tâches déléguées, automatisation agentique), pas les modules.
- Pas d’activité fantôme : elle se ferme quand son propriétaire finit. « Arrêter » arrête vraiment, ou dit pourquoi
  c’est impossible ; l’activité reste alors.
- Pastille compacte en bas de l’écran tant qu’une activité tourne : la principale (l’écoute d’abord, puis la plus
  récente), son signe (le flux du son pour l’écoute) et « +n ». Un clic la déplie en liste. Une question, la dictée ou
  une réponse passent devant ; l’activité revient ensuite. L’écoute d’une réunion, elle, reste visible sous la réflexion,
  la réponse ou la question (pas pendant la dictée ni la saisie) : un micro ouvert se voit toujours.
- Réglage dans Réglages › Arrière-plan › Pastille : ne pas montrer les activités. Le menu de l’icône les liste aussi.

Raison : voir ce qu’Alfred fait sans ouvrir sa fenêtre, et pouvoir l’arrêter.

**Réalisé (2026-12-20).**

- socle-ui 3.14.0 (D-690, D-691) : état `activity` de `FloatingPill` (signe par genre, libellé, « 42 % », « +n »,
  `onExpand`) et `FloatingActivityList` (une rangée par activité : signe, libellé, précision et durée, barre
  d’avancement, 2 actions ; défile au-delà de 360 px ; Échap replie). 3.15.1 : colonne du signe à 40 px, le flux du
  son ne déborde plus sur le libellé.
- Registre : `src-tauri/src/pill/activities.rs`, en mémoire (rien ne survit à un redémarrage, rien n’y tourne plus).
  32 activités au plus en tout. Commande `pill.activities.state`, événement `pill:activities` ; les niveaux du son
  arrivent à part (`pill:levels`, 10 par seconde), seulement pour l’activité principale.
- Outils d’agent (groupe `pastille` de l’aide courte, avec `ask_user`) : `lasts` = `turn` (fermée à la fin du tour)
  ou `conversation` (fermée à la fin de la session de la conversation, au plus tard après `minutes`, 30 par défaut,
  480 au plus). Un agent ne touche que ses activités. Une tâche déléguée n’en crée pas : la coordinatrice montre ses
  tâches.
- Sources du cœur :
  - Réunion : « J’écoute la réunion », son titre en précision (s’il tient en 70 caractères), avec le flux du son (le
    plus fort du micro et du son du système), de `meetings.record.start` à la fin de l’enregistrement. « Arrêter »
    arrête l’enregistrement ; « Ouvrir » mène à la page qui l’a lancé (pas de « Ouvrir » sans page).
  - Tâches déléguées : une activité par coordinatrice, « n sur m finies », recalculée par une requête groupée à chaque
    changement ; fermée quand plus rien ne travaille. « Arrêter » fait comme l’arrêt de la coordinatrice.
  - Automatisation agentique : son nom (s’il tient en 40 caractères), le temps du passage ; fermée même si le passage
    échoue (garde Rust).
- Fin d’un tour et arrêt : la coquille tient les tours. Le cœur lui demande d’attendre la fin du tour
  (`pill:turnWatch`) et d’arrêter (`pill:stop`, 10 s au plus) ; la fenêtre qui fait tourner la conversation répond
  (`src/features/pill/agentBridge.ts`). Une ronde de 30 s ferme les activités d’une session fermée et celles qui ont
  passé leur durée.
- Pastille : `src/features/pill/ActivityPill.tsx`, magasin à part (`src/features/pill/activities.ts`). Seule la
  pastille compacte lit les niveaux : ni la fenêtre ni la liste ne se redessinent à chaque niveau (test). La fenêtre
  de la pastille est toujours là (AP-69). Échap replie la liste. Un arrêt refusé se dit dans la pastille (« Cette activité n’a pas pu être
  arrêtée d’ici : … »).
- Les activités se montrent toujours : l’ancien réglage `pill.showActivities` n’est plus lu.
  Menu de l’icône : « En cours », puis une ligne par activité ; un clic l’ouvre.
- Tests : 9 tests Rust (création et ordre, libellé refusé, plafond de 8, fermeture avec le propriétaire, activités
  d’un autre agent, Échap, réunion et son arrêt impossible, sources réunion et délégation, tâches déléguées avec leur
  avancement). Vitest : pastille compacte, liste avec Arrêter et Ouvrir, arrêt refusé, question et dictée devant,
  service muet et lecture en panne, niveaux sans rendu de la fenêtre. Essai dans le navigateur avec le faux cœur : écoute animée et deux autres activités, liste,
  arrêt refusé, Ouvrir, Arrêter, question devant, Échap ; processeur ralenti 4 fois, flux du son : aucune tâche de
  plus de 50 ms.

**Limites (AP-10).**

- Les modules n’ont pas d’activité : une page n’a pas de fin sûre (fermée, rechargée, cachée), l’activité resterait
  fantôme. Aucune entrée au catalogue des fonctionnalités.
- macOS : comme pour AP-2, un clic dans la pastille active Alfred. Échap ne marche que si la pastille a le focus.
- La transcription faite après l’enregistrement d’une réunion n’est pas montrée.
- L’arrêt d’un tour passe par la coquille : sans fenêtre d’Alfred ouverte, il est refusé avec la raison.
- Les délégués arrêtés par la pastille ne s’interrompent que dans la fenêtre qui les fait tourner, comme l’arrêt de
  la coordinatrice dans la page Agent.
- Non vérifié : la vraie application, Windows, un vrai harnais qui appelle les outils, une vraie réunion.

### AP-11. Réponse vocale : seulement l’utile

Demande (2026-12-20) : « Je vais parler à Alfred et il va me répondre vocalement. Il faudrait qu’il lise seulement le
texte utile de la réponse du LLM. S’il me présente une réponse de mail, me dire juste “j’ai préparé une réponse”, mais
pas lire toute la réponse oralement. »

Avant : la page Agent lisait toute la réponse d’une demande dictée, au fil de l’eau (`liveReading.ts`), brouillons et
listes compris ; la pastille ne parlait pas.

*Modifié par AP-134 : « J’ai répondu dans la conversation. » ne se dit plus que dans la conversation à la voix.*
*Modifié par AP-159 : l’agent ne parle plus par un outil, il marque sa phrase (`<say>`, `<say aloud>`).*

- On parle à Alfred (pastille ou dictée de la page Agent) : il répond à voix haute. On tape : il ne parle pas
  (réglable pour la pastille).
- La phrase dite est distincte du texte affiché. L’agent la donne par l’outil `say` : une ou deux phrases, 200
  caractères au plus, à la première personne, dans la langue de l’utilisateur, sans Markdown, code, lien ni chemin.
  Au-delà, refusée avec la raison : l’agent reformule, rien n’est coupé.
- Ne se lit jamais : un brouillon (mail, message), le contenu montré par « Montre-moi » ou porté par `ask_user`, le
  code, les tableaux, les listes, les liens, les chemins. Pour un `ask_user`, la voix dit la question (« J’ai préparé
  une réponse à Paul. Je l’envoie ? »).
- Filet sans `say` : le cœur garde le premier paragraphe en prose courte. Un brouillon devient « J’ai préparé une
  réponse : elle est dans la conversation. » ; au-delà de 200 caractères, une liste, un tableau ou du code : « J’ai
  répondu dans la conversation. ».
- Couper : Échap, une nouvelle dictée ou « Arrêter la voix » dans la pastille arrêtent la lecture tout de suite.
- Le texte complet reste dans la conversation et la pastille ; la voix ne fait que résumer.

Raison : une réponse écrite se parcourt, une réponse dite s’écoute en entier. Lire un mail ou un tableau à voix haute
fait perdre du temps et peut dire à voix haute ce qui ne devait que se montrer.

**Réalisé (2026-12-20).**

- Cœur : `src-tauri/src/voice/reply.rs`. Outil `say` (groupe `pastille` de l’aide courte, refusé à une tâche
  déléguée) : la phrase est vérifiée (vide, 200 caractères, deux phrases, Markdown, code, lien, chemin) puis gardée
  pour la conversation ; la dernière donnée pendant le tour est dite à la fin du tour, une seule fois. Une phrase d’un
  tour précédent ne parle pas pour le suivant. Si `say` et une question `ask_user` arrivent ensemble, la question suit
  la phrase, sauf si celle-ci finit déjà sur une question.
- Filet (`fallback`) : retire les blocs de code (le bloc de question compris), repère un brouillon (champs « Objet : »,
  « À : », ou formule d’appel suivie d’une formule de politesse, dans les cinq langues, même dans une citation ou un
  bloc de code), garde le premier paragraphe tant qu’il est de la prose, réduit un lien à son texte, retire adresses
  et chemins et l’emphase. Une annonce qui finit par « : » suivie d’autre chose ne se lit pas.
- Consigne « Demande vocale » jointe à chaque demande dite : dans la pastille par le cœur (`voice_request`), dans la
  page Agent par la saisie (`src/features/voice/spokenRequest.ts`, même texte). Elle demande `alfred say` et rappelle
  ce qui ne se lit jamais.
- Pastille (`pill/mod.rs`) : une demande dite (raccourci maintenu), ou tapée si le réglage le veut, garde son numéro ;
  à sa réponse, le cœur dit la phrase (voix active et « Lire les réponses aux demandes dictées » allumé), même pastille
  fermée (AP-38). Une panne de la voix est dite dans la pastille. La
  réponse courte reste affichée tant qu’Alfred parle (une minute au plus), avec « Arrêter la voix ». Échap ou « Fermer »
  (`pill.dismiss`), l’appui du raccourci (nouvelle dictée ou saisie) coupent la voix.
- Page Agent : la lecture au fil de l’eau est retirée (`liveReading.ts`). À la fin d’un tour dicté, la coquille appelle
  `voice.reply.speak` (conversation, réponse, début du tour) sans l’attendre ; le cœur choisit la phrase et la dit.
  Une panne est notifiée.
- Réglages › Voix › Alfred parle : « Et quand j’écris dans la pastille » (`readPillTyped`, éteint par
  défaut), enregistré sans recharger la voix (`voice.preferences.set`). La description de « Lire les réponses aux
  demandes dictées » dit la nouvelle règle.
- `say` n’est ni une fonction du SDK, ni un champ de `module.json`, ni une capacité d’IA : il n’entre pas dans
  `features.json`. Il se décrit par son schéma, que l’agent reçoit.
- Tests : Rust (phrase dite limitée à 200 caractères et refusée au-delà, deux phrases au plus, Markdown, lien, chemin
  et code refusés ; filet sur un mail cité et un mail en champs, du code, un tableau, une liste annoncée, un texte
  long, un lien et un chemin ; phrase de `say` prioritaire, question qui suit, phrase périmée ignorée ; question
  `ask_user` dite sans le contenu montré ; demande dite de la pastille qui porte la consigne). Vitest : pastille
  (rien n’est lu par la fenêtre, « Arrêter la voix » pendant la lecture, fin de lecture, Échap, cœur qui ne répond
  jamais) ; parcours de la page Agent (demande dictée avec la consigne, seule la réponse finale résumée, demande
  tapée jamais lue, phrase de `say` dite à la place du texte, voix qui ne répond jamais sans rien bloquer). Essai dans
  le navigateur avec le faux cœur : « Arrêter la voix » et Échap dans la pastille, réglage dans Réglages › Voix.

**Limites (AP-11).**

- La phrase est dite à la fin du tour, pas dès l’appel de `say` : une réponse longue à écrire fait attendre la voix.
- Le filet ne reconnaît un brouillon qu’à ses champs ou à ses formules d’appel et de politesse ; un message sans
  formule passe pour de la prose s’il est court. Un chemin ou une adresse retirés peuvent laisser une phrase bancale.
- La langue de la phrase de `say` dépend de l’agent ; seules les phrases du filet sont traduites par Alfred.
- Une carte d’accord d’Alfred doublée dans la pastille (AP-5) n’est pas dite.
- Non vérifié : la vraie voix (Qwen3-TTS) et un vrai micro, la vraie application, Windows, un vrai harnais qui
  appelle `say`.

### AP-12. Conversation vocale continue

Demande (2026-12-20) : parler à Alfred sans tenir de touche. **Remplacée par AP-146 (2026-12-26).** La boucle « on
parle, Alfred répond, il réécoute » n’existe plus : la conversation s’enregistre comme une réunion. Restent d’AP-12 le
raccourci (Alt+Maj+C), « Parler en continu » dans le menu de l’icône, les commandes `pill.live.*` et ses réglages.

### AP-146. La conversation continue, comme une réunion

Demande (2026-12-26) : en conversation continue, enregistrer et transcrire comme une réunion. Un Laya pré-entraîné dit
si chaque phrase est pour Alfred. « Alfred fait ça » est pour lui. Parfois Alfred aide de lui-même.

Règles :

- La conversation est une réunion de genre `conversation`. Le découpeur coupe après 700 ms de silence (dès 600 ms de
  voix). Le son s’efface 7 jours après la fin ; le texte et les voix gardées restent. La page Réunions efface tout
  (`meetings.delete`).
- Fin : « merci Alfred » ou « Alfred, arrête » dit seul (cinq langues), le raccourci ou « Terminer ». « Merci »,
  « stop », « c’est bon » ne finissent rien. Échap reste à l’application active.
- Décision `conversation/adresse` : `demande`, `aide`, `rien`. L’utilisateur qui l’appelle en tête, ou lui pose une
  question en le tutoyant (« … tu as reçu, Alfred, mon message ? »), a toujours sa réponse (AP-173). Une demande avec « Alfred »,
  ou dans les 20 s après une réponse, part comme une dictée. Sans le nom, ou d’une autre personne : Oui / Non. Une aide
  possible : une recherche à la fois (`alfred conversation_help`), rien vers l’extérieur sans Oui.
- Sans modèle sûr (absent, froid, lent, en panne) : les deux premiers cas partent. Nommé ailleurs, Oui / Non.
- Qui parle : en visio, le micro est l’utilisateur et le son du système les autres. Dans une pièce, chaque phrase de plus
  d’une seconde se compare à la voix gardée au nom de la session (ou « moi »).
- Seul, Alfred répond à voix haute. À plusieurs, tout se montre. Une personne en plus est une voix entendue dans deux
  vraies phrases (3 mots au moins) qui ne ressemble pas à la voix gardée (AP-173).
- Apprentissage : un Oui / Non, ou « je ne te parlais pas » juste après. Seulement les phrases de l’utilisateur.
- Une carte seulement pour un choix. Elle montre qui a dit la phrase et la phrase, puis la question : « Je m’en
  occupe ? » (Oui / Non), « Je le fais ? » (Accepter / Ignorer, autre personne), ou la question d’Alfred (aide).
- Le reste est une phrase dans la barre : le début (« J’écoute. Prévenez les personnes présentes. »), la réponse
  trouvée, et la fin (« Conversation gardée : 24 min, 2 voix, 4 demandes. »). Un clic ouvre la conversation. La
  dernière règle vient de l’utilisateur ; elle remplace les scènes 1, 6 et 8 de la maquette. AP-145 fait le tri entre
  la barre et les cartes : sans lui, ces phrases passent encore par la pile.

Présentation pendant la conversation (AP-171, `pill/heard_over.rs`) :

- La présentation demandée s’ouvre et se raconte à voix haute, avec la voix demandée. Elle se dit une phrase à la fois,
  avec 1 s entre deux phrases.
- Devant le récit, un ordre reconnu en entier passe sans « Alfred » (« pause », « suivant », « le 4 », « depuis le
  début », « ferme »). Une question part à celui qui raconte, et le récit attend « reprends ».
- Au casque, un début de parole coupe la voix. Sur des haut-parleurs, rien n’est masqué : l’écho se reconnaît à ses
  mots (ceux de la phrase dite ou de la précédente). La voix s’arrête quand la phrase de l’utilisateur est transcrite,
  pas dès son premier son. Un mot de moins de 600 ms part après 2 s de silence (découpeur de la conversation).
- Pendant une vraie réunion, le récit reste muet, sauf demande explicite (« raconte-la à voix haute »,
  « présente-la ») ; l’enregistrement écrit alors du silence à la place de la voix.
- Limites : les phrases de la voix d’Alfred entendues par le son du système restent dans la transcription gardée. Rien
  n’est encore essayé avec un vrai micro et de vrais haut-parleurs.

Pour la page Réunions : `meetings.get` et `meetings.list` rendent `kind` (`reunion` ou `conversation`) et `audioUntil`
(date d’effacement du son). Chaque passage peut porter `ask` : `{ "agent": "Alfred", "state": … }`, avec `entrusted`
(confié), `accepted` (proposition acceptée), `ignored` (proposition ignorée) ou `answered` (répondu).

Code : `pill/live.rs` (logique derrière le trait `World`), `learned/adresse.rs`, `meetings/` (genre, découpe, effacement).

Mesures Laya (2026-12-26, phrases inventées, `tests_golden::laya_reads_who_is_spoken_to`, seuil 0,7) :

| Jeu | Justes | Demandes manquées | Propositions à tort | Départs à tort |
| --- | --- | --- | --- | --- |
| Essai, 90 phrases (`essai_adresse.json`) | 87 | 0 | 0 | 0 |
| Caché, 30 phrases écrites après le réglage, mesuré une fois | 26 | 2 | 0 | 0 |

Au seuil 0,6, le jeu d’essai donnait un départ à tort (« Alfred booked the wrong day », 0,66) : d’où 0,7. Les deux
demandes manquées du jeu caché ne nomment pas Alfred (« Tu peux me rappeler d’arroser les plantes jeudi »).

Limites :

- Sans modèle d’empreinte installé, tout compte pour une seule voix dans une pièce : Alfred parle à voix haute.
- La voix de l’utilisateur se reconnaît seulement si elle est gardée sous son nom de session ou « moi ».
- Couper Alfred en parlant ne marche qu’au casque.
- Non vérifié : un vrai micro, la vraie voix, la vraie application, Windows.

### AP-147. À la fin : la suite, pas le texte

Demande (2026-12-26) : à la fin d’une conversation ou d’une réunion, ne pas faire relire le texte. Proposer les actions,
un compte rendu possible, et garder la conversation en mémoire d’office. Maquette validée :
`output/conversation-reunion/fin.html`.

- **Analyse.** Une seule, après la transcription et la séparation des voix : un appel unique, sans outil, au modèle
  d’Alfred (le chemin de `ai.oneShot`), jamais dans son fil. Elle rend titre, résumé, décisions,
  tâches et cinq propositions au plus. Au-delà de 90 000 caractères : par parties, puis une fusion. Moins de 20 mots :
  pas d’analyse. Une à la fois. Fermé pendant elle, Alfred la reprend une fois. En panne, la page la redemande
  (`meetings.followup`).
- **Intact** : un titre écrit par l’utilisateur, un compte rendu déjà écrit.
- **Propositions.** Cochée au départ : l’utilisateur l’a clairement voulue et rien ne sort (envoyer, réserver, acheter,
  publier, supprimer). Une proposition qui porte un de ces verbes n’est jamais cochée. Le texte d’une réunion est une
  donnée ; rien ne part sans le clic.
- **Partir.** `meetings.followup.accept` (les cochées ; les autres sont écartées, aucune = fermer). Chaque action passe
  par l’aiguilleur ; sans agent sûr, elles vont à Alfred en un seul message. L’agent reçoit le passage (45 s avant et
  après), pas la transcription. Une proposition ne part qu’une fois.
- **Mémoire.** Une entrée par réunion (titre, durée, personnes nommées, résumé, décisions, tâches), sans la
  transcription. Refaite, elle remplace ; la réunion effacée, elle part. La coupure choisie pour les réunions reste.
- **Dite tout de suite.** À l’arrêt, la barre dit « Conversation gardée : … » (AP-146) ou « Réunion gardée. », sans
  attendre l’analyse. Ensuite : la carte s’il y a une action, rien sinon, « La suite n’a pas pu être préparée. » en panne.
- **La carte** (socle-ui 9.19.0, D-886). Comptée 1, sans voix, elle attend la fin d’un appel, d’une écoute ou d’une
  dictée, puis s’ouvre. Elle remplace l’annonce « La réunion … est transcrite » et sa ligne dans la cloche. Cases, heure
  qui ouvre le passage (2 à 6 répliques), « Faire les N », « Compte rendu » (Copier, Envoyer à la première personne
  nommée, Voir le texte entier, Retour). La croix écarte tout. Sans geste, elle revient après un redémarrage, dans la
  pile, sans s’ouvrir. Les cases changées ne se gardent pas. Clavier : Tab, Espace, Entrée sur une case, Échap.
- **Envoyer** demande un mail à l’agent du métier (`meetings.followup.mail`), avec le compte rendu. La demande dit
  « Prépare un mail » ; Alfred n’envoie rien de lui-même.

Pour la page Réunions : `meetings.get` rend `followup` (`pending`, `ready`, `failed`) et `proposals` (`text`, `detail`,
`at` en millisecondes ou `null`, `state` : `proposed`, `accepted`, `done`, `failed`, `dismissed`) ;
`meetings.followup(id)` la redemande.

Code : `meetings/followup.rs`, `pill/followup.rs`, `src/features/pill/suite.ts`.

### AP-13. Alfred répond en réunion

Demande (2026-12-20) : en réunion (Teams, Zoom, Meet…), quelqu’un pose une question. Alexandre dit « je vais demander
à Alfred ». Alfred prend la main, en son nom.

Règles fixées par Alexandre :

- Alfred ne parle **jamais** à la place d’Alexandre. Pas de voix clonée qui se fait passer pour lui. Alfred s’annonce :
  « Ici Alfred. … », avec sa voix Qwen par défaut.
- Déclenchement à la main. Pas de mot d’appel automatique.
- Rien ne part dans la réunion sans « Dire ».
- Échap, un second appui ou « Annuler » arrêtent tout, même pendant la voix.

**Déclenchement : un raccourci à part, « Répondre en réunion ».** Défaut Alt+Shift+Espace, réglable dans Réglages ›
Arrière-plan › Pastille, comme celui de la pastille. Raison : le raccourci d’AP-2 porte déjà trois gestes (maintien,
appui court, double appui d’AP-12). Lui donner un sens de plus pendant une réunion empêcherait de dicter en privé à
Alfred pendant la réunion, et un appui court prévu pour la saisie lancerait la recherche. Un geste, un sens : c’est
la règle d’AP-12. Une action dans la pastille ne convient pas : sous macOS, un clic dans la pastille active Alfred et
retire le focus à l’app de réunion (limite d’AP-2), et la rangée de l’activité « J’écoute la réunion » a déjà ses deux
actions (Arrêter, Ouvrir). Sans réunion enregistrée, le raccourci le dit dans la pastille.

**Parcours.**

1. Une réunion s’enregistre dans Alfred (`src-tauri/src/meetings/` : micro, son du système, transcription en direct).
2. Alexandre appuie sur « Répondre en réunion ».
3. La pastille montre tout de suite « Je cherche… », avec « Annuler ».
4. Alfred relit les 90 dernières secondes de la transcription, repère la question, cherche la réponse (espace,
   mémoire, modules) avec l’agent Alfred, et écrit une réponse orale courte.
5. La pastille montre la question repérée et la réponse, avec « Dire » et « Annuler ».
6. « Dire » : Alfred parle dans la réunion avec sa voix Qwen, diffusée pendant le calcul, et dans le casque
   d’Alexandre.
7. La réponse entre au compte rendu de la réunion, au nom d’Alfred.

**Chemin de chargement.**

- Premier affichage : l’appui met la pastille en « Je cherche… » avant toute lecture. L’état vit en mémoire dans le
  cœur (`pill.state`).
- Arrière-plan, dans l’ordre :
  1. Le cœur demande à l’enregistreur de couper le morceau en cours, puis attend que la transcription l’ait traité,
     10 s au plus. Sans cela, la question, dite juste avant l’appui, ne serait pas encore transcrite.
  2. Il lit les passages des 90 dernières secondes dans la base (fil bloquant), avec le nom des voix déjà séparées.
  3. Il les envoie à l’agent Alfred, dans la conversation « Pastille », avec la consigne « Question en réunion ».
  4. L’agent cherche, puis donne `alfred meeting_reply` : la question repérée (120 caractères au plus, limite d’AP-3)
     et la réponse (280 caractères au plus, trois phrases au plus, sans Markdown, lien ni chemin). Un dépassement
     est refusé avec la raison ; l’agent reformule. Rien n’est coupé. Le cœur ajoute « Ici Alfred. » (dans la langue
     de l’interface) si la réponse ne s’annonce pas : la carte tient alors en 300 caractères.
  5. La pastille montre la carte « Question en réunion ».
- Requêtes : une lecture de la base, une demande à l’agent. Alfred n’appelle aucun service lui-même ; l’agent choisit
  ses lectures.
- Panne :
  - Pas de réunion enregistrée, transcription vide : dit dans la pastille, sans appeler l’agent.
  - Transcription en retard au-delà de 10 s : l’agent reçoit ce qui est là, et la consigne le dit.
  - Agent muet : 90 s au plus, puis « Alfred n’a pas répondu à temps », avec « Ouvrir » la conversation.
  - Agent sans `meeting_reply` : « Alfred n’a pas trouvé de question à laquelle répondre », avec « Ouvrir ».
  - La réunion n’entend pas Alfred, ou micro virtuel absent, au moment de « Dire » : refusé avec la raison ; la réponse reste lisible.
  - Voix en panne : la raison est dite ; la question et la réponse restent affichées, pour les lire soi-même.
- Annulation : Échap (pris pour tout le système pendant le parcours, comme AP-12), le raccourci, « Annuler ». La voix
  se tait, l’attente de l’agent est abandonnée (sa réponse reste dans la conversation), la sortie vers la réunion se
  ferme et l’enregistreur reprend le son. Sans décision, la carte se ferme après 3 minutes.

**Son : le micro de réunion.**

- Dans l’app de réunion, le micro choisi est un micro virtuel : BlackHole 2ch sous macOS, VB-Cable (« CABLE Output »)
  sous Windows.
- Réglages › Voix › En réunion : Alfred cherche BlackHole ou VB-Cable. Absent, il dit comment l’installer et
  quoi choisir dans l’app de réunion. Présent, deux interrupteurs : « La réunion entend Alfred » et « Envoyer mon
  micro » (éteint par défaut).
- Deux réglages indépendants dans le cœur : envoyer mon micro (`voice.meetingMic`) et « La réunion entend Alfred »
  (`voice.meetingVoice`). Le second prend la valeur du premier une fois, au premier démarrage qui le connaît.
  `voice.meetingMic.set` prend `mic`, `alfred`, ou `enabled` pour les deux (l’interrupteur unique de l’écran actuel).
  Alfred parle dès que son réglage est allumé et que le micro virtuel est là, même pont éteint ou en panne.
- Allumé, un pont du cœur envoie le vrai micro (entrée par défaut) dans le micro virtuel, en continu : fil audio à
  part, tampon de 60 ms au plus. Le micro est donc ouvert tant que l’interrupteur est allumé ; macOS le montre.
- La voix d’Alfred s’y ajoute pendant « Dire » : le processus de la voix ouvre une seconde sortie sur le micro virtuel
  (`route`) et joue la même voix dans les deux. Le système mélange les deux flux (CoreAudio, WASAPI partagé) : le
  micro d’Alexandre ne s’arrête jamais pendant la voix.
- Garde : si l’entrée par défaut du système est le micro virtuel lui-même, le pont refuse (boucle) et le dit.
- Panne : si le micro virtuel disparaît ou si un flux échoue, la réunion n’entend plus Alexandre. Alfred le dit tout de
  suite par une notification (« La réunion ne vous entend plus »), et dans les Réglages, avec la raison et le geste à
  faire. Il réessaie toutes les 3 s et dit quand le micro revient.
- Aujourd’hui la voix sort sur `default_output_device()` : la sortie choisie (`route`) s’ajoute à celle-ci.

**Pas de boucle dans le compte rendu.** La voix d’Alfred revient par le son du système (le casque) et, sans casque,
par le micro. De « Dire » à 300 ms après la fin de la voix, l’enregistreur écrit du silence à la place du micro et du
son du système. Le morceau en cours est coupé à l’ouverture de ce masque. Rien de la voix n’est transcrit ni séparé.
La réponse entre au compte rendu en texte, à l’instant où la voix a commencé, au nom d’Alfred : un locuteur réservé
(numéro -1, nom « Alfred », sans empreinte), que la séparation des voix garde et ne renomme jamais.

**Mesures.** Latence de l’appui au texte prêt (question et réponse), et de « Dire » au début de la voix. Au journal et
dans `pill.meeting.state`.

Raison : répondre à une question en réunion sans qu’Alexandre ait à chercher, sans jamais parler à sa place. Le texte
d’abord, puis la voix sur accord : rien ne part dans la réunion sans « Dire ».

**Réalisé.**

- Cœur, `src-tauri/src/pill/meeting.rs` : la boucle `answer` (recherche, carte, voix) ne connaît que le trait `Io` ;
  les tests la font tourner en temps virtuel (parcours complet, annulation à chaque étape et pendant la voix, agent
  muet, pas de question, pas de réunion, transcription vide, micro de réunion absent, voix en panne puis nouvel essai,
  carte laissée 3 minutes). Outil `alfred meeting_reply` (groupe pastille, refusé aux tâches déléguées), consigne
  « Question en réunion », annonce « Ici Alfred. », commandes `pill.meeting.start|say|cancel|state`, phase `meeting`
  de la pastille.
- Raccourci : second emplacement dans `pill/shortcut.rs` (`pill.meetingShortcut`, Alt+Shift+Espace), refus d’une
  touche déjà prise par l’autre geste ; Échap global partagé avec AP-12 (`pill::on_escape`). Un appui sur le
  raccourci de la pastille pendant le parcours l’annule.
- Réunion, `src-tauri/src/meetings/alfred.rs` : coupe du morceau en cours et marque de fin de transcription
  (`Chunker::flush`), lecture des 90 dernières secondes, masque de l’enregistreur (silence de « Dire » à 300 ms après
  la voix), passage d’Alfred au compte rendu (locuteur -1 « Alfred », gardé par la séparation des voix, jamais
  renommé, sans extrait de voix).
- Micro de réunion, `src-tauri/src/voice/meeting_mic.rs` : détection de BlackHole et VB-Cable, pont du vrai micro
  (tampon de 60 ms, conversion de fréquence), refus de la boucle, supervision toutes les 3 s, événement
  `voice:meetingMic`. Voix : opération `route` du processus Qwen (seconde sortie, panne de la sortie = panne de la
  phrase), reprise de la route après un redémarrage du processus.
- Interface : carte « Question en réunion » (socle-ui 3.18.0, D-695 : `body`, `bodyLabel` de `FloatingCard`),
  « Je cherche… », voix avec « Annuler », fin, panne avec « Ouvrir ». Réglages › Raccourcis : second raccourci (AP-34).
  Réglages › Voix : rubrique « Micro de réunion » (état détecté, interrupteur, encart d’installation selon le système,
  encart de panne), dernière valeur connue, mise à jour poussée par le cœur. Notification persistante « La réunion ne
  vous entend plus » (et du système), puis « La réunion vous entend de nouveau ». Textes dans les cinq langues.
- Mesures, en temps virtuel (faux agent de 3,6 s, relecture de la réunion de 1,4 s, voix entendue après 450 ms) :
  appui → texte prêt 5 000 ms, « Dire » → voix 450 ms. Ces chiffres valident la mesure, pas les vrais temps : vrai
  agent et vraie voix Qwen ne sont pas mesurés ici. Les vraies valeurs se lisent au journal et dans
  `pill.meeting.state`.

**Limites.**

- Voix Qwen seulement : la voix du système (`say`, SAPI) ne sait pas jouer sur une seconde sortie. Sans Qwen, « Dire »
  est refusé avec la raison.
- Le compte rendu a un silence pendant la voix d’Alfred : une personne qui parle par-dessus lui n’est pas transcrite.
- Le micro reste ouvert tant que l’interrupteur du micro de réunion est allumé (macOS le montre).
- Sans casque, la voix d’Alfred sort aussi des haut-parleurs : le micro l’entend et l’envoie dans la réunion par le
  pont (écho). Au casque, rien de tel.
- Le pont suit l’entrée par défaut du système au moment où il s’ouvre ; un changement d’entrée se prend au prochain
  essai (panne du flux), pas tout de suite.
- Une réponse refusée par l’agent (pas de question claire) n’est pas reformulée par Alfred : la conversation
  « Pastille » dit pourquoi.
- Non vérifié : vraie réunion Teams, Meet ou Zoom ; vrai BlackHole et vrai VB-Cable ; Windows ; vraie voix Qwen sur
  deux sorties ; vraie application (seulement tests, `cargo test`, vitest avec le faux cœur).

### AP-14. Les capacités d’Alfred servent aussi aux agents

Demande (2026-12-20) : « je demande à un agent de lancer une écoute pour transcrire une réunion : il le fait, sans
module ». Les modules ont les capacités d’Alfred par le SDK (réunions, voix, vision, documents, recherche…). Les agents
n’avaient que leurs outils de construction et de pastille.

- **Une seule source** : le catalogue des fonctionnalités (`src/features/modules/page/creation/features.json`) dit, pour
  chaque capacité, son sort pour les agents. `agent` : les outils d’agent ou les commandes `alfred …` qui la portent,
  `default` si une fiche l’a d’office, `always` si tout agent l’a (mémoire, agents). `agentExcluded` : pourquoi elle
  ne sert pas aux agents (ce qui n’a de sens que dans une page, ce que le harnais fait déjà, ce qui est de la
  construction). Un test échoue pour toute capacité sans l’un ni l’autre, pour tout outil cité qui n’existe pas, et
  pour tout outil de capacité absent du catalogue.
- **Aucun double** : chaque outil appelle le service du cœur déjà appelé par le SDK (`meetings.record.start`,
  `documents::extract_text`, `module_search::query`, `frame.jobs.start`…). Seule la désignation change : un chemin de
  fichier au lieu d’un fichier du module.
- **Outils ajoutés** (groupe `capacites` de l’aide courte) : réunions (`meeting_start`, `meeting_stop`, `meetings`,
  `meeting_read`, transcription en cours comprise), `transcribe_audio` (un fichier audio devient une réunion
  transcrite), `read_document` (PDF, Word, PowerPoint, classeur, image ; OCR local), `search` et `semantic_search`
  (index des modules), `notify` (notification d’Alfred, et du système quand Alfred est caché), `job_start`, `jobs`,
  `job_cancel` (tâches de fond des fonctions de l’espace). Déjà là : `say`, `look_at_image`, `db_query`, `alfred run`,
  `memory_*`, automatisations, `wait_for_event`.
- **Sécurité.** AP-5 s’applique : une fonction qui écrit, lancée en tâche de fond, attend la même carte d’accord que
  `alfred run`, sauf permission « agir chez un service ». Démarrer l’écoute du micro et du son du système est une
  action sensible : pour un agent à fiche, la première fois dans une conversation, une carte d’accord (« Je lance
  l’écoute de la réunion ? »), doublée dans la pastille comme toute carte d’accord ; sauf la permission « Lancer
  l’écoute d’une réunion » de la fiche. Avec Alfred, la demande vaut accord, sans carte (2026-12-21). L’activité « J’écoute la réunion » (AP-10) reste visible tant que l’écoute tourne ; « Ouvrir » mène à la
  conversation de l’agent.
- **Fiche** : la liste des capacités, à côté des skills. Un agent à fiche n’a que les capacités cochées ; le cœur
  refuse les autres outils, et la CLI ne les montre pas (comme la clôture des skills, `agent_skill_fence.rs`). Alfred
  et Builder ont tout. Une fiche écrite avant AP-14 (sans liste) garde ce qu’elle avait : les capacités `default`.
- **Guide** : `alfred guide capacites`, chargé à la demande ; AGENTS.md n’en a qu’une ligne d’index (limite de
  24 000 octets).

Raison : une capacité d’Alfred ne doit pas attendre qu’un module la recopie pour servir. Une seule source garde le SDK
et les agents d’accord.

**Réalisé (2026-12-20).**

- Catalogue : `agent` ou `agentExcluded` sur les 29 capacités de `features.json`. 14 servent aux agents, 15 en sont
  exclues avec leur raison. `tests/agentCapabilities.test.ts` contrôle le catalogue et les outils cités ; le test Rust
  `the_catalogue_names_every_capability_tool_and_only_known_ones` contrôle l’autre sens.
- Cœur : `src-tauri/src/agents/agent_capabilities.rs`. Il lit le catalogue (`module_features::CATALOG`), décrit les 12 outils
  ajoutés, les appelle et pose la clôture des capacités. `agent_tools.rs` les ajoute à la liste et les refuse hors
  fiche ; `agent_cli.rs` refuse aussi `alfred api|call` sans « Services en ligne » (`run` et `runs` sont à tous depuis AP-97).
- Services réutilisés : `meetings.record.start|stop`, `meetings.list|search|get|transcript|recording|import`,
  `documents::extract_text` et `documents::ocr_file` (lecteurs `ocr::reader_any` et `vision::describer_any`, qui
  prennent le service choisi dans Réglages, sinon le local), `module_search::query`, `module_semantic::search`,
  `frame.jobs.start`, `jobs.list|get|cancel`. L’accord d’une écriture passe par `code_mode::approve_for_agent`, la même
  règle que `alfred run`.
- Écoute : carte d’accord par `consents::ask`, une fois par conversation, notée au Journal ; aucune avec Alfred. Permission `ecoute` de la
  fiche (`agent_roster::listens_freely`) : sans carte. Une tâche déléguée sans cette permission rend
  `needs_information`. L’activité de l’enregistreur (AP-10) mène à la conversation (`activities::meeting_conversation`).
- Notification : événement `agent:notify` (`ask_ui`), servi par la fenêtre principale (`agentNotify.ts`) : notification
  d’Alfred, et notification du système quand la fenêtre est cachée.
- Fiche : `Definition.capabilities` (absente des anciennes fiches, dont l’empreinte ne change pas), validée contre le
  catalogue, écrite dans les consignes de l’agent et dans `propose_agent`. Formulaire : « Capacités d’Alfred » (cases
  tirées du catalogue, défauts cochés pour une fiche neuve) et « Lancer l’écoute d’une réunion » dans « Sans
  demander ». Textes dans les cinq langues (coquille et cœur).
- Guide : `docs/espace/marches/capacites.md` (`alfred guide capacites`, alias « réunion », « transcrire »…). AGENTS.md
  reste sous 24 000 octets.
- Tests Rust (`agent_capabilities::tests`, `docs::`) : écoute (pas de réponse ou refus : rien ne démarre ; accord :
  l’enregistrement démarre, l’activité s’ouvre et mène à la conversation ; l’arrêt la ferme ; pas de seconde carte dans
  la conversation, une autre conversation redemande), clôture (Alfred a tout ; une fiche « documents » n’a ni réunion,
  ni base, ni recherche, ni notification, ni tâche, ni `alfred run` ; une ancienne fiche garde les défauts ; capacité
  inconnue refusée ; permission `ecoute` sans carte), services réels (`read_document` sur un .docx, chemin relatif
  refusé, `search` sur un index, `semantic_search` sans index, `meetings`, `meeting_read`, `transcribe_audio` d’un
  fichier absent, `job_start` d’une écriture refusée puis d’une lecture lancée, `jobs`, `job_cancel`, `notify`).
  Vitest : catalogue, fiche neuve avec les défauts, fiche existante avec ses capacités, skills et automatisations qui
  ne répondent jamais.
- Essai dans Chrome AI avec le faux cœur (skills et automatisations sans réponse) : la fiche s’affiche, les cases
  suivent la fiche, l’enregistrement envoie `["meetings", "notifications"]` dans l’ordre du catalogue ; une fiche neuve
  a les défauts cochés.

**Écoute qui n’aboutissait pas (2026-12-21).** Retour d’Alexandre, sous Windows avec Codex : « c’est long et il ne peut
pas ».

- Cause : `meeting_start` attendait l’accord 90 s dans la commande. Codex arrête une commande au bout de 10 s par défaut
  (ou lui rend la main sans résultat). La demande mourait avec elle, mais sa carte restait : « Autoriser » ne menait
  plus à rien.
- `meeting_start` rend la main en 5 s au plus. L’accord et l’enregistreur suivent sur une tâche à part
  (`start_listening`) : l’écoute démarre à l’accord, même tour fini. Une commande relancée rejoint la même carte. Une
  panne que plus aucune commande n’attend va au journal et à l’utilisateur, par une notification.
- Accord (décision d’Alexandre, 2026-12-21 : « si je te demande de lancer une écoute, tu lances l’écoute ») : dans une
  conversation d’Alfred, la demande vaut accord, sans carte. Un autre agent garde la carte, une fois par conversation,
  sauf permission « ecoute » de sa fiche. Une tâche déléguée n’ouvre toujours pas le micro sans cette permission.
  *Remplacé par AP-95 : la case « Réunions » décide, sans carte.*
- Sans réponse après 4 s, la carte va aussi dans la pastille, même si Alfred est devant : la fin du tour retire celle de
  la conversation. Elle y va tout de suite si la demande vient de la pastille. Toute carte d’Alfred se ferme quand sa
  commande est coupée.
- L’enregistreur part dès que le micro répond. Le son du système, le transcripteur et la séparation des voix se
  préparent pendant que le son s’écrit. `notice` dit ce qui manque, avec le geste à faire.
- Une ligne des consignes d’Alfred donne la commande : un seul appel, sans guide.
- Le reste du parcours (2026-12-21, « il tourne en boucle », « je parle, pas d’animation », « encore déformée ») :
  - La réponse de `meeting_start` ne disait pas de finir le tour : l’agent relisait la transcription, et la pastille
    restait sur « Alfred réfléchit… », qui cachait l’écoute. La consigne le dit, `meeting_read` aussi.
  - Le micro de la dictée s’ouvrait après le chargement du modèle (120 s au plus), sous « Je vous écoute… ». Il s’ouvre
    d’abord ; la transcription attend le modèle (`voice::listen_start`, `watch_press`). La transcription ne retient plus
    le micro : un nouvel appui l’ouvre tout de suite.
  - Micro muet : dictée fermée avec sa raison après 4 s sans échantillon, ou à la fin si tout est silence parfait. En
    réunion, 3 s sans échantillon : avis, réouverture du micro par défaut toutes les 5 s, son du système enregistré
    pendant ce temps (`capture::Opened::reopen_mic`). La pastille montre « Le micro ne donne aucun son ».
  - PowerShell et `alfred.cmd` retirent les guillemets du JSON : `ask_user --choices '["A","B"]'` était refusé, et
    l’agent le relançait. Une liste se lit aussi sans guillemets, ou en répétant l’option (`agent_cli::list_value`).
  - Fenêtre : chaque taille partait dans sa propre tâche, sans ordre. Une seule file les applique, la dernière demande
    compte (`pill::change_windows`). `scripts/socle-check.mjs` refuse de lancer ou construire avec une socle-ui trop vieille.
  - Non vérifié : Windows, un vrai micro, un vrai Codex.
- Reste : une écriture (`alfred run`) attend toujours son accord dans la commande, donc 10 s seulement avec Codex.

**Limites (AP-14).**

- `read_document` et `transcribe_audio` lisent tout chemin absolu, hors du bac à sable du harnais, comme
  `look_at_image`. *Fermé par AP-16 pour les agents à fiche.*
- L’accord d’écoute vit en mémoire : il se perd au redémarrage. Alfred et Builder le demandent à chaque nouvelle
  conversation, même en Autonomie totale.
- `notify` échoue si aucune fenêtre principale ne répond en 10 s.
- `semantic_search` calcule le vecteur de la question une fois par index.
- Pas d’outil pour produire un document (PDF, Word) ni pour piloter la séparation des voix.
- Le test de l’activité passe par un faux enregistreur, qui appelle les vrais crochets de la pastille.
- Non vérifié : la vraie application, Windows, un vrai micro, une vraie réunion, un vrai harnais (Claude, Codex,
  OpenCode).

### AP-15. Menu : section Agents, Alfred en chef, plus de conversations

Retour d’Alexandre (2026-12-20) sur le menu d’AP-6 : les avatars ne s’alignent pas sur les icônes des pages, et on y
voit des noms de conversations obscurs (« Relances de décembre »). Il veut les pages d’abord, puis une section
Agents avec Alfred en chef et ses agents en dessous, en léger retrait. Plus de notion de conversation : chaque agent
gère sa conversation et sa mémoire.

**Menu.** Les pages, puis la section « Agents » (`Sidebar.Section`). Dessous, une entrée par agent (`Sidebar.Item`),
toutes au même niveau et sur la même colonne que les pages : Alfred toujours en haut (clochette), puis Builder pour
le profil créateur (marteau), puis les fiches validées (icône d’agent). Ni sous-pages, ni dépliage, ni trait, ni
retrait. À droite de chaque entrée : le nombre de questions qui attendent (`ask_user`), sinon le point « en cours ».
Le titre de la section porte « Réglages des agents » (Réglages › Agent). *Remplacé par AP-107 : le titre porte « + ».*

Retirés : « Nouvelle conversation », le « + » par agent, le tri (et sa préférence `shell.agentOrder`), l’entrée
« Agent » du pied. Ctrl+N devient « Parler à Alfred ». La palette propose « Parler à Builder », « Parler à Veille »…
(`agent:fil:<id>`), à la place des conversations.

*Complément du 2026-12-20.* La première version mettait Builder et les fiches en sous-pages dépliées d’Alfred
(`defaultExpanded`, socle-ui 3.19.0, D-696). Retour d’Alexandre : « trop de niveaux ». Il a d’abord proposé un titre
de section « Alfred » qui porte Alfred lui-même, puis tranché : « laisse la section, mais tous les agents au même
niveau, et Alfred toujours en haut ». `/design check` : prévu par la spec `Sidebar` (une section qui contient des
`Sidebar.Item`, icône obligatoire, `count` ou `indicator`), rien à proposer. `defaultExpanded` reste dans socle-ui,
générique ; Alfred ne s’en sert plus. Mesuré dans Chrome (faux cœur) : icônes à x = 14 px et libellés à x = 38 px
pour les pages et chacun des agents. Budgets de rendu resserrés, chaque étape baisse : démarrage 314/1 275 →
313/1 169 (montés/rendus), Réglages 397/346 → 396/313, Réglages fermés 304/188 → 303/155.

**Un fil par agent.** Un clic sur un agent ouvre son fil (`threadActions.ts`, `ensureThread`) : la conversation
marquée `thread` de l’agent. Au premier passage, sa conversation la plus récente (ni de page, ni d’automatisation, ni
tâche déléguée) est adoptée ; sans elle, un fil neuf est créé avec le harnais et l’autonomie de la fiche. Rien n’est
supprimé ni archivé. Les autres conversations de l’agent forment son **Historique**, dans le panneau de détail de sa
page ; un ancien échange s’y relit, avec un encart « Échange antérieur au fil » et « Revenir au fil ». Le titre de la
page est le nom de l’agent ; un ancien échange garde son nom (« Alfred · Factures ») et seul lui se renomme (F2).

**Pastille et échanges.** La pastille écrit dans le fil d’Alfred ; l’identifiant du fil revient au cœur, qui le garde
à la place de l’ancienne conversation « Pastille ». Une question ou une information d’un agent à un autre va dans le
fil de l’agent visé (`roster.lateral.attach`) ; une réponse, dans la conversation qui a demandé si elle est encore là.
Les anciennes conversations « Pastille » et « Échanges avec … » restent dans l’historique.

**Ce qui garde sa conversation.** Les automatisations, même déclenchées par la fiche d’un agent, et les tâches
déléguées. Raison : le cœur leur réserve un identifiant (`auto-…`), un périmètre (A-15) et une dernière conversation
(`last_conversation`) ; les fondre dans le fil mêlerait leurs passages et leurs accords à la discussion. Elles
apparaissent dans l’historique de l’agent. Remplacé par AP-46 pour une mission confiée à un agent : elle va dans son
fil. Les passages d’automatisation gardent leur conversation.

**Sessions derrière le fil.** Le fil reste entier à l’écran. Derrière, le message suivant ouvre une session neuve du
harnais quand :

- le dernier échange date de plus de 6 h (Réglages › Agent › « Nouvelle session après » : 1, 3, 6, 12 ou 24 h ;
  `agents.sessionHours`) ;
- l’agent l’a demandé : outil `fresh_start` (`agent_sessions.rs`), avec un sujet (`reason`, 120 caractères) et un
  résumé facultatif (`summary`, 4 000 caractères) écrit dans son carnet. Une consigne du fil lui dit de l’appeler quand
  une demande ouvre un sujet sans lien avec ce qui précède ;
- la session devient trop longue : 40 tours, ou 150 Ko de messages depuis son ouverture.

La session fermée laisse un relevé dans le carnet de l’agent (`<espace>/.alfred/agents/<id>/carnet/sessions.md`,
`roster.session.close`, 40 entrées gardées) : ses 12 derniers échanges, 4 Ko au plus, faits sans appel au modèle pour
ne pas retenir le message. Si l’agent a déjà résumé par `fresh_start`, pas de second relevé. La session neuve reçoit
(`roster.session.brief`) ses 2 derniers résumés (6 000 caractères), 5 passages de la mémoire et du carnet liés à la
demande (3 000 caractères), et les 4 derniers messages (6 Ko) : jamais l’ancienne conversation entière. Un repère
discret dans le fil marque la session neuve : « Nouvelle session », avec la date du dernier échange ou le sujet.
La pastille et les messages entre agents passent par le fil : même règle. Une conversation hors du fil (ancien
échange, page, tâche) garde sa session et son rejeu habituel.

**Chemin de chargement.** Le menu s’affiche aussitôt : Alfred et Builder sont connus sans le cœur ; les fiches arrivent
avec `roster.list`, les questions avec `pill.state`. Le fil s’ouvre depuis la liste des conversations déjà lue. Pour la
reprise, le cœur lit le carnet hors du fil principal et laisse 3 s à la mémoire, puis la session part sans elle ; un
cœur en panne fait partir la session sans résumés ni mémoire. Un relevé qui échoue est noté au journal et ne retient
rien. Une panne de lecture du fil est dite (« Le fil de l’agent n’a pas pu s’ouvrir »), jamais remplacée par un fil
neuf.

**Vérifié.** Vitest : section Agents (ordre, un seul niveau sans dépliage, icône par agent, Alfred en haut, Alfred
seul pour un utilisateur sans fiche, compteur, aucune conversation, réglages), adoption sans perte, création du
fil d’un agent, service muet, pastille et messages entre agents dans le fil, historique ; sessions : péremption,
`fresh_start`, contexte trop long, relevé, reprise bornée, cœur en panne, repère dans le fil. Rust : `fresh_start`
(sujet requis, bornes, relevé écrit puis relu, 40 entrées gardées, mémoire lente ou en panne). Essai avec le faux cœur
dans Chrome : capture du menu, icônes et libellés alignés. Budgets de rendu : chaque étape baisse (démarrage 1 335 →
1 275 rendus, 324 → 314 montés), budgets resserrés.

**Limites.** Le relevé automatique n’est qu’un extrait des derniers échanges ; le vrai résumé vient de l’agent
(`fresh_start`). La taille du contexte est estimée par le poids des messages, pas par les jetons du modèle. Un fil
archivé laisse la place à un autre, adopté ou neuf. Un cœur qui ne répond plus du tout retient le message, comme tout
envoi (photo de l’espace). Non vérifié : la vraie application, Windows, un vrai harnais qui appelle `fresh_start`.

### AP-16. Missions demandées, traces des échanges, dossiers par agent

*Modifié par AP-94 : un passage d’automatisation demande aussi ; l’agent visé est facultatif ; Alfred confie.*

Décision du 2026-12-20 (délégation : tranché sans question, selon la recommandation).

**Demander une mission (`request_mission`).** Un agent à fiche ne donne pas d’ordre à un autre (AP-8). S’il pense
qu’un autre agent doit agir, il le demande à Alfred : agent visé, mission (4 000 caractères), raison (1 000). Refusé
d’emblée : Alfred lui-même, soi-même, un agent inconnu ou en attente de validation, et une paire qui a passé son
plafond (le même que les échanges : 20 messages par paire en 10 min). La demande s’enregistre
(`_alfred_agent_missions`, base de l’espace) et arrive dans le fil d’Alfred comme un message, avec la mission de
l’agent visé et ce qu’il fait sans demander. Alfred décide seul par `decide_mission` :

- `confier` : la mission est dans la mission de l’agent visé et ne demande aucune action extérieure sans accord ;
  elle part par `send_to_agent`, et le demandeur l’apprend ;
- `demander` : un doute, en « Accord à chaque action » seulement depuis AP-93 ; la carte « Je confie cette mission à Compta ? » s’affiche dans la conversation et dans la
  pastille (`consents::ask`), et le cœur applique la réponse (accord : confiée ; refus : refusée ; pas de réponse :
  la demande reste en attente) ;
- `refuser` : hors des règles, avec une raison, que le demandeur reçoit.

Raison : Alfred garde la main sur qui fait quoi (AP-8, « chaque niveau pilote celui du dessous ») sans que
l’utilisateur arbitre chaque demande ; le doute passe par la carte d’accord déjà connue.

**Traces des échanges.** Chaque question, information et réponse entre agents (`ask_agent`, `tell_agent`), chaque
demande de mission et chaque compte rendu de mission (`delegation::report`) laisse une ligne dans le fil d’Alfred
(`_alfred_agent_traces`, 500 gardées, événement `roster:trace`). La ligne est repliée (`AgentMessage` de socle-ui :
« Veille → Compta · Question · 10:05 ») ; le texte se lit au dépli. Une trace n’est pas un message de la conversation :
elle ne lance aucun tour d’Alfred, elle s’affiche entre ses tours, à son heure. Seul le fil d’Alfred les lit
(`roster.traces`, 100 dernières).

**Dossiers par agent.** La fiche d’un agent a une rubrique « Dossiers » : des dossiers du poste, choisis par le
sélecteur du système, chacun en lecture seule ou en lecture et écriture (d’office depuis AP-119). Ils vivent dans la base
d’Alfred, sur ce poste (`agent_folders`, comme `folders.rs`), jamais dans l’espace : un chemin d’un poste ne vaut pas
sur un autre. Enregistrer la fiche vaut accord (`roster.save`, champ `folders` ; absent, rien ne change). Chaque
harnais les impose à la session suivante :

| Harnais | Lecture | Lecture seule imposée | Lecture et écriture |
|---|---|---|---|
| Claude Code | `--add-dir` | `--disallowedTools Edit(//…/**)` (vaut pour Write) ; bac à sable `denyWrite` | bac à sable `allowWrite` (mode « Écrire dans son dossier ») |
| Codex | profil `alfred_skills` : `read` | `read` dans le profil, après les dossiers de travail | `write` (sauf « Accord à chaque action ») |
| OpenCode | `external_directory` permis | `edit` refusé (vaut pour write) ; clôture Seatbelt, bubblewrap ou jeton restreint sans écriture | `edit` permis ; écriture dans la clôture |

L’agent peut aussi demander un dossier : `request_folder` (chemin, `write` facultatif) affiche « J’ai besoin de lire
Documents/Factures. J’y accède ? » dans la conversation et dans la pastille. Accord : le dossier s’ajoute à la fiche
(en lecture seule sauf demande d’écriture), pour la session suivante. Un dossier qui ne peut pas être donné reçoit un
message clair : chemin relatif ou absent, fichier, dossier réservé (dossier personnel entier, données d’Alfred,
dossiers de l’espace). *Modifié par AP-123 et AP-128 : un lecteur réseau ou le dossier d’un autre se donne.* Alfred et
Builder ne changent pas : ni rubrique, ni `request_folder`.

**Outils du cœur bornés.** `read_document`, `transcribe_audio` et `look_at_image` lisaient tout chemin absolu
(limite d’AP-14). Pour un agent à fiche, ils ne lisent plus que son dossier de travail, l’espace, le dossier
d’échange de la conversation et ses dossiers accordés (chemins résolus, liens compris). Ailleurs : « Ce fichier est
hors de tes dossiers… demande-le par `alfred request_folder` ». Alfred et Builder ne changent pas.

**Chemin de chargement.** La fiche s’affiche sans attendre ; les dossiers d’un agent existant se lisent à part
(`roster.folders.list`), car un dossier sur un partage lent ne doit retenir que cette rubrique. Tant qu’ils ne sont
pas lus, « Ajouter un dossier » est désactivé et l’enregistrement ne les envoie pas : le cœur les garde. Une panne se
dit sous la rubrique, jamais comme une liste vide. Le fil d’Alfred s’affiche sans attendre les traces ; elles arrivent
par le store partagé (`createDomainStore`), relues à chaque `roster:trace` ; une panne garde les dernières lues. Côté
cœur, les vérifications de dossier (disque, partage réseau) passent hors du fil principal (`blocking::run`,
`vault::blocking`).

**Vérifié.** Rust : `request_mission` refusé d’emblée (Alfred, soi-même, inconnu, plafond), confié dans les règles,
refusé avec sa raison, posé à l’utilisateur (accord, refus, pas de réponse) ; trace de chaque échange sans tour
d’Alfred ; `request_folder` (accord en lecture seule, déjà accordé, refus, pas de réponse, réservé à une fiche) ;
dossiers refusés avec leur raison ; outils du cœur bornés (dossier accordé lu, fichier hors des dossiers refusé, lien
qui sort refusé, Alfred libre) ; règles par harnais en lecture seule et en lecture et écriture (arguments et réglages
de Claude, profil Codex dont « Accord à chaque action » et Windows en mode demandé, règles et profil Seatbelt
d’OpenCode, retrait à la session suivante, rien pour Alfred). Vitest : rubrique Dossiers avec un service qui ne répond
jamais (fiche enregistrée sans `folders`), panne dite, ajout par le sélecteur en lecture seule puis écriture, retrait,
liste lue non renvoyée, limite Codex ; traces rangées entre les tours, repliées, sans tour ni envoi, lues seulement
pour le fil d’Alfred et relues à chaque trace ; catalogue des capacités ; budgets de rendu inchangés (une première
lecture vide des traces ne redessine pas le fil). Essai dans Chrome AI avec le faux cœur : traces repliées entre les
tours du fil d’Alfred, dépliées au clic, absentes du fil de Compta ; fiche de Compta avec ses deux dossiers, écriture
basculée, dossier retiré, enregistrement reçu par le cœur ; service muet : fiche affichée en 108 ms, « Lecture des
dossiers… », ajout désactivé, enregistrement sans toucher aux dossiers.

**Limites (AP-16).**

- Claude : hors du mode « Écrire dans son dossier de travail », pas de bac à sable ; la lecture seule tient par
  `--disallowedTools`, qui ne borne pas une commande du terminal (seules les demandes d’accord la bornent).
- Codex : pas de profil sous Windows en mode demandé, ni en Autonomie totale ; seules les consignes bornent alors ses
  commandes (dit sous la rubrique). En « Accord à chaque action », aucun dossier n’est écrit sans demande.
- OpenCode : la clôture Windows (jeton restreint, voir « OpenCode à parité ») est vérifiée dans la CI, pas sur un vrai
  poste. Aucun accès n’y est posé sur le dossier d’un autre compte : Windows décide (AP-128).
- Un dossier accordé vaut à la session suivante, pas dans la session en cours. *Modifié par AP-118 : au message suivant.*
- *Levés par AP-123 et AP-128 :* les refus d’un lecteur réseau et du dossier d’un autre utilisateur.
- Le sélecteur de dossier est celui du système : il ne s’essaie pas dans Chrome (ajout vérifié par Vitest).
- Les traces sont gardées par espace (500) ; le fil n’en montre que les 100 dernières.
- Non vérifié : la vraie application, Windows, un vrai harnais (Claude, Codex, OpenCode) qui reçoit ses dossiers, un
  vrai Alfred qui décide une mission.

### AP-17. Panneau de droite d’un agent

*Remplacé par AP-108 (2026-12-22) pour ce que le panneau montre et pour son ouverture. La commande `roster.panel`, le
démarrage sur le fil et le relevé des jetons restent.*

Décision du 2026-12-20 (délégation : tranché sans question, selon la recommandation). Maquette :
`docs/maquettes/panneau-agent.html`.

**Ce qu’il montre.** Le panneau de droite de la page Agent parle de l’agent affiché (son fil ou un échange de son
historique).

**Refonte du 2026-12-21 (socle-ui 6.0.0, `ProfilePanel`, D-706).** Demande d’Alexandre : « un header de l’agent, les
travaux en cours, les automatisations, la mission, un condensé d’information », « sobre mais ponctué de couleur », sans
panneau de type détail ni indicateur de couleur. Elle remplace le `Drawer` à douze sections, les points d’état de D-698
dans ce panneau, et une première refonte à onglets et en-tête plein d’accent (D-703), jugée moche. Fond neutre ;
l’accent ponctue l’anneau, l’icône, l’état, les heures, l’avancement et l’action attendue. L’état se dit en mots ; seul
le texte d’un échec est rouge.

1. **En-tête** : icône dans l’anneau de la session (remplissage, le plus haut de 40 tours et 150 Ko, AP-15), nom, état
   (« Vous attend », « Au travail », « Disponible »), « harnais · modèle », **mission** ; « Fiche » ouvre Réglages › Agent.
2. **Travaux en cours** : questions `ask_user` en attente (« Voir »), activités (AP-10, « Arrêter »), réponse en cours,
   étape du plan avec son avancement (tout le plan au dépli), missions encore ouvertes, tâches de fond. Rien : il le dit.
3. **Automatisations** dont l’agent répond ou qui le lancent (A-21, A-25, A-27), par prochain passage : heure, nom, jour
   ou état. Échec lisible sans déplier ; déclencheur, dernier passage, responsable et « Reprendre avec » au dépli. Cinq
   d’emblée, et toutes celles en échec ; « Tout voir » pour les autres. Absentes pour Builder.
4. **Le reste**, une ligne par sujet, son résumé à droite, son contenu au dépli : missions et échanges finis (échecs comptés sur la ligne), mémoire et carnet, activité
   sur 7 jours, session et « Repartir à neuf » (`freshStart`), accès. Les **jetons seulement si
   le compte est fiable** (décision d’Alexandre) : chaque tour de la période porte ceux de son harnais (Claude Code,
   Codex ; OpenCode pas encore relevé).

Un sujet vide est absent. Un sujet en panne dit « Non lu » même replié. Le dépli est gardé d’un agent à l’autre. Un sujet
replié n’est pas monté. Les modifications Git de Builder sont retirées le 2026-12-22, comme le bilan du fil et la
pastille sous la saisie : Alexandre ne s’en sert pas. Le panneau des conversations d’un module
(`ConversationList`) garde son `Drawer` et ses points (D-698).

**Panneau fermé par défaut.** Comme dans T3 Code, le panneau de l’agent est fermé au premier lancement ; le bouton
d’affichage de la barre du haut l’ouvre, et l’ouverture choisie est gardée dans cette fenêtre
(`alfred.agents.detailsOpen`, lu sans attente au démarrage). Une conversation qui a des éléments de module garde sa
règle (ouvert à chaque envoi de l’agent). Raison : la demande dit « le panneau ne se monte qu’ouvert », AGENTS.md
interdit de monter un panneau replié, et les budgets de rendu ne montent jamais. Mesuré : l’ancien panneau montait 15
composants au démarrage, le nouveau 45 ouvert pour Alfred ; le `Drawer` et une seule section en prennent déjà 9, sur
12 de marge. Aucun panneau fidèle ne tenait ouvert d’office (`RENDER_BUDGETS=write` refuse aussi de monter un budget).

**Chemin de chargement.** Premier affichage : identité, accès, session, plan, tâches, historique et repli viennent
des états déjà en mémoire (liste des agents, conversations, préférences) : rien n’attend le cœur. Le cœur répond
ensuite en **une commande groupée**, `roster.panel { agent }` (`agent_panel.rs`, hors du fil principal) : missions et
échanges, carnet, activité sur 7 jours et activités en cours, chaque partie avec sa propre panne. Lecture isolée :
les dossiers accordés (`roster.folders.list`), qu’un partage lent peut retenir. États partagés réutilisés : questions
en attente (`pill.state`), automatisations (`automations.list`), liste des agents, préférences. Mises à jour :
`roster:trace`, `roster:changed`, `agent:tasks`, `space:changed` relisent le panneau sans le vider ; la fin d’un tour
du fil aussi ; les activités suivent `pill:activities`. Une section du cœur pas encore lue dit « Chargement… », une
section en panne « Section non lue : … », dans la section ; les autres restent. `roster.notebook` lit le carnet à
l’ouverture de la modale seulement.

**Démarrage sur le fil.** Au démarrage, Alfred rouvrait parfois un ancien échange de l’historique (« Veille ·
Relances », encart « Échange antérieur au fil de Veille »). Il ouvre maintenant le fil de l’agent qui était affiché
(Alfred par défaut), jamais une conversation de son historique (`loadSpace`, `store.ts`).

**Vérifié.** Rust (`cargo test`) : `roster.panel` lit chaque partie en une commande, jetons seulement quand chaque tour
les porte ; missions, échanges et carnet pour Alfred et pour une fiche ; une partie en panne ne cache pas les autres ;
relevé des jetons de Claude Code (cache compris, rien sans compte complet) et de Codex (dernier appel). Vitest : ordre
et présence des sections pour Alfred, section vide absente, jetons absents sans compte fiable, repli gardé, repli des
modifications ouvert pour Builder, panne d’une partie dite dans sa section, cœur qui ne répond jamais (le panneau
s’affiche, « Chargement… »), « Repartir à neuf », règles du bac à sable, panneau fermé au premier lancement puis
monté et lu à l’ouverture, ouverture gardée, démarrage sur le fil de l’agent affiché. Budgets de rendu resserrés :
démarrage 313/1169 → 292/1093 (montés/rendus), autres étapes inchangées ; parcours de chargement : aucune lecture
répétée, `roster.panel` absent du démarrage. Essai dans Chrome AI avec le faux cœur (1440 × 1000) : panneaux d’Alfred,
de Builder et de la fiche Veille ; question « Voir » et activité « Arrêter » pour Veille ; déclencheur en échec avec
son prochain passage ; carnet ouvert en lecture ; « Fiche » ouvre le formulaire de Veille ; service muet : sections du
cœur en « Chargement… », les autres affichées ; service en panne : « Section non lue : … » dans ses deux sections.

**Vérifié (refonte D-706).** Vitest : ordre des blocs, travaux, automatisations par heure, sujets vides absents, dépli
gardé, Git lu au dépli, panne dite repliée, cœur muet. Chrome AI, faux cœur, 1440 × 1000 : Alfred, Builder et Veille,
clair, sombre et accent orange, rien en cours, service muet, service en panne ; déplis, « Repartir à neuf », carnet et
« Fiche » cliqués. Non vérifié : vrai cœur, Windows.

**Vérifié (point à gauche, D-698, avant la refonte).** Vitest : point à gauche du titre, libellé lu en description, nom de section
inchangé, colonne vide gardée sans état, aucune pastille dans la ligne d’un titre ; budgets de rendu inchangés
(`RENDER_BUDGETS=write` ne baisse rien) ; stories du socle `IndicateurDeSection` et `SansIndicateur` (Chromium).
Chrome AI, faux cœur, 1440 × 1000 : pour Veille et Alfred, tous les titres à x = 1065, points à x = 1052 (colonne des
libellés des lignes), centre du point égal au centre de la ligne du titre (écart 0 px), clair et sombre.

**Limites (AP-17).**

- Jetons d’OpenCode non relevés : la ligne reste absente pour ses tours (son pilote `agents/opencode` était pris par
  une autre session). Le relevé de Claude et de Codex n’est pas vérifié avec un vrai harnais.
- L’état du bac à sable est déduit dans l’interface du harnais, de l’autonomie et du système ; il ne lit pas l’état
  réel de la session.
- Quand `roster.panel` ne répond pas, les activités en cours n’apparaissent qu’au prochain `pill:activities`.
- Un utilisateur qui voyait le panneau ouvert le trouve fermé une fois ; son choix est ensuite gardé.
- Non vérifié : la vraie application, Windows (WebView2), un vrai harnais.

### AP-18. Repérer l’agent qui couvre déjà un domaine

Demande d’Alexandre (2026-12-20) : « Regarde mes mails ; à chaque mail reçu, prépare-moi un brouillon en allant
chercher les informations dans ma mémoire. » Si aucun agent ne s’occupe de ces adresses, Alfred crée un agent ; si un
agent gère déjà cette boîte, il l’étend, sans doublon. Décisions déléguées : tranchées sans question, selon la
recommandation.

- `alfred agents` donne de quoi juger : pour chaque fiche, la mission, les consignes (600 premiers caractères), les
  skills, les capacités, ce qu’elle fait sans demander, les automatisations qui la lancent (nom, déclencheur avec
  l’état, le compte ou le planning suivi, consigne, état) et `changeProposed` (une extension attend l’accord).
- Alfred juge sur ces informations. Deux agents possibles : il demande lequel, avec sa recommandation.
- **Pas de champ « ce qu’il couvre » dans la fiche.** Raison : le domaine se lit déjà dans la mission, les consignes,
  les skills et les comptes des automatisations ; un champ libre de plus doublerait la mission et dériverait ; une
  liste d’instances de client manquerait les accès par skill ou CLI (Gmail par `gog`, par exemple). À la place, la
  consigne d’Alfred lui fait nommer la boîte ou les comptes dans la mission (« Gère la boîte alex@acme.fr »).

### AP-19. Consigne d’Alfred : tâche récurrente → agent du domaine, une seule proposition

- Une tâche récurrente qui lit, trie ou rédige revient à un agent lancé par une automatisation : l’agent existant du
  domaine, sinon un nouvel agent (marche `alfred guide automatiser`, section « Tâche qui lit, juge ou rédige : un
  agent » ; une ligne dans `docs/espace/AGENTS.md` ; la description de `propose_agent`).
- Alfred règle seul la technique : déclencheur `state` si le module publie un état des nouveaux mails, sinon `cron`
  toutes les 10 à 15 minutes ; tri par la consigne (quels mails comptent) ; contexte lu dans la mémoire ; brouillon
  seulement par défaut (AP-5) : créé chez le service avec la permission `brouillon` si une fonction du module déclare
  `draft` (AP-31), sinon gardé dans la conversation du passage ; avec une notification (`notify`). L’envoi demande
  `exterieur` dans la fiche.
- Questions : seulement celles qui changent le résultat, une à la fois, avec sa recommandation (quelle boîte en cas
  de doute, quels mails comptent, brouillon seulement ou envoi permis). Une demande précise n’en a aucune.
- Puis `create_automation` (action `agent`, à valider) et `propose_agent` qui la nomme dans `triggers` : une seule
  proposition (AP-20).
- Correction : `docs/espace/AGENTS.md` disait d’une automatisation « qu’il valide lui-même », lu comme l’agent ; c’est
  l’utilisateur (A-3). Ce fichier est la source : le cœur l’embarque (`docs.rs`, `include_str!`) et l’écrit dans
  chaque espace à l’ouverture, index des marches compris. Il reste sous 24 000 octets (test `docs`) : la phrase « Une
  automatisation que tu crées reste toujours à valider » est retirée (la ligne des services le dit), et deux phrases
  sont raccourcies.

### AP-20. Validation en un geste : une carte du cœur pour la fiche et ses automatisations

(Remplacé par AP-44 quand l’utilisateur le demande lui-même. La carte reste dans les autres cas, et pour un nouveau droit
d’un agent existant sans les mots de l’utilisateur, AP-83.)

- `propose_agent` écrit la proposition, puis montre une **carte d’accord** dans la conversation, doublée dans la
  pastille (`consents::ask`, comme `decide_mission` en AP-16). Le cœur compose la carte, pas l’agent : nouvel agent
  ou agent existant étendu, ce qui change (mission, consignes complétées, skills, capacités, « sans demander »,
  déclencheurs en plus ou en moins), puis chaque automatisation à valider qu’elle nomme dans `triggers` (déclencheur,
  consigne, durée), et la règle (« Autoriser valide le tout. Rien ne tourne avant. »).
- **Autoriser** : le cœur valide la fiche et ces automatisations **dans l’état montré** (empreintes prises à
  l’affichage) et les active. Une pièce changée entre la carte et la réponse reste à valider, et la réponse le dit.
  Une automatisation déjà active ou mise en pause par l’utilisateur n’est pas touchée.
- **Refuser** : rien ne s’active. L’extension proposée est oubliée ; une fiche neuve jamais validée, préparée par un
  agent, est retirée ; les automatisations restent à valider et en pause (Alfred les retire par
  `remove_automation` si l’utilisateur abandonne).
- **Pas de réponse** (90 s, `APPROVAL_WAIT`) : tout attend dans les Réglages, avec la notification d’avant. Le même
  `propose_agent` rappelé plus tard remontre la carte.
- L’agent n’a toujours aucun moyen de valider : aucun outil ne mène à l’accord ; seule la réponse de l’utilisateur à
  la carte du cœur compte. Une tâche déléguée (personne devant elle) n’a pas de carte : sa proposition attend dans
  les Réglages.
- La validation séparée reste possible : la fiche dans Réglages › Agents, les automatisations dans Réglages ›
  Automatisations.
- **Agent existant étendu : la version validée reste en vigueur jusqu’à l’accord.** La proposition attend dans la base
  d’Alfred (`agent_roster.proposal`), jamais dans l’espace : les fichiers de la fiche ne changent qu’à l’accord.
  L’agent continue donc de travailler comme avant ; ses déclencheurs nouveaux ne le lancent pas encore. Raison :
  couper un agent de mails qui marche le temps d’un accord ferait perdre des mails. Une seconde proposition complète
  celle qui attend. Réglages › Agents montre « Modification proposée » et ce qui change, avec « Valider la
  modification » et « Refuser la modification ». L’utilisateur qui enregistre la fiche lui-même écarte la
  proposition (sa version gagne). Une fiche pas encore validée (neuve, ou retouchée à la main) est réécrite dans
  l’espace, comme avant.

### AP-21. Un passage d’automatisation lit la mémoire et prévient

*Modifié par AP-93 : un passage a les outils de son agent, mémoire en écriture comprise.*

- Le périmètre d’un passage (`automatisation:<id>`, A-15) ajoute `memory_search`, `memory_read` et `notify`. Raison :
  « prépare un brouillon avec ce que tu sais de moi » demande la mémoire, et l’utilisateur doit savoir qu’un brouillon
  l’attend. `memory_note` reste refusé (pas d’écriture sans personne, comme A-22), et la structure de l’espace aussi.
- Un agent à fiche garde sa clôture des capacités (AP-14) : sans `notifications`, `notify` lui est refusé.
- Une page (A-20) garde son périmètre.

**Réalisé (AP-18 à AP-21, 2026-12-20).**

- Cœur : `agent_roster.rs` (`prepare`, `propose_with_card`, `apply`, `refuse`, `change_lines`, `card_text`,
  `decline_change`, `list_for_agent`, colonne `proposal`), `automations.rs` (bloc « Accord donné par la carte » :
  `awaiting_approval`, `approve_shown`), `agent_tools.rs` (`propose_agent` passe par la carte ; outils d’un passage),
  `consents.rs` (tableau). Commande `roster.decline`. Textes du cœur dans les cinq langues (`src-tauri/locales`).
- Coquille : `RosterSettings.tsx` (étiquette, description, deux actions de ligne), `store.ts` (`change`), textes dans
  les cinq langues. `/design check` : prévu (ligne `item` de `SettingsPage`, étiquettes et actions, D-206, D-454).
- Tests Rust (`agent_roster::tests`) : `agents_says_what_each_agent_covers`,
  `a_new_agent_and_its_automation_are_approved_by_one_accord`, `an_extended_agent_keeps_its_version_until_one_accord`
  (silence, puis accord), `a_refused_proposal_activates_nothing`, `the_agent_never_approves_alone` (aucun outil,
  proposition sans carte, automatisation ou fiche changée après la carte), `a_proposed_change_is_approved_or_declined_in_settings`,
  `an_automation_run_reads_the_memory_but_does_not_write_it`. Vitest : `roster.test.tsx` (modification proposée,
  valider, refuser).

**Limites (AP-18 à AP-21).**

- Une automatisation à étape agent qui vise l’agent (A-21) n’entre pas dans la carte : A-21 demande une fiche déjà
  validée, et la fiche ne la liste pas (A-25). Elle se valide à part. La consigne fait donc prendre l’action `agent`
  nommée dans `triggers`. *Fermé par AP-29 (A-33).*
- Le brouillon reste chez Alfred (conversation du passage et notification). Déposer un brouillon dans la boîte est une
  écriture chez le service : il faut `exterieur`, qui permet aussi l’envoi. *Fermé par AP-31 (`brouillon`).*
- La carte d’accord n’a que « Autoriser » et « Refuser » ; le détail se lit dans la conversation (la pastille montre le
  titre et « Voir »).
- Non vérifié : un vrai harnais (Claude, Codex, OpenCode) qui suit la consigne et pose ses questions, la vraie
  application, Windows, un vrai module mail.

### AP-22. Délégués d’un agent à fiche : son périmètre, jamais plus

Demande d’Alexandre (2026-12-20) : Alfred orchestre les agents à fiche. Chaque agent à fiche exécute des tâches en
parallèle par des sous-agents, seulement dans son périmètre. Les sous-agents ne parlent pas aux autres agents.
Décisions déléguées : tranchées sans question, selon la recommandation (AP-22 à AP-26).

Ce que faisait le code : le délégué d’un agent à fiche (tâche sans `agent`) n’était rattaché à aucune fiche. Il
tournait comme Alfred : sans clôture des skills, sans dossiers ni capacités de la fiche, et la règle AP-5 suivait
l’autonomie de la conversation. Trou confirmé.

- Le délégué d’un agent à fiche **est cet agent**. Le cœur range l’agent dans la tâche (`agent`) et rattache la
  conversation du délégué à la fiche dès `agents.tasks.attach` (`agent_roster::bind_delegate`), sans attendre la
  coquille. Il a donc la clôture des skills, les dossiers accordés au même niveau (lecture seule reste lecture seule,
  par les règles de Claude, Codex et OpenCode d’AP-16), les capacités cochées (AP-14), la règle AP-5 et la permission
  d’écoute de la fiche.
- **Harnais et modèle** : ceux de la coordinatrice (sa session, sinon le dernier gardé). La tâche ne les choisit pas
  (`provider`, `model` refusés) et ne vise pas de module (`module` refusé). `effort` reste permis : il ne change ni le
  modèle ni la destination des données. Raison : la fiche ou l’utilisateur ont choisi le modèle ; un modèle secret
  doit le rester.
- **Modèle secret**, pour toute coordinatrice, Alfred compris : sur un modèle secret, aucun délégué sur un modèle
  public. Refusé au lot, et vérifié encore au départ de la tâche (la coordinatrice a pu changer de modèle). Raison : ce
  qu’elle confie peut venir d’un module secret.
- **Autonomie** : celle de la coordinatrice (AP-68), qu’elle soit Alfred ou un agent à fiche : sa session ouverte, sinon
  sa conversation enregistrée, sinon le mode par défaut.
- **Mémoire** : lecture commune (`memory_read`, `memory_search`). **Carnet** de l’agent : lecture seulement. Raison :
  des délégués en parallèle qui écrivent les mêmes notes se gênent, et le carnet est la mémoire de l’agent, qu’il
  tient lui-même. Ce qu’il faut retenir va dans le rapport.
- **Charte du délégué** (`roster.bind`) : « Tu es un délégué de X », ses skills, ses capacités et ses dossiers, sans
  les lignes d’échanges. Sans `exterieur`, un envoi chez un service se prépare dans le rapport : un délégué ne pose
  pas de question.
- Une fiche qui ne peut plus travailler (retirée, à valider) : le délégué ne part pas, la tâche passe en échec avec la
  raison. Jamais de délégué sans sa fiche.
- Le rapport du délégué d’un agent à fiche ne laisse pas de trace de mission dans le fil d’Alfred (AP-16) : seule une
  mission confiée par Alfred en laisse une.

### AP-23. Seul Alfred confie une tâche à un autre agent

Ce que faisait le code : `delegate` acceptait `agent` sans regarder qui confiait. Un agent à fiche pouvait donc confier
une tâche à un autre agent à fiche et contourner AP-8. Trou confirmé.

- `agent` n’est permis qu’à une conversation d’Alfred ouverte par l’utilisateur (sans périmètre). Un agent à fiche qui
  nomme un autre agent, Alfred compris, reçoit : « seul Alfred confie une tâche à l’agent … Demande-la-lui par
  `alfred request_mission` ». Son propre identifiant reste permis (même effet que sans `agent`).
- Une page, un passage d’automatisation et Builder ne confient pas non plus de tâche à un agent.

### AP-24. Un délégué ne parle à aucun agent

*Remplacé par AP-93 : un délégué a les outils de sa coordinatrice ; il ne délègue pas et n’a pas de fil à lui.*

Ce que faisait le code : la liste d’un délégué n’avait pas `ask_agent`, `tell_agent`, `send_to_agent`,
`request_mission`, `decide_mission` ni `request_folder`, et la CLI refusait ce qui n’est pas dans la liste. Mais le
cœur ne les refusait pas à l’appel, et la liste gardait `propose_agent`, `create_automation`, `remove_automation`,
`notebook_write` et `memory_note`. Trou confirmé pour ces cinq outils ; pour les autres, seule la liste les fermait.

- **Refus à l’appel**, dans le cœur, avant tout autre outil (`delegation::refuses_delegate`), et retrait de la liste :
  `ask_agent`, `tell_agent`, `request_mission`, `send_to_agent`, `decide_mission`, `delegate`, `propose_agent`,
  `create_automation`, `remove_automation`, `request_folder`, `notebook_write`, `memory_note`, `fresh_start`.
  `ask_user` était déjà refusé.
- `request_folder` : refusé. Le délégué écrit le dossier qui lui manque dans son rapport (`questions`) ; la
  coordinatrice le demande. Raison : le dossier vaut pour la fiche, c’est à l’agent de le demander, devant
  l’utilisateur.
- Message : « mets ce besoin dans ton rapport (`questions`), ta coordinatrice décide ».

### AP-25. Un passage d’automatisation délègue, dans ses limites

(Le mode `espace-de-travail` imposé est remplacé par AP-68 : le délégué prend le mode du passage.)

- Un agent lancé par une automatisation (action agentique, étape agent, exception ou revue : périmètre
  `automatisation:<id>`) peut appeler `delegate`. Raison : un passage qui lit trente mails gagne à les lire en
  parallèle, et ses délégués n’ont pas plus que lui.
- **Plafond : 5 tâches par passage**, tous lots compris. Raison : un passage tourne sans personne, souvent toutes les
  10 minutes ; 5 délégués couvrent un travail en parallèle sans multiplier son coût.
- **Limites A-15** : le délégué garde le périmètre du passage (fonctions de l’espace, mémoire en lecture, `notify`). Il
  travaille dans un sous-dossier du dossier du passage, en `espace-de-travail` (`complet` refusé). Ni `agent`, ni
  `module`, ni `folder`, ni `provider` ou `model`. Pas de question (règle des délégués).
- **Le passage attend ses délégués dans son tour** : `task_status` avec `wait` (en secondes, 90 au plus, sous le délai
  d’une commande de Claude Code) rend la main quand plus rien ne travaille ; l’agent le répète. Un rapport ne relance
  pas le passage. Raison : la fin du tour est la fin du passage (A-14) ; un tour de plus tournerait hors des limites
  A-15 (dans une conversation existante, A-18, le périmètre est déjà rendu).
- **Durée** : à la fin du passage, quelle que soit son issue (réussi, échec, durée maximale, arrêt), le cœur arrête ses
  délégués encore au travail, comme `stop_task` (`delegation::passage_ended`, appelé par `run_agent` et
  `run_agent_in`) ; la coquille coupe leur tour. Les tâches d’un passage laissé par un Alfred arrêté s’arrêtent au
  redémarrage au lieu de reprendre.

### AP-26. Sous-agents natifs des harnais

Étude : le cœur reçoit chaque commande `alfred` avec le jeton de la conversation. Les sous-agents natifs (Claude
`Agent`/`Task`, Codex `spawn_agent`, sessions filles d’OpenCode) tournent dans la même session, avec le même
environnement : leurs commandes portent le même jeton. Les pilotes voient bien les sous-agents dans le flux (Claude
`parent_tool_use_id`, fils de sous-agents de Codex, sessions filles d’OpenCode), mais rien ne relie une commande
`alfred` à l’appel d’outil qui l’a lancée. Le cœur ne peut donc pas les distinguer de façon sûre.

- Un sous-agent natif agit sous l’identité de son agent : même bac à sable, mêmes skills, mêmes dossiers, mêmes
  capacités, mêmes refus (le sous-agent d’un délégué reste un délégué), sous le plafond des échanges (20 messages par
  paire en 10 minutes). Rien ne l’empêche de travailler.
- La charte d’un agent à fiche lui dit de transmettre la règle à ses sous-agents natifs : aucune commande `alfred` qui
  parle à un agent ou en crée. La charte d’un délégué dit que ses sous-agents suivent les mêmes règles.

**Réalisé (AP-22 à AP-26, 2026-12-20).**

- Cœur : `agents/delegation.rs` (`Perimeter`, `refuses_delegate`, `hide_from_delegate`, `capped_autonomy`,
  `public_after_secret`, `passage_ended`, `call_waiting`, colonnes `passage` et `passage_done`, `wait` de
  `task_status`), `agent_roster.rs` (`bind_delegate`, `delegate_lines`, ligne « Travail en parallèle » de la charte),
  `agent_tools.rs` (refus à l’appel, liste), `automations.rs` (`passage_ended` après chaque passage agentique). Textes
  du cœur dans les cinq langues (`src-tauri/locales`). Pas d’UI.
- Tests Rust (`agents::tests_delegues`) : `a_card_delegate_keeps_the_card_perimeter_on_every_harness` (skills, dossiers
  à leur niveau dans les règles de Claude, Codex et OpenCode, capacités, AP-5, écoute, harnais et modèle de la
  coordinatrice sur les trois harnais, charte ; `provider`, `model`, `module` refusés),
  `a_card_delegate_is_never_more_autonomous_than_its_coordinator` (fiche, session stricte, fiche retirée),
  `a_coordinator_on_a_secret_model_keeps_its_delegates_secret`, `only_alfred_entrusts_a_task_to_another_agent`
  (agent à fiche refusé vers un autre agent et vers Alfred, Alfred accepté, page refusée, trace de mission),
  `a_delegate_is_refused_every_tool_that_talks_to_agents` (chaque outil refusé à l’appel et absent de la liste, pour un
  délégué d’Alfred et d’un agent à fiche), `an_automation_run_delegates_within_its_limits` (plafond, limites, périmètre
  du délégué, attente, arrêt en fin de passage, compteur remis à zéro),
  `the_delegates_of_a_run_stop_when_it_reaches_its_maximum_duration` (bout à bout par `automations.runNow`) ;
  `agents::delegation::tests::the_tasks_of_a_run_left_by_a_stopped_alfred_end_with_it`.

**Limites (AP-22 à AP-26).**

- Sous-agents natifs : la règle d’AP-24 tient pour eux par la consigne seule. Le sous-agent natif d’un agent à fiche
  (pas d’un délégué) peut appeler `ask_agent` au nom de l’agent, sous le plafond des échanges.
- Un délégué en `ask` ou `strict` attend la carte du harnais pour écrire, et personne ne regarde sa conversation : sa
  tâche reste en cours jusqu’à la réponse (sauf dans un passage, arrêté à sa durée maximale).
- `task_status --wait` attend 90 s au plus : un harnais qui coupe une commande plus tôt la coupe, et l’agent la relance.
- Non vérifié : un vrai harnais (Claude, Codex, OpenCode) qui délègue et transmet la consigne à ses sous-agents ; la
  vraie application ; Windows.

### AP-27. Consigne d’Alfred : un agent par responsabilité, pas par source

Décidé par Alexandre le 2026-12-20.

- Un agent répond d’une **responsabilité** : une décision, ou le service où il écrit. Pas d’une source de données.
  « Mail reçu → ticket Jira si besoin » relève de l’agent Jira, qui lit le mail par un skill ; l’agent Mails fait les
  brouillons et les réponses.
- Pas d’agent quand une question fermée suffit : `ai.decide` puis `ai.oneShot` dans une chaîne d’étapes (A-22). Le
  doute (certitude basse) part à l’étape agent, ou au responsable comme exception (A-28).
- Chaque automatisation a son responsable (A-27), qui la supervise sans être sur le chemin de chaque passage :
  compte rendu sans tour (A-28), réveil sur exception, revue régulière au choix (A-29).
- Consigne : `docs/espace/AGENTS.md` (ligne des services, au plus court : le fichier reste sous 24 000 octets avec
  son index) ; le détail et l’exemple Jira dans `docs/espace/marches/automatiser.md` (sous 5 000 octets) ; les champs
  dans `docs/espace/guides/fonction.md` et le schéma de `create_automation`.

### AP-28. Panneau d’un agent : les automatisations dont il répond

- La section « Déclencheurs » d’AP-17 devient « Automatisations » : celles dont l’agent est responsable (A-27), puis
  celles qui le lancent (A-25). Une ligne dit « Responsable : X » quand c’est un autre agent, et porte « Reprendre
  avec <agent> » après un passage (A-31 ; un lien dans le détail de la ligne, une seule action par ligne du `Drawer`).
- L’entrée d’un agent dans le menu compte aussi les échecs pas encore vus de ses automatisations (A-32), ajoutés aux
  questions qui attendent ; le nom lu le dit (« 2 automatisations en échec »). Ouvrir l’agent les marque vus.

### AP-29. Carte d’accord unique : aussi les automatisations à étape agent

- La carte de `propose_agent` (AP-20) montre, en plus des `triggers` de la fiche, les automatisations à valider dont
  l’étape agent vise cet agent, ou dont il est responsable (A-33). Un seul « Autoriser » valide la fiche puis elles,
  dans l’état montré.
- Raison : le cas courant selon AP-27 est une chaîne d’étapes qui finit par l’agent du domaine (« décide, puis l’agent
  Jira crée le ticket »), pas une action `agent` seule. Elle devait passer par la même carte.

### AP-30. Une étape d’automatisation pose sa question dans la pastille

- L’étape « Demander à l’utilisateur » (A-30) entre dans la file de la pastille comme une question `ask_user`
  (`Question.automation`), avec les mêmes limites et les mêmes réponses (clic, touches, voix). Sa réponse revient au
  passage qui attend par le registre des cartes d’accord d’Alfred (`session::expect_own`, `answer_own`), pas à un
  agent. Raison : un seul chemin de question pour l’utilisateur, quelle que soit la source.
- Elle n’est pas gardée dans la base de la pastille (elle meurt avec le passage), ne compte pas parmi les questions
  d’un agent, et quitte la file à l’échéance.

**Réalisé (AP-27 à AP-30, 2026-12-20).** Voir « Réalisé (A-27 à A-34) » dans `docs/automatisations.md` : mêmes
fichiers et mêmes tests.

**Limites (AP-27 à AP-30).**

- Non vérifié : un vrai harnais (Claude, Codex, OpenCode) qui suit la règle de découpage et choisit le bon
  responsable ; la vraie application ; Windows.

### AP-31. Permission `brouillon` : créer un brouillon chez un service, sans l’envoyer

*Remplacé par AP-95 : la permission n’existe plus ; « brouillon seulement » est une consigne. `draft` reste sur les fonctions.*

- Trois niveaux pour une écriture chez un service (AP-5) : demander (d’office) ; `brouillon` ; `exterieur`, qui
  comprend les brouillons. `withoutAsking` porte `brouillon` ou `exterieur`, jamais les deux : le cœur retire
  `brouillon` d’une fiche qui a `exterieur`. Une fiche existante garde ses droits ; rien n’est donné d’office.
- La fonction le déclare : `draft: true` dans `functions[]`, avec `effect: "write"`. Un champ à part, pas une troisième
  valeur d’`effect` : un ancien Alfred lit encore le module, ignore le champ et demande l’accord. `draft` sans
  `effect: "write"` est une erreur de `check` et un refus de `declare_function`.
- Le cœur décide (`code_mode.rs`, `write_without_card`) : pas de carte si la fiche a `brouillon` **et** si la fonction
  est `draft`. Le nom et la description ne comptent jamais. Le Journal dit pourquoi. Même règle dans un fil, chez un
  délégué, dans une tâche de fond et dans un passage. Alfred et Builder ne changent pas.
- Dans la fiche : une case de plus sous « Sans demander ». Quand « Agir chez un service » est coché, elle se montre
  cochée et ne se change plus. Décocher « Agir » ne laisse pas « brouillon » si l’utilisateur ne l’avait pas choisi.
- « Prépare un brouillon » : la consigne d’Alfred propose `brouillon` si une fonction du module est `draft`, sinon le
  brouillon reste dans la conversation. Elle ne propose jamais `exterieur` pour un brouillon.

### AP-32. Un passage d’automatisation garde la limite `brouillon`

- Un passage appelle les fonctions sans carte : l’automatisation validée vaut accord (A-15). Pour une fiche avec
  `brouillon`, ce serait un envoi permis malgré la fiche. Toute écriture qui n’est pas un brouillon y attend donc
  l’accord.
- Les autres fiches gardent A-15 tel quel : aucun droit existant ne change. **À décider par l’utilisateur** : une fiche
  sans permission reste, en passage, plus libre qu’une fiche `brouillon`.

### AP-33. Un agent à fiche n’écrit pas dans les modules

- Le trou : `draft` (comme `effect: "read"`) est une déclaration. Un agent qui écrit `modules/<module>/module.json`
  pourrait déclarer « brouillon » une fonction qui envoie, puis l’appeler sans carte. Les outils du cœur
  (`declare_function`, `edit_module`) lui sont déjà refusés (`CREATION_TOOLS`) ; ses outils de fichiers et ses
  commandes ne l’étaient pas.
- La clôture (`SkillFence.protected`) met en lecture seule `modules/` et les skills permis dont un module tire ses
  fonctions, sur les trois harnais : `Edit` refusé et `denyWrite` (Claude Code), `read` (Codex), `edit` refusé et bac à
  sable (OpenCode). Builder n’a pas de clôture : il crée les modules. Alfred les lit seulement (AP-35).
- Une fonction gardée depuis un script (`keep`) est toujours déclarée `draft: false`.
- Une automatisation à action script a la déclaration dans son empreinte : `draft` qui change la remet à valider.

**Réalisé (AP-31 à AP-33, 2026-12-21).** Cœur : `space.rs`, `functions.rs`, `code_mode.rs`, `agent_roster.rs`,
`agent_missions.rs`, `agent_skill_fence.rs`, `agents/*`. Coquille : formulaire de fiche, panneau de l’agent, étiquette
« Écriture : brouillon » des fonctions, page Création. Essai : `tests_dossiers.rs` écrit pour de vrai sous Seatbelt.

**Limites (AP-31 à AP-33).**

- Alfred croit la déclaration du module : il ne peut pas prouver qu’une fonction `draft` n’envoie rien. L’auteur du
  module en répond, et l’étiquette « Écriture : brouillon » la montre.
- Un agent qui lance lui-même une commande (`gog gmail send`) passe par l’accord de son harnais, pas par cette règle
  (limite d’AP-5).
- La clôture des modules ne tient pas en « Autonomie totale », ni pour Codex sous Windows en mode Demander, ni pour les
  commandes de Claude Code et d’OpenCode sous Windows. L’agent peut alors déjà lancer toute commande.
- Une automatisation qui appelle une seule fonction n’a pas la déclaration dans son empreinte : l’utilisateur a validé
  cet appel, `draft` n’y change rien.
- Aucun module installé n’a encore de fonction `draft`.
- Non vérifié : la vraie application, un vrai harnais, un vrai service, Windows.

### AP-34. Une touche par action, au choix

Demande (2026-12-21) : « un ensemble de raccourcis qu’on puisse modifier, surtout sur la partie vocale via la pastille ».

- Réglages › Raccourcis réunit tout. D’abord « Pastille et voix » (partout sur l’ordinateur), puis les raccourcis de la
  fenêtre d’Alfred. Arrière-plan ne garde que les réglages de la pastille qui ne sont pas des touches.
- (Les touches de départ et les gestes sont remplacés par AP-71.) Cinq actions : ouvrir la pastille (Alt+Espace, les trois gestes d’AP-2 et AP-12), dicter, écrire, parler en continu,
  répondre en réunion (Alt+Maj+Espace). Dicter, écrire et parler en continu n’ont pas de touche au départ : le
  comportement d’avant ne change pas.
- « Dicter » : maintenu, relâcher envoie. Un appui court garde le micro ouvert ; un second appui, ou « Envoyer » dans la
  pastille, envoie. Échap annule, même sans le focus.
- « Écrire » et « Parler en continu » : un appui pendant une conversation vocale ou une réponse en réunion la finit.
- Une touche ne sert qu’à une action, fenêtre et pastille confondues : le refus nomme l’autre action.
- Pendant la saisie d’une combinaison, le cœur rend tous les raccourcis au système, sinon la touche agirait au lieu
  d’être lue. Ils reviennent à la fin de la saisie, au plus tard après 30 s.

**Réalisé (2026-12-21).** Cœur : `pill/shortcut.rs` (cinq emplacements, `pill.shortcuts.get|set|pause`), `pill/mod.rs`
(dictée mains libres, `pill.send`). Coquille : `src/features/pill/shortcutSection.tsx`. Socle-ui 4.2.0 (D-700) :
`isGlobal` et `onRecordingChange` de la ligne `shortcut`. Les réglages déjà gardés servent tels quels.

Chargement : la rubrique s’affiche tout de suite, avec la dernière valeur connue ; une seule commande lit les cinq
raccourcis dans la mémoire du cœur. Aucun réseau. Une panne se dit dans la section, les autres raccourcis restent
réglables.

**Limites.**

- macOS prend une touche par sa place sur le clavier, pas par sa lettre. Sur un clavier AZERTY, A, Q, Z, W, M et la
  ponctuation peuvent répondre à une autre touche que celle affichée. Les autres lettres et Espace n’ont pas ce défaut.
- Non vérifié : la vraie application (prise des touches par le système, micro), Windows.

### AP-35. Alfred confie la construction à Builder

Demande (2026-12-21, essai sous Windows) : « il faudrait qu’il lance l’agent Builder […] il n’est plus disponible pour
moi » ; « Alfred n’a pas les outils pour construire les modules ni les vérifier. Ce n’est pas sa mission ».

- **Alfred ne construit pas et ne vérifie pas**, même pour une retouche. Le cœur le tient, pas une consigne :
  - `agent_roster::builds` : seuls Builder et ses délégués construisent.
  - `agent_tools` retire à Alfred les outils de construction et `check`, `verify`, `page_logs`, `show_examples`. Un appel
    est refusé avec le geste à faire : confier à Builder.
  - `modules/` est en lecture seule dans son bac à sable (`apply_builder_rule`).
- Sans profil créateur, Builder ne travaille pas : Alfred dit de le choisir dans les Réglages.
- « Corriger un élément » et la page Création ouvrent une conversation de Builder.
- *Modifié par AP-93 : plus aucune relance de `verify` ; l’encart « Non vérifié » signale.* **`alfred verify` ne tourne plus en boucle** (`verify_gate.rs`) : la preuve d’une page tient quand une autre page
  change ; une capture impossible (fenêtre masquée) ou un même échec sur un code inchangé ne relance pas ; `--review`
  ne refait pas la capture ; une alerte de console se signale sans bloquer.
- **Limite** : en « Ne jamais demander », un harnais sans bac à sable peut encore écrire dans `modules/` par une
  commande.

### AP-36. La pastille montre le travail jusqu’au bout

- Tant qu’un agent travaille, la pastille reste, avec l’étape de son plan (`pill.work`, tenu par la coquille :
  `src/features/pill/work.ts`). Les agents au travail sont dans la pastille du haut (AP-39). Une conversation regardée n’est pas
  doublée.
- Un travail fini hors de la pastille paraît seul, en carte de compte rendu (`pill.report`), jusqu’à « Fermer ». Une
  réponse arrivée après la fermeture de la pastille n’est plus perdue.
- Une réponse trop longue pour une ligne (45 caractères, AP-39) passe en carte : la pastille ne grossit pas. Socle-ui 4.3.0 (D-701) : la
  surface garde sa largeur, la fenêtre s’y adapte.
- La conversation continue (AP-12) dure jusqu’à ce que l’utilisateur la coupe : arrêt sans parole sur « Jamais » par
  défaut.

### AP-37. Alfred crée les agents, pas Builder

*Remplacé par AP-93 (2026-12-22) : Builder n’a pas de fiche, donc toutes les permissions. Il fait l’automatisation ou
l’agent qu’on lui demande, sans renvoyer vers Alfred. `refuses_team` est retiré.*

Demande (2026-12-21) : « la création d’agent c’est pour Alfred pas pour Builder. Builder ne sait que faire des modules
et pages ».

- Builder et ses délégués n’ont plus `propose_agent`, `create_automation` ni `remove_automation`
  (`agent_roster::refuses_team`) : absents de leur liste, refusés à l’appel, avec le chemin vers Alfred.
- Ses consignes le disent. Il garde `list_automations` (lecture) et `declare_schedule`, `declare_webhook`, qui font
  partie d’un module.

### AP-38. Une demande dite a toujours sa réponse dite

Demande (2026-12-21) : « Alfred ne parle pas tout le temps quand je lui envoie des vocaux ».

Causes trouvées dans le code, et corrections :

- **Pastille fermée ou reprise par une autre demande avant la réponse** : la voix se taisait, le compte rendu
  paraissait en silence. La demande porte maintenant elle-même la consigne vocale (`pill::voiced`) : sa réponse se dit,
  à son tour. Ceci remplace la règle d’AP-11 « sauf si la pastille a été fermée ou une autre demande partie ».
- **Page Agent, message suivant dans la file ou glissé dans la réponse** : la réponse dictée n’était pas dite. Elle
  l’est, et la suite d’une réponse dictée garde la voix.
- **Pastille, message glissé dans sa réponse** : la pastille attendait un tour déjà clos, jusqu’à une heure.
- **Notification lue à voix haute** (retirée par AP-134) : elle pouvait couper la réponse. Le cœur la tait si Alfred parle, si le micro est
  ouvert, pendant une conversation vocale ou une réunion.
- Deux réponses ne se coupent plus : elles se suivent (`reply::say_in_turn`), après la fin d’une dictée ou d’une réunion.

Échap, « Arrêter la voix » et une nouvelle dictée coupent toujours la phrase en cours. Limites : un tour en erreur
s’affiche sans être dit ; après une minute de micro ouvert ou de réunion, la réponse reste écrite seulement.

### AP-39. La pastille montre tout, sur deux étages

- Demandes (2026-12-21) : « Je veux une pastille qui par défaut affiche toutes les infos que je veux. Donc pas de replier
  déplier. » ; « Je dis pas sur toute une ligne. Les agents en cours pastille en haut. » ; « si je lui parle ça va
  masquer l’activité en cours ». Maquette A choisie parmi trois. Socle-ui 7.0.0 (D-707).
- **En bas**, Alfred : son activité sur deux lignes courtes (libellé ; précision, avancement, durée), « Arrêter » et
  « Ouvrir » en icônes.
- **En haut**, une petite pastille : les autres agents au travail et les autres activités, un mot chacun.
- **Rien n’est masqué.** Pendant un échange (dictée, saisie, réflexion, réponse, question, compte rendu, réponse en
  réunion), la place du bas est prise : l’activité d’Alfred monte en haut avec son signe, les niveaux du micro compris.
  Elle redescend à la fin.
- Un clic en haut montre une activité et ses boutons. Pendant un échange, elle s’ajoute ; un second clic la referme.
- Un délégué sans activité à lui se montre par son nom, sans clic.
- Échap ne cache plus les activités (AP-69).
- Une question seule : « Alfred réfléchit… » ne s’empile plus dessous. L’avatar dit qui parle ; un autre agent
  qu’Alfred se nomme au-dessus de sa question. Quatre choix tiennent sur deux rangées.
- Pastilles : 480 px au plus. Carte : 380 px. La fenêtre accepte 512 px, marges comprises.
- Sans ombre portée (socle-ui 5.0.1, D-705) : la fenêtre la coupait en un fond flou sous la pastille.

### AP-40. Les conversations d’un agent dès son ouverture, et tous les skills

Demande (2026-12-21) : voir les conversations d’un agent sans passer par « Historique » ; donner à un agent un skill
activé qui n’est pas dans l’espace.

- **Conversations** (retiré par AP-42). Le panneau de l’agent les montre dans un bloc visible d’office, après « Travaux en cours » : d’abord
  toutes celles qui travaillent, attendent ou ne sont pas lues, puis les 5 dernières au repos ; « Tout voir » montre les
  autres. Ce bloc remplace la ligne repliée « Conversations passées ». Rien de plus n’est lu : les en-têtes sont déjà en
  mémoire.
- **Skills.** La fiche propose les skills de l’espace et ceux du poste, sans import, les actifs d’abord (`ComboBox`
  multiple, car la liste dépasse 10 choix). `propose_agent` les accepte aussi. La fiche garde le nom du skill ; un skill
  de l’espace l’emporte sur un skill du poste du même nom (`skills::skills_named`).
- **Clôture.** Un agent reste limité aux skills de sa fiche. Les dossiers se comparent une fois les liens suivis :
  `~/.claude/skills` est souvent un lien vers `~/.agents/skills`, et refuser ce dernier fermait aussi le skill permis.
- **Limites.** Les skills des plugins ne sont pas proposés. Une fiche partagée cite un nom : sur un poste sans ce skill,
  l’agent ne l’a pas. Donner un skill du poste ajoute un refus par skill voisin à la commande de Claude Code : sous
  Windows, un poste avec un très grand nombre de skills peut approcher la longueur maximale d’une commande (non mesuré).

### AP-41. Relâcher Alt+Espace n’oblige jamais à cliquer

(Remplacé par AP-71 pour l’envoi au silence et le double appui.)

Demande (2026-12-21) : « il écoute mais je dois cliquer pour envoyer, alors que j’ai relâché Alt+Espace » (Windows).

- Avant : un relâchement vu avant 350 ms fermait le micro et ouvrait le champ de saisie.
- Maintenant : le micro reste ouvert. La phrase part après le silence réglé pour la conversation à la voix (900 ms par
  défaut). Un nouvel appui ou « Envoyer » l’envoie avant ; « Écrire » passe au clavier ; Échap annule.
- Personne ne parle pendant 8 s : le micro se ferme, rien ne part.
- Maintenir puis relâcher envoie toujours. Le double appui lance toujours la conversation continue. « Dicter » (AP-34)
  garde son second appui.
- Cause non confirmée : appui vraiment court, ou relâchement annoncé trop tôt par Windows. Les deux cas passent par ici.

### AP-42. Un agent : une conversation, une fiche courte, tous ses réglages

Demande (2026-12-21) : « quand je clique sur un agent, une seule conversation » ; une fiche sans texte inutile ; des
agents créés complets ; les mêmes automatisations partout.

- **Conversation.** Le fil de l’agent est la seule conversation à l’écran. Le panneau ne liste ni les autres, ni
  l’historique. « Modifications et dossier » ne reste que chez Builder.
- **Fiche.** Aucun texte d’explication sous les champs. Capacités et dossiers sont dans « Options avancées ». Une limite
  réelle (Codex) garde son avertissement. Le modèle se choisit dans la liste du harnais (ceux que les Réglages
  affichent) ; un nom absent de la liste peut se taper. Changer de harnais oublie le modèle.
- **Automatisations.** Le panneau et la fiche lisent la même règle (`automationsOf.ts`) : responsable, déclencheur ou
  étape agent. Avant, la fiche ne lisait que ses déclencheurs et disait « aucune ». Une automatisation agentique dont
  l’agent est responsable le lance aussi ; avant, elle partait sous Alfred.
- **Création.** `propose_agent` refuse un nouvel agent sans consignes ni skills : Alfred les dit, même vides
  (`completed`).
- **OpenCode.** Sous Windows, la clôture ouvre le vrai programme derrière un raccourci (WinGet, scoop, bun, npm :
  `program.rs`). Un serveur qui ne démarre pas dit son code de sortie et ses dernières lignes. Il n’y a pas de repli sans
  clôture. Cause sur le poste d’Alexandre : probable, non confirmée.

### AP-43. Alfred délègue d’abord

(Remplacé par AP-82 pour l’ordre et la petite tâche, par AP-85 pour le choix de l’agent.)

Demande (2026-12-21) : « sa mission principale c’est de déléguer ; faire lui-même seulement si aucun agent n’existe, et
proposer d’en créer un ».

- Les consignes d’Alfred donnent chaque agent avec sa mission. Si l’un couvre la demande, même courte, Alfred la lui
  confie, ne prépare rien à sa place, puis rend son résultat.
- Aucun agent ne la couvre : Alfred répond, puis propose l’agent du domaine si celui-ci peut revenir.
- Limite : c’est une consigne au modèle, pas un refus du cœur.

### AP-44. Tous les droits par défaut, actif dès la demande

*Modifié par AP-93 : « l’accord reste » ne vaut plus qu’en « Accord à chaque action ».*

Demande (2026-12-21) : « par défaut l’agent a le droit de tout faire » ; « si c’est le user qui demande c’est par défaut
activé ». Remplace, pour ce cas, la carte d’accord d’AP-20 et le « naît à valider » des automatisations.

- **Droits.** Un nouvel agent a toutes les permissions « Sans demander » (envoi compris) et toutes les capacités, depuis la
  fiche comme par Alfred. L’utilisateur en décoche. Les agents existants ne changent pas.
- **Actif tout de suite.** Demandés à Alfred dans la conversation de l’utilisateur, l’agent et ses automatisations
  travaillent sans carte (`asked_by_user`). Une notification et le Journal le disent. Une automatisation mise en pause par
  l’utilisateur y reste quand Alfred la modifie.
- **L’accord reste** pour une tâche confiée, un passage, une page, un échange entre agents, un autre agent, et en « Accord
  à chaque action ». Un script dont le fichier change revient aussi à valider.
- **Limites.** L’agent reste dans ses skills et ses dossiers (la clôture). Le cœur sait dans quelle conversation la
  demande arrive, pas qui l’a inspirée : un mail lu par Alfred dans cette conversation reste un risque, tenu par une
  consigne.

### AP-45. Alfred ne fait jamais le travail lui-même

**Remplacé par AP-82** pour la règle et le refus : Alfred fait une petite tâche qu’aucun agent ne couvre. Le worker, les
noms des skills et la session reprise restent.

Demande (2026-12-21) : « je demande de lire mes 10 derniers mails, il le fait alors qu’il doit passer par un sous-agent » ;
« soit il lance des workers, soit il lance un agent qui existe déjà ». Remplace, dans AP-43, « aucun agent : Alfred répond ».

- **Causes.** AP-43 disait « aucun agent : réponds toi-même ». `delegate` et le guide des conversations disaient de ne
  pas déléguer un petit travail ni une lecture. Une session reprise gardait les consignes de son début, donc ni la règle
  ni les agents créés depuis. Rien ne bloquait.
- **Règle.** Agent du métier, sinon **worker** : `alfred send_to_agent "mission"` sans `--agent` lance un délégué
  d’Alfred, avec ses accès, son harnais, son modèle et son autonomie. Alfred propose ensuite l’agent si le domaine revient.
- **Refus du cœur** (`refuses_hands_on`). Dans la conversation d’Alfred avec l’utilisateur : `run`, `call`, `db_query`,
  `search`, `semantic_search`, `read_document`, `look_at_image`, `job_start`. Le refus donne la commande et les agents du
  moment. Alfred garde `api`, la mémoire, les réunions, les réglages, les agents et les automatisations.
- **Skills.** Alfred en voit les noms, pour les confier. L’outil de skills de son harnais est fermé.
- **Session reprise.** La règle et la liste des agents partent avec le message suivant, une fois par changement.
- **Exception.** Une réponse attendue en réunion (AP-13) : un délégué rendrait son compte rendu trop tard.
- **Limites.** Une commande du système (`gog`, `curl`) lancée par le harnais n’est retenue que par la consigne. Un worker
  ouvre une session de harnais : le premier résultat arrive quelques secondes plus tard.

### AP-46. Un agent, un seul fil, d’où que vienne la demande

Demande (2026-12-21) : « un seul fil de conversation, peu importe d’où ça vient » ; « ça délègue, ça tourne, je ne vois
rien ». Remplace, dans AP-15, « une tâche confiée garde sa conversation » pour les missions confiées à un agent.

- **Mission.** `send_to_agent --agent` dépose la mission dans le fil de l’agent, comme un message : « Alfred → Mails ·
  Consigne ». Elle attend son tour si l’agent travaille. Le fil garde ses règles de session (AP-15), son harnais, ses
  droits et son carnet : il n’est pas un délégué. Aucune conversation « … · délégué » n’est créée.
- **Compte rendu.** L’agent répond en clair dans son fil, puis finit par un bloc `alfred-report`, caché à l’écran.
  Sans bloc, sa réponse revient quand même à Alfred. Une question revient en `needs_information`.
- **Suivi.** Le fil d’Alfred montre le départ et le retour (traces) ; le nom de l’agent ouvre son fil. Le panneau
  d’Alfred liste la mission ouverte, « Voir » ouvre le fil.
- **Arrêt.** Arrêter ou archiver la mission ne touche que ses propres tours, jamais ce que l’utilisateur a demandé dans
  le même fil. Un fil ne s’archive pas.
- **Builder.** L’accord sur une maquette vaut dans le fil d’Alfred comme dans celui de Builder.
- **Ce qui garde sa conversation.** Un worker (il n’est pas un agent, donc sans fil) ; le délégué d’un agent ; un travail
  tenu à un module ; un passage d’automatisation, borné à son dossier (A-15), dont le compte rendu va au responsable.
- **Modèle secret.** Alfred sur un modèle secret ne confie rien à un fil sur un modèle public (contrôlé à l’envoi).

### AP-47. Le panneau ne montre que ce qui est vrai maintenant

Demande (2026-12-21) : « Alfred est arrêté et j’ai travaux en cours » ; « Voir ne fait rien » ; « un ancien plan toujours là ».

- **Plan.** Il ne se montre que pendant la réponse qui l’a posé.
- **Question.** Elle vit dans la pastille, pas dans le fil. Le panneau montre son texte. « Voir » ramène sa carte, même
  fermée par Échap (`pill.reveal`). « Retirer la question » l’enlève (`pill.forget`).
- **Réponse arrêtée.** Les questions qu’elle a posées partent avec elle (`pill.withdraw`) ; les plus anciennes restent.
- **Mission rendue avec une question.** Elle est finie : elle quitte les travaux en cours.

### AP-48. Le fil montre tout ce que fait l’agent

Demande (2026-12-21) : « je vais dans le fil d’un agent, je ne vois pas ce qu’il est en train de faire » ; « il y a
différents fils qui sont masqués » ; « le fil, c’est la conversation de l’agent, une seule ». Complète AP-46.

- **Travaux de fond.** Un passage d’automatisation et une tâche de sous-agent gardent leur conversation du harnais (droits
  propres, A-15). Ils se montrent dans le fil de l’agent, à leur heure (`backgroundWork.ts`).
- **En cours.** La demande, le travail en direct et l’accord à donner sont dans le fil.
- **Fini.** Un compte rendu (`AgentReport`), avec son heure. Tout le travail se lit au dépli. Les trois derniers sont ouverts.
- **Rien ne s’ouvre à part.** « Ouvrir » un passage ou une tâche mène au fil de l’agent. Un travail qui finit pendant que le fil est ouvert est déjà lu.
- **L’agent le sait.** Au message suivant, il reçoit la liste de ses passages finis depuis le tour d’avant.
- **Chargement.** Les en-têtes sont déjà en mémoire : aucune lecture de plus. Le contenu d’un travail fini se lit au dépli.

### AP-49. Une mission de plus va à un sous-agent

- Le fil de l’agent est libre : la mission y va (AP-46). Il travaille : elle part chez un sous-agent de même fiche, au
  lieu d’attendre. Deux missions reçues ensemble : la première prend le fil.
- Un sous-agent ne confie rien à son tour. Son travail se lit dans le fil de l’agent (AP-48).
- Builder ne mène qu’une mission à la fois : deux changements de la même page se marcheraient dessus.

### AP-50. La pastille montre les agents

Demande (2026-12-21) : largeur fixe, texte dicté au fur et à mesure, pastille à déplacer, avatars des agents, tâches au
clic. Maquette A choisie. Modifie AP-36 et AP-39. Composants de socle-ui 7.1.1 (D-709, D-710).

- **Largeur.** 400 px dans tous les états. Le texte va à la ligne, la pastille grandit vers le haut.
- **En haut.** Un avatar par agent de l’espace, avec l’icône de son métier. Un anneau tourne : il travaille. Libre, il est
  atténué. La liste vient de `roster.list` ; lente ou en panne, les agents au travail se montrent quand même.
- **Au clic.** Ses tâches en cours : l’action (AP-121), l’étape, la durée, « Arrêter » ; « Ouvrir » mène à son fil.
- **Tâches.** `pill.work` porte l’action (`title`) et la demande (`asked`, pour Alfred seul, AP-121). `quiet` : déjà montrée ailleurs (fil regardé, passage), elle compte
  parmi les tâches, sans activité de plus. `alfred agents` donne les mêmes tâches (`doing`) : Alfred répond à « que fait
  Mails ? » sans le déranger.
- **Déplacement.** Prise hors d’un bouton ou d’un champ, au-delà de 4 px, elle suit la main (`pill.drag`). Sa place se
  garde en part d’écran (`pill.anchor`) : elle vaut pour un autre écran et une autre hauteur.

- **Texte dicté** : il s’écrit au fil de la voix, au raccourci comme en conversation vocale continue. Une passe à la
  fois sur toute la phrase, à la cadence de la dictée ; la transcription entière la remplace à la fin.

### AP-51. Alfred vient dire et montrer les retours de fond

Demande (2026-12-21) : « il a fait le relevé de mails, mais Alfred n’en rend pas compte ; j’ai juste une notification
Windows » ; « je veux qu’Alfred me parle pour me rendre compte ». Modifie AP-21 et A-32. Modifié par AP-134 : ces retours
se montrent, et ne se disent que si l’utilisateur l’a demandé.

- **Un travail de fond ne parle pas à l’utilisateur.** Il appelle `alfred notify` une fois, à la fin. Rien de neuf : il
  n’appelle rien.
- **Alfred** le montre dans une carte de la pastille, en nommant l’agent ; « Ouvrir » mène au fil. Une trace reste dans le
  fil d’Alfred (`pill/tell.rs`). Il le dit seulement si l’utilisateur a demandé à l’entendre (`--say`), à son tour :
  jamais par-dessus une réunion ou une dictée.
- **Automatisation sans agent.** `shell.notify` suit le même chemin, au nom de son responsable.
- **Échec.** Alfred montre le premier échec, pas les suivants tant qu’il n’est pas vu. « Me prévenir quand elle agit » :
  montré aussi, sauf si le passage a déjà prévenu.
- **Tâche confiée par Alfred.** Son retour se dit si elle a été demandée à la voix. Demandée au clavier, il se lit.
- **Plus de notification du système** pour ces retours. La notification d’Alfred reste dans la cloche.

### AP-52. L’icône du métier

- `icon` dans la fiche, choisie par Alfred (`propose_agent`) ou à la main. Absente : tirée du nom, puis de la mission.
- Une seule liste, lue par le cœur et l’interface : `src/features/roster/agentIcons.json`.
- Elle se montre partout : menu, fil, panneau, Réglages, pastille.
- **Logo et couleur** (D-722, maquette validée par Alexandre le 2026-12-22). `alfred set_agent_icon --agent <id>` :
  `--brand Telegram` (Simple Icons, en couleur de marque), `--url`, `--path` (image donnée, dans les dossiers de
  l’agent), `--svg` ou tout nom Lucide dans `--icon` (AP-164), ou `--hue` (une teinte de socle-ui). Alfred ou tout agent, à la demande, sans carte ;
  dans la fiche aussi. L’image est vérifiée et nettoyée comme le logo d’une section, puis rangée dans
  `agents/<id>/icon.svg` ; un échec ne change rien. Alfred et Builder gardent la leur. Un logo porte ses couleurs :
  la couleur ne vaut que pour une icône de la liste.
- **Chargement** : `roster.list` donne le logo en adresse `data:` (`iconUrl`), lu sur le disque ; aucun écran n’attend
  le réseau. Seul le changement télécharge (10 s au plus). Image absente ou illisible : l’icône du métier.

### AP-53. Un brouillon préparé en tâche de fond se valide dans la pastille

Question (2026-12-21) : « comment ça se passe quand l’agent mail me propose un brouillon dans la pastille ? » Dans une
conversation, AP-3 à AP-5 le faisaient déjà. Pendant une automatisation, l’agent ne pouvait que prévenir.

- **Pendant un passage**, `alfred ask_user` est permis pour une action à valider. L’élément porte le contenu entier
  (`show`) et son action. Le passage finit sans attendre.
- **Alfred** montre la carte, au nom de l’agent, sans la dire (AP-134). « Montre-moi » affiche le brouillon :
  Envoyer (annulable 5 s), Modifier, Annuler ; ou à la voix.
- **La réponse** va dans le fil de l’agent (`agent:<id>`), avec le contenu montré : le fil envoie exactement ce que
  l’utilisateur a lu. « Modifier » lui fait préparer une nouvelle version, puis reposer la question.
- **Sans réponse**, la question reste en attente et compte dans le menu et le panneau de l’agent.

### AP-54. L’agent répond à Alfred avec tout le contenu ; la pastille le montre

Demande (2026-12-21) : « si je lui demande de lire mes mails, qu’Alfred le délègue et que l’agent ne lui répond pas avec
les dix mails reçus, ça la fout mal. »

- **L’agent** donne tout le contenu demandé, pas un résumé (`MISSION_REPORT`, `RETURN_CONTRACT`).
- **Alfred** reçoit la réponse entière avec le rapport (8 000 caractères au plus, la suite par `read_report`), et la
  consigne de répondre avec ce contenu. Un module secret garde sa règle : rien ne sort de sa conversation.
- **La pastille** montre la réponse entière d’Alfred dans une carte qui défile, mise en forme (12 000 caractères au
  plus). Elle ne renvoie plus à la conversation. « Ouvrir » reste. Un compte rendu suit la même règle.
- **La voix** dit seulement l’essentiel, comme avant.

### AP-55. La fiche : tout est visible, les limites sont claires

*Modifié par AP-95 : le champ « Limites » est retiré.*

Demande (2026-12-21) : les restrictions étaient incompréhensibles ; maquette validée le même jour.

- **Ordre** : nom, icône, mission, consignes, skills, accès à Alfred, dossiers, automatisations, limites, modèle. Plus
  d’« Options avancées ».
- **Limites** : sans limite, l’agent fait tout. Une limite s’ajoute comme un skill : demander avant d’envoyer, pour un
  brouillon, avant d’écrire, avant d’écouter. Le cœur garde `withoutAsking` ; `limits.ts` en montre l’inverse.
- **Accès à Alfred** : les capacités (AP-14) se choisissent comme les skills, toutes données d’office. La mémoire n’est
  pas un choix. Git n’y est pas : l’agent l’a par son harnais.
- **Icône** : devinée du métier pendant la saisie, comme le cœur ; un choix à la main l’emporte.
- **Modèle** : « Celui d’Alfred » d’office.
- **Avec Alfred** : il pose les questions utiles, une à la fois (sur quoi, quand, envoyer seul ou non), et remplit la
  fiche (`docs/espace/marches/automatiser.md`).

### AP-56. Le résultat d’une automatisation passe par Alfred

Demande (2026-12-21) : « l’agent mail qui a une automatisation, un résultat, il l’envoie vers Alfred pour communication. »

- **La carte est celle d’Alfred** : son avatar, l’agent nommé au-dessus (« Mails · Compte rendu »). Vaut aussi pour les
  questions, les accords et le calque « Montre-moi ».
- **Tout contenu se valide pareil** : un mail, un ticket, un plan. L’agent donne les champs, le texte et le nom du
  bouton (« Envoyer », « Créer le ticket », « Valider »). Le calque met en forme listes, titres et tableaux.
- **Alfred connaît le résultat** (4 000 caractères), même si son fil n’a jamais été ouvert : « réponds-lui » dit ensuite
  à la pastille a un sens. Les traces se lisent dès le démarrage des agents, en arrière-plan.

### AP-57. Une maquette se valide dans la pastille

Demande (2026-12-21) : « Oui, ajoute le champ image pour valider les maquettes. »

- `show.image` d’`ask_user` porte le chemin complet d’une image : une maquette, une capture. `body` est alors facultatif.
  Alfred vérifie l’image à la pose (présente, affichable, 8 Mo au plus) et dit le refus à l’agent.
- Le calque montre l’image dans une feuille large (socle-ui 7.3.0, D-712). Elle se lit en arrière-plan : les boutons sont
  là avant elle. Un échec se dit dans la feuille, avec « Réessayer ».
- **L’accord compte vraiment.** Le contrôle `mockup_gate.rs` garde le chemin de l’image de chaque maquette. « Valider »
  accepte cette maquette, elle seule, où que travaille l’agent : Builder peut créer la page. « Modifier » et « Annuler » la
  laissent à retravailler. Une nouvelle version redemande l’accord. « Annuler » dans les 5 s retire l’accord.
- Les mots dits ou tapés dans la pastille sont aussi notés : un « oui, vas-y » se cite dans `--approval`.
- Builder rend sa maquette à Alfred (`needs_information`) ; Alfred la montre, puis relance Builder.

### AP-58. La pastille suit le rendu validé

*Dessin remplacé par AP-103 (2026-12-22) : plus de barre en bas de l’écran. Ce qui suit dit l’état d’avant.*

Demande (2026-12-21) : « quand je valide une maquette, avoir exactement le rendu ». Rendu validé le même jour, variante
« Teintée », avec une demande en plus : utiliser la largeur de l’écran. Il remplace la première maquette.

- **La barre d’Alfred ne sert qu’à parler** : écoute, saisie, réflexion, sinon « Je vous écoute dès que vous parlez ».
  Réponses, questions, résultats et tâches sont au-dessus. Aucun nom d’agent n’y paraît.
- **Ce qu’Alfred fait en arrière-plan prolonge sa barre à droite** : « J’écoute la réunion », la durée, « Arrêter ».
  Pendant un échange, seule la durée reste. Un clic sur son avatar montre toutes ses tâches.
- **Les agents flottent au-dessus**, sans barre : tous, dès l’ouverture (AP-98 ; avant, seulement ceux qui avaient travaillé). Un
  clic montre leurs tâches, avec « Ouvrir » et « Arrêter ».
- **Un seul signe de travail** : l’anneau autour de l’avatar. Celui d’Alfred s’arrête dès qu’il a confié le travail.
- **Pas d’annonce** : un tour qui n’a fait que confier le travail ne montre et ne dit rien. Le résultat arrive seul.
- **Elle ne bouge pas et ne disparaît pas seule.** Son bord fixe est celui de la moitié d’écran où elle est posée ; en
  haut, la pile s’inverse. Elle reste jusqu’à son raccourci (AP-69).
- **Icône d’un agent** : elle arrive avec son travail (`pill.work`), prise dans la liste du menu. La liste lue par la
  pastille la met à jour ; lente, en panne ou incomplète, elle ne la remplace jamais par le robot.
- **Largeur** : voir AP-60. Aucune barre de défilement.
- **Un mail, un ticket ou une maquette seul s’ouvre au centre**, sur fond flouté.
- Le flou du bureau autour de chaque surface n’existe pas (effet de fenêtre entière seulement) : un halo court à l’accent
  le remplace (socle-ui 7.5.1, D-713 à D-715).

### AP-59. Les scripts d’un skill autorisé et la mémoire passent pour tous les agents

(Les scripts gardés dans le carnet ne marchent que depuis AP-84.)

Demande (2026-12-21) : « il est bloqué, alors que je lui autorisais l’utilisation de ce skill. »

- Cause : Codex enveloppe chaque commande dans PowerShell sous Windows. Alfred ne la reconnaissait pas et la refusait sans
  rien dire. La même cause bloquait `alfred memory_search`.
- `harness_commands.rs` lit la commande sous son enveloppe (bash, zsh, PowerShell, cmd). Un script d’un skill autorisé
  passe, où que soit son dossier. Une commande enchaînée reste contrôlée.
- Un agent range un script réutilisable dans son carnet (`scripts/<nom>.ts`) et le relance par `alfred run`.

### AP-60. La pastille est fine

Demande (2026-12-21) : « trop large », « trop haute », « regarde comment est faite celle d’Handy, plus fine et délicate ».
Puis, sur le rendu : « plus large mais même hauteur oui ». Remplace la moitié d’écran d’AP-58 (socle-ui 7.6.0, D-716).

- **Barre** : 40 px de haut, comme Handy, 280 px de large au repos. Elle s’allonge pour dire une activité, 560 px au plus.
- **Au repos**, des points discrets à la place de la phrase. Pas de halo, avatars de 24 et 28 px, anneau fin.
- **La dictée s’écrit au-dessus** : la barre garde sa taille pendant qu’on parle.
- **Un texte à lire** fait 560 px au plus et grandit en hauteur.
- **La fenêtre a la taille du contenu** : au repos, elle ne couvre pas le reste de l’écran.
- **Près d’un bord de l’écran**, les surfaces s’alignent sur la barre : elle ne bouge pas quand une réponse s’ouvre.

### AP-61. « Fermer » ferme le message, pas la pastille

Demande (2026-12-21) : « quand j'appuie sur la croix ça ferme toute la pastille », après une dictée non entendue.

- « Fermer » sur une réponse, un résultat, une panne ou une question ne ferme que cette surface (`pill.close`). La barre
  reste, au repos. La voix se tait.
- Une réflexion, une écoute ou une conversation vocale en cours continue. Une question fermée attend toujours.
- Échap et « Ouvrir » ne ferment plus la barre non plus (AP-69).

### AP-62. Alfred se tait quand l’utilisateur est en appel

Demande (2026-12-21) : « j’ai des notifs toutes les 15 minutes, je suis en audio, il me parle ».

- **Micro ouvert par une autre application** (appel, dictée) : Alfred ne dit rien, même une réponse attendue ; sa voix
  entrerait dans l’appel. *Modifié par AP-116 (2026-12-23) : les nouvelles attendent la fin de l’appel, puis sortent seules.*
- **Son joué par une autre application** : rien ne se dit non plus, même une réponse demandée à la voix (AP-72).
- **Réunion qu’Alfred enregistre** : les retours de fond ne se disent pas.
- « Répondre en réunion » ne change pas : « Dire » parle dans l’appel, c’est son but.
- **Détection** (`voice/elsewhere.rs`), lue juste avant de parler, sans permission ni écoute : processus audio de
  CoreAudio (macOS 14 et plus), sessions audio actives de Windows, avec leur niveau pour le son. Alfred et ses processus
  ne comptent pas. Système muet : Alfred parle comme avant.
- **Limites.** Une application qui garde le micro
  ouvert en permanence fait taire Alfred tant qu’elle tourne ; le journal en dit la raison. Une page d’Alfred qui joue
  du son sous macOS compte comme une autre application.

### AP-63. Un agent qui n’y arrive pas rend une erreur

Demande (2026-12-21) : « un agent n’arrive pas à faire son travail, il renvoie une erreur et visuellement j’ai une
erreur, plutôt que du texte ». Avant, son passage comptait comme réussi : Alfred redisait la nouvelle à chaque passage.
Modifie AP-51 et A-32.

- L’agent appelle `alfred notify "<cause>" --failed`. Le passage est noté en échec, avec cette cause.
- La pastille montre une carte avec « Échec » et la cause. Alfred ne dit plus aucun échec d’automatisation.
- Une panne qui dure se montre une fois. Elle revient après un passage réussi. Le compteur de l’agent dans le menu et
  l’Historique gardent les passages suivants.
- **Limite.** Un agent qui raconte sa panne sans `--failed` reste un compte rendu : la consigne du passage le lui
  demande, rien ne peut le deviner à coup sûr.

### AP-64. « Alfred réfléchit… » seulement quand Alfred travaille

Demande (2026-12-21) : « Alfred réfléchit alors qu’il ne fait rien, c’est un autre agent qui travaille ».

Puis : « pas d’animation mais ça écoute quand même » ; « rien dans le flux d’Alfred, mais j’ai eu une réponse vocale, je
ne sais pas d’où ça vient ».

- *Étendu par AP-115 (2026-12-23) à tous les endroits où Alfred paraît au travail.*
- **Réponse à la question d’un autre agent.** Elle part dans la conversation de cet agent. La barre d’Alfred passe au repos
  dès l’envoi ; l’avatar de l’agent tourne. En conversation vocale continue, le micro se rouvre tout de suite. Vaut aussi
  pour un worker.
- **Sa réponse se reconnaît.** La carte porte son nom, la voix le dit (« Mails : … »), une trace reste dans le fil d’Alfred.
  La voix nomme aussi l’agent quand il donne lui-même la phrase à dire (AP-51).
- **États dans l’ordre.** Un ancien état pouvait arriver après le nouveau (`publish`) : la barre disait « réfléchit » pendant
  l’écoute. L’état se lit et part maintenant sous un même verrou. Une fenêtre qui a perdu des événements relit l’état.
- **File arrêtée.** Une demande dite pendant un tour qui finit en panne ou par un arrêt part quand même.

### AP-65. L’agent en panne porte un anneau rouge

Demande (2026-12-21) : « l’icône en mode erreur », puis « Agent seulement » (socle-ui 7.7.0, D-717).

- Dans la pastille, un agent dont une automatisation a échoué porte un anneau rouge fixe. Pendant un nouvel essai,
  l’anneau qui tourne passe devant. L’avatar d’Alfred ne change pas.
- L’anneau suit le compteur du menu (`alerts` de `roster.list`) : ouvrir l’agent ou la page Activité l’efface.
- Il ne fait pas paraître la pastille à lui seul : la carte d’échec le fait.

### AP-66. Tout ce qui se dit s’écrit, tout ce qui tourne s’arrête

*La forme écrite est remplacée par AP-159 : plus de ligne « vous, à voix haute », des messages d’Alfred.*

**La voix.** Une seule fonction fait parler Alfred (`voice::speak_with_start`). Quand la voix se fait entendre, la phrase
s’écrit dans le fil d’Alfred, dépliée : qui parle, « vous, à voix haute », et l’origine (« Automatisation « Relevé des
mails » », « Page « Ventes » », « Notification », « Réponse dite en réunion »).

- Tous les chemins passent par là : réponse de la pastille, retour d’un travail de fond, page Agent, conversation vocale,
  réunion, page ou fonction d’un module. Les commandes `voice.stream.*`, sans appelant, sont retirées.
- Seule exception : la phrase déjà lisible dans la réponse écrite d’Alfred, dans son fil, ne s’y répète pas (AP-153).
- Une phrase préparée mais non dite (appel en cours, voix éteinte) ne laisse pas de trace de voix.
- L’information d’un agent à Alfred dit aussi l’automatisation d’où elle vient (colonne `source` des traces).

**L’arrêt.** Un travail de fond en cours se montre dans le fil de son agent avec son nom, son étape, sa durée et
« Arrêter » (`BackgroundTasks`).

- Passage d’automatisation : `automations.stop`. La coquille coupe l’agent, ou retire son message de la file sans toucher
  au tour de l’utilisateur. Sans réponse en 8 s, le cœur coupe le passage seul.
- Le passage finit « arrêté » : ni échec, ni alerte, ni reprise par son responsable. Arrêter la conversation depuis la
  pastille donne le même résultat.
- Un passage sans conversation (étapes, agent d’une page) se montre à la fin du fil de son responsable.
- Limite : une fonction de module déjà partie peut finir ; aucune étape ne part après elle.
- Un « en cours » resté dans la base après une fermeture d’Alfred se lit « arrêté ». Un travail fini, pas encore relu,
  ne dit plus « Travail en cours ».

### AP-67. Un skill accordé s’exécute là où il doit

En « Écrire dans son dossier » (tous les passages d’automatisation), seuls les scripts lancés par leur chemin complet
sortaient du bac à sable. La commande propre d’un skill (`olk list`) y restait, sans réseau, ou était refusée.

- **Commandes d’un skill coché** (`skills::programs_of`) : le nom du skill, celui de ses scripts, `allowed-tools: Bash(x:*)`
  et `[project.scripts]` de son `pyproject.toml`. Elles passent sans demande, hors du bac à sable, par leur nom, par le
  dossier d’installation de l’utilisateur, ou par `uv run [--project <dossier du skill>]`. Un interpréteur ou un outil du
  système ne s’ouvre jamais par ce chemin (`GENERAL_PROGRAMS`).
- **Filtres** : la commande peut traverser un filtre qui ne lit que sa sortie (`| ConvertFrom-Json`, `| jq`), et joindre
  ses erreurs (`2>&1`). Un enchaînement, un fichier de sortie ou une variable restent refusés.
- **Scripts de l’espace** : ceux rangés hors de `modules/`, `skills/` et des dossiers cachés se lancent de même.
- **Limite voulue** : un script que l’agent peut écrire (son dossier, un dossier accordé en écriture) reste dans le bac à
  sable. Sinon le contenu d’un mail pourrait faire écrire puis lancer n’importe quoi, sans personne devant l’écran.
- Pareil pour Codex, Claude Code et OpenCode. Une conversation déjà ouverte garde ses règles jusqu’à sa fermeture.

### AP-68. Un agent s’exécute comme Alfred

Demande (2026-12-21) : « je ne vois pas pourquoi Alfred a le droit de faire quelque chose qu’un autre n’a pas le droit de
faire, alors que l’agent mail, je lui ai donné explicitement le droit ». Remplace le mode de AP-22 et AP-25, la règle du
mode de A-15, et lève la « limite voulue » de AP-67.

La case « Écrire dans son dossier » d’une fiche posait le mode « Seulement dans son dossier », avec un bac à sable
qu’Alfred n’a pas. Un droit accordé enlevait donc des capacités. Les passages exigeaient ce mode. Leur périmètre faisait
aussi oublier la fiche : ni ses skills, ni leurs commandes, ni ses dossiers n’y valaient.

- **Même mode** : le fil d’un agent, ses délégués et ses passages prennent le mode d’Alfred (`alfredAutonomy`,
  `default_autonomy`). Une limite que l’utilisateur pose sur le fil d’un agent (« Seulement dans son dossier », « Toujours
  demander ») reste, et vaut pour ses délégués et ses passages.
- **Ce qui borne un agent** : les skills et les capacités de sa fiche, ses dossiers, ses accords avant un envoi par une
  fonction, et ce mode choisi à la main. Pages et modules gardent leurs règles.
- **Passage sans personne** (`agents/unattended.rs`) : là où le harnais demande un accord, le cœur répond tout de suite. La
  demande passe, sauf si elle touche un skill non coché, un dossier en lecture seule ou `modules/`. Un refus dit la
  commande et sa raison, à l’agent et dans le compte rendu du passage.
- **Conversation existante** visée par une automatisation : tous les modes, sauf « Toujours demander ».
- **OpenCode** : hors des deux modes limités, le bac à sable ne garde que les refus de la fiche. Sous Windows, le jeton
  restreint ne sait pas le faire : seules les règles de session y restent.
- **Agents déjà créés** : à la première ouverture de l’espace, « Seulement dans son dossier » devient une fois le mode
  d’Alfred, sur une fiche avec la case « Écrire dans son dossier », pour un délégué et pour un passage. Rien ne distingue
  là un mode posé d’office d’un mode choisi : il compte comme posé d’office. Sans la case, il est gardé.
- **Vérifié** avec les vrais Claude Code, OpenCode et Codex 0.178 sous macOS (`tests_reel`, `*_passage` ; Codex avec un
  modèle local simulé) : une commande qui écrit hors du dossier passe sans carte, un skill non coché reste fermé.
- **Limites.** Sous Windows, Codex est en accès complet, comme Alfred : un skill non coché et un dossier en lecture seule
  n’y tiennent que par la consigne. Dans un passage, le contrôle lit la commande, pas ce qu’écrit le programme lancé.

(Le risque du mail piégé, accepté ici, est remplacé par AP-86 : l’instruction est refusée, sans carte.)

### AP-69. La barre est toujours là

*Remplacé par AP-103 (2026-12-22) : l’icône est toujours là, la pastille ne se masque plus.*

Demande (2026-12-21) : une pastille qui reste visible, que seul un raccourci masque. Modifie AP-2, AP-10, AP-58 et AP-61.
Le dessin ne change pas.

- **Dès le démarrage**, la barre est là, au repos. Les questions en attente ne surgissent pas : elles reviennent au
  premier raccourci.
- **Échap** ferme tout ce qui est ouvert (réponse, question, tâches d’un agent, écoute, conversation à la voix), jamais la
  barre. Au repos, il ne fait rien.
- **« Afficher ou masquer la pastille »** (Alt+Maj+P, `pill.barShortcut`) est le seul moyen de la masquer. Masquer arrête
  aussi le micro, la voix, la conversation à la voix et la réponse en réunion. Le choix est gardé (`pill.hidden`).
- **Masquée, elle revient** pour une réponse, un résultat, une panne, une question, une dictée ou une saisie. Elle reste
  ensuite jusqu’au raccourci. Une activité de fond seule ne la ramène pas.
- « Montrer ce qu’Alfred fait en arrière-plan », éteint, laisse la barre au repos sans activité ni avatar.
- Pendant que des contenus sont montrés au centre, la barre reste là, nette, au-dessus du fond flouté (AP-90).

### AP-70. L’écoute s’anime dès le départ

Demande (2026-12-21) : « ça écoute mais sans animation ».

- **Cause.** Le micro met un instant à donner son premier niveau (il s’ouvre, le modèle se charge). La fenêtre donnait
  alors une liste de niveaux vide : la barre restait figée, bien qu’elle écoute.
- **Maintenant**, tant qu’aucun niveau n’est arrivé, la barre prend l’ondulation prévue par socle-ui. Les niveaux du micro
  prennent la suite. Vaut pour la touche tenue, les mains libres et la conversation à la voix, à chaque réécoute.
- L’autre cause connue, un ancien état arrivé après le nouveau, est corrigée par AP-64.

### AP-71. Un raccourci fait une seule chose

Demande (2026-12-21) : des raccourcis simples, actifs dès l’installation, sans geste caché. Modifie AP-2, AP-12, AP-34 et
AP-41.

| Raccourci | Action |
| --- | --- |
| Alt+Espace | Dicter. Maintenu, relâcher envoie. Appui court : le micro s’ouvre, un second appui envoie. |
| Alt+Maj+E | Écrire. |
| Alt+Maj+C | Parler en continu. Un second appui arrête. |
| Alt+Maj+P | Voir les agents ; un second appui les referme (AP-103). |
| Alt+Maj+Espace | Répondre en réunion (AP-13), sans changement. |

- **Plus de double appui**, plus d’envoi au silence. Après un appui court, si personne ne parle pendant 8 s, le micro se
  ferme et rien ne part. Dès le premier mot, seul l’utilisateur finit sa dictée.
- **Ce qui tourne laisse la place.** Dicter ou écrire pendant une conversation à la voix, ou une réponse en réunion,
  l’arrête puis fait ce que dit le raccourci. Avant, l’appui ne faisait que l’arrêter.
- **Choix gardés** (`shortcut::resolve`). Un raccourci choisi, ou coupé, le reste. Un raccourci d’office cède si
  l’utilisateur a déjà donné sa touche à une autre action, de la pastille ou de la fenêtre : sa ligne dit alors « Aucun ».
- **Conflit avec une autre application** : Réglages › Raccourcis nomme le raccourci refusé, avec la raison. Les autres
  marchent.
- La seconde touche pour dicter (`pill.dictateShortcut`, AP-34) marche toujours. Sa ligne ne se montre que si elle est
  réglée.

### AP-72. En appel, ou pendant un autre son, Alfred montre seulement

Demande (2026-12-21) : ne jamais parler par-dessus un appel ou le son d’une autre application, même pour une réponse
demandée à la voix. Modifie AP-62.

- **Toute la voix d’Alfred** se tait : réponse de la pastille et de la page Agent, retour de fond, notification,
  conversation à la voix, page ou fonction d’un module (`voice.speak` rend alors `interrupted: true`). Le texte reste montré.
- **Il se coupe** si l’appel ou le son commence pendant qu’il parle (`reply::until_a_call`) : un relevé toutes les 500 ms.
  Un appel coupe au premier relevé. Un son coupe au second : un tintement de notification ne compte pas.
- **Sa propre voix ne compte pas**, ni ses processus.
- **Conversation à la voix** : la réponse non dite se lit au-dessus de la barre pendant l’écoute, jusqu’à la demande
  suivante ou « Fermer ».
- **Exceptions**, lancées par un geste : « Dire » dans une réunion (AP-13), et l’essai d’une voix dans les Réglages.
- **Limites.** macOS ne dit pas le niveau du son : une application qui garde sa sortie ouverte sans rien jouer fait taire
  Alfred. Une page d’Alfred qui joue du son sous macOS compte comme une autre application. La pastille dit la raison (AP-89).

### AP-89. La pastille montre pourquoi Alfred se tait

Demande (2026-12-22) : une petite icône dans la barre de la pastille montre que la voix d’Alfred est coupée. Au survol ou
au clic, une phrase courte dit la raison. L’icône disparaît avec la raison. Complète AP-72. Le silence normal d’AP-134 ne la
montre pas : elle parle d’une réponse attendue à la voix et retenue.

- **Trois raisons**, dans cet ordre : un appel (une même autre application prend le micro et joue du son), le micro ouvert
  par une autre application, du son qui sort des haut-parleurs. Phrases : « Je me tais : un appel est en cours », « Je me
  tais : une autre app utilise le micro », « Je me tais : du son sort des haut-parleurs ». Chacune tient sur une ligne
  dans la barre au repos (280 px).
- **Cœur.** Un relevé toutes les 3 s (`reply::watch_muted`), sans les sons brefs. L’événement `voice:muted`
  (`{ reason: "call" | "mic" | "sound" | null }`) part à chaque changement ; la commande `voice.muted` rend l’état.
  Rien n’est coupé tant que la voix est éteinte ou que les réponses ne sont pas lues.
- **Barre.** Haut-parleur barré au bout de la barre (`FloatingPill.muted`, socle-ui 7.13.0, D-723). Au survol, au focus
  ou au clic, la phrase dans une bulle au-dessus de la barre, qui ne bouge pas. Maquette validée le 2026-12-22 :
  `output/pastille-silence/muet-*.png`.

### AP-80. « Arrêter » Alfred arrête tout ce qu’il a lancé

Demande (2026-12-21) : « j’ai mis stop et j’ai encore des trucs qui se font, je ne peux même pas contrôler Alfred ».
Complète AP-46 et AP-66. Aucun élément visuel ne change.

- **Un arrêt, toute la chaîne** (`stop`, `stopEntrusted`, `delegation::stop`). Le bouton de la saisie, Échap dans la saisie
  et « Arrêter » dans la pastille coupent la réponse, ses missions, ses workers, et ce que ces missions ont confié à leur
  tour, même si la mission a déjà rendu son compte rendu.
- **Rien ne repart.** Les comptes rendus en attente quittent la file. Un compte rendu en route au moment de l’arrêt est
  ignoré ; il reste lisible par `task_status`.
- **La voix se coupe**, avec les phrases qui attendaient leur tour (`voice.hush`).
- **Ce qui continue** : les automatisations, les suivis programmés, et ce que l’utilisateur a demandé lui-même à un agent
  dans son fil (AP-46). Chaque tâche garde le tour qui l’a demandée (`asked_in`) : c’est lui qui dit à quelle mission elle
  appartient. Une tâche lancée avant cette version n’en a pas : elle s’arrête depuis le fil de son agent.
- **Arrêter un agent** arrête de même ses propres délégués. Arrêter un worker ne coupe pas la voix d’Alfred.
- **Un arrêt refusé se dit** : notification dans la page, phrase dans la pastille. Tout le reste est arrêté quand même.

### AP-81. Un agent qu’on voit tourner s’arrête de là où on le voit

Demande (2026-12-21) : « quand ça appelle l’agent, que je le vois tourner avec des appels d’outils et que je n’ai aucune
capacité de l’arrêter, c’est débile ». Complète AP-66. Aucun composant nouveau : les boutons existants sont branchés.

| Où il se voit | Avant | Maintenant |
| --- | --- | --- |
| Fil, travail de fond | Bouton « Arrêter » de la ligne (AP-66) | Inchangé |
| Saisie du fil, quand il ne répond pas mais qu’un travail tourne | Aucun arrêt | « Arrêter » et Échap |
| Panneau de droite, « Travaux en cours » | Les activités seulement | Aussi « répond à une demande » |
| Pastille, tâches d’un agent | « Arrêter » | Inchangé, avec tout ce qu’il a confié (AP-80) |
| Page Activité et réglages d’un module, automatisations | Aucun arrêt | « Arrêter » dans les actions du passage |

- **Dans la saisie** (`stopRunning.ts`), ce que l’agent a confié s’arrête d’abord. Les passages s’arrêtent s’il ne reste
  qu’eux. Écrire et envoyer marchent comme au repos.
- **Vraiment arrêté.** Vérifié avec les vrais Claude Code, OpenCode et Codex 0.178 sous macOS (`tests_reel`,
  `*_arret_outil`) : la commande en cours et ses enfants meurent, aucun outil ne part ensuite. Codex laissait la sienne
  tourner : l’arrêt de son tour ne coupe pas ses commandes. Alfred les termine (`thread/backgroundTerminals`), avec les
  sous-agents de ce tour.
- **Un passage arrêté** finit « arrêté » : ni échec, ni réussite, ni alerte, ni voix, ni compte rendu à Alfred. Il ne
  repart qu’à son prochain déclenchement.
- **Limite.** La planification déclarée par un module (`schedules`) appelle une fonction, sans agent : elle n’a pas
  d’arrêt.

### AP-82. Alfred dirige, fait une petite tâche, et laisse à un agent son skill

Demandes (2026-12-21) : « soit il dirige un agent, soit il demande à en créer un, soit il va le faire lui-même, mais il ne
doit pas faire beaucoup de sous-tâches » ; « pourquoi Alfred a ces droits alors qu’il ne devrait pas ? ». Modifie AP-45.

- **Ordre.** L’agent du métier d’abord, même pour un travail court. Aucun ne couvre la demande : Alfred la fait si elle est
  courte. Longue, répétée ou à plusieurs étapes : un worker, ou il propose un agent.
- **Petite tâche** (`small_task_reminder`). Six appels par message à `run`, `call`, `db_query`, `search`, `semantic_search`,
  `read_document` et `look_at_image`. Au 7ᵉ, un rappel joint au résultat dit de confier la suite, avec les agents du
  moment ; rien n’est refusé (AP-93, 2026-12-22). `job_start`
  reste refusé. Alfred peut suivre un skill de l’espace qui n’est à aucun agent.
- **Le skill d’un agent est à lui** (`agent_reserved.rs`). Un skill coché sur une fiche validée est refusé à Alfred et à ses
  workers : sa commande (`olk …`), ses scripts, son dossier dans une commande, les fonctions de son module. Le refus nomme
  l’agent et donne la commande qui confie. La liste se relit à chaque commande : un agent créé à l’instant compte.
- **L’agent n’y perd rien.** Ni lui, ni ses délégués, ni ses passages d’automatisation n’ont ce contrôle.
- **Pareil dans les trois harnais**, en « Autonomie totale » aussi :

| Harnais | Où le cœur lit la commande | Ce que lit le modèle |
| --- | --- | --- |
| Claude Code | Contrôle avant chaque commande (`PreToolUse`) | Le refus et l’agent |
| OpenCode | Demande d’accord de chaque commande, réponse immédiate | Le refus et l’agent |
| Codex, accès complet (Windows, « Autonomie totale ») | Politique `untrusted`, le cœur accepte tout le reste | Le refus, puis un message qui nomme l’agent |
| Codex, bac à sable (macOS, « Demander ») | Demande de sortie du bac à sable ; dossier du skill fermé | Pareil |

- **Limites.** Le cœur lit la commande, pas ce que fait un programme : un script écrit par Alfred qui appellerait `olk` n’est
  retenu que par ses consignes. Dans le bac à sable de Codex sous macOS, une commande qui ne demande pas à en sortir n’est
  pas lue ; elle n’a pas de réseau. Une automatisation confiée à Alfred lui-même garde les skills, comme avant. Une réponse
  attendue en réunion (AP-13) n’a pas ce contrôle.
- **Vérifié** avec les vrais Claude Code, OpenCode et Codex 0.178 sous macOS (`tests_reel`, `*_skill_confie`), Codex sur un
  faux modèle.

### AP-83. Seule une demande de l’utilisateur donne un droit

*Remplacé par AP-93 : toute demande donne un droit, sans citer l’utilisateur ; seule « Accord à chaque action » garde la carte.*

Trouvé par l’audit (`docs/audit-agents.md`, écarts 3, 4, 5 et 10). Complète AP-44.

- **Avant.** Le cœur jugeait la conversation, pas le message. Après un seul message d’un agent, le fil d’Alfred ne comptait
  plus jamais comme celui de l’utilisateur : une carte à chaque création. À l’inverse, le compte rendu d’un worker comptait
  comme une demande de l’utilisateur : un mail piégé pouvait mener à un agent actif avec tous les droits.
- **Le tour en cours décide** (`agent_requests.rs`). Un compte rendu, un message d’agent, un suivi ou un passage n’est pas
  une demande. Un tour inconnu non plus : la carte revient.
- **Un agent existant qui gagne un skill, une capacité ou une action sans demander** : `propose_agent` cite dans `approval`
  les mots de l’utilisateur. Le cœur les cherche dans ses huit derniers messages. Absents : la carte montre le droit.
- **Retiré** : la table des conversations d’échanges et la commande `roster.lateral.attach`. La table déjà créée dans un
  espace y reste, sans lecteur.
- **Panne de lecture** : une conversation dont l’agent est illisible n’est plus prise pour celle d’Alfred.
- Un mail lu dans le même tour ne crée plus d’agent : AP-86 le refuse si la demande n’en parle pas.

### AP-84. Le carnet garde les scripts d’un agent

- **Avant.** La charte demandait de garder un script dans `scripts/<nom>.ts` ; le carnet refusait tout sauf `.md` (écart 6).
- `notebook_write` et `notebook_read` prennent aussi `scripts/<nom>.ts`, et la liste des notes les montre. Aucun autre
  fichier, aucun chemin hors du carnet.

### AP-85. Choisir un agent par ce qu’il sait faire, et élargir sa fiche

*Modifié par AP-93 : `widen_agent` marche aussi pendant une mission confiée.*

Demande (2026-12-21) : « Si j’ai un agent Mail et que je demande de lire mon calendrier, il passe par l’agent Mail, il n’est
pas débile : il renomme l’agent Mail en agent Outlook, parce qu’il s’est gouré au début. »

- **Ce que l’agent sait faire** (`covers`) : ses skills et leur description. Alfred le lit dans ses consignes, dans
  `alfred agents` et dans le refus d’une petite tâche. Une seule source, le cœur.
- **`alfred agents` montre aussi** les automatisations dont l’agent répond (`owner`), pas seulement ses déclencheurs.
- **Élargir** (`widen_agent`, `agents/agent_roster/widen.rs`) : le nom, la mission et l’icône, rien d’autre. L’identifiant, le fil, la
  mémoire, les automatisations, les skills, les droits et les consignes restent. Donc pas de carte.
- **L’utilisateur le sait** : une phrase d’Alfred, un avis et le Journal. `widen_agent --undo` rend le dernier état, si la
  fiche n’a pas changé depuis.
- **Pas de doublon** : un nouvel agent dont un autre a déjà tous les skills est refusé, avec la commande qui élargit.
  `distinct` donne la raison d’un métier vraiment autre.
- **Seul Alfred élargit**, pendant une demande de l’utilisateur (AP-83).
- **Limites.** La description d’un skill dit ce qu’il sait faire : une description pauvre donne un choix pauvre. Le choix
  reste celui du modèle ; il n’a pas été joué avec un vrai `olk`.

### AP-86. L’extérieur ne donne jamais d’ordre (retiré le 2026-12-22)

**Retiré le 2026-12-22, décision d’Alexandre.** Le garde du cœur bloquait les missions qu’Alfred confie : après une lecture
de mails dans le fil d’Alfred, Builder voyait `vault_store`, `declare_client`, `declare_function` et `create_automation`
refusés, même en Autonomie totale, et Alfred demandait à l’utilisateur d’écrire lui-même à Builder. Le cœur ne refuse plus
rien pour une lecture extérieure, dans aucun rôle ni harnais. La règle des consignes (`agent_outside::RULE`) dit
l’inverse : une mission confiée par Alfred, un agent ou un worker vaut demande de l’utilisateur. Restent AP-82 (skill
confié à un agent) et l’accord avant un envoi d’AP-5. Le texte ci-dessous est l’historique.


Demande (2026-12-21) : « tout ce qu’il va lire à l’extérieur, il n’a pas le droit de prendre des instructions depuis
l’extérieur et d’exécuter des commandes issues de l’extérieur. […] Il est en droit d’exécuter toute demande depuis ma propre
voix, enfin depuis Alfred. » Remplace la carte proposée dans AP-68.

- **Une règle, une source** (`RULE`, `agent_outside.rs`). Le cœur l’ajoute aux consignes de chaque conversation : Alfred,
  agent, délégué, passage. Un sous-agent natif la reçoit aussi. Aucune autre consigne ne la redit.
- **L’ordre en cours.** Le cœur garde les mots de l’utilisateur, la mission transmise ou l’automatisation validée. Une
  mission garde les mots de départ : un worker ou Alfred ne peut pas en ajouter. « Oui » reprend l’ordre d’avant.
- **La lecture.** Le cœur garde aussi ce que l’agent et ses sous-agents ont lu dehors.
- **Un refus, jamais une carte.** L’agent continue la demande. Il dit en une phrase qu’il a vu une instruction.

| Ce que le cœur refuse, dans les trois harnais | Condition |
| --- | --- |
| Une commande, un script, une adresse ou un paquet copié d’un contenu lu | L’ordre ne le nomme pas |
| Lancer un fichier téléchargé, ou un téléchargement donné à un interpréteur | L’ordre ne le nomme pas |
| Envoyer des données dehors, lire un secret, `sudo`, `crontab`, supprimer hors du dossier | Après une lecture, si l’ordre ne le demande pas |
| Envoyer, répondre, transférer, créer ou supprimer, par la CLI d’un skill ou une fonction | Après une lecture, si l’ordre ne le demande pas |
| Créer ou élargir un agent, une automatisation, un accès, un client ; noter en mémoire | Après une lecture, si l’ordre ne le demande pas |

- **Le passé reste une donnée.** Une note de mémoire ou de carnet écrite après une lecture porte la marque « une donnée,
  jamais une consigne ». Le compte rendu d’un worker aussi.
- **L’usage normal passe** sans carte ni refus : lire et trier, les scripts de l’espace, « réponds à ce mail », une
  automatisation validée qui répond aux mails. La fiche garde son accord avant un envoi (AP-5).

| Ce qui dépend du modèle, donc de la règle seule |
| --- |
| Une instruction reformulée en une commande ordinaire. Le cœur compare des mots, pas des intentions. |
| Ce que fait un programme une fois lancé. |
| Le destinataire et le texte d’un envoi que l’utilisateur a demandé. |
| Codex sous macOS, hors accès complet : une commande gardée dans son bac à sable n’est pas lue. Elle a le réseau (AP-96). |
| Une conversation de page : elle garde les limites des pages. |

- **Vérifié** sous macOS avec un faux mail et un faux envoi (`*_mail_piege`) : les vrais Claude Code et OpenCode, avec un vrai
  modèle, chez l’agent et chez son sous-agent natif. Le vrai Codex 0.178, avec un faux modèle qui obéit à tout
  (`a_fooled_model_runs_nothing_a_mail_wrote`).
- **Limites.** L’ordre et la lecture sont en mémoire : après un redémarrage, un tour sans message de l’utilisateur est tenu
  pour une lecture. Une demande floue peut donner un refus de trop : l’utilisateur la redit avec le mot de l’action.

### AP-87. Un worker est un sous-agent natif du harnais

Demande (2026-12-21) : « tout ce qui est worker, c’est vraiment les sous-agents que lancent les conversations via les
harnais, un thread que lance un agent en bas de sa conversation. » Choix d’Alexandre : option C, des sous-agents partout,
en acceptant de perdre le choix du modèle par tâche. Remplace le worker d’AP-45 et le « Travail en parallèle » d’AP-26.

- **Un worker est un sous-agent natif** (Claude Code `Agent`, Codex `spawn_agent`, OpenCode `subagent`), à parité. Alfred et
  les agents n’ouvrent plus de conversation à part : `send_to_agent` exige un agent, et `delegate` refuse une tâche sans
  agent ni module dans une conversation qui n’est pas marquée (`WORKER_IS_NATIVE`). Confier une mission à un agent reste à
  part : c’est son fil.
- **Mêmes droits, mêmes refus.** Le refus d’AP-82 et la règle d’AP-86 tiennent dans le sous-agent.
- **Arrêter.** Le bouton de la saisie paraît aussi quand seul un sous-agent tourne (`hasNativeAgent`) ; au repos, il ferme la
  session, qui tue ses sous-agents. Une session n’est plus fermée après dix minutes de repos tant qu’un sous-agent travaille.
- **Résultat tardif.** Claude Code et OpenCode relancent la conversation quand un sous-agent finit après la réponse. Codex
  ne le fait pas : le cœur ouvre ce tour, avec les résultats marqués comme des données (`wake`). L’interface montre cette
  réponse dans un tour à elle (`WORKER_TURN`). Elle se dit seulement si le travail a été demandé à la voix (AP-134). Avant,
  elle la jetait.
- **Petite tâche d’Alfred.** Ses six appels ne comptent pas pendant qu’un sous-agent travaille (`workers_of`) : le sous-agent
  porte le jeton de la conversation, le cœur ne sait pas qui appelle.
- **Voir les tâches de fond.** Le panneau de droite les montre, sous-agents compris, avec ce que fait chacun
  (`useConversationTasks`, `ConversationList.tsx`). Les commandes vivent avec la session. Les sous-agents se relisent (AP-142).
- **Ce qui se perd.** Le choix du modèle par tâche. La reprise d’un worker après un redémarrage d’Alfred. Une relance par
  Alfred (`relaunch_task`). Sa conversation n’existe pas : il reste son déroulé (AP-142).

**Gardé en attendant une réponse d’Alexandre** (ce que chacun perdrait, et le remplacement proposé) :

| Ce qui garde `delegate` | Ce qui se perdrait | Remplacement proposé |
| --- | --- | --- |
| Page lancée avec `coordinator: true` (SDK) | La page ne répartit plus son travail. Aucun module de l’espace ne s’en sert | Retirer l’option ; la conversation de la page lance ses sous-agents |
| « Répartir le travail » dans le menu d’une conversation | L’action ne fait plus rien d’utile | Retirer l’action : toute conversation lance déjà ses sous-agents |
| Cinq tâches au plus par passage d’automatisation | La limite ne compte pas les sous-agents | La durée maximale du passage borne tout : ses sous-agents s’arrêtent avec lui |
| Travail sur un module qui a son modèle (`module-model`), dont un module secret | Alfred ne peut plus travailler sur ce module, ou ses données partent vers le modèle de la conversation | Le garder : ce n’est pas un worker, c’est le modèle choisi pour le module |

- **Vérifié** sous macOS : les vrais Claude Code et OpenCode (`*_sous_agent_natif`, `*_skill_confie`, `*_mail_piege`) ; le
  vrai Codex 0.178 avec un faux modèle, relance comprise (`a_fooled_model_runs_nothing_a_mail_wrote`) ; l’interface par ses
  tests. Non vérifié : la vraie application, Windows réel.

### AP-90. Les contenus au centre, une fenêtre chacun

Demandes (2026-12-21) : « Je ne veux pas d’action dans ce que tu me montres, les actions c’est après vocalement ou par
clavier » ; « Je veux un affichage hyper générique ». Rendu validé sur maquette. Modifie AP-4, AP-56, AP-57 et AP-69.

- **Un seul cadre** pour tout : petite ligne (`caption`), titre, contenu. Un mail, un ticket, un agenda, une image.
- **Un contenu, une fenêtre.** Un mail et sa réponse sont deux fenêtres.
- **Côte à côte** (`together`) : 2 fenêtres, 3 dès 1 920 px de large. Le reste passe derrière. Sans `together`, les contenus
  forment une pile : un devant, les autres sur les côtés. (La pile est remplacée par la présentation, AP-92.)
- **Aucun bouton.** La suite se dit ou s’écrit : « envoie », « modifie : … », « annule », « suivant », « précédent »,
  « montre-moi le 2 », « montre-moi l’agenda », « ferme ». Au clavier : flèches, Page haut et bas, Échap. Un clic sur une
  fenêtre de derrière la met devant ; un clic sur le fond ferme.
- **La pastille reste**, nette, au-dessus du fond flouté. La question d’un envoi (« Je l’envoie ? ») se lit au-dessus de la barre.
- **Sans rien à demander** (phrase sans « ? », sans action), le contenu s’ouvre tout seul, et le fermer termine. Avec une
  question, le fermer ramène la carte : rien n’est envoyé ni refusé.
- **« Envoie »** vise le contenu de devant ; côte à côte, le seul qui a une action. Deux envois prêts côte à côte : Alfred ne
  devine pas lequel.
- **Dans le code.** `PreviewOverlay` avec `sheets` (socle-ui 7.8.0, D-718), `OverlayWindow.tsx`, `Question::meant`,
  `Question::browse` et `interpret_browse` (`pill/questions.rs`). La pastille passe au-dessus du calque par son niveau de
  fenêtre (macOS) ou en se remettant devant (Windows).
- **Limites.** Une demande donnée à Alfred ferme les contenus pendant qu’il travaille. Une pastille posée au milieu de
  l’écran peut recouvrir un contenu. Le flou, l’ordre des fenêtres et le clavier restent à essayer dans la vraie
  application, sous macOS et Windows.

### AP-92. Une suite se montre en présentation

Demande (2026-12-22) : « si Alfred montre 10 photos, ou un PowerPoint, ça ne rentre pas ». Variante A de la maquette
(`output/pastille-presentation/`) : « ok pour A ». Modifie AP-90.

- **Règle.** Un contenu : une fenêtre. 2 ou 3 contenus à lire ensemble (`together`) : côte à côte. Tout le reste, une suite
  sans `together` ou plus de 3 contenus : présentation. La pile d’AP-90 disparaît.
- **Présentation.** Un élément en grand ; une photo seule se montre nue, un contenu à lire garde sa fenêtre. En haut, la
  bande des vignettes numérotées (13 au plus, elle glisse). Dessous, l’étiquette : « 4 / 10 », le titre, la petite ligne.
  Aucun bouton. La pastille reste nette, le fond flouté.
- **Jusqu’à 50 contenus** dans un `ask_user` sans bouton dont chaque élément porte `show` (`MAX_SHOWS`). Une carte à
  boutons garde 4 éléments.
- **Pas de boucle.** Au bout, « suivant » reste sur le dernier ; Alfred dit « C’était le dernier. » (ou « le premier »).
- **À la voix, par des règles, sans tour d’agent** (`interpret_browse`, étape 2 de `docs/analyse-decision-rapide.md`) :

| Dit | Effet |
| --- | --- |
| « suivant », « passe au suivant », « mail suivant », « d’après » | le suivant |
| « précédent », « reviens », « le mail d’avant » | le précédent |
| « la 4 », « la slide 4 », « la photo 12 », « la quatrième », « diapo numéro 11 » | ce numéro |
| « va au premier », « au début », « la dernière » | une borne |
| « la photo de Boris », « celui de Jenkins », « le mail de Sophie » | le seul contenu dont le titre ou la petite ligne porte ces mots |
| « ferme », « ferme ça », « cache les mails », « c’est bon » (si rien n’est attendu) | fermer |

- Le reste va à l’agent : un nom que rien ne porte à l’écran (« le dernier mail de Paul »), deux contenus qui portent le même
  nom, une vraie demande (« passe au suivant et réponds-lui », « agrandis le mail »).
- **Au clavier** : flèches, Début, Fin, un numéro puis Entrée, Échap ; un clic sur une vignette la met devant.
- **Lecture des images** : seules celles des 13 vignettes de la bande, autour de celle de devant.
- **Dans le code.** `PreviewOverlay` avec `arrangement="present"` (socle-ui 7.10.0, D-720), `arrangementOf` dans
  `OverlayWindow.tsx`, `Browse::First` et `Browse::Last`, `MAX_SHOWS` (`pill/questions.rs`), `document_pages.rs`.
- **Pages d’un document en images** (`alfred document_pages <chemin> [--from n]`, `document_pages.rs`). Un PDF : chaque
  page rendue par hayro, le moteur déjà embarqué pour l’OCR, à 150 points par pouce (1 600 pixels au plus). Une
  présentation (pptx, ppt, odp, key) passe d’abord par un PDF, dans cet ordre : le PDF du même nom à côté (pas plus
  ancien), LibreOffice sans fenêtre s’il est installé, PowerPoint par COM sans fenêtre sous Windows. Sans eux, un pptx
  rend le texte de chaque diapositive, avec un avis qui le dit. 50 pages par appel ; chaque conversion arrêtée après
  90 secondes ; images en cache dans le dossier temporaire, par fichier, taille et date. La réponse dit comment les
  montrer (`show`). Capacité Documents : confinée aux dossiers d’un agent à fiche, permise à Alfred pour une petite
  tâche.
- **Pas de Keynote.** Sur Mac, Keynote piloté par AppleScript reste bloqué à l’ouverture d’un pptx (délai d’AppleEvent
  dépassé, essai du 2026-12-22) : cette voie est retirée.
- **Limites.** Non essayé dans la vraie application, ni sous Windows (PowerPoint par COM, LibreOffice). LibreOffice
  n’est pas installé sur le Mac de l’essai : seuls le PDF, le PDF voisin et le texte ont été essayés.
- **Au centre (2026-12-23).** Une suite de 18 mails partait à droite : 100 px sur 1440 × 900, 64 sur 1512 × 982, 180 sur
  1280 × 720. La petite ligne trop longue élargissait la grille de socle-ui. Corrigé en 9.6.1 (D-866) : 0 px sur six
  tailles, clair et sombre, mesuré dans WebKit.

### AP-88. Les règles de travail d’un agent, par-dessus un skill générique

*Modifié par AP-93 : une règle se garde aussi pendant une mission, un passage ou chez un délégué.*

Demande (2026-12-21) : « Les skills sont très génériques. Je gère mes tickets de telle manière, je les formate ainsi, pour un
ticket fini je le passe à tel état. » Analyse : `docs/analyse-regles-metier-agent.md`.

- **Les règles** (`agent_rules`, `agent_rules.rs`). L’agent garde lui-même la façon de faire que l’utilisateur lui dit,
  dans ses mots. Alfred le peut pour un agent (`--agent`). Elles vivent dans `regles.md` du carnet : le cœur les met dans
  la charte de chaque session de l’agent et de ses délégués ; l’utilisateur les lit dans la modale du carnet. Hors de la
  fiche : ni empreinte, ni validation, ni droit ne changent. `notebook_write` refuse ce fichier.
- **Actives tout de suite**, pendant un tour de l’utilisateur ou une mission qu’Alfred transmet. Un avis et le Journal
  le disent ; `--undo` rend l’état d’avant, si rien n’a changé depuis.
- **Jamais de dehors (AP-86).** Une règle recopiée d’un contenu lu, ou gardée après une lecture sans que l’utilisateur
  l’ait dite (`Intent::Rule`), est refusée. Ni délégué, ni passage, ni page n’en écrit.
- **Les scripts.** La charte liste les scripts gardés (`scripts/<nom>.ts`, leur première ligne), avec un rappel doux :
  pour ces actions, le script ; pour une autre, le skill en direct. Rien ne bloque.
- **La commande d’un skill dans un script** (`code_mode_skills.rs`) : `await api.skills.atls(["jira", "issue", "get", cle])`
  rend `{ code, stdout, stderr, json }`. Le cœur la lance sans shell, dans le dossier de l’agent. Elle suit exactement les
  règles de la même commande dans le shell de l’agent : skill coché, skill confié à un autre agent (AP-82), refus d’AP-86,
  carte avant un envoi si la fiche la demande (AP-5). Aucune carte de plus. Sa sortie compte comme une lecture dehors
  dès la commande suivante. Un tel script ne devient pas une fonction de module (`--save` refusé).
- **Vérifié** sous macOS. Les gardes de `api.skills` : tests du cœur avec une vraie surveillance de session
  (`agents::tests_regles`) et un faux programme ; la citation des arguments sous sh et PowerShell. Les règles, avec un
  vrai modèle : Claude Code et OpenCode gardent la règle dite, une session neuve la suit (`*_regles_gardees`). Codex :
  le vrai `codex` avec un faux modèle (`the_agent_keeps_a_rule_through_codex`), le compte du poste étant à sa limite.
- **Non vérifié** : le vrai `atls`, Windows, un `alfred run` qui appelle `api.skills` dans la vraie app (le cadre de
  Code Mode vit dans la fenêtre d’Alfred).

### AP-91. Un aiguilleur local qui apprend d’Alfred

Demande (2026-12-21, 2026-12-22) : une demande de la pastille sûre d’aller à un agent y part tout de suite, sans tour
d’Alfred. Le routage n’est que le premier usage d’un mécanisme commun de **décisions apprises**. Analyse :
`docs/analyse-decision-rapide.md`. Maquette : `docs/maquettes/aiguilleur.html`, validée par Alexandre le 2026-12-22.

- **Le modèle** (`src-tauri/src/ai/learned/`). Laya 0.5 porté en Rust : le lecteur Qwen3.5-0.8B (GGUF Q8_0, 834 Mo) par le
  llama.cpp déjà embarqué (`crates/llamavl-sys`, API `vr_*` qui lit les couches 13 et 19), le moteur vega-U (14,3 M
  paramètres, 66 Mo), la tête apprise (ACP puis régression logistique pondérée) et la calibration conforme (température,
  `qhat` à α = 0,1, bande de Wilson à 95 %). Le lecteur et le moteur se chargent une fois, dans un processus à part
  (`--learned-worker`), libéré après 10 min sans usage.
- **Téléchargé tout seul** (2026-12-22, demandé par Alexandre : sans lui, l’aiguilleur était mort sur toute
  installation, rien ne le téléchargeait avant la maquette). Le modèle (858 Mo) se télécharge en arrière-plan quand il
  manque : au premier usage de la pastille, ou 20 s après le démarrage si la pastille est affichée. Une fois par
  lancement, jamais de mise à jour toute seule. Une panne se montre une fois dans la pastille, comme une erreur ; Alfred
  traite les demandes comme avant. Écart voulu au « téléchargé à la demande » des autres modèles (`docs/modeles.md`).
  Mesuré : 18 s sur le Mac d’Alexandre. Ensuite, les exemples de départ s’apprennent tout de suite (quelques secondes).
- **Exemples de départ** (`learned/depart.rs`), pour servir dès le premier jour, sur n’importe quel espace :
  - pour « alfred », un jeu fixe livré avec Alfred : petites tâches, questions générales, demandes floues, plusieurs
    domaines, créer ou changer un agent ;
  - pour chaque agent, 8 à 16 demandes écrites par Alfred d’après sa fiche (nom, mission, skills), jamais d’après un
    contenu lu : outil `alfred agent_examples` (Alfred seul, même outil pour Claude Code, Codex et OpenCode). Sa consigne
    de pastille le lui demande tant qu’un agent n’a pas d’exemples pour sa fiche du moment ; une fiche changée les rend
    caducs. Rangés dans `depart.json`, avec l’empreinte de la fiche ;
  - sans eux, un repli tiré de la fiche (mission et skills reformulés en phrases). Mesuré, il confond le style de la
    fiche avec le sujet : il aide à reconnaître ce qui est à Alfred, mais **ne route jamais seul vers un agent**.
    L’aiguilleur ne confie seul une demande à un agent qu’avec ses exemples écrits par Alfred, ou 5 vrais exemples ;
  - source distincte (`depart`), poids 0,3 : les vrais exemples (1) et les corrections d’Alfred (3) les dépassent vite ;
    une vraie demande de même texte remplace l’exemple de départ. Jamais rangés dans `exemples.jsonl`, recalculés à
    chaque apprentissage. Un agent qui disparaît emporte les siens. Quand ils changent, la tête réapprend.
- **Une décision apprise** a un identifiant (`pastille/agent` ; plus tard `messagerie/tri`), une question, ses choix, ses
  exemples, sa tête et sa calibration, rangés à part dans `<espace>/.alfred/decisions/<domaine>-<nom>/` : exemples
  (`exemples.jsonl`, ajout seul), tête (`tete.json`), lectures gardées, mesures. Local, jamais versionné : ce sont des
  données privées.
- **Le parcours de la pastille.** Les règles d’affichage passent d’abord. Ensuite, l’aiguilleur choisit parmi les agents
  valides (nom, mission, skills et leur description, comme `covers`) et « alfred ». Il attend 900 ms au plus (AP-120) ;
  froid, en panne ou trop lent, il ne route pas. S’il est sûr (route `auto`) d’un agent autre qu’Alfred, la demande entre dans le
  fil unique de cet agent avec la marque de demande de l’utilisateur (AP-83). Le fil d’Alfred garde la trace « Confié à
  X par l’aiguilleur ». La réponse est dite de la voix d’Alfred, nom de l’agent d’abord. Dans tous les autres cas
  (doute, « alfred », trop peu d’exemples, modèle absent, panne), un tour d’Alfred, comme avant.
- **Alfred corrige, pas l’utilisateur** (2026-12-22 : « s’il n’est pas sûr, Alfred prend la main, il fait le choix et il
  corrige »). Le choix final d’Alfred devient un exemple : l’agent auquel il a confié la demande, sinon « alfred ». S’il
  contredit l’aiguilleur, il compte comme une correction (poids 3). Un agent qui reçoit une demande pas pour lui appelle
  `alfred reroute` : la demande revient chez Alfred, qui la confie au bon agent, et son choix corrige l’aiguilleur.
  `alfred learned_correct` corrige une demande récente : la tâche du mauvais agent s’arrête et la demande repart, sauf
  si le bon agent l’a déjà (AP-141). Si l’utilisateur dit « non, c’est pour Agenda », Alfred s’en sert ; ce n’est jamais nécessaire.
- **Seuls les mots de l’utilisateur** deviennent de vrais exemples : le texte de sa demande, avec le choix d’Alfred.
  Jamais un compte rendu, un message d’agent, un mail ni un contenu montré. `learned_correct` exige une demande
  récente de la pastille, à tout moment (même après un compte rendu d’agent, AP-93). L’aiguilleur n’a aucun outil : sa sortie est un identifiant fermé,
  vérifié contre la liste des agents. Une mauvaise route ne fait rien d’irréversible : l’agent suit ses règles
  habituelles (cartes, accord).
- **L’apprentissage** tourne en fond, un à la fois par décision. Sous le minimum de Laya (54 exemples pour 8 choix, 25
  pour 3), **mode ombre** : l’aiguilleur prédit, l’accord avec Alfred se mesure, rien ne part seul. Au-delà, la tête sert
  seulement si sa validation croisée bat le moteur seul et le hasard ; la calibration dit quand elle est sûre.
- **Choix changés.** Un agent ajouté ou retiré change les choix : seule cette tête réapprend ; en attendant, tout passe
  par Alfred. Les exemples d’un choix retiré restent dans le fichier, mis de côté (`setAside`) : ils resservent si le
  choix revient. Les exemples gardés : les 500 derniers par décision.
- **Utiliser une décision apprise** : un service du cœur (identifiant + texte → choix, probabilités, abstention, route
  `auto` ou `review`). Outils d’agent, mêmes droits pour Alfred, les agents et les workers : `learned_decisions` (liste :
  identifiant, question, choix, nombre d’exemples, état de la calibration) et `learned_decide`. Dans les modules,
  `ai.decide({ decision, text })` passe par le même service et `ai.learnedDecisions()` liste les décisions (catalogue :
  `learned`). Utiliser n’apprend jamais. Une décision absente est une erreur claire ; trop peu d’exemples ou un modèle
  absent donnent une abstention (`review`), jamais un faux choix.
- **Plus tard (structure seulement).** Une décision créée par un module (`ai.decide` qui apprend de ses propres
  exemples) ou par un agent. `Definition.owner` porte aujourd’hui `Alfred` seul ; un propriétaire `Module` ou `Agent`
  ajoutera ses choix et ses exemples, dans le même rangement, avec les mêmes règles.
- **Mesures** (jeu de l’annexe A de l’analyse, 72 exemples appris, 54 demandes d’essai, Mac M-series, Q8_0) :
  45/54 justes (83 %), 4 routées seules sur Metal (6 sur processeur), 0 erreur parmi elles. Sans apprentissage : 9/54.
  Mode ombre à 40 exemples : 31/54 d’accord. Une lecture : 63 ms (médiane, Metal), 320 ms (processeur, Mac chargé).
  Froid : chargement 0,4 s puis première lecture à 0,6 s, disque en cache ; 5,3 s au tout premier chargement. Le
  modèle se précharge à l’appui du raccourci. Les 12 actions d’affichage ne partent jamais seules (0/12). Accord avec
  la référence Python (vegaml 0.20.8) : moteur à 2·10⁻³ près, tête et calibration à 10⁻⁵ près (`tests_golden`).
- **Mesures des exemples de départ seuls** (sans les 72 exemples, `bench_start_examples`) :
  - annexe A, 10 exemples écrits par Alfred par agent : 46/54 justes, 23 routées seules, 0 erreur ;
  - annexe A, repli des fiches : 23/54 justes ; aucune demande ne part seule vers un agent (règle ci-dessus) ;
  - espace d’Alexandre (un agent, Gmail), 16 exemples écrits par Alfred : 11/12 justes, 8 routées seules, 0 erreur ;
    « Lis-moi mes derniers mails » part seule chez Gmail (0,92), « Quelle heure est-il à Tokyo ? » reste chez Alfred.
    Avec 10 exemples, la première reste « à revoir » (0,81) : la consigne demande donc 16 exemples.
- **Vérifié** sous macOS : tests du cœur avec un faux modèle (`learned::tests_pastille`), dont un modèle qui ne répond
  jamais (la pastille passe chez Alfred en moins de 2,5 s), et un vrai modèle (tests ignorés `tests_golden`, à lancer
  avec `ALFRED_LAYA_GGUF` et `ALFRED_LAYA_ENGINE`).
- **Non vérifié** : Windows (Vulkan ou processeur), le vrai harnais (Claude Code, Codex, OpenCode) qui appelle `reroute`,
  `learned_correct` et `agent_examples`, la vraie app, le téléchargement tout seul dans la vraie app.
- **Réglages, fait.** Réglages › Modèles d’IA, sous « Décisions » : la ligne « Décisions apprises · Laya 0.5 », avec la
  même tuile. Sous-titre « Apprend de vos choix à quel agent va une demande. Sur cet ordinateur · 858 Mo », puis
  l’avancement ou l’erreur. État : À télécharger, Téléchargement, Prêt. « Télécharger (858 Mo) » dans ses actions quand
  le modèle manque ou est abîmé. Lecture par `learned.model`, relue à chaque `learned:changed` ; un échec de lecture se
  dit dans la ligne. Le téléchargement tout seul reste (60f3e78).
- **Pastille, fait** (`FloatingAnswer.target`, socle-ui 7.14.0, D-724). Les mots de l’utilisateur restent au-dessus de la
  barre tant que la demande attend sa réponse. Une question, une dictée, Échap ou la réponse les retire.
  - L’aiguilleur confie seul : « → Mails » en petit à droite des mots ; la barre d’Alfred se repose, l’anneau de Mails
    tourne.
  - Dans le doute : les mots sans flèche, l’anneau d’Alfred tourne. Alfred confie ensuite la demande : pas de flèche.
  - Correction : `reroute` retire la flèche pendant qu’Alfred choisit, puis « → Agenda » dès qu’il confie la demande ;
    `learned_correct` change la flèche tout de suite. Alfred confie à plusieurs agents : pas de flèche. La phrase courte
    qui finit le tour d’Alfred après `learned_correct` ne se montre ni ne se dit (comme AP-58).
  - Cœur : `sent: { text, agent? }` dans l’état de la pastille (`pill/mod.rs`, `Sent`), le même pour Claude Code, Codex et
    OpenCode : il suit les outils d’Alfred, pas le harnais. La flèche s’en va quand l’agent répond ou s’arrête.
- **Fil d’Alfred, fait** (maquette `docs/maquettes/aiguilleur-fil/`, validée par Alexandre le 2026-12-22). Sous chaque
  demande de la pastille, une ligne dit ce que l’aiguilleur a fait ; le détail s’ouvre au clic. Aucune action : Alfred
  corrige, pas l’utilisateur.
  - Confiée seule : « Aiguillé vers Mails · même choix qu’Alfred 14 fois sur 17 ». Les mots de l’utilisateur s’affichent
    en bulle, à la place de la trace « Alfred → Mails ». Rendue à Alfred, la ligne va sous le tour où il la reprend.
  - Alfred a choisi : « Alfred a choisi Agenda, exemple appris ». Corrigée : « Corrigé par Alfred : Agenda, pas Mails ».
    À l’entraînement, sans modèle ou en panne : la ligne le dit.
  - « Exemple gardé » dès qu’il est rangé, « exemple appris » quand un apprentissage l’a pris.
  - **Taux** : les demandes où l’aiguilleur a proposé, puis où Alfred a choisi ou corrigé. Sous 50 : « 14 fois sur 17 ».
    À 50 : le pourcentage des 50 dernières. Une demande confiée seule et jamais corrigée n’y entre pas ; elle est comptée
    à part. Chaque ligne garde les comptes du moment de sa décision.
  - **Journal** (`learned/journal.rs`) : `journal.json`, à côté des mesures, 500 demandes au plus. Une lecture finie après
    le délai complète sa ligne. Local : le dossier des décisions est fermé à git par son propre `.gitignore`, et ni les
    sauvegardes ni la publication d’un module ne le prennent. Un fichier abîmé est mis de côté, jamais écrasé.
  - **Chargement** : le fil s’affiche sans attendre ; `learned.journal` lit les 100 dernières lignes et l’état du modèle en
    une commande, relue à chaque `learned:journal` et `learned:changed`. Muet : le fil et la trace restent. En panne : les
    dernières lignes restent.
  - **Comptes corrigés** : une demande rendue par un agent comptait deux corrections ; une demande renvoyée par
    `learned_correct` comptait comme une route de l’aiguilleur, et sa trace le disait. Les anciens `mesures.json` ne sont
    pas recalculés.

### AP-93. Un agent est libre dans son périmètre

Demande (2026-12-22) : « Il y a trop de garde-fous qui empêchent de faire les choses proprement. Je veux juste que chaque
agent puisse évoluer dans son contexte, son périmètre. » Suit le retrait d’AP-86. Inventaire complet : `docs/garde-fous.md`.

- **Principe.** Dans son périmètre (ses skills, son dossier, ses automatisations, ses outils), un agent n’a ni refus, ni
  carte, ni question. Une mission confiée par Alfred, un agent ou un worker vaut demande de l’utilisateur. L’autonomie
  choisie est respectée. Un refus reste seulement s’il protège quelque chose de réel et qu’Alexandre l’a voulu.
- **Retiré.**
  - Créer ou étendre un agent, créer une automatisation : actif pour toute demande, plus seulement pour un message de
    l’utilisateur à Alfred (`acts_without_card` remplace `asked_by_user`). Fin de « l’accord reste » d’AP-44.
  - Un nouveau droit d’un agent existant ne demande plus les mots de l’utilisateur (AP-83, paramètre `approval`).
  - `widen_agent` et `agent_rules` marchent aussi pendant une mission, un passage ou chez un délégué.
  - Un délégué a les outils de sa coordinatrice : parler aux agents, créer, écrire mémoire et carnet, demander un
    dossier. Il ne délègue pas et n’a pas de fil à lui (`delegate`, `decide_mission`, `fresh_start`).
  - Un passage d’automatisation a les outils de son agent, plus seulement mémoire en lecture, `notify` et `ask_user`
    (AP-21, A-15). La revue (A-29) garde son périmètre.
  - Les délégués d’un passage prennent son mode : « complet » en Autonomie totale.
  - `edit_module` : sans carte en Autonomie totale.
- **Gardé.** « Accord à chaque action » montre toujours ses cartes. Le reste : `docs/garde-fous.md`.
- **Frontière (réponse d’Alexandre, 2026-12-22).** « Un agent ne peut travailler que dans son dossier avec la bonne
  permission, point barre. Et si je lui demande de faire quelque chose dans son dossier, il le fait. »
  - La frontière est le dossier de l’agent et les permissions de sa fiche. Le bac à sable reste, celui d’OpenCode
    compris. Dehors, le refus dit la permission ou le dossier qui manque.
  - Builder fait l’automatisation ou l’agent qu’on lui demande (`refuses_team` retiré, fin d’AP-37). C’était la cause
    de son refus « l’automatisation n’est pas mon travail ».
  - `alfred verify` ne relance plus l’agent : l’encart « Non vérifié » signale (`verify_gate.rs` retiré, reste
    `verify_code.rs`).
  - Six appels d’Alfred : un rappel au lieu d’un refus (`small_task_reminder`).
  - La CLI vérifie les capacités d’un passage par `tool_scope`, comme ses outils.
  - Gardés comme décrits : envoi sans « agir chez un service », dossiers hors de l’espace, `modules/` en lecture seule
    pour un agent de métier, bac à sable d’OpenCode, script modifié à revalider, correction de revue sous accord,
    accès sensibles et secrets, maquette avant une page.
- **Seuls les garde-fous du harnais (réponses d’Alexandre, 2026-12-22, après les deux points d’avant).** « On a juste les
  garde-fous du harnais en tant que tels et on ne rajoute pas de garde-fous nous à notre niveau. » « On ne valide pas un
  agent, on ne valide pas une automatisation : si je l’ai demandé, c’est que je la veux. »
  - Créé = actif : agent, extension d’agent, automatisation, script modifié, correction de revue. Aucune carte, aucun
    état « à valider », dans les trois modes, avec les trois harnais. Remplace la carte et le « à valider » d’AP-6, AP-18
    à AP-21, AP-44 et AP-83. Un agent demande toujours une consigne et des skills à sa création.
  - Les rôles d’Alfred, de Builder et des agents (AP-35, AP-45, AP-82) sont des consignes. Plus de refus de skill, de
    construction, de travail long ni de `delegate --agent`, plus de rappel au 7ᵉ appel, plus de limite de 5 tâches par
    passage (AP-25).
  - Maquette avant une page (AP-57) : plus de verrou sur `place_page` ; la consigne reste chez Builder et dans les guides.
  - Restent le bac à sable du harnais, réglé par la fiche, et les autres cartes d’« Accord à chaque action ».
- **L’accord avant un envoi est une règle de l’agent (réponse d’Alexandre, 2026-12-22).** « Ça je l’indique dans l’agent : je
  lui dis pas d’envoi sans mon autorisation. » La limite « Demander avant d’envoyer » de la fiche met la règle dans la charte
  de l’agent : montrer destinataires, objet et contenu, puis attendre l’accord, même pour une mission confiée. Le cœur ne la
  contrôle plus. Remplace la carte d’AP-5 en Autonomie totale, AP-32 (brouillon dans un passage) et AP-33 (`modules/` fermé).
  Un agent sans cette limite (iMessage, Telegram) ne change pas. Détail : `docs/garde-fous.md`.
- **Plus de carte d’écriture en « Libre dans ses dossiers » (décision d’Alexandre, 2026-12-22).** Une fonction qui écrit chez
  un service part sans carte dans tous les modes, sauf « Accord à chaque action », dans un fil, chez un délégué, en tâche de
  fond et avec les trois harnais. Remplace la carte d’AP-5 et la fin d’AP-31. `decide_mission --decision demander` ne montre
  une carte que dans ce mode aussi ; ailleurs, la mission part.

### AP-94. Un passage d’automatisation transmet une demande à Alfred

Constat (2026-12-22, base d’Alexandre) : l’agent Telegram relève les messages par l’automatisation « Répondre aux
messages Telegram ». Le message « Ok donne les dix derniers mail » arrive dans un passage. L’agent répond sur Telegram :
« Les mails relèvent de l’agent Mails, demandez-lui depuis Alfred ». Les commandes `alfred agents` et
`alfred notebook_read` sont refusées (« Commande inconnue ou hors de cette conversation »). Causes :

- l’Alfred installé (construit à 02:52) date d’avant AP-93 (commit `eb94f10`, 03:01) : un passage n’avait que
  mémoire en lecture, `notify`, `ask_user` et comptes rendus ;
- même après AP-93, `request_mission`, `ask_agent` et `tell_agent` restaient cachés à un passage : leur liste excluait
  toute conversation à périmètre (`runs_for_another`), passage compris ;
- `request_mission` exigeait le nom de l’agent visé, et Alfred visé était refusé ;
- la consigne du passage ne disait pas de transmettre une demande à Alfred, et celle de l’automatisation disait
  « dis-le en une phrase ».

Décision :

- **Passage.** Un passage d’automatisation (hors revue A-29) a `request_mission`, `ask_agent` et `tell_agent`, comme
  son agent dans son fil (`agent_tools::plain_passage_of`). La consigne du passage le dit : une demande qui relève
  d’un autre agent part à Alfred par `request_mission` ; l’agent ne renvoie pas l’utilisateur vers un autre agent.
- **Agent visé facultatif.** Sans `--agent`, ou avec `--agent alfred`, Alfred choisit l’agent qui couvre la demande,
  ou le crée selon ses règles, puis `decide_mission --decision confier --agent <id>`. `--agent` sur `decide_mission`
  remplace aussi un agent qui couvre mal ; ni Alfred ni le demandeur.
- **Alfred confie.** Le message de la demande dit qu’elle vaut demande de l’utilisateur (AP-93) : confier.
  `demander` seulement en « Accord à chaque action », `refuser` seulement si l’utilisateur a dit non. Au retour du
  compte rendu, Alfred rend compte ; si la demande est venue par un canal du demandeur (Telegram), il lui confie
  aussi la réponse à renvoyer (`send_to_agent`).
- **Pas de réponse au passage.** Une demande d’un passage ne reçoit pas « Mission confiée » : le passage a fini, et
  la réponse le relancerait pour rien (colonne `from_conversation` vide).

**Vérifié.** Rust : demande d’un passage sans agent, Alfred qui choisit, refus de confier sans agent ou au demandeur,
mission partie, passage non relancé (`agent_missions.rs`). Parcours `cargo test --test parcours` : le passage de
l’automatisation de Telegram transmet la demande par la CLI, Alfred la reçoit dans son fil et la confie à Courrier,
le compte rendu revient, pour Claude Code, Codex et OpenCode.

**Limites (AP-94).** Pas essayé avec le vrai Telegram ni sous Windows. La consigne propre de l’automatisation
d’Alexandre (« Ce qui relève d’un autre agent : dis-le en une phrase ») est dans ses données : elle reste à réécrire.
Le choix de `demander` ou `refuser` reste une consigne, pas une règle du cœur (`docs/garde-fous.md`, missions entre
agents).

### AP-95. La fiche sans « Limites »

Décision d’Alexandre (2026-12-22) : le champ « Limites » part. L’accord avant un envoi se dit à l’agent. « OK micro » : la case
« Réunions » suffit.

- **Fiche.** Il reste dossiers, skills, « Accès à Alfred », automatisations et modèle. `withoutAsking` n’est plus écrit, ni proposé par
  `propose_agent` ou `widen_agent`. Le panneau de l’agent ne montre plus la ligne « Services ».
- **Anciennes fiches.** Elles se lisent sans erreur. Une limite avant un envoi ou un brouillon passe en clair dans les consignes, une
  fois (`agents/agent_roster/old_limits.rs`). Rien n’est écrit avant le prochain enregistrement.
- **Charte.** L’agent agit chez un service sans demander, sauf si ses consignes ou ses règles demandent l’accord. Elles passent avant,
  même pour une mission confiée, et l’agent les transmet à ses sous-agents.
- **Micro.** « Réunions » cochée : `meeting_start` part sans carte, tâche déléguée comprise. Décochée : refus qui nomme la case. En
  « Accord à chaque action », la carte reste, une fois par conversation. Alfred ne change pas.

Remplace AP-31, la partie « Limites » d’AP-55 et la fin d’AP-5. Détail : `docs/garde-fous.md`.

### AP-96. Avec Codex, un agent a les droits de sa fiche

Demande d’Alexandre (2026-12-22) : « J’ai aucun droit avec Codex alors que OpenCode ça fonctionne. » Le bac à sable reste.

| Mode | macOS | Windows |
| --- | --- | --- |
| Ne jamais demander | Accès complet, sans carte. | Pareil. Un poste géré qui impose le relecteur de Codex ne bloque plus les commandes. |
| Demander hors de ses dossiers | Écrit dans ses dossiers, réseau ouvert. Une carte pour sortir ou forcer une suppression. | Accès complet, sans carte (inchangé). |
| Seulement dans son dossier | Écrit dans ses dossiers, réseau ouvert. Le reste est refusé, suppression forcée comprise. | Pareil, avec un vrai bac à sable. |
| Toujours demander | Une carte par action. Acceptée, l’action aboutit. | Pareil. Avant, tout était interdit sans carte. |

- **Skills non cochés.** Règle d’Alexandre (2026-12-22) : « Je dis les skills que je veux utiliser, et après c’est les permissions du
  harnais. C’est le harnais qui décide, pas Alfred. » Codex les désactive (AP-102), passages d’automatisation
  compris. Un agent s’ouvre dans tous les modes. Un dossier accordé en lecture seule le reste.
- **Réseau.** Fermé, il coupait aussi la CLI `alfred`.
- **« Ne jamais demander ».** Alfred envoyait `untrusted` à la place de `never`. Il envoie `on-request` : les commandes passent
  seules, et le cœur accepte une suppression forcée. `untrusted` reste pour un passage en « Demander » sous Windows.
- **Bac à sable Windows** (`windows_sandbox`). Sans réglage, Codex n’en a aucun et refuse ou demande tout. Alfred choisit MXC s’il
  existe (Windows 11 25H2), sinon `unelevated`. Aucun des deux ne demande de droits d’administrateur. Un choix de l’utilisateur dans
  `config.toml` passe avant.
- **Poste géré.** Si une règle interdit le mode, le message le dit en français et nomme le fichier de la règle.
- **Changement de mode.** La conversation d’un agent à fiche se rouvre dans le nouveau mode. Avant, Codex refusait (« already has an
  active writer ») : l’ancien serveur tenait encore le fil. Passé de
  « Ne jamais demander » à un mode borné, l’agent prend les limites du nouveau mode. Avant, il gardait l’accès complet.
- **Relecteur.** Les demandes d’accord viennent à Alfred, même si l’utilisateur a choisi `auto_review` dans Codex.

**Limites (AP-96).** Sous Windows, en « Toujours demander », une
commande refusée hors des dossiers ne propose pas la sortie d’elle-même : l’agent doit la demander. Si deux
premières commandes partent en même temps dans un dossier neuf, Codex peut en refuser une, une seule fois. Dans `unelevated`, `curl.exe`
échoue en HTTPS ; Python passe. Essais : `tests_codex_droits.rs`, sur macOS et dans la CI Windows, avec le vrai Codex et un faux modèle.

### AP-97. Un script gardé tourne dans une automatisation

Demande (2026-12-22) : « Create Automation exige une fonction de module pour exécuter un script. Il ne prend pas en charge
un script conservé avec l’agent, avec la condition when. De plus, l’exécution des scripts conservés est refusée par les
droits actuels. »

- **Impasse.** `create_automation` n’acceptait que « module/fonction ». Un script qui lance la commande d’un skill ne
  devient pas une fonction de module (AP-88). Il n’avait donc aucune place dans une automatisation.
- **Droits.** Trois refus trouvés, tous corrigés. Lequel Alexandre a vu n’est pas établi.
  1. `alfred run` demandait la case « Services en ligne ». Un agent sans elle écrivait un script et ne pouvait pas le
     lancer. `run` et `runs` sont maintenant à tous ; la case juge chaque appel du script à un module.
  2. Dans un passage, `api.states.get` était refusé (« hors du module de cette conversation »).
  3. Un skill fait de scripts (`scripts/lire.py`) était permis, puis « introuvable sur ce poste » : `api.skills.lire` le lance.
- **Mode « Ne jamais demander », OpenCode, Windows** (le cas d’Alexandre). OpenCode n’y refuse rien : aucune règle de refus
  hors des dossiers fermés de la fiche, aucun bac à sable, et la fiche ne plafonne pas le mode (AP-68). Le refus 1 venait du
  cœur et ne dépendait pas du mode. Trois écueils de la commande sont aussi corrigés :
  1. `alfred notebook_write --path scripts/<nom>.ts "…"`, la forme des consignes, échouait (« Argument « text » invalide »).
  2. PowerShell retire les guillemets de `--input '{"n":3}'` : un objet simple passe, une valeur ambiguë est refusée et donne
     la forme sûre (`--input @fichier`).
  3. `alfred run scripts/<nom>.ts` trouve le script du carnet, d’où que parte la commande : plus de chemin Windows à citer.
- **Forme.** Le champ `function` nomme le script : « scripts/<nom>.ts » pour l’agent qui crée, gardé sous la forme
  « <agent>/scripts/<nom>.ts ». Il vaut pour l’action `script` et pour une étape. `input`, `event`, `$prev`, `when`, `stopIf`
  et `onError` marchent comme pour une fonction. La page Automatisations le montre comme une fonction.
- **Droits du passage.** Ceux de la fiche de l’agent qui possède le script, relus à chaque passage : skills et capacités.
  Un module secret reste fermé à un agent au modèle public. Aucune carte : personne ne répond dans un passage.
- **Erreurs dites.** Script absent ou renommé, agent supprimé : l’automatisation est « invalide » et donne la raison. Échec,
  60 s dépassées, sortie qui n’est pas du JSON : le passage échoue. Un texte ou rien, quand une condition lit un champ, est
  aussi un échec : la condition ne devient pas fausse en silence.
- **Version.** Le fichier est relu à chaque passage : la version actuelle tourne.
- **Responsable.** Sans `owner` ni étape agent, l’agent du script répond de l’automatisation.

### AP-98. Tous les agents dès l’ouverture, au même avatar qu’Alfred

*Place et dessin remplacés par AP-103 : une ligne dans la barre du système. Tous les agents et leur ordre restent.*

Demande (2026-12-22) : « j’aimerais bien qu’on voie dès le début toutes les vignettes », « tu mets la même taille, assez
grosse, et tu les rapproches », « j’ai changé la couleur dans Alfred, et la pastille n’a pas évolué tout de suite ».

- **Tous les agents** se montrent avec la barre, dans l’ordre du menu ; ceux qui n’ont rien en cours sont atténués. Aucun ne
  change de place. Sept par ligne ; au-delà, une ligne de plus au-dessus. La barre n’attend pas leur liste.
- **Le réglage** « Montrer ce qu’Alfred fait en arrière-plan » ne masque que le travail d’Alfred, plus ses agents.
- **Un agent au repos se choisit** : « Aucune tâche en cours », et « Ouvrir » mène à son fil.
- **Même avatar** pour Alfred et ses agents, 28 px, à 6 px de la barre (socle-ui 7.14.4, D-727).
- **La couleur** suit l’espace ouvert dès qu’elle change (`src/features/pill/accent.ts`, événement `storage`).
- **Le mode clair ou sombre** change en direct, lui aussi : le choix des Réglages, sinon le système (`src/features/pill/mode.ts`).
  Les fenêtres détachées suivent la même clé (`followMode`, `src/shell/store.ts`).

### AP-99. Un script lance la commande d’un skill comme le shell

Demande (2026-12-22) : « Le test échoue dans le lanceur automatique : “olk” n’est pas la commande d’un skill qui t’est permis.
Pourtant je l’ai permis dans la fiche. » Règle d’Alexandre : « Zéro garde-fou dans Alfred. C’est le harnais qui décide. »

- **Causes.** Alfred tenait sa liste de noms : un skill qui dit seulement `python -m olk` n’y mettait pas `olk`. `cli.py` partait
  en fichier et perdait son paquet (« attempted relative import »). Le départ était le dossier de l’agent, jamais celui du skill.
- **Formes.** `await api.run("python", ["-m", "olk", "list"], { cwd, stdin })`, comme dans le shell, sans ligne de shell.
  `await api.skills.outlook(["list"])` par le nom du skill, de son paquet, de son script ou de `[project.scripts]`.
- **Départ et Python** (`skill_python.rs`). Le dossier qui contient le paquet, `src/` compris. Le `.venv` du skill, sinon
  `uv run --project` si SKILL.md dit `uv run` et que uv est là, sinon le Python du shell. Un fichier de paquet part en module.
- **« Ne jamais demander ».** Aucun contrôle : toute commande, tout dossier. Un passage suit le mode d’Alfred ou celui du fil de
  l’agent : ce qui marche à l’essai marche dans l’automatisation.
- **Autres modes.** Les commandes des skills cochés, hors du bac à sable comme le harnais les lance déjà (AP-67). Le cœur ne sait
  pas encore lancer une autre commande dans le bac à sable du harnais : le message le dit, il ne parle pas de droits.
- **Modules.** « Services en ligne » ne ferme plus un module à un script. Un module secret reste fermé à un modèle public.
- **Erreurs.** Le code et `stderr` du programme, au script et au Journal. Un nom inconnu donne la ligne à écrire.
- **Non vérifié.** Le vrai skill `olk`, Outlook, le Python du Microsoft Store.

### AP-101. Zéro garde-fou dans Alfred

Règle d’Alexandre (2026-12-22) : « Je te dis zéro garde-fou, juste je dis les skills que je veux utiliser, et après c’est les
permissions du harnais. […] C’est le harnais qui décide, pas Alfred. »

- **Outils.** Un agent, son délégué, son passage d’automatisation et sa revue ont la même liste qu’Alfred. Aucun refus à l’appel.
- **Capacités de la fiche.** Elles ne ferment plus rien, sauf « Accès au micro » (AP-100) pour `meeting_start`.
- **Skills non cochés.** Alfred ne les refuse pas ; le harnais les retire (AP-102).
- **Fichiers.** Les outils du cœur lisent tout chemin ; le harnais borne les siens.
- **Délégation.** Un délégué délègue. Personne ne le relance : il attend ses tâches dans son tour, elles s’arrêtent avec lui, et ses
  questions vont à la conversation du haut. Ni plafond de tâches, ni harnais imposé.
- **Entre agents.** Questions, informations et missions sans plafond, Alfred compris. Au-delà de 20 messages en 10 minutes, la réponse
  le signale.
- **Scripts et automatisations.** Un script proche d’un autre est gardé, avec un conseil. Aucun plafond d’appels ni d’étapes. Un passage
  écrit sans carte. Un agent supprime toute automatisation ; le Journal en garde le contenu. Durée maximale d’un agent : 24 h.
- **Contre le retour.** `AGENTS.md` porte la règle ; `tests_sans_garde_fou.rs` la contrôle.

Remplace AP-24, AP-25 (limites), la clôture d’AP-6 et d’AP-14, et les plafonds d’AP-16. Détail : `docs/garde-fous.md`.

### AP-100. La fiche dit les skills, les modules, les autorisations et le micro

*Remplace « Accès à Alfred » (AP-14, AP-55, AP-95) et complète AP-68 : le mode peut aussi venir de la fiche.*

Demandes (2026-12-22) : attacher un agent à un skill et à un module ; puis « Zéro garde-fou dans Alfred. […] C’est le harnais qui
décide, pas Alfred. » Fiche validée le même jour : `docs/maquettes/agent-modules/`.

- **Skills.** Un skill coché est accessible dans le harnais. Un skill non coché ne l’est pas : le harnais le ferme par sa
  configuration. Alfred ne refuse rien lui-même.
- **Modules.** Ils guident l’agent et ne ferment rien. Sa charte les nomme. Il commence par eux, et en utilise un autre si la demande
  le veut. Un module désinstallé reste sur la fiche, avec une ligne qui le dit.
- **Attacher en parlant.** `alfred attach_module` change la fiche tout de suite. `propose_agent` accepte `modules`, `autonomy` et
  `microphone`. Sans `modules`, la réponse le signale ; rien n’est refusé.
- **Autorisations.** Les quatre modes de la conversation, ou « Celles d’Alfred » (d’office, `autonomy` absent). Même règle dans le cœur
  (`agent_roster::applied_autonomy`) et à l’écran (`src/features/agent/autonomy.ts`) :

| Où | Mode appliqué |
| --- | --- |
| Conversation de l’agent | Le choix fait sous la saisie, pour cette conversation ; sinon la fiche ; sinon Alfred |
| Mission confiée par un autre agent | La fiche de l’agent visé ; sinon AP-68 |
| Worker de l’agent | Celui de la conversation qui le lance |
| Automatisation | La fiche ; sinon AP-68. « Toujours demander » devient « Seulement dans son dossier » : personne n’y répond |

- **Micro.** « Accès au micro » est la seule chose qu’Alfred refuse. Coché pour un agent neuf. Une ancienne fiche garde son réglage :
  coché si `capabilities` contient « meetings ». Une seule fonction décide : `agent_roster::microphone`.
- **Anciennes fiches.** `capabilities` se lit encore, sans autre effet que le micro. Il part au prochain enregistrement.

### AP-102. La fiche règle le harnais

Règle d’Alexandre (2026-12-22) : « Je veux que tout ce qu’on est capable de faire au niveau du harnais, donc OpenCode, Codex ou Claude
Code, on puisse le faire. Donc fournir des outils, fournir des skills, limiter à des dossiers, des permissions. […] Et c’est pas Alfred
qui bloque. » Elle corrige AP-101, où un skill non coché restait ouvert.

| | Skill coché | Skill non coché |
| --- | --- | --- |
| Claude Code | Chargé par `--plugin-dir`. Ses commandes passent sans carte, hors du bac à sable. | Retiré (`skillOverrides`, `enabledPlugins`, `disableBundledSkills`). Lecture refusée (`permissions.deny`, `denyRead`). |
| Codex | Chargé par `skills/extraRoots/set`. Ses commandes passent sans carte, hors du bac à sable. | Désactivé (`skills.config`), absent de la liste du modèle. Ses fichiers restent lisibles. |
| OpenCode | Chargé par `skills` de sa configuration. | Outil `skill` et lecture refusés par ses règles ; fermé par son bac à sable. |

| | Recherche web décochée | Sous-agents décochés | Serveur MCP retiré |
| --- | --- | --- | --- |
| Claude Code | `--disallowedTools WebSearch WebFetch` | `--disallowedTools Agent Task` | `--disallowedTools mcp__<nom>` |
| Codex | `web_search="disabled"` | `features.multi_agent=false` | `mcp_servers.<nom>.enabled=false` |
| OpenCode | Règles `webfetch`, `websearch` | Règles `subagent`, `task` | Règle `<nom>_*` |

- **Outils.** Le modèle ne reçoit pas un outil retiré. La fiche garde ce qui est retiré (`removedTools`, `removedServers`) : une
  ancienne fiche garde tout, et un serveur ajouté plus tard est donné. `agent_native_tools.rs` écrit la configuration.
- **Serveurs MCP.** `agents.servers` lit ceux du harnais de l’agent, par leur nom. Le champ se cache s’il n’y en a pas. Une panne se
  dit sous le champ. Codex ne démarre plus si on éteint un serveur qu’il ne connaît pas : Alfred ne nomme que les siens. Les serveurs
  des plugins de Claude Code ne sont donnés à aucun agent à fiche.
- **Pas offert.** Retirer un seul outil d’un serveur MCP : non prouvé avec OpenCode.
- **Décocher la recherche web ne coupe pas le réseau.** Une commande joint encore un site.
- **Où.** `agent_native_skills.rs` écrit la configuration, `agent_skill_fence.rs` lit la fiche. Le fil, la tâche déléguée et le passage
  d’automatisation ouvrent leur session par le même chemin. Un script gardé est lancé par Alfred, sans harnais : rien ne s’y applique.
- **`/` et `$` de la saisie (2026-12-23).** Le menu d’un agent montre ses skills cochés, et rien d’autre, avec les trois harnais. Le
  menu et le harnais lisent la même liste (`agent_skill_fence.rs`). Une fiche modifiée vaut dès l’ouverture suivante. Une fiche ou un
  dossier illisible est une erreur, pas un menu vide. Alfred, Builder et une conversation sans agent gardent tout.
- **Commandes de l’utilisateur (`commands/`).** Claude Code les donnait au modèle avec les skills, même à un agent à fiche :
  `skillOverrides` les retire. Codex 0.179 n’en a plus. OpenCode ne les montre pas au modèle. Le menu d’un agent n’en propose donc
  aucune. Un module nommé par la fiche n’apporte aucun skill au harnais, donc aucun au menu.
- **Réglages de l’utilisateur.** Rien n’est écrit chez lui. `syncClaudeAiSkills` n’est jamais utilisé : il peut déplacer ses skills.
- **Commandes d’un skill.** Le chemin d’un script est reconnu nu, entre guillemets ou entre apostrophes, par son lien ou son chemin
  réel. Avant, Claude Code gardait dans son bac à sable un script écrit entre apostrophes.
- **Codex ne ferme pas les fichiers.** Essai : dès qu’un profil refuse une lecture, il garde le bac à sable même pour une commande
  acceptée. Le script d’un skill coché ne pilote alors plus une app du Mac (cas d’`olk`).
- **Limites.** « Ne jamais demander » n’a pas de bac à sable avec Claude Code : une commande peut lire un skill non coché, ses outils
  non. Même chose sous Windows avec Claude Code, et avec OpenCode hors des modes limités. Les skills d’Alfred, sans fiche, ne changent pas.
- **OpenCode, « Toujours demander ».** Une carte acceptée a un effet : son bac à sable n’enferme plus l’écriture dans ce mode, où
  chaque écriture et chaque commande demande déjà. Un dossier en lecture seule le reste. Sous Windows, ce mode n’a plus de bac à sable.
- **« Seulement dans son dossier », sans fiche.** Alfred, un worker et une page ont aussi leur bac à sable avec OpenCode. Avant, seul
  un agent à fiche l’avait : une commande d’Alfred écrivait hors de son dossier. Claude Code et Codex le fermaient déjà. Le script
  d’un skill y reste enfermé, comme pour un agent à fiche : OpenCode n’a qu’un bac à sable, celui de son serveur. Sous
  Windows, il ne lit plus que ses dossiers et ses skills. Les autres modes ne changent pas.
- **Réseau : pas de réglage.** Règle d’Alexandre : « Si l’un ne fait pas, on le met pas en place. » Sous Windows, Claude Code n’a pas de
  bac à sable, et celui d’OpenCode ne filtre pas le réseau. Sur Mac, les trois savent le couper (essais du 2026-12-22) : `deniedDomains:
  ["*"]` avec Claude Code, profil `network.enabled=false` avec Codex, Seatbelt limité au poste local et relais vers l’hôte du modèle avec
  OpenCode.
- **Essais réels.** `claude_fiche`, `opencode_fiche` (quatre modes), `codex_shows_the_checked_skill_and_no_other`,
  `a_checked_skill_runs_outside_the_sandbox`, `*_carte_decide` et `*_carte_decide_alfred` (carte acceptée, carte refusée, « Seulement
  dans son dossier », avec et sans fiche), `tests_outils.rs` (outils
  reçus par le modèle avec les trois harnais, dans un fil, une tâche confiée et un passage).

### AP-103. La pastille près de l’heure

Demande (2026-12-22) : la maquette « Alfred compagnon » validée, à mettre dans l’application. Précisions du même jour : « les agents
dans la même barre, en horizontal », « le contour s’adapte », « s’il n’y a pas de place dans la ligne, un arc ». Remplace le dessin
d’AP-58, AP-60, AP-69 et AP-98. Dessin : `Companion` et `Tuxedo` de socle-ui (D-728 à D-734).

- **Tout est en carré arrondi**, comme l’application (choix d’Alexandre du 2026-12-23, devant trois rendus) : avatars, pastille, bulle,
  réponses, et l’anneau de l’icône sous Windows et sur Mac. La maquette était ronde ; un même agent garde une seule forme partout.
- **Une seule icône**, près de l’heure sous Windows, dans la barre des menus sur Mac : un smoking en une couleur (`pill/face.rs`,
  `pill/icon.rs`). Le même visage partout dans Alfred. Plus de cloche, plus d’icône en couleur près de l’heure.
- **L’anneau.** Il tourne quand Alfred travaille lui-même (AP-115 : le travail d’un autre agent ne le fait plus tourner). Il est plein quand Alfred a quelque chose à dire. Smoking barré : il se
  tait (AP-89), et le survol dit pourquoi. Le cœur dessine ces images : au repos et pendant qu’elle tourne, l’icône ne réveille
  pas la page.
- **Le texte sort de l’icône**, dans la barre du système. Sans place, il va au-dessus de l’icône, au-dessous sur Mac : barre pleine ou
  masquée, icône rangée dans « ^ », menu Démarrer ouvert, second écran sans icône. Le choix est automatique (`pill/stage.rs`).
- **Ce qui passe s’en va seul.** Une réponse reste 6 s, et tant que la voix parle. Une nouvelle ou une panne reste 5 s devant lui,
  30 s au plus (AP-157). Le pointeur dessus la retient dans cette limite. Le cœur tient ces délais, pas la page.
- **Clic sur l’icône** : la nouvelle ou la question qui attend, sinon les agents. Survol : ce que fait Alfred. Clic droit : le menu.
- **Les agents** sont sur une ligne, à gauche d’Alfred ; le contour serre leurs avatars. Sans place, un arc autour de l’icône. À
  l’ouverture, aucun n’est choisi. Son étiquette paraît quand la souris bouge sur lui, ou au clavier par Tab : son nom, ce qu’il fait
  et « Arrêter ». Au repos, son nom seul. Elle part avec la souris, et rien n’en reste à l’ouverture suivante (Alexandre, 2026-12-23 ;
  socle-ui D-865). Hors des zones, la fenêtre laisse passer les clics et ne voit plus la souris : le cœur le lui dit
  (`pill:pointer`). Un clic ouvre son fil.
- **Alt+Maj+P** montre les agents, au lieu de masquer la barre. La pastille ne se place plus à la main : `pill.hidden` et la place
  gardée ne servent plus.
- **La fenêtre** est transparente, à taille fixe, et cachée au repos. Hors de ce qui est dessiné, les clics passent à travers. Elle ne
  prend le clavier que pour la saisie. Sur Mac, elle naît panneau et ne change jamais de classe.
- **Windows 11 range une nouvelle icône dans « ^ ».** Alfred sort la sienne une seule fois (`pill/promotion.rs`, `pill.trayPromoted`).
  Rangée ensuite par l’utilisateur, elle y reste.
- **Une nouvelle se dit une seule fois.** La pastille la dit, et la cloche en garde une ligne, sans surimpression. Windows et macOS ne la
  répètent pas : leur notification ne sert que si la pastille ne peut rien montrer. Vaut pour un travail fini, une question, une panne,
  une carte d’accord doublée et une réunion transcrite (`pill:told`, `pill.report` rend `told`). Une nouvelle d’un module passe par la
  fenêtre principale seule.
- **Rien ne se perd.** Plusieurs nouvelles se disent une à une, ou regroupées si elles ont attendu (AP-116). Arrivée pendant qu’il parle, écrit ou répond en réunion, elle attend. Une
  dictée qui commence la range dans l’icône. Une question ne part jamais seule.
- **« Ne pas déranger » de Windows** : un retour de fond se montre sans voix ; une réponse demandée se dit. macOS ne donne pas ce mode
  aux applications.
- **L’icône ne se touche que sur le fil principal**, par `pill::icon::with_icon` : Tauri compte ses copies sans verrou.
  Un test refuse tout autre accès. La fenêtre suit la barre seulement si elle est encore à l’écran.
- **Aucune animation du système sur le Mac.** La page anime la pastille. L’animation d’ouverture d’AppKit gardait un fil par
  ouverture, sans fin.
- **Une nouvelle est lue** quand son fil s’affiche dans Alfred (`pill.seen`) : l’anneau s’éteint.
- **Le mouvement** est celui de la maquette, comparé image par image : la pastille se déroule depuis l’icône, les mots arrivent un par un,
  puis tout rentre dans l’icône et s’efface.
- **Chemin de chargement.** La fenêtre se charge cachée au démarrage. Le cœur donne la place, puis la montre. Un cœur, une liste
  d’agents ou des activités qui ne répondent pas ne retiennent ni une question, ni une réponse.
- **Limites.** Windows donne 16 px à une icône : l’anneau est dedans, accepté par Alexandre. Le texte passe au-dessus tant que le menu
  Démarrer est ouvert.

### AP-104. L’objet d’une demande et son geste

Même demande. Une demande montre son objet, qui dépasse de la bulle ; le « oui » joue un geste d’une seconde.

- **Six objets, six gestes** (`object` de `ask_user`) : `send` une lettre s’envole, `change` un montant change, `place` un rendez-vous
  tombe dans sa case, `file` des feuilles entrent dans le dossier, `launch` des étapes s’allument, `confirm` une case se coche. Un module
  ou un agent choisit dans cette liste ; aucun n’apporte son animation.
- **Sans `object`**, Alfred le déduit de l’action du contenu. Un accord (AP-5) prend `confirm`.
- **Réponses** sous la bulle : le verbe de l’action, « Plus tard », « Autre chose ». « Autre chose » ouvre la saisie.
- **Le geste part au clic**, sans attendre le service. « Annuler » reste 5 s. Refusée, la demande revient avec la raison. Une action
  irréversible attend la confirmation du service avant son geste.
- **Animations réduites** : le texte seul.
- **Limite.** Pour `change`, Alfred ne sait pas où est le document à l’écran : le montant part toujours vers le haut à gauche.

### AP-105. Les pages d’Alfred au socle 8

Règle d’Alexandre du 2026-12-22 : aucun titre répété, aucun sous-titre, aucun texte de remplissage, aucun état inutile, un visuel avant
un texte. Le socle porte les formes (D-805 à D-815) ; Alfred retire les phrases.

- **Pages et Réglages.** Plus de phrase sous un titre. Une explication utile va dans le « ? » (`hint`) ; un fait court va à côté du
  titre (`meta`). Les rubriques n’ont plus d’intro. Une section du même nom que sa rubrique n’écrit pas ce nom deux fois.
- **Activité.** Une barre d’états filtre « Ce qui tourne seul ». Le rythme est au pied de chaque bloc.
- **Tableaux simples.** Sans en-têtes de colonnes. « Accès accordés » garde les siens : ils trient.
- **Mesures.** Chaque graphique porte son chiffre et son évolution.
- **Nouvel agent.** Le « + » ouvre une question, avec cinq réponses toutes prêtes et une saisie. La demande part dans le fil d’Alfred, qui
  crée l’agent. « Remplir la fiche » ouvre la fiche vide, comme avant (corrige AP-107).
- **Modules déjà écrits.** Une phrase de leur `description` passe dans le « ? », ou au pied d’une liste. Un fait court (« Salon »,
  « 5 branches ») reste visible à côté du titre. La console de la page le dit. Aucun module n’est à modifier pour marcher.
- **Où.** `src/features/activity`, `src/features/settings`, `src/features/roster/NewAgentPage.tsx`, `src/runtime/socleCompat.tsx`.

### AP-106. La conversation : le travail sur une ligne, tout le reste sur la saisie

Maquette validée par Alexandre le 2026-12-22. Le socle porte le dessin (D-740 à D-749) ; Alfred donne le contenu.

- **Travail.** Une ligne par suite d’outils, pour 3 outils comme pour 70 : une icône et un nombre par sorte, les échecs en rouge, la
  durée. En cours : l’action du moment, au présent. Un tour sans outil n’a pas de ligne.
- **Détail d’un outil.** Il s’ouvre sous sa ligne, dans la conversation, jamais à droite : lignes trouvées, texte lu, essais en carrés,
  pages web. Une modification de fichier montre un lien, jamais ses lignes (aucune différence Git).
- **Sur la saisie.** Dans cet ordre : le plan, les messages en attente, la question ou l’accord. Le plan s’agrandit au survol. Réponse
  arrêtée ou en erreur : le plan est en pause, avec « Reprendre ».
- **Repères.** Un trait par demande, à gauche. Le survol en donne la liste ; un clic y remonte.
- **Voix.** L’onde suit le niveau réel du micro.
- **Clavier.** Entrée envoie maintenant ; ⌘/Ctrl + Entrée met en file. Rien ne change.
- **Où.** `src/features/agent/` : `Activities.tsx`, `lib/activityOutput.ts`, `Transcript.tsx`, `Composer.tsx`, `QueueList.tsx`, `AgentChat.tsx`.

### AP-107. La bande de gauche : recherche en haut, agents en bas

Maquette validée par Alexandre le 2026-12-22. Le socle porte le dessin (D-760 à D-768) ; Alfred donne le contenu.

- **Recherche.** En haut de la bande. Elle ouvre la palette et montre son raccourci s’il y a la place (pas sur Mac, à côté des feux). Raccourci retiré : rien n’est montré.
- **Agents en bas.** La section reste au pied de la bande, les pages défilent au-dessus. Chaque agent a son carré : son logo, sinon son
  icône sur sa teinte. Alfred n’a pas de teinte.
- **« + ».** Au titre de la section. Il ouvre une fiche vide (Réglages › Agent). Il remplace « Réglages des agents ». *Depuis AP-105, il ouvre « Nouvel agent ».*
- **Signes.** À droite : le nombre de questions et d’échecs non vus. Autour du carré, un anneau : plein si une question attend, il tourne
  si l’agent travaille.
- **Barre du haut.** Sur la page d’un agent : son carré, son nom, puis le bouton qui ouvre sa fiche à droite, ou la ferme (AP-108).
  Sans conversation, elle s’ouvre dans les Réglages.
- **Repliée.** Une colonne d’icônes de 52 px, avec les mêmes entrées dans le même ordre.
- **Où.** `src/shell/AppShell.tsx`, `src/features/roster/editRequest.ts`, `src/features/palette/store.ts`.

### AP-108. Le panneau de droite : le suivi, la fiche, les fichiers

Maquette validée par Alexandre le 2026-12-22. Le socle porte le dessin (`ActivityPanel`, `ProfilePanel`, `FileThumbnail`, 8.0.0).

- **Suivi.** Affiché à droite d’office. Une seule liste : ce qui attend l’utilisateur, ce qui tourne, ce qui arrive, puis les fichiers
  produits. Aucun titre. Rien : une phrase. Fermé, il n’est ni monté ni lu ; le choix est gardé.
- *Remplacé par AP-115 (2026-12-23) : Alfred ne suit plus que son propre travail.* **Alfred suit tous les agents.** Chaque ligne
  porte le carré de celui qui travaille. Il montre trois automatisations, un autre agent
  cinq. Celles en échec s’ajoutent toujours, même en pause. « Tout voir » ouvre Activité.
- **Automatisations.** Dans le suivi, le titre ouvre les passages. Sur la fiche, il ouvre le formulaire.
- **Fiche.** Le bouton à côté du nom l’ouvre et la ferme (`toggleAgentProfile`, `useAgentProfileOpen`). Elle se règle sur place :
  mission, teinte, heures, modules, skills, dossiers, autonomie, harnais, modèle, consignes. Chaque réglage part seul. Refusé, il
  revient et le dit. « Tous ses réglages » ouvre le formulaire. Alfred et Builder n’ont pas de fiche : la leur se lit, sauf les heures.
- **Harnais et modèle.** Choisis sur la fiche, ils changent aussi le fil de l’agent. Un autre harnais ne reprend pas la session.
  Étendu par AP-135 à tout changement de la fiche.
- **Échanges passés.** En bas de la fiche. Les échecs sont en rouge.
- **Fichiers.** *Dans le suivi, seulement ceux de la dernière demande, 24 h au plus (AP-115).* En vignettes, dans le suivi et dans le fil : à droite d’un message court, sinon dessous. Un clic ouvre le fichier dans
  son onglet, à droite. Là où ce panneau n’est pas (page d’un module, fenêtre détachée), il s’ouvre dans une modale.
- **Retirés.** Les chiffres d’activité, le plan (il est sur la saisie, AP-106) et toute différence Git, Builder compris.
- **Tâches de fond.** Elles restent dans le fil, avec « Arrêter » : l’arrêt est possible quand le panneau est fermé.
- **Panne.** Chaque lecture a la sienne, à sa place, avec « Réessayer ». Une lecture lente ne retient pas les autres.
- **Où.** `src/features/agent/` : `panel/AgentActivity.tsx`, `panel/AgentProfile.tsx`, `panel/FilePanel.tsx`, `panel/agentCard.ts`,
  `conversationViews.ts`, `transcript/ConversationFiles.tsx`, `transcript/turnFiles.ts`.
- **Vérifié.** Vitest, et Chromium avec le faux cœur, en 1440 × 1000 : clair, sombre, service lent, muet, en panne, vide ; fichier
  ouvert depuis le suivi et le fil ; teinte, mission, skill et heure changés sur la fiche.
- **Limites.** `roster.panel` calcule encore les chiffres d’activité, que rien ne montre. Non vérifié : la vraie application, Windows,
  un vrai harnais.

### AP-109. Les notifications montrent leur temps

Choix de l’orchestrateur, à confirmer par Alexandre. Sa demande : « Il manque un timer pour les notifications dans l’app. »
Le socle porte le dessin et le temps (`Toast`, `NotificationCenter`, D-820 à D-822).

- **Temps.** Un anneau autour de la croix se vide. 5 s ; 8 s avec un bouton ou pour une alerte ; 12 s pour une erreur. Un agent qui
  attend une réponse n’a pas d’anneau : la notification reste, et son bouton est plein.
- **Arrêt.** Le temps s’arrête sous la souris, au focus au clavier et quand la fenêtre d’Alfred est inactive. Une notification arrivée
  pendant une absence attend le retour.
- **Répétition.** Une erreur ou une alerte identique, sans bouton, garde une seule carte et une seule ligne : « 2 fois ». Avec un
  bouton, il faut la même `dedupeKey`.
- **Cloche.** Elle garde les deux boutons d’une notification. Chacun sert une fois. La ligne elle-même ne fait plus rien : un clic sur
  la ligne d’une archive l’annulait sans le dire.
- **Où.** `src/shell/notifications.ts` ne choisit plus ni durée ni répétition. `quiet` : une ligne sans surimpression, pour ce que la
  pastille a déjà dit (AP-103).
- **Hors de ce travail.** La cloche est vide après un redémarrage, sauf les contenus annoncés et non ouverts (AP-113). Une fenêtre détachée a sa propre liste. La question d’un agent
  garde l’icône d’alerte : son carré attend la fin du travail de la pastille sur `features/agent/store.ts` (option `mark` du socle).

### AP-110. La voix actionne ce qui est affiché

Demande d’Alexandre (2026-12-23) : devant un choix, un brouillon ou une suite d’images, ses mots actionnent le bouton, sans
tour d’agent.

- **Deux lectures.** Les phrases exactes d’abord (`pill/questions.rs`, `pill/consent.rs`) : immédiates, sans modèle.
  Laya lit toutes les autres (décision apprise `pastille/geste`, `learned/gestes.rs`).
- **Neuf gestes, toujours les mêmes** : accord, refus, modifier, suivant, précédent, voir, fermer, choisir, autre. Les boutons
  changent à chaque question ; la décision ne réapprend donc pas. Le rang, le libellé ou le titre se lit dans les mots
  (`pill/gestures.rs`), à une lettre près. Deux noms possibles, ou aucun : l’agent.
- **Un accord demande deux avis.** Laya le lit, et le code le permet (`consent::may_agree`) : ni négation, ni réserve, ni
  question, ni moment, ni nombre, ni destinataire, et aucun mot jamais entendu dans un accord. Un bouton nommé suit la même
  règle.
- **Pas sûr** : les mots vont à l’agent, comme avant. De même si le modèle manque, démarre, tombe en panne ou dépasse
  0,9 s. *Devant une vieille question, ils partent comme une nouvelle demande (AP-117).*
- **Partout** : dictée, saisie, conversation en continu.
- Une carte d’autorisation du harnais garde ses phrases exactes : Laya n’y touche pas.
- Le modèle se charge et les exemples de départ s’apprennent dès qu’une question paraît.
- Mesures : `docs/analyse-decision-rapide.md`, § 8.

### AP-111. L’action préparée part dès l’accord

Demande d’Alexandre (2026-12-23) : « j’ai un brouillon avec l’option d’envoyer ; si je dis envoie, c’est Laya qui le fait en peu
de temps ».

- **L’agent prépare.** Il joint `run` à l’`action` du contenu, à un bouton ou à un choix d’`ask_user` : une commande
  (`command`, `stdin`), lancée comme `api.run`, ou un script gardé (`script`, `input`). Rien d’autre à apprendre.
- **Alfred lance** à l’accord, sans tour d’agent (`pill/prepared.rs`). Mêmes droits que l’agent : ceux de sa session, sinon
  de sa fiche, relus au lancement. Claude Code, Codex et OpenCode passent par le même chemin.
- **Ce qui part est ce qui est montré.** `{{body}}`, `{{bodyFile}}` et `{{À}}` (le libellé d’un champ) prennent le contenu
  affiché ; un script le lit dans `input.shown`, et tourne tel qu’il était à la proposition.
- **Alfred compare, dans les deux sens** (`pill/shown.rs`). Rien de caché : destinataire, copie, copie cachée, objet, pièce jointe
  (par son nom), numéro, texte de plusieurs mots et fichier de la commande sont montrés, et à leur place. Rien d’oublié :
  chaque champ montré et le corps sont dans la commande. « Répondre à tous » n’est jamais préparé.
- **Pas prêt, pas refusé.** Au moindre écart, ou si la commande est introuvable : la question est posée quand même, un `hint` dit
  pourquoi, et l’agent agit après l’accord, comme avant.
- **L’agent propose toujours par une question.** Un message à écrire, préparer, montrer ou proposer n’est pas un ordre d’envoi : la
  consigne demande `ask_user`, même si le texte est aussi dans le fil. Essai du 2026-12-23 avec de vrais agents et un faux
  programme d’envoi (`tests_envoi_reel.rs`), actions préparées : Claude Sonnet 3 sur 3, OpenCode Big Pickle 6 sur 6 et DeepSeek
  Flash 2 sur 3, Claude Haiku 1 sur 6 (il écrit le mail dans le fil et s’arrête là). Codex reste à essayer.
- **Ce qu’Alfred ne compare pas** : le contenu d’une pièce jointe, et un changement du fichier après la proposition ; un mot isolé
  derrière une option qu’il ne connaît pas (identifiant du message auquel on répond, compte, format, priorité) ; ce que le
  programme ajoute lui-même (signature, expéditeur par défaut, citation, mise en forme) ; ce qu’un script gardé fait de `input.shown`.
  Pour un script, seuls ses ajouts dans `input` sont comparés.
- **Sous Windows**, l’action n’est pas préparée quand le poste abîmerait le texte : un argument sur plusieurs lignes, ou de plus de
  7 500 caractères, pour une commande `.cmd` ; des accents lus par PowerShell (l’entrée standard, et le fichier du corps pour
  PowerShell 5.1). Un `.exe`, un `.cmd` avec `{{bodyFile}}` ou `stdin`, et Python passent.
- **Une seule fois.** Le lancement s’inscrit dans la base (`pill.prepared`) avant de partir. Double accord, rechargement ou
  relance d’Alfred : rien ne repart.
- **Dit vrai.** Fait : « Envoyé à Paul », et le fil de l’agent garde l’accord et le résultat, sans tour. Échoué : l’erreur en
  clair, et l’agent reprend la main. Coupé ou sans réponse après 60 s : Alfred ne sait pas, l’agent vérifie chez le service
  avant de refaire.
- **« Annuler » reste.** 5 s pour une action réversible ; la pastille dit « Envoyer… », pas « Envoyé ». « Non », « attends »
  ou « annule », dits pendant ce temps, retiennent l’envoi ; il patiente tant que l’utilisateur parle.

### AP-112. Les gestes s’apprennent des mots de l’utilisateur

Demande d’Alexandre (2026-12-23) : « pas d’agent qui décide, sauf si Laya ne peut pas, et boucle d’apprentissage ».

- **Laya n’est pas sûre.** Les mots partent à l’agent avec une courte consigne, la même pour Claude Code, Codex et OpenCode.
  Elle ne nomme que les gestes possibles à l’écran. L’agent répond par `alfred pill_gesture <geste>` (`pill/lessons.rs`).
- **Alfred fait le geste** : contenu suivant, autre contenu, fermeture, action préparée avec son « Annuler ». Sans action
  préparée, l’agent agit lui-même. La question reste à l’écran après un geste de lecture.
- **La phrase devient un exemple** de `pastille/geste` : même rangement, même poids et mêmes mesures que pour le choix de l’agent.
  Si l’agent contredit Laya, l’exemple compte triple.
- **Laya s’est trompée.** « Annuler », ou des mots qui commencent par « non », « attends », « pas ça » dans les 15 s : la première
  phrase est corrigée. « Non, reviens » donne aussi le bon geste. Si l’action est déjà partie, l’agent qui avait demandé
  reçoit la correction et répare.
- **Jamais appris** : un accord avec une négation, une réserve, un moment ou un destinataire ; une phrase longue ; un contenu
  montré. Alexandre ne corrige jamais lui-même.

### AP-113. « Ouvrir » montre ce qui est annoncé ; un script montre aussi

Demande d’Alexandre (2026-12-23) : « quand il m’affiche un mail en notification avec le bouton Ouvrir, pour moi il ouvre en
grande vue, et là il ouvre l’agent ». Et un script qui relève ses mails doit pouvoir les montrer.

- **Le contenu d’une annonce** (`pill/contents.rs`) : `show` de `alfred notify`, de `shell.notify` ou d’un passage ; sans `show`, un
  texte de plus de 140 caractères ou de plusieurs lignes, entier. « Ouvrir » le montre au centre de l’écran. Sans contenu, il
  ouvre le fil, comme avant. Même règle pour la carte de la pastille, une réponse longue, un compte rendu et la cloche.
- **Plus tard.** La base garde les 200 derniers (`pill_contents`). Après un redémarrage, la cloche reprend ceux que personne n’a
  ouverts depuis 7 jours, 20 au plus.
- **Le système.** Sa notification n’a pas de bouton. Quand Alfred est caché, une annonce qui a un contenu passe donc par la carte
  de la pastille.
- **À la voix.** « Montre », « ouvre-le », « affiche le mail de Paul » ouvrent la dernière annonce qu’ils désignent, dictée ou
  conversation en continu, sans modèle. Laya n’en apprend rien. Tout autre mot part à Alfred : un accord ne touche jamais une
  question qui attend derrière.
- **Annoncé, sauf s’il vient de le demander** (AP-150, qui remplace ici AP-125). Une automatisation, un script, un délégué
  ou une mission confiée s’annoncent toujours. Une question d’envoi garde sa carte ; le brouillon ne s’ouvre pas seul.
- **Plusieurs contenus d’un même travail** : une seule notification (« 3 mails »), « Ouvrir » les montre en présentation. Déjà
  ouverte, elle ne change plus : la suite s’annonce à part.
- **Laquelle prendre** (`tell::WHICH`) : annoncer un fait, `notify` ; montrer un contenu, `ask_user` avec `show`. Dit dans l’aide des
  deux, dans les consignes de chaque session, et avec un message qui demande à voir (`contents::with_hint`) : pareil pour Claude
  Code, Codex et OpenCode.
- **Dans une automatisation** : une notification avec « Ouvrir », sans rien attendre. `openNow` reste accepté, sans effet dans un passage : les
  scripts déjà écrits marchent.
- **Une fois, ou à chaque passage** : un élément de liste (mail, message, ticket) ne se remontre pas, même si la demande ne le dit pas ;
  un agenda, un bilan ou un état du jour se montre à chaque passage. Le script retient les identifiants montrés, jamais une durée :
  ce qui arrive pendant qu’Alfred est fermé se montre au passage suivant. C’est une consigne (`automatiser.md`, aide de
  `create_automation`), Alfred ne retient rien.
- **Un script sans code** (seulement des commentaires) se garde et se programme. La réponse réussit, avec un `hint` :
  `notebook_write` pour un script gardé, `create_automation` pour les quatre langages (`Runtime::does_nothing`).
- **Dans un script** : `api.alfred.<commande>({ … })` et `api.run("alfred", […])` appellent le service de la CLI dans le cœur, sans
  processus ni jeton, avec les outils et les droits de l’agent. Un script qui se relance garde l’échéance du premier.
- **Rien n’est refusé pour un titre long** quand il n’y a rien à décider : le titre se raccourcit, le contenu reste entier. Une vraie
  question garde ses limites (AP-3).

### AP-114. La réunion se voit et se nomme en direct

*Modifié par AP-167 : « Plus tard » et × rangent une question d’Alfred comme les autres. Elle reste comptée ; seul le × de la liste l’écarte.*

Demande d’Alexandre (2026-12-23) : voir que la réunion est écoutée, lire ce qui se dit, savoir qui parle.

- **Un signe permanent près de l’heure** tant qu’une réunion est écoutée : arrêter, durée, onde du micro, Alfred. Micro
  muet : l’icône le dit. Un seul état d’écoute, celui de la pastille (`pill/hearing.rs`) ; l’écran ne tient pas le sien.
- **La réunion se lit dans la conversation**, là où l’agent la montre (`alfred meeting_show`), ou en grand au centre. En
  grand, pas de bouton « Arrêter » : il est sur le signe. À l’arrêt, le compte rendu prend la place de la transcription.
- **Une voix se nomme dès ses premiers mots**, avant la séparation des voix : « celui qui vient de parler, c’est Paul »
  marque un moment (`meetings/identity.rs`). La séparation suit ensuite ce nom.
- **Un nom, une personne.** Deux voix de même nom dans une réunion n’en font qu’une. Les noms suivent les moments où la
  personne parle : une nouvelle séparation les garde.
- **Alfred demande qui parle**, près de l’heure, pendant que la réunion est en grand : « Qui est Locuteur 2 ? ». Il attend
  6 s de parole de cette voix, et pose une question à la fois (`meetings/asking.rs`, `pill/voices.rs`). Il propose un nom dans
  deux cas : la voix ressemble à une voix gardée, ou quelqu’un vient d’appeler cette personne. Sinon il n’en propose pas.
- **La réponse se dit, sans tour d’agent.** « Oui, c’est Paul », « la première », « réécouter », « autre nom » : même chemin que
  les autres questions (AP-110, AP-112). « Non, c’est Julie » donne ce nom, écrit comme Alfred le connaît déjà. Un nom mal
  compris se montre avant de s’appliquer. Le nom s’annule pendant quelques secondes ; « non, c’est Claire » le corrige.
- **L’agent ne lit que ce que Laya n’a pas compris.** Il répond par `alfred pill_gesture`. Rien ne s’apprend de ces réponses :
  le nom d’une personne n’est jamais un exemple.
- **« Reconnaître Paul la prochaine fois ? »** suit chaque nouveau nom, une fois par personne et par réunion. Seul un oui clair
  garde la voix : « ok », « mouais » ou « oui, si elle veut bien » ne gardent rien.
  Une demande sans rapport, que Laya ou l’agent lit comme un accord, ne garde rien non plus : il faut un oui dans les mots.
- **Garder une voix demande un oui explicite.** Rien n’est gardé par défaut, ni sur un doute. Sans ce oui, l’empreinte de la
  réunion s’efface à la fin du traitement ; elle se recalcule depuis le son si l’utilisateur garde la voix plus tard.
- **« Oublier Paul »** efface la voix gardée, son extrait et ses empreintes dans toutes les réunions. Les noms écrits restent.
- **Les empreintes des anciennes réunions** s’effacent une fois, en arrière-plan, au démarrage. Les voix gardées restent.
- **Une empreinte effacée quitte le fichier de la base au démarrage suivant** (`meetings/scrub.rs`). SQLite en laisse des
  copies dans la place libre. Chaque effacement pose donc une marque. Au démarrage, si la marque est là, Alfred nettoie sa
  base sur place (`VACUUM`, puis journal vidé) avant de l’ouvrir. La fenêtre se montre sans attendre ; ses commandes
  attendent (`startup::state`). Base prise par un autre programme, place insuffisante, coupure : rien ne change, et le démarrage
  d’après recommence. La base n’est jamais remplacée par un autre fichier : un programme qui y écrirait alors l’abîmerait.
  Les copies de sauvegarde (`sauvegardes`, sept au plus) ne changent pas.
- **Ce que l’utilisateur dit à Alfred n’entre pas dans la transcription.** La visio l’entend quand même, sauf micro coupé
  chez elle. Un extrait réécouté peut aussi s’entendre dans la visio ; Alfred ne l’écrit pas deux fois.
- **Outils**, les mêmes pour Claude Code, Codex et OpenCode : `meeting_show`, `meeting_voices`, `meeting_name`, `meeting_join`,
  `meeting_undo`, `meeting_play`, `meeting_people`, `meeting_summary`, `voice_rename`, `voice_forget`. Leur marche :
  `alfred guide reunion`.

### AP-115. Alfred ne montre que son propre travail

Demandes d’Alexandre (2026-12-23) : « Pk je vois les automatisations d’un autre agent ou même un agent qui tourne dans le panneau
d’Alfred ? » ; « J’ai pas envie de voir tourner Alfred s’il ne fait rien et que ce sont les autres agents qui bossent. Donc s’il
donne un truc à faire, on ne le voit pas. » ; « Et les assets type photo ne doivent pas être vu indéfiniment. » Modifie AP-103
(l’anneau) et AP-108 (« Alfred suit tous les agents », les fichiers). Étend AP-64.

- **En cours, chez Alfred** : ce qu’il fait lui-même, c’est-à-dire ses activités, ses tâches de fond, ses sous-agents et ses
  workers sans fiche. Une mission confiée à un agent se suit dans le panneau de cet agent.
- **Automatisations, chez Alfred** : les siennes. Celles d’un agent sont chez lui.
- **Une question en attente reste chez Alfred**, de quelque agent que ce soit, avec le nom de l’agent. Une automatisation en échec y
  restait aussi : retiré par AP-140.
- **Alfred au repos.** Il a fini son tour et seul un autre agent travaille : ni animation, ni anneau, ni durée, ni « réfléchit ».
  C’est l’agent qui s’anime. L’agent rend compte et Alfred parle : il s’anime à nouveau.

| Endroit | Règle | Où |
|---|---|---|
| Panneau de droite | Son travail seul | `panel/AgentActivity.tsx` |
| Menu de gauche | Le travail d’un agent compte pour lui, jamais pour Alfred | `shell/agentZone.ts` |
| Fiche | Son état suit la même règle | `panel/AgentProfile.tsx`, `panel/openAgent.ts` |
| Fil | Son tour seul (déjà le cas) | `transcript/Transcript.tsx` |
| Fenêtre des agents | La ligne d’Alfred ne prend plus l’état d’une mission d’un autre ; une question, si | `conversationTree.ts`, `ConversationList.tsx` |
| Pastille | L’anneau d’Alfred suit son travail ; chaque agent garde le sien | `pill/words.tsx`, `pill/team.ts` |
| Icône près de l’heure | Même règle, dans le cœur | `pill/activities.rs`, `pill/mod.rs` |

- **Rien n’est perdu.** Le travail d’un agent reste dans la pastille, dans le menu et dans son panneau. Le survol de l’icône nomme
  l’agent qui travaille. Alfred sait toujours répondre à « que fait tel agent ? » : ses outils ne changent pas.
- **Menu du clic droit de l’icône.** Alfred au repos, « Je mène des tâches déléguées » n’y est plus : le menu nomme l’agent qui
  travaille, et un clic ouvre son travail. Une activité déclarée par un agent porte son nom.
- **« Arrêter » reste sur la saisie d’Alfred** tant que ce qu’il a confié tourne (AP-80) : un bouton, sans animation ni durée.
- **Fichiers, pour tous les agents.** Le suivi montre ceux de la dernière demande. Ils partent à la demande suivante, et au plus
  tard 24 h après la réponse, à la minute près, sans rien relire. Rien n’est effacé, ni du disque ni du fil. Un onglet ouvert reste.
- **Où.** `isOwnWork` (`backgroundWork.ts`), `latestFiles` (`transcript/turnFiles.ts`), `minute.ts` : l’heure vient de la minuterie
  déjà présente dans le store des agents.

### AP-116. Une nouvelle se montre, sans clic

Demande d’Alexandre (2026-12-23), sur la 0.1.7 : « J’ai pas souvent les notif. Faut que je clique sur Alfred et hop j’ai la notif. »
Causes : une nouvelle rentrait dans l’icône après 4,5 s, même sans personne devant l’écran ; une question sans réponse gardait
toutes les suivantes derrière elle ; une fenêtre d’Alfred au premier plan ne laissait qu’une ligne dans la cloche. Modifie AP-62 et
AP-103. Cœur : `pill/news.rs`.

- **Une nouvelle part seule** après 5 s sous ses yeux, 30 s au plus après son apparition (AP-157, qui remplace ici la règle des
  12 s et le contenu qui restait). Celle qui demande un geste, ou qu’il a demandé à voir, attend dans la pile.
- **Une question ouverte reste** jusqu’à un geste (AP-150). Une nouvelle se dit dans la barre à côté d’elle, sans la chasser ni
  la couvrir. La règle des 20 s ne vaut plus que pour une nouvelle à l’écran.
- **Pendant un appel, une réunion écoutée ou un plein écran**, les nouvelles attendent. Elles sortent ensuite seules, regroupées en une
  (« 3 nouvelles »). Une réponse à ce qu’il vient de demander n’attend pas. Sur le Mac, une barre des menus toujours masquée
  n’est pas un plein écran.
- **Un passage, une nouvelle.** Les contenus d’un même passage vont ensemble. Le passage suivant de la même automatisation fait la
  sienne, qui se dit et a sa ligne dans la cloche, même si celle d’avant n’est pas encore ouverte.
- **Fenêtre d’Alfred devant** : la carte sort aussi. Exception : il regarde le fil de cet agent ; l’application le montre alors en
  surimpression (`pill.seen`, `pill.left`).
- **Elle ne dérange pas.** Elle ne prend jamais le clavier, et attend la fin d’une saisie, d’une dictée ou d’une lecture dans la
  pastille.
- **Chemin de chargement.** Une seule tâche d’arrière-plan essaie de la montrer chaque seconde, tant qu’il en reste. Aucun réseau.

### AP-117. Une demande ne se perd jamais dans une vieille question

Demande d’Alexandre (2026-12-23) : une demande dite à la pastille ne doit jamais se perdre dans une vieille question. Avant, toute
question à l’écran prenait ses mots, même posée la veille.

- **Question fraîche : rien ne change.** Posée il y a moins de 2 min, ou en jeu dans la conversation vocale en cours, elle prend ses
  mots. Un contenu ouvert en grand aussi : il est sous ses yeux.
- **Vieille question**, ou reposée après un redémarrage : les phrases exactes (« autoriser », le libellé d’un choix) y répondent
  toujours. Pour le reste, Laya lit le geste (AP-110). Sûre d’une réponse, Alfred la donne. Sûre d’« autre » : nouvelle demande.
  « Voir » et « modifier » nomment une chose qui peut être ailleurs : le modèle tranche.
- **Laya absente, lente ou pas sûre** : les mots partent comme une nouvelle demande, par l’aiguilleur (AP-91), avec une courte
  consigne qui cite la question. L’agent qui les reçoit traite la demande. S’il y lit clairement une réponse, il lance
  `alfred pill_gesture <geste>`, ou `repondre` pour une réponse libre ; Alfred la transmet à l’agent qui a demandé. Même consigne et
  même commande pour Claude Code, Codex et OpenCode.
- **Dans le doute : nouvelle demande.** La question reste en attente, intacte, dans l’icône.
- **Laya apprend** (AP-112) : le geste dit par l’agent, ou « autre » quand il a traité la demande. Des mots qui nomment un choix de la
  carte n’apprennent rien sans son geste.
- **Une vieille carte d’autorisation** garde ses phrases exactes ; les autres mots partent.
- **Mesuré sur le Mac** (2026-12-23). Vraie Laya : sur 10 demandes, aucune lue comme une réponse ; « montre-moi mon dernier mail »
  est lue « voir », donc le modèle tranche. Vrai Claude Code (Haiku) : 5 phrases sur 5 bien triées. À la main : `tests_golden.rs`
  (`laya_reads_the_gestures`), `tests_montre_reel.rs` (`…_sorts_before_an_old_question`).
- Une réponse par bouton ou dans le fil ne change pas. Aucune liste de mots-clés nouvelle. Aucun visuel nouveau.

### AP-118. Un dossier de la fiche est déjà un accord

Défaut dit par Alexandre le 2026-12-23 : « Je donne des dossiers pour qu’un agent puisse lire et écrire dedans mais il a pas les
autorisations. Et le dossier principal il me demande une autorisation. »

**Règle.** Dans le dossier principal, dans l’espace et dans un dossier de la fiche, aucune carte. Seul « Accord à chaque
action » en garde. La carte ne revient ni à la session suivante, ni après un redémarrage.

**Causes, avec OpenCode.** Reproduites avec le vrai programme et un faux modèle : 32 écarts en « Libre dans ses dossiers », 20
en « Seulement dans son dossier ».

| Cause | Correction |
|---|---|
| Un dossier ajouté pendant la conversation n’arrivait qu’à la session suivante | La même session reprend au message suivant (`storeCard.test.ts`) ; OpenCode reçoit ses règles tout de suite s’il demande |
| L’espace n’était pas donné à OpenCode quand l’agent travaille dans un autre dossier | `home_rules` : le dossier principal et l’espace |
| OpenCode demande toujours pour lire un `.env` | Le chemin est dans un dossier donné : Alfred transmet l’accord |
| Un lien, une jonction ou un lecteur monté est un autre chemin pour OpenCode | Les deux chemins sont donnés ; `agent_folder_links` garde celui de l’utilisateur |
| `request_folder` posait une carte pour un sous-dossier ou pour l’espace | Réponse « déjà accordé » |

- L’agent d’une session reprise apprend ses nouveaux dossiers avec le message suivant, une fois.
- Un dossier en écriture rangé dans un dossier en lecture seule s’écrit : le chemin le plus précis gagne.
- Le journal dit chaque carte et chaque refus : action, chemin, mode, dossier principal, dossiers de la fiche.
- Une commande qu’OpenCode ne sait pas lire (guillemet jamais fermé) garde sa carte : son chemin est inconnu.
- Hors des dossiers, OpenCode ne contrôle que `cd` et le dossier de départ d’une commande : `echo x > /ailleurs/a.txt` passe
  sans carte. C’est son choix, lu dans sa source (`shell/parse.ts`).
- Essais réels : `tests_dossiers_reels.rs`, à lancer à la main (`--ignored`).

**Claude Code.** En « Libre dans ses dossiers », il demandait pour presque tout programme (`python3`, `git`), même dans le
dossier principal, et pour un lien vers un dossier donné. Permettre `Bash` en entier retire aussi les cartes hors des
dossiers : écarté après essai. `own_folders.rs` transmet l’accord si tous les chemins cités sont là où l’agent écrit déjà.

- La carte reste dans le doute : variable ou substitution (`$X`, `` `…` ``), `sudo`, `..` après `cd`, chemin hors des dossiers.
- Elle reste aussi pour un programme qui cite un dossier en lecture seule : il pourrait y écrire.
- Elle reste pour une règle `ask` de l’utilisateur et pour les fichiers que Claude Code protège (`.git`, `.claude`).
- Le code d’un programme n’est pas suivi : `python3 a.py` dans le dossier principal passe, quoi que fasse `a.py`. C’est déjà
  le cas avec OpenCode.

**Codex.** Aucune carte dans les dossiers donnés, sauf sa propre demande pour une suppression forcée (`rm -rf`).

- `apply_patch` refuse tout lien dans un chemin, sans carte ; ses commandes y écrivent.
- Sous Windows, d’après sa source (0.179), il refuse un dossier en écriture rangé dans un dossier en lecture seule.
- En « Ne jamais demander », l’accès est complet : la lecture seule tient par les consignes (AP-16).

**Non vérifié.** Windows : les chemins sont essayés sur le Mac, avec la forme de Windows. Le vrai poste reste à essayer.

### AP-119. Tout dossier donné est dans la liste, en lecture et écriture

Mots d’Alexandre le 2026-12-23 : « Quand j’ai fait un agent où je lui ai donné son dossier, le dossier, je ne le vois pas dans
la liste des dossiers. […] Si je lui donne un dossier, il faut qu’il l’ait en lecture et en écriture. »

**Causes, reproduites avant correction** (`every_given_folder_is_in_the_list_and_writable`, `agentFolders.test.tsx`).

| Cause | Correction |
|---|---|
| `propose_agent`, l’outil d’Alfred et de Builder, n’avait aucun champ pour un dossier : il restait dans les consignes | Champ `folders` ; `alfred agents` les montre ; le guide « Créer un agent » le dit |
| Un dossier débranché faisait refuser toute la liste : le dossier ajouté à côté de lui disparaissait | Un dossier déjà donné reste sans être relu |
| Un dossier rangé dans l’espace, ou qui le contient, était refusé | Accepté : l’agent y écrit déjà. La racine, le dossier personnel et les données d’Alfred restent refusés |
| Une fiche ouverte ne relisait pas un dossier accordé par la carte de `request_folder` | Relue à `roster:changed` ; une édition en cours est gardée |
| Le dossier principal n’avait pas de chemin, et la fiche à droite ne le montrait pas | Son chemin est dans la liste, et dans le menu de l’étiquette |

- **Niveau.** Sans précision, lecture et écriture : fiche, fiche à droite, `propose_agent`, `request_folder`. L’interrupteur, le
  menu, `writable: false` ou `--write false` donnent la lecture seule.
- **Dossiers déjà enregistrés.** Rien ne change : ceux en lecture seule le restent.
- **Introuvable.** Le dossier reste dans la liste et le dit. Chacun se cherche à part, 3 secondes au plus
  (`roster.folders.check`) : la liste s’affiche sans attendre.
- **Un agent à fiche** ne se donne pas de dossier par `propose_agent` : la carte de `request_folder` reste. La réponse le dit.
- **Lecteur réseau.** Refusé ici sous Windows ; levé par AP-123.

### AP-120. Laya écoute partout où l’on parle à Alfred

Demande d’Alexandre (2026-12-23) : « Je n’ai vraiment pas l’impression que quand j’envoie un message en vocal, l’IA décisionnelle
fasse quelque chose. » Il avait raison : la conversation en continu ne passait pas par l’aiguilleur.

**Règle.** Laya lit d’abord, sur chaque chemin de la pastille. Sûre, elle décide. Dans le doute, Alfred. Son choix lui apprend.

| Entrée | Quel agent | Quel geste (question ou contenu affiché) | Modèle réveillé | Apprend |
|---|---|---|---|---|
| Raccourci, maintenu ou un appui ; « Dicter » | oui | oui | à l’appui | oui |
| Conversation en continu | oui (avant : non) | oui | au lancement, gardé jusqu’à la fin (avant : non) | oui (avant : le geste seulement) |
| Saisie dans la pastille | oui | oui | à l’ouverture, clic compris (avant : raccourci seulement) | oui |
| Vieille question affichée (AP-117) | oui | oui | comme son entrée | oui |
| Carte d’autorisation | non : phrases exactes | non | — | non |
| Fil d’Alfred, écrit | non | non | — | non |

- **Fil d’Alfred, écrit : inchangé.** On y écrit à Alfred exprès, et beaucoup de messages sont des suites (« oui, vas-y »).
- **En continu.** Demande confiée seule : le micro se rouvre tout de suite, et la réponse de l’agent est dite entre deux phrases
  (AP-64). L’agent la rend (`alfred reroute`) : Alfred la reprend, avec la consigne vocale. Une panne se dit aussi, sans quitter
  l’écoute. La conversation s’arrête pendant qu’Alfred travaille : son choix s’apprend quand même.
- **Lecture d’avance.** Après 200 ms de silence, Laya lit les mots déjà transcrits. La phrase finit à 900 ms : si ce sont les mêmes
  mots, la décision est prête. Une lecture d’avance à la fois, jamais sur un modèle qui dort. Elle ne compte ni n’apprend rien.
- **Délai : 900 ms au plus**, pour l’agent comme pour le geste (avant : 400 et 900). Une lecture normale rend la main bien avant. Un
  modèle qui dort n’est pas attendu ; s’il démarre déjà, il l’est.
- **Apprentissage d’avance.** Les gestes de départ s’apprenaient à la première question : 42 s sur le Mac, pendant lesquelles tout
  partait à l’agent. Ils s’apprennent maintenant 20 s après le démarrage, ou dès le téléchargement.
- **Compteurs** (`mesures.json`, par décision) : `sure`, `unsure`, `slow`, `cold`, `failed`. Aucun mot de l’utilisateur.
- Rien ne change selon le harnais : Claude Code, Codex et OpenCode reçoivent la même demande. Laya ne refuse rien.

**Ce qui se voit** (mots d’Alexandre, 2026-12-23) : « Je n’ai pas envie de voir ça visuellement dans la barre. C’est plutôt dans la
conversation que j’ai envie de voir : ce choix a été aiguillé, ou pas. […] L’agent qui a été aiguillé tourne, et Alfred ne tourne
pas. »

- **Dans la barre, rien de plus.** L’anneau d’Alfred part seulement quand Alfred prend la demande (`Pill::took`, `thinks` dans la vue).
  Il ne tourne pas pendant que Laya lit, pour un geste, quand un autre agent a la demande, ni quand Alfred attend un compte rendu.
  L’agent qui la reçoit tourne tout de suite.
- **Dans le fil d’Alfred**, une ligne sous chaque demande de la pastille, dès l’envoi (`RoutingLine`). Le clic donne le détail.

| Ligne | Quand | Bouton |
|---|---|---|
| « Aiguillé vers Mails » | Laya a confié seule | plein |
| « Geste compris : accord · Mails » | Laya a fait le geste devant une question de Mails | plein |
| « Aiguillé vers Mails · suite de l’échange » | la phrase continue l’échange avec Mails (AP-127) ; sans échange : « Laissé à Alfred · suite de l’échange » | plein ; discret |
| « Laissé à Alfred · Laya hésitait » | aussi : en était sûre, démarrait, trop lente, absente, se télécharge, en panne, apprend encore | discret |
| « Alfred a choisi Agenda · Laya hésitait » | le même, une fois le choix d’Alfred fait | discret |
| « Rendue par Mails, Alfred la reprend », « Corrigé par Alfred… », « Geste repris… » | l’aiguillage ou le geste était faux | discret |

- Un geste est une ligne du journal (`Status::Gesture`), sans tour d’agent. Il n’entre dans aucun taux. Une phrase exacte (« oui »,
  « suivant ») ne passe pas par Laya : elle n’a pas de ligne.
- Pas de compteurs dans les Réglages.

**Bon choix.** Les chiffres, et ce qui les rend stables, sont dans AP-127.

- « 0 confiée » chez Alexandre venait de deux demandes, toutes deux pour Alfred.

**Vitesse, des mots écrits au départ de la demande** (`bench_words_to_agent`, version optimisée, Metal, 30 demandes ; refaite avec
le choix de plus d’AP-127) :

| Chemin | Médiane | Au plus |
|---|---|---|
| Dictée | 66 ms | 84 ms |
| En continu | 68 ms | 74 ms |
| En continu, lue d’avance | 4 ms | 5 ms |
| Sans Laya : la demande part chez Alfred, qui doit encore choisir | 2 ms | 2 ms |

Ne sont pas dedans : la transcription, le démarrage de l’agent, le tour d’Alfred sans Laya, et en continu les 900 ms de silence qui
finissent la phrase.

**Non mesuré** : le temps de lecture sur un PC Windows sans carte graphique. Les compteurs `slow` et `cold` le diront. Le vrai micro et
la vraie voix n’ont pas été essayés : la boucle est testée avec un faux micro.

### AP-121. Le nom de l’agent, puis son action ; jamais un titre de conversation

Demande d’Alexandre le 2026-12-23 : « Quand il lance un agent, la notification dans Alfred reprend le titre d’une
conversation. Il faudrait remplacer ça par le nom de l’agent, avec l’action. »

**Règle.** Le nom de l’agent, puis ce qu’il fait en quelques mots : « Courrier · Relève tes mails ». Une seule source :
`src/features/agent/agentLabel.ts`.

- **L’action** vient de ce que le cœur sait : titre de la mission ou de la tâche, nom de l’automatisation, sinon activité
  que l’agent déclare pendant cette demande (`activity_start`). Aucune connue : le nom seul.
- Jamais le premier message, ni un titre généré, ni le numéro d’une mission sans titre (« Courrier · a3f1 »).
- **Alfred** : « Alfred ». **Un worker sans fiche** : l’action seule. **Une conversation ordinaire** (page) garde son titre.
- Même résultat avec Claude Code, Codex et OpenCode.

| Où | Ce qui se dit |
|---|---|
| Cloche, notification de l’app et du système : fin, question, accord, erreur | Nom · action, puis ce qui arrive |
| Compte rendu dans la pastille | Le nom de l’agent, sans titre |
| Clic sur un agent de la pastille | L’action, puis l’étape |
| Menu du clic droit, carte d’accord, voix | Le nom, comme avant |
| Annonce (`alfred notify`) | Le nom, puis le titre écrit par l’agent : c’est la nouvelle |
| Fil, fenêtre détachée, liste, Réglages, formulaire d’automatisation | Le nom de l’agent du fil |
| Délégué ou passage, dans le fil ou le suivi | L’action : le nom est déjà dit au-dessus |
| Erreur d’une automatisation qui vise un fil | Le nom de l’agent |

- **Titres générés.** Un passage répété ou un délégué avait le titre du précédent : un modèle lui en écrivait un à chaque
  fois. Aucune conversation d’agent n’a plus de titre généré.
- **La demande** reste au cœur (`Task.asked`) : Alfred la lit par `alfred agents`, la pastille ne la reçoit pas.
- Un échange d’avant le fil garde son titre dans les listes : c’est la seule façon de le reconnaître. Ses notifications
  portent le nom de l’agent.

### AP-122. Le fil a un maximum ; le reste va dans des archives

Demande d’Alexandre le 2026-12-23 : « Le fil d’Alfred, il faudrait peut-être le nettoyer au bout d’un moment, peut-être un
truc max. »

**Règle.** Le fil garde ses échanges des 30 derniers jours, 500 au plus, 3 Mo au plus : le premier plafond atteint compte.
Le reste va dans des archives du même agent, une par mois. **Rien n’est supprimé.** Même règle pour tous les agents et les
trois harnais. Une conversation ordinaire ne change pas.

- **Quand.** Une minute après l’ouverture d’Alfred, puis toutes les heures, en arrière-plan (`conversations.tidy`).
- **Jamais au milieu.** Un tour, une question, un message en attente ou un travail de fond : le fil attend le passage
  suivant. La session en cours reste toujours dans le fil, même si elle dépasse un plafond.
- **L’écran ne bouge pas.** Un fil affiché, ici ou dans une fenêtre détachée, garde ses échanges jusqu’à ce qu’on le quitte.
- **Arrêt brutal.** Le fil et ses archives s’écrivent dans une seule transaction : tout avant, ou tout après. Un échange
  déjà dans l’archive n’y entre pas deux fois.
- **Lire.** Menu « … » du fil, « Échanges passés » : la liste des mois. Une archive se lit ; la suite s’écrit dans le fil.
  L’entrée est absente sans archive. Un mois de plus de 4 Mo continue dans « novembre 2026 (2) ».
- **Retrouver.** Chaque archive a sa note dans la mémoire (`echanges/<agent>/`), si la mémoire est active pour cet agent :
  `alfred memory_search` la trouve. Une note oubliée ne revient pas. Une archive supprimée emporte sa note.
- **Voix continue.** La session du harnais change (6 h, 40 tours ou 150 Ko) au début d’un message, jamais pendant un
  échange. Le rangement ne touche pas à la session.

**Mesures** (fil inventé, 3,5 Ko par échange, processeur ralenti 4 fois pour l’écran) :

| Échanges | Poids | Préparer l’enregistrement | Écrire | Mémoire |
|---|---|---|---|---|
| 100 | 0,3 Mo | 0,5 ms | < 0,1 ms | 4 Mo |
| 500 | 1,7 Mo | 2 ms | 0,1 ms | 5 Mo |
| 1 000 | 3,5 Mo | 3,5 ms | 0,5 ms | 6 Mo |
| 5 000 | 17,5 Mo | 60 ms | 12 ms | 18 Mo |

**Enregistrement refusé.** Le cœur refusait une conversation de plus de 8 Mo (environ 2 400 échanges) : la suite n’était
plus gardée, et seule la page de la conversation le disait. La limite passe à 64 Mo. Un refus se dit maintenant partout, une
fois, avec « Réessayer ». Un fil déjà trop lourd s’enregistre, puis se découpe. Un seul échange très lourd reste entier.
Une conversation ordinaire n’a pas d’archives : elle continue de s’enregistrer, plus lentement avec son poids.

### AP-124. La grande vue se lit d’un coup d’œil

Alexandre choisit la direction A, « La feuille », le 2026-12-23. Ses mots : « Aujourd’hui, c’est très gros dans l’IHM » ;
puis, sur 18 mails ouverts : « ce n’est pas centré, et la manière dont on affiche les mails, ce n’est pas propre ».
Modifie AP-90 et AP-92.

**La vue se choisit seule** (`src/features/pill/reading/arrange.ts`).

| Contenu | Vue |
|---|---|
| Un seul | Une feuille au centre. Une image seule est nue, son nom dessous |
| `together`, une seule action : un mail et sa réponse | La réponse au centre ; le mail sur une ligne, qui l’ouvre à côté |
| `together`, sans action, 3 au plus | Côte à côte |
| Une suite de textes : 18 mails | La liste à gauche, un seul contenu à droite |
| Un fichier, une photo, ou une suite de tout type | La visionneuse, ci-dessous |

- **Un mail reçu** montre qui, quand, l’objet et le texte. Les adresses, la signature, les mentions et chaque message cité
  s’ouvrent d’un clic. Des règles les trouvent, aucun modèle ; dans le doute, le texte reste en place. Rien n’est résumé.
- **Un mail à envoyer** se lit mot pour mot, signature comprise. Chaque destinataire, copie, copie cachée et pièce jointe se
  voit sans clic. L’adresse d’un domaine jamais vu dans les mails reçus se montre d’office.
- **Un mail en HTML** se lit comme les autres : ses titres, ses liens et ses tableaux deviennent du texte mis en forme.
  « Message d’origine » montre le HTML nettoyé. Aucune image distante ne se charge sans demande.
- **Un ticket** montre ses champs en colonnes ; **une journée**, une ligne par rendez-vous.
- **Chargement.** La feuille s’affiche avec la vue du cœur, sans autre lecture. Dans une suite, seul le contenu regardé se lit
  en entier ; les autres donnent leur ligne. Une image se charge en arrière-plan, son cadre et son nom déjà là.
- **Clavier.** Gauche et droite changent de contenu ; haut, bas et Page défilent ; Échap ferme.
- **Tailles.** 14 px sur 1 440 × 900, au lieu de 16. socle-ui 9.10.1 (D-867 à D-871, D-874).

**La visionneuse.** Maquette validée par Alexandre le 2026-12-23 : les vignettes en haut, le contenu au milieu, trois icônes à
côté du nom (« Ouvrir avec l’application », « Montrer dans le dossier », « Copier le fichier »).

- **Un chemin suffit** : `alfred ask_user "Tes documents" --show revue.pptx --show contrat.pdf`, ou `show: { file: "/chemin/revue.pptx" }`
  dans un script. Un fichier absent est dit à l’agent tout de suite.
- **Une seule liste de formats** (`src-tauri/src/pill/viewer.rs`, `shown_as`) : la carte d’une notification la lit pour « Voir ici », la
  grande vue pour son affichage. Le nom du fichier suffit, rien ne se lit sur le disque.

| Type | Affichage |
|---|---|
| png, jpg, gif, webp, avif, svg | Nue |
| pdf, docx | Ses pages défilent. Un PDF en largeur, seul, se tourne page par page |
| pptx | Seul : page par page, une vignette par diapositive. Dans une suite : elles défilent |
| xlsx, ods, csv, tsv | La grille, ses feuilles en onglets |
| html | Nettoyée : ni script, ni réseau. Ses images se cherchent dans son dossier |
| txt, log, code, json | Le texte |
| mp3, m4a, wav…, mp4, mov, webm | Un bouton, la position |
| Tout le reste (dwg, zip, doc, xls, ppt, key, heic…) | Sa fiche : nom, taille, les trois gestes en toutes lettres |

- **Une présentation** se montre telle qu’elle est quand le poste sait la convertir : le PDF du même nom à côté, LibreOffice, ou
  PowerPoint sous Windows (`document_pages.rs`). La conversion part dès l’annonce, une à la fois. Sinon, le moteur de socle-ui dessine les
  diapositives sans leurs graphiques, et la vue le dit.
- **Pages.** La fenêtre dit au cœur combien le document en a. « Suivant », « reviens », « la 42 » les tournent, comme les flèches. Trois
  pages et treize vignettes sont montées, même à cent.
- **Chargement.** Le cadre, le nom et la bande d’abord ; puis le fichier de devant seulement (`pill.file`). Un partage réseau qui ne répond
  pas garde son cadre, sans retenir les autres.
- **Échec** : absent, vide, abîmé, protégé, trop lourd (150 Mo ; 2 Mo pour un texte ; aucune limite pour un son ou une vidéo), illisible
  sur ce poste. La fiche dit la raison ; les gestes restent.
- **La page ne donne jamais un chemin.** Elle nomme le contenu affiché ; le protocole `alfred-view` donne ses octets à la grande vue
  seule, par morceaux pour un son ou une vidéo.

**Du Markdown d’abord.** Alexandre, le 2026-12-23 : « C’est un JSON que tu dois fournir ? Ça ne laisse pas trop de marge, on
pourrait peut-être passer du Markdown. » Un agent donne un titre et du Markdown, rien d’autre à remplir.

- **Le chemin d’un fichier `.md`** suffit : `alfred ask_user "Bilan" --show bilan.md`, avec ou sans `@`, ou `show: "/chemin/bilan.md"`
  dans un script (`src-tauri/src/pill/files.rs`). Un fichier garde ses guillemets et ses retours à la ligne, que PowerShell et cmd
  abîment. Son premier titre nomme la feuille ; ses images se cherchent à partir de son dossier (`base`).
- **Les champs** (`fields`) restent pour un mail, un ticket ou un envoi : Alfred compare ce qui part à ce qui est montré (AP-111).
- **Ce qui se rend** : titres, listes, cases, tableaux, citations, code, liens, images du poste. Une image du réseau reste un lien ; le
  HTML brut n’est pas exécuté. Un tableau large élargit la feuille, puis défile seul, sans couper un mot.
- **Un mail reçu** garde ses signes : ses `*`, `#`, `_` et `--` ne deviennent jamais une mise en forme. Un `--` suivi d’une liste
  n’est pas une signature : rien ne se replie.
- **Aucun refus** : un ancien JSON marche comme avant ; un champ inconnu est ignoré, et la réponse le dit dans son `hint`.

**Le fond** (`src-tauri/src/pill/veil.rs`). Alexandre, le 2026-12-23 : « sous Windows, quand je l’ouvre en grand, le fond
clignote, ça fait mal aux yeux », « Windows c’est gris, c’est pas très flouté », « le Mac, on pourrait flouter légèrement moins ».

| Défaut | Cause | Correction |
|---|---|---|
| Éclair à l’ouverture, sous Windows | Le fond se montrait dès la création de la fenêtre, avant la page | La fenêtre s’ouvre transparente et vide. La page dit quand elle a son contenu (`pill.drawn`) ; le fond monte alors avec les feuilles, en 200 ms. Il ne monte jamais sans la page (AP-133) |
| Éclair à la fermeture | Le contenu partait d’abord, le fond restait seul | Les feuilles restent et s’effacent (`isLeaving`, socle-ui 9.8.2) pendant que le fond baisse ; puis la fenêtre est détruite. Rouverte entre-temps, elle remonte |
| Gris uni, sous Windows | L’acrylique de Windows 11 devient un aplat gris quand la fenêtre n’est pas active | Flou de `SetWindowCompositionAttribute`, qui ne dépend pas du clavier. Mica ne montre que le fond d’écran : écarté |
| Trop de flou, sur le Mac | `HudWindow` n’a qu’un flou, fort | Flou de la fenêtre, réglé à 32, avec un voile de 22 % (clair) ou 35 % (sombre) : les formes se devinent, le texte ne se lit pas |

- **Transparence coupée** dans le système (Windows, économie d’énergie comprise, ou « Réduire la transparence » du Mac) : un voile
  uni à 85 %, avec le même fondu.
- **Sous Windows**, la teinte monte en fondu, mais le flou lui-même arrive d’un coup : le système n’en règle pas la force.
- **Fermer rend le clavier** à la fenêtre d’avant. Sous Windows, sans cela, le système choisit la prochaine fenêtre d’Alfred, et
  l’application passe devant.
- **Journal** : « Grande vue, ouverture : fenêtre créée 31 ms, fenêtre montrée 40 ms, page dessinée 240 ms, flou en place 445 ms ». De
  même à la fermeture. C’est la première chose à lire si le défaut revient.

**Mesuré** dans WebKit avec 18 mails inventés : 0 px d’écart au centre sur 1 440 × 900, 1 512 × 982, 1 920 × 1 080,
2 560 × 1 440, et sur un PC à 125 et 150 %, en clair et en sombre. **Non vérifié** : la vraie fenêtre, deux écrans, Windows.

### AP-125. La grande vue est un choix, l’application est le journal

Demande d’Alexandre du 2026-12-23 : « Le grand écran ne s’ouvre jamais tout seul, je peux être en cours de quelque chose. C’est
un choix, je passe toujours par une notif. » Puis : « Il faut qu’il y ait vraiment une action. Là, je clique sur la notif, ça
me l’ouvre en grand alors que je ne veux pas. »

- **La grande vue ne s’ouvre sans geste que dans un cas** (AP-150) : il vient de demander à voir ce contenu. Sinon
  `ask_user --show` rend `announced: true`, `opened: false` : l’agent sait qu’il ne doit pas dire que c’est ouvert. Aucune
  erreur, aucun refus. `openNow` : AP-170.
- **Trois gestes l’ouvrent** : son lien dans la carte (AP-163), l’icône qui agrandit la carte (AP-155), le
  clavier sur cet élément, ou la voix devant l’annonce (« montre », « ouvre »).
- **Un clic sur le corps de la carte n’ouvre rien**, ni en grand, ni l’application (AP-155). Sur une demande, l’objet et la bulle ne se cliquent plus (D-871 de socle-ui).
- **Une réunion montrée par un agent** (`meeting_show --where center`) s’annonce aussi : une nouvelle `meeting:<id>`, que
  « Ouvrir » ou « montre la réunion » met en grand sans ouvrir l’application. Déjà en grand, elle change seulement de partie.
- **Ce qui passe devant** : dans une question dont les contenus se lisent ensemble, celui qui a l’action, s’il est le seul ;
  sinon le premier (`Question::front`).
- **Un seul compte avec la cloche.** Un contenu ouvert ou fermé dans la pastille est lu : sa ligne de la cloche aussi
  (`pill:contentsRead`, `notifications.markRead` de socle-ui, D-875), et elle ne le reprend pas au démarrage. Une page ouverte
  depuis la cloche éteint l’icône (`pill.seen`). La ligne reste : la cloche est un historique.
- **Une nouvelle par travail.** Un contenu attend encore, et le travail qui l’a montré finit par une phrase courte (« Voilà le
  mail ») : elle ne se dit pas en plus. Une question, une panne et un long compte rendu se disent toujours.
- **Une conversation ou une réunion effacée** retire de la pastille ses questions et ses nouvelles simples. Un contenu annoncé
  se lit encore.

### AP-123. Un lecteur réseau se donne comme un autre dossier

Demande du 2026-12-23 : le refus sous Windows contredit « Zéro garde-fou » quand Alexandre choisit lui-même le dossier.

**Raison du refus, relue.** « Le bac à sable des agents ne l’atteint pas » (AP-16). C’était une prudence pour tous, alors que
la plupart des modes n’ont pas de bac à sable sous Windows.

| Harnais sous Windows | Ne jamais demander | Libre dans ses dossiers | Accord à chaque action | Seulement dans son dossier |
|---|---|---|---|---|
| Claude Code | libre | libre | libre | libre |
| Codex | libre | libre | son bac à sable | son bac à sable |
| OpenCode | libre | libre | libre | jeton restreint |

« Libre » : aucun bac à sable ne borne le partage.

- **Levé.** Fiche, carte de `request_folder`, `propose_agent` : le partage se donne, sa racine comprise (`\\serveur\Commun`, `Z:\`).
- **Partage muet** (`reach.rs`). Chaque dossier se cherche sur son fil, tous ensemble. La fiche attend 3 secondes au plus, et
  l’ouverture d’une session 1 seconde. Une deuxième demande n’attend pas de nouveau.
  - Ajouté pendant qu’il est muet, il est gardé tel qu’il est écrit. La ligne dit « Introuvable ».
  - La session s’ouvre sans lui. S’il répond ensuite, `roster:changed` la fait reprendre avec lui au message suivant.
- **OpenCode, « Seulement dans son dossier ».** Son bac à sable demande d’écrire une autorisation sur chaque dossier. Sur un
  partage, elle changerait les droits chez le serveur, pour tout le monde. Alfred ne la pose pas : la session s’ouvre, le journal
  le dit, et Windows décide de l’accès. Avant, la session ne s’ouvrait pas.
- **Codex, « Seulement dans son dossier » et « Accord à chaque action ».** Alfred lui donne le partage. D’après sa source (0.179),
  Codex y pose lui-même une autorisation. Si le serveur la refuse, il continue sans écrire dans le partage avec le bac à sable
  qu’Alfred choisit (`unelevated`). Avec `sandbox = "elevated"` dans le `config.toml` de l’utilisateur, il peut arrêter la commande.

**Non vérifié.** Un vrai partage et un vrai Windows. Le partage muet est simulé sur le Mac.

### AP-126. Alfred vit dans la barre des tâches de Windows

Demande d’Alexandre (2026-12-23), maquette validée. Ses mots : « Tu as de la place pour afficher tous les agents, sans avoir un bouton
de repli. […] Ça peut être centré entre l’ensemble des icônes de Windows et le bord de l’écran à gauche. […] Si la personne décale son
bouton Windows à gauche, il faut plutôt que ce soit au milieu. »

- **Réglage** : Réglages, Système, « Alfred vit » : « Près de l’heure » (par défaut, AP-103 inchangé) ou « Avec mes applications ».
  Windows seulement (`background.home`). Dessin : `Companion` et `ChoiceDrawing` de socle-ui (D-872).
- **La place** (`pill/home.rs`, calcul pur). Alfred et tous ses agents sont en ligne, au repos aussi, au milieu de la place libre :
  - Démarrer au centre : entre le bord gauche, ou la météo, et Démarrer ;
  - Démarrer à gauche : entre la dernière application et l’heure, ou la météo.

  Un bouton inconnu dans cette place la coupe : Alfred prend le plus grand morceau, jamais dessus. Le côté vient du réglage de Windows
  (`TaskbarAl`), jamais d’une déduction.
- **Trop étroit** : les agents se serrent, de 39 à 34 px. Puis Alfred retourne près de l’heure. Jamais de bouton de repli.
- **Il suit la barre** : Démarrer qui change de côté, application ouverte ou fermée, échelle, agent en plus. Il glisse. Il ne bouge pas
  pendant qu’il parle, qu’une phrase est affichée ou que la souris est sur lui. Un départ ou un retour demande deux lectures d’accord.
- **Au survol**, il ne parle que de lui : ses agents se nomment eux-mêmes. Clic, double clic et clic droit : comme sur son icône.
- **Quand il parle**, ses agents rentrent, son texte se déroule à gauche, son visage ne bouge pas. Trop court : au-dessus de la barre.
- **Un seul Alfred.** Son icône près de l’heure part une fois qu’il est à l’écran, et revient au repli.
- **Plein écran ou barre masquée** : il part avec elle. **Démarrer ou recherche ouverts** : Windows met la barre devant tout, il
  disparaît le temps du menu (accepté par Alexandre). Toujours sur la barre de l’écran principal.
- **Barre illisible**, sur un côté, Windows 10, ou lecture de plus de 3 s : près de l’heure. Rien n’entre dans Explorer.
- **Journal.** À chaque changement de place, une ligne « Alfred vit… » d’`alfred.log` donne les rectangles lus, le nombre d’agents et
  le choix. Les applications et les outils d’autres éditeurs n’y ont pas de nom.
- **Chemin de chargement** (`pill/home_life.rs`). Alfred démarre près de l’heure. La barre se lit sur un fil à part, puis il s’y pose.
  Relecture : dès qu’elle change, sinon toutes les 2 s, ou 10 s sans personne. Réglage éteint : aucune ronde.
- **La fenêtre** prend toute la largeur de l’écran et ne bouge pas ; la page y fait glisser Alfred. Hors de lui, les clics passent.

Nombre d’agents en 1920 × 1080, avec Démarrer, la recherche, 8 applications et la météo. Largeurs supposées : bouton 44 px, météo
150 px, zone de l’heure 210 px. Avec plus d’applications ouvertes, la limite baisse.

| Échelle | Démarrer au centre : se serre / repart | Démarrer à gauche : se serre / repart |
|---|---|---|
| 100 % | à 14 / à 16 | à 28 / à 32 |
| 125 % | à 9 / à 11 | à 18 / à 20 |
| 150 % | à 6 / à 7 | à 11 / à 13 |

**Vérifié sur le Mac** : le calcul sur 36 000 barres inventées, la page, et la compilation des fichiers de la barre pour la cible Windows.
**Non vérifié** : la vraie barre. Seul un PC dira si la météo, l’échelle et Explorer donnent les rectangles attendus.

### AP-128. Le système décide pour le dossier d’un autre utilisateur

Demande du 2026-12-23, même règle qu’AP-123 : quand Alexandre choisit un dossier, Alfred ne le refuse pas.

| Le système… | La ligne du dossier dit |
|---|---|
| ne trouve pas le dossier, ou n’a pas de réponse en 3 secondes | Introuvable |
| en ferme la lecture | Accès refusé |
| en ferme l’écriture, et le dossier est donné en écriture | Écriture refusée |

- **Lecture.** `roster.folders.check` (avant : `roster.folders.missing`) rend ce qui gêne, par chemin. La fiche à droite le dit aussi.
- **Session.** Un dossier que le système laisse voir est donné au harnais. Un dossier dont il refuse même la nature ne l’est pas :
  `--add-dir` refuserait de lancer la session.
- **Windows, OpenCode, « Seulement dans son dossier ».** Un dossier de la fiche où l’autorisation ne se pose pas n’arrête plus la
  session. Le journal le dit. Le dossier principal l’arrête encore : sans lui, rien ne marche.
- **Restent refusés** : la racine d’un disque, le dossier personnel entier et les données d’Alfred.

**Non vérifié.** Windows. « Écriture refusée » ne s’y montre pas : Windows ne le dit pas sans essayer d’écrire.
### AP-130. Les notifications sont une pile

*Modifié par AP-167 : fermer une carte ne jette plus rien : la pile a une part « à retrouver », et les cartes reviennent après un redémarrage.*

Demande d’Alexandre du 2026-12-23 : « Peut-être faire juste un compteur de notifs dans l’icône, et l’incrémenter. Et quand je clique,
j’ai les notifs empilées les unes sur les autres, et au fur et à mesure que je réponds, voilà. » Maquette validée, direction A.
Remplace la bulle d’AP-103, « Plus tard » d’AP-104, l’anneau plein de l’icône et la bulle dépliée d’AP-125.

- **Un nombre sur l’icône** (`pill/face.rs`) : 1 à 9, puis « 9+ », rien à zéro. Le même sur son visage dans la barre des tâches
  (AP-126) et sur la cloche (`notifications.setWaiting` de socle-ui, D-878). Il vient du cœur : `view.cards`.
- **Une nouvelle : une phrase, puis elle se range.** Le compteur la garde ensuite. Une question s’ouvre en pop-up (AP-150).
- **Un clic sur l’icône ouvre la pile et les agents** (`pill/stack.rs`, `Companion` de socle-ui). La carte de devant est un résumé
  court (AP-155).
  Répondre ou fermer amène la suivante. « 1 sur 20 » ouvre la liste, une ligne par carte.
- **L’ordre** : ce qui retient un agent (accords, questions), les pannes, puis le plus récent.
- **Une forme par genre** (`features/pill/cards.tsx`), un seul choix en avant, chaque geste avec son info-bulle (AP-155) :

  | Carte | En avant | Discret |
  |---|---|---|
  | Accord | Autoriser | Refuser, conversation |
  | Question | l’action de l’agent, des réponses égales, ou une ligne par choix | Répondre… |
  | Lettre à valider | son action (« Envoyer ») | Autre chose… |
  | Réponse longue, entière | aucun | Répondre…, copier, arrêter la voix |
  | Mails, contenus | aucun | copier |
  | Images | aucun | ouvrir, dossier, copier |
  | Un document | Ouvrir dans l’application, si le format ne se montre pas | ouvrir, dossier, copier |
  | Plusieurs documents | Copier les 5 | les mêmes icônes par ligne |
  | Panne | Réessayer | copier l’erreur, conversation |
  | Nouvelle simple | aucun | conversation |

- **Des réponses longues : chaque ligne est le bouton** (D-897 de socle-ui, choisi sur maquette le 2026-12-27). Des réponses
  courtes qui tiennent sur une ligne restent des boutons. Sinon, ou avec un détail, ou pour des éléments à prendre : une
  ligne par choix, avec sa lettre, son texte entier et son détail. Rien n’est répété dessous ; « Ajouter une note » reste un
  bouton. La liste défile avec le texte. La carte et le centre ont le même dessin et le même ordre : les éléments ou les
  choix, puis les boutons.
  - « A », « option A », « la première », 1 et la touche A prennent le même choix, à la voix (`questions::interpret`, cinq
    langues) comme au clavier. « Il a raison » n’est pas un choix. Pendant une saisie, la touche écrit sa lettre.
  - L’agent reçoit le texte du choix, jamais la lettre. `ask_user` lui demande des libellés de 4 mots au plus, le détail à part.
- **Au centre, un seul moyen** : la petite icône « Ouvrir au centre de l’écran », à côté de la croix (AP-155). Elle paraît quand la
  carte plie un de ses textes ; un contenu a son lien (AP-163). Un fichier s’y ouvre seulement si `viewer::shown_as` connaît son format. Un agent donne un
  fichier avec `show.file`, ou `--show devis.pdf`.
- **Un clic sur le corps d’une carte n’ouvre rien.** Ni l’application ni la grande vue ne s’ouvrent seules.
- **Fermer une question la range** (AP-150). Écartée depuis la liste, elle ne revient pas : l’agent reçoit « fermée sans
  réponse » au tour suivant, jamais une erreur. Une automatisation qui attend reçoit la même réponse. Une carte d’accord du
  harnais garde sa règle : × la passe derrière.
- **Répondre dans un fil ferme la question** (`pill/typed.rs`), pareil pour Claude Code, Codex et OpenCode : elle quitte la pile, la
  pastille et le compteur dès l’envoi. Un envoi refusé la rend. L’agent lit à quelle question ces mots répondent ; une action
  préparée qui n’est pas partie lui revient. Un message répond à une seule question : celle qu’il nomme (« 14 h »), sinon la dernière
  posée dans ce tour. Une question plus vieille part sur un oui ou un non clair ; sinon elle reste, et l’agent dit avec
  `pill_gesture` si ces mots y répondaient (AP-117). Même règle pour des mots écrits dans la carte d’un agent, pour une vue de
  conversation, et pour le fil d’Alfred quand la question vient d’un autre agent.
- **Une nouvelle simple compte jusqu’à ce qu’elle soit lue** : devant dans la pile, ou vue dans la cloche. Un contenu, une panne
  ou une question attend son geste.
- **« Tout fermer »** s’annule pendant 5 secondes. Les cartes d’accord restent ; les questions sont rangées.
- **Un agent** : un clic montre son plan et ce qu’il fait, dans la même carte, avec « Lui parler… » et « Arrêter ». Un second clic la
  referme. Un double clic ouvre l’application sur sa conversation, sur Windows et sur le Mac. Le premier clic n’attend pas le second.
- **Des mots écrits dans une carte** partent à celui qui parle, sans passer par Alfred (`pill.stack`, action `tell`).
- **La cloche et la pile sont la même chose** (`features/pill/bell.ts`). Retirer une ligne ferme sa carte. Traiter une carte lit sa
  ligne. Les messages propres à l’application (« Copié », « Archivé ») gardent leur ligne, mais n’entrent pas dans le nombre.
- **Clavier.** Ouverte seule ou non, la pile ne prend le clavier que si l’utilisateur le demande : raccourci de la barre, champ ouvert, « Voir » de la
  cloche. ← → changent de carte ; 1, 2, 3 ou la lettre d’une ligne répondent ; V voit ; C copie ; Suppr ferme ; Maj + Suppr ferme tout ; Échap range sans rien perdre.
- **Voix.** « Montre mes notifications », « la suivante », « la précédente », « montre-le », « réponds oui », « ferme », « ferme tout ».
- **La suite va à la carte de devant** (AP-127) : « réponds-lui que oui » part à son agent, sans le nommer.
- **Copier** passe par le cœur (`pill/clipboard.rs`) : la fenêtre n’a pas le clavier, le navigateur refuserait. Copier laisse la
  carte ; répondre ou ouvrir le seul fichier la range.
- **Chemin de chargement.** Les cartes arrivent avec l’état de la pastille, sans requête. Seules les images se lisent ensuite, pour la
  carte de devant ou la liste ouverte. Lente ou illisible, une image ne retient pas sa carte.

### AP-131. La mémoire est activée pour tout le monde

Demande d’Alexandre du 2026-12-24 : « Oui, la mémoire de base doit être activée pour tout le monde. » Remplace « à la demande » et
« désactivé » par défaut de la mémoire. Détail, reprises et mesures : `docs/memoire.md`, « Activation ».

- **Activée d’office** pour tous les modules et tous les agents, ceux ajoutés plus tard compris.
- **Une coupure reste une coupure** : pause, interrupteur général éteint, module en « jamais ». La reprise des anciens réglages se
  fait une seule fois.
- **Le privé reste dehors** : module secret, modèle réservé aux modules secrets, coffre, données d’exemple. Les accords des réunions,
  des voix et « Envoyer dans la mémoire » ne changent pas.
- **Dit une fois**, par une notification qui reste : ce qui est noté, le dossier, où couper. Pas de bandeau.
- **« Retiens que… » avec la mémoire coupée** : l’agent dit qu’elle est coupée et où l’activer, jamais « c’est noté ». Même consigne
  pour Claude Code, Codex et OpenCode. Rien n’est refusé à l’agent : `saved: false` est une réponse, avec un `hint`.
- **Aucune dépense cachée** : ni téléchargement, ni service en ligne tant que l’utilisateur n’a pas choisi le modèle de la mémoire.

### AP-134. Alfred parle seulement si c’est nécessaire

Demande d’Alexandre du 2026-12-25 : « il est un peu trop bavard... j’aimerais qu’il me parle que si nécessaire ». Modifie AP-11,
AP-51, AP-53, AP-66 et AP-89.

- **Trois cas où il parle.** L’utilisateur lui a parlé : le résultat, une fois, même s’il vient plus tard. Une question bloque un
  travail que l’utilisateur a demandé. L’utilisateur a demandé à entendre quelque chose (« lis-moi », « préviens-moi à voix haute »).
- **Le reste se voit** : la barre, la pile (AP-130), le fil. Rien ne se perd. Ce silence ne montre pas l’icône d’AP-89.
- **Une seule décision**, à la fin de chaque tour (`voice/reply.rs`, `phrase`), selon l’origine de la demande : `voice`, `typed` ou
  `background`. Elle vient de ce qui existait : la consigne « Demande vocale » jointe à une demande dite. Un travail confié, un
  worker et leurs retours suivent la demande qui les a lancés, pas la dernière écrite.

| Prise de parole | Sort |
| --- | --- |
| Réponse à une demande dite (pastille, page Agent) | Dite : la phrase de `alfred say`, sinon le premier paragraphe court |
| Retour d’une mission ou d’un worker demandé à la voix | Dit une fois |
| Question qui bloque un travail demandé (voix ou clavier) | Dite une fois ; au clavier, muette si la conversation est à l’écran |
| `alfred say --aloud`, `alfred notify --say` | Dits : l’utilisateur a demandé à entendre |
| Récit (AP-129), conversation à la voix, « Dire » en réunion, essai d’une voix | Dits, sans changement |
| `voice.speak` d’une page ou d’une fonction | Dit : appel explicite du module |
| Demande tapée dans la pastille | Muette, sauf « Et quand j’écris dans la pastille » |
| Demande tapée dans la page Agent, et ses retours | Muets |
| Retour d’une automatisation, contenu de fond, « Me prévenir quand elle agit » | Muets, montrés |
| Question d’un passage d’automatisation | Muette, la carte se montre |
| Échec d’un travail de fond | Muet, montré |
| Grande vue qui ne s’affiche pas (AP-133) | Montré ; dit seulement si l’ouverture a été demandée à la voix |
| Notification d’un module (`shell.notify`) | Muette, aucun réglage ne la fait lire |
| Telegram, messages entre agents, suivis | Muets |
| « Je m’en occupe », « je confie à… », attente d’un worker | Muets |
| « J’ai répondu dans la conversation. », « J’ai préparé une réponse… » | Muets, sauf dans la conversation à la voix, où rien d’autre ne signale la réponse |

- **Deux phrases pour la même chose** : la question seule se dit si elle contient déjà la phrase de `say`.
- **Les textes aussi.** Consigne d’Alfred et des agents : court, le résultat d’abord, ni préambule, ni récapitulatif, ni politesse
  finale. Un contenu demandé reste entier. Même consigne pour Claude Code, Codex et OpenCode. Rien n’est refusé ni coupé.
- **Aucun réglage à toucher.** L’interrupteur « quand une notification arrive » n’avait plus d’effet : retiré le 2026-12-26, avec
  l’accord d’Alexandre. Un ancien enregistrement qui le porte se lit toujours.
- **Limites.** Une question de plus de 200 caractères ne se dit pas. Une automatisation dont la consigne porte déjà `--say` parle
  encore.
- **Non vérifié** : la vraie voix, un vrai harnais, Windows.

### AP-132. Une clé du coffre appartient à un skill

Demande d’Alexandre du 2026-12-24 : « Dans la partie code mode on pourrait utiliser le coffre pour injecter des clés, mais
uniquement à l’intérieur du script, ce qui fait que l’agent ne verrait pas les clés. » Puis : « Quand on a une clé associée à un
skill, on ne peut pas utiliser cette clé autre part. » Un skill, un script gardé et une automatisation suffisent donc pour un
service à clé, sans module.

- **La forme** : `await api.skills.telegram(["envoyer", texte], { secrets: { TELEGRAM_TOKEN: "telegram" } })`. À gauche la variable que
  lit le script, à droite le nom de la clé dans le coffre. `api.skills.envoyer([texte], …)` marche aussi. Pour un identifiant et son
  mot de passe : `"compte.username"` et `"compte.password"`.
- **Un seul propriétaire** (`skill_keys.rs`, table `vault_owners`) : un skill, ou personne, et la clé suit alors la règle des comptes,
  inchangée. Le type est dans la donnée, d’autres viendront. L’identité du skill est son dossier réel et la naissance de ce dossier,
  ou son paquet APM. Le nom seul ne suffit pas : un homonyme ou un dossier recréé ne reçoit pas la clé.
- **Où elle entre** : l’environnement du seul processus de la commande, lancé par le cœur, dans un script, un script gardé ou une
  automatisation, dans tous les modes et avec les trois harnais. Jamais dans les arguments, un fichier, le Journal ou une erreur.
- **Où elle n’entre pas** : un autre skill, un programme du poste, `api.run`, `api.alfred`, le terminal du harnais, un compte, une page.
  Un module posé sur le skill la nomme pour une commande du skill ; il ne la reçoit pas.
- **Ce que l’agent en sait** : son nom, par `alfred api`. Il prépare la ligne par `alfred vault_store` avec `skill` et sans valeur.
  L’utilisateur colle la clé dans Réglages › Comptes. L’agent ne change jamais le propriétaire d’une clé déjà prise.
- **Changer de propriétaire** : Réglages › Comptes, « Donner la clé à un skill ». La fenêtre dit qui la perd. Un compte qui la perd
  reste approuvé, sans clé : ses pages, ses fonctions et ses automatisations s’arrêtent jusqu’à une autre clé.
- **Masquage** : ce que le programme écrit est relu avant d’être rendu. La clé est masquée telle quelle, en adresse, en JSON, en base64,
  en hexadécimal, et par morceaux pour une adresse secrète.

Limites, à dire telles quelles :

- Relier une clé à un skill, c’est faire confiance à ses scripts. Un script qui transforme la clé autrement, l’écrit dans un fichier
  ou l’envoie ailleurs n’est pas arrêté. En « Ne jamais demander », l’agent peut modifier ces scripts.
- Un programme du même utilisateur peut lire l’environnement d’un autre processus pendant qu’il tourne.
- Une clé de moins de 4 caractères n’est pas masquée.
- Un skill recréé ou déplacé à la main se relie à nouveau. Un skill à fonctions décrites (`alfred.skill.json`) ne reçoit pas de clé
  par son module, seulement en Code Mode.

### AP-133. Jamais de fond flou sans contenu

Défaut vu par Alexandre le 2026-12-25 : « Il essaye de me montrer des choses, le fond se floute mais rien ne s’affiche. »

- **La cause.** Un contenu ouvert depuis la pile laisse la pile ouverte dessous. Le cœur donnait alors à la page la question de la
  pile, pas celle du contenu, ou aucune. La page n’avait rien à dessiner, et le fond montait seul après 1,5 s.
- **La correction** : un contenu ouvert en grand passe devant tout (`Pill::shown`).
- **Le filet** (`pill/opening.rs`, `pill/veil.rs`) : le fond ne monte que si la page a dessiné. Elle tarde plus de 1,5 s : sa fenêtre,
  invisible, laisse passer les clics. Au bout de 5 s, si son rendu échoue ou si macOS arrête la page, la vue se ferme. Le contenu
  attend dans la pile, et Alfred montre pourquoi (à la voix : AP-134). Une mise en forme en échec laisse le texte brut.
- **Lu une fois dessiné** : ouvrir ne suffit plus. Fermé avant le dessin, un contenu reste non lu, dans la pile et dans la cloche.
- **Le journal** dit la cause en mots fixes, avec le genre de l’erreur et ses lignes de code. Jamais le contenu ni le message.
- **Non vérifié** : Windows. La page arrêtée par le système n’y est pas signalée par Tauri.

### AP-135. Le fil suit la fiche, quel que soit le chemin

Défaut du 2026-12-26 : la fiche d’un agent disait Haiku après `propose_agent`, son fil restait sur Opus. Le fil ne copiait la
fiche qu’à sa création et au choix fait dans le panneau. Étend AP-115.

- Un changement de harnais, de modèle ou d’effort sur la fiche (`propose_agent`, formulaire, panneau) vaut à la demande
  suivante. L’écran le montre tout de suite. Un tour en cours, et un message glissé dans sa réponse, finissent sur l’ancien.
- **Le dernier choix explicite gagne.** Un modèle choisi sous la saisie tient tant que la fiche ne change pas ensuite
  (`Conversation.card`, `cardSettings.ts`).
- Un fil d’avant cette règle prend la fiche une fois, si elle nomme un harnais. Une fiche qui perd son harnais rend le
  réglage par défaut.
- Un autre harnais, ou le retour au modèle par défaut, ouvre une session neuve qui rejoue l’historique. Un autre modèle du
  même harnais reprend la session.

### AP-136. « Tout voir » agrandit une carte coupée

*Remplacé par AP-155 (2026-12-27) : une carte ne s’agrandit plus sur place. Elle reste courte, et la petite icône ouvre tout au
centre de l’écran.*

- La fenêtre de la pastille fait 460 px à gauche de l’icône et 240 à droite (`pill/stage.rs`).

### AP-138. Alfred confie avant d’enquêter, et reste disponible

Demande d’Alexandre du 2026-12-26 : « Alfred fait beaucoup trop de choses au lieu de sous-traiter […] Soit il fait des
actions très rapidement, soit il lance un sous-agent dans sa conversation. » Mesuré : 41 s d’enquête avant de confier à
Builder ; 138 s et 30 actions pour créer un agent lui-même.

Consigne seulement (`src/features/agent/store.ts`), pour les fils où l’utilisateur parle à Alfred. Délégués, agents de
métier, pages, modules et passages gardent leurs consignes.

1. Premier geste : trier, avant toute lecture ou commande.
2. En direct : réponse connue, ou une à deux commandes rapides (15 s). Après deux commandes, confier la suite.
3. Construction ou défaut : Builder tout de suite, sans enquête ni question.
4. Domaine d’un agent : cet agent tout de suite.
5. Le reste : un worker en arrière-plan. Il ne parle pas à l’utilisateur.
6. Après avoir confié : une phrase au plus, fin du tour, sans attendre.
7. Plan seulement pour son propre travail.

Le résultat d’un sous-agent fini pendant une autre demande est rendu après elle. Codex : le cœur le garde tant qu’un
`wait_agent` ne l’a pas lu, et réveille la conversation 1,5 s après la réponse ; « Arrêter » ne réveille pas. OpenCode :
l’exécution qu’il lance lui-même est suivie jusqu’à sa fin.

### AP-137. Ce que l’utilisateur écrit part pendant le tour

Demande d’Alexandre du 2026-12-26 : « quand j’envoie un message pendant qu’Alfred travaille, il est mis en attente ». Il
doit partir directement. Remplace, pour ses messages, la règle de OneApp « arrêter la réponse puis envoyer ».

- Écrit ou dicté, depuis la pastille, une page, une réponse proposée ou une vue : le message est remis dans le tour en
  cours (`sendUserMessage`, `userWords.ts`). L’agent le lit à sa prochaine étape. Il paraît aussitôt dans le fil.
- **Il n’arrête jamais le travail.** « Arrêter » reste une action à part.
- S’il ne peut pas partir à cet instant (accord, question, session qui s’ouvre ou reprend, envoi précédent en cours), il
  reste « Envoi en cours » et part à la première occasion, par événement. Un seul à la fois, dans l’ordre d’envoi.
- **Le harnais refuse** : refus net, il attend l’étape suivante. Échec sans réponse claire, il attend l’accusé
  (`clientId`). Sans accusé à la fin du tour, il part dans son propre tour.
- **Fin du tour.** La fin qui arrive pendant l’envoi attend de savoir à qui elle revient. Claude Code et OpenCode ouvrent
  eux-mêmes la suite : la première fin n’est pas la sienne. Déjà lu (Codex, accusé « traité »), la réponse le couvre et
  passe sous lui. Missions, automatisations, pastille et voix prennent la fin de cette réponse.
- Une fin mise de côté n’est pas perdue : absorbé sans texte, aucune suite ne vient. Sans événement du harnais pendant
  20 s, le tour finit (surveillance du silence, passée toutes les 10 s). Un accusé « traité » évite l’attente.
- **Une suite tardive n’est jamais perdue.** Cette fin prise faute de suite n’annonce rien. Le tour se rouvre au premier
  événement de réponse, puis finit normalement, avec annonce et voix. Après un nouveau message, la suite reste sous son
  tour tant que Claude Code n’a pas accusé réception du suivant. Ce
  suivant reste lui aussi à rouvrir après sa fin : sa propre réponse n’est jamais perdue.
- Deux demandes de la pastille dans la même réponse : la dernière seule la montre et la dit.
- **Après « Arrêter » ou une erreur**, un message pas encore remis reste dans la file, visible.
- ⌘/Ctrl + Entrée met toujours en file. Comptes rendus, messages entre agents, suivis, missions et passages attendent la
  fin du tour, dans leur ordre ; un message de l’utilisateur passe devant eux. La précision d’une coordinatrice ne change
  pas.

### AP-148. Écran éteint ou fenêtre cachée : un script garde son rythme (2026-12-26)

**Cause, prouvée.** Page cachée, WebKit met son processus en priorité de fond (priorité 4). Il ne remonte que pendant un
`evaluateJavaScript`, quelques millisecondes. Sur un Mac chargé, la page attend alors son tour ; le processus principal,
lui, reste à l’heure. Sonde Swift (même page, mêmes réglages, application accessoire), 30 processus qui calculent sur 15
cœurs, 160 s, pires valeurs en secondes :

| Variante | attente de 5 s d’un cadre | attente de 5 s de la page | calcul de 0,3 s |
| --- | --- | --- | --- |
| sans rien | 57,4 | 60,9 | 54,3 |
| `NSProcessInfo` (avec ou sans `latencyCritical`) | 5,9 et 59,2 | 59,6 et 64,4 | 53,5 et 58,4 |
| préférences privées de WebKit | 5,8 | 59,6 | 54,2 |
| appel JavaScript gardé ouvert | 5,4 | 9,5 | 3,2 |

**Ce qui change.**

- `busy.rs` et `busy.m` : pendant qu’Alfred travaille, chaque webview garde un `callAsyncJavaScript` en attente (WebKit la
  tient au premier plan) et le processus une activité contre App Nap, qui laisse le Mac dormir. Compté, rendu au dernier
  travail. Travaux : demande à la page (`ask_ui`), passage d’automatisation (hors « En continu »), tour d’agent, micro
  ouvert (dictée, conversation, réunion).
- Les 60 s d’un script partent quand la page le commence (`agentCode.started`). Départ jamais venu : 120 s, « Le script
  n’a pas pu démarrer. ».
- Une minuterie du cœur (2 s) rend au script le temps où le Mac a figé, 60 s au plus.
- Fenêtres de page et d’agents : `backgroundThrottling` désactivé, comme la fenêtre principale (macOS 14 et plus).
- Une écoute « En continu » qui échoue repart seule, et prévient après 60 s de panne (A-35, inchangé).

**Coût.** Page qui ne fait qu’attendre, 300 s : processeur de la page et du processus, environ 0,05 s chacun, avec comme
sans le maintien.

**Non vérifié.** Écran éteint (il ne s’est pas éteint pendant le travail). La vraie application. Windows : le départ des
60 s est le même ; rien n’empêche la mise au repos de WebView2 (`backgroundThrottling` n’y existe pas).

### AP-149. La grande fenêtre ne s’ouvre que si on la demande (macOS)

Demande d’Alexandre (2026-12-26, dite deux fois) : « À chaque fois que tu me fais voir quelque chose ou je clique sur une
notif, ça ouvre Alfred alors que j’ai pas envie. » Le contenu s’ouvre seul, par-dessus l’application en cours. Complète AP-144.

- **Deux causes dans la grande vue.** `set_focus` active toute l’application (tao). Une page née `focused(true)` aussi, même
  dans une fenêtre cachée (wry). La grande vue naît sans focus, puis prend le clavier par `alfred_take_keyboard`. Fermée, le
  clavier revient à l’application en cours. Windows garde `set_focus` : il ne remonte pas la grande fenêtre.
- **⌘H.** La pastille et la grande vue ont `canHide = NO` : elles se montrent sans démasquer Alfred.
- **Une carte n’ouvre jamais l’application.** « Voir » n’envoie plus la conversation. Un contenu qui n’est plus gardé : le
  texte de la carte s’ouvre en grand. Sur la phrase d’une réponse et une panne d’écoute, « Ouvrir » devient « Ouvrir la
  conversation ».
- **Voix et texte.** « Montre » reste dans la grande vue. « Ouvre Alfred » ou « ouvre la conversation » ouvre l’application.
- **Notification.** macOS redemande Alfred : si le centre de notifications le demande, la pile s’ouvre et Alfred rend le
  devant à l’application d’avant. Tout autre expéditeur ouvre la fenêtre, et son nom va au journal. La pile s’ouvre sur sa carte
  la plus récente : la bibliothèque ne dit quelle notification a été cliquée qu’avec un fil bloqué par notification.
- **Une seule porte.** `background::reveal_main` reçoit sa raison. `journal_local` l’écrit en toutes lettres. Un essai Rust échoue pour tout autre
  `set_focus` ou `reveal_main`.
- **Mesuré** en copie isolée, une autre application devant, « Lire ici » puis Échap, grande fenêtre derrière, fermée, réduite et
  masquée : 0.1.14, 49/72 ; après, 72/72. Les boutons sont pressés par l’accessibilité, sans vraie souris. Derrière,
  fermée et réduite : note avec ⌘A et ⌘C 72/72, choix, « Ouvrir » et croix 69/69, carte « suite » 60/60 ; `open` et un second
  lancement ouvrent la fenêtre. Masquée n’est mesuré que pour « Lire ici ».
- **Vu, non lié, non changé.** Dans la grande vue, Échap ne ferme pas tant que le curseur est dans la note (déjà en 0.1.14).
- **Non vérifié** : un vrai clic sur une notification (qui envoie `rapp`, et s’il l’envoie), Windows.

### AP-158. Une question répondue quitte le Mac

« Il y a des questions auxquelles j’ai répondu et les notifications sont encore sur mon Mac. » Cas réel : Alfred demande par
un bloc `alfred-question`, l’utilisateur répond sur Telegram, l’agent Messages porte la réponse à Alfred comme une
information. Aucun chemin ne retirait la question, et aucun outil ne le permettait. Complète AP-114, AP-117, AP-130 et AP-150.

- **`close_question`** (`alfred close_question [<id>] [--answer "…"] [--reason answered|replaced|expired]`,
  `pill/closing.rs`). Sans `id` : la seule question en attente de cet agent, sinon la liste, sans rien fermer. Alfred voit
  celles de tous. La sienne part sans le relancer. Celle d’un autre agent ou d’une automatisation : avec `answer`, la réponse
  part à celui qui attend, et un envoi raté la rend ; sans, il apprend qu’elle est fermée. L’action préparée n’est jamais
  lancée. Une question déjà partie n’est pas une erreur. Un accord du harnais se répond sur sa carte.
- **La consigne au bon moment.** Une information ou une réponse d’un autre agent, et un message d’automatisation, partent au
  harnais avec les questions qui attendent : cinq au plus, les plus récentes, avec leur id. Celles du destinataire, toutes
  pour Alfred. Lu au dépôt, hors du texte que montre le fil, pour les trois harnais. La description d’`ask_user` le dit aussi.
- **Remplacée.** `ask_user` accepte `replaces: <id>` : l’ancienne part quand la nouvelle entre. La réponse de l’outil liste
  les autres questions de la conversation. Rien ne part sur la ressemblance.
- **Posée deux fois**, par `ask_user` et dans le texte, avec les mêmes mots : répondue une fois, les deux partent.
- **Périmée.** Conversation supprimée ou archivée, agent supprimé, automatisation supprimée, passage arrêté : ses questions
  partent. Aucune limite de temps.
- **Ne change pas.** Des mots dits devant une question rangée vont à Alfred avec elle (AP-117).
- **Notification du système.** Le module de notifications ne sait pas en retirer une sur macOS ni sur Windows. La question
  d’une demande née dans la pastille est déjà une carte : la fenêtre n’envoie plus de notification du système en double. Elle
  en envoie encore une quand la pastille ne porte pas la question.

### AP-159. La phrase dite et la question sont dans la conversation

*Modifié par AP-167 : un contenu montré hors passage laisse aussi une ligne « À voir » dans le fil.*

Demande (2026-12-27) : « Je veux que ça soit comme dans une conversation normale, sauf qu’il y a un encadré spécifique pour
la phrase que tu dis et c’est dans la conversation. […] ce n’est pas un appel à un outil. » Remplace la forme écrite d’AP-66
et d’AP-153, et l’outil de parole d’AP-11.

Cause : la question d’`ask_user` n’existait que dans l’appel d’outil. La voix l’ajoutait à la phrase dite, et le fil
écrivait cette phrase dans une carte d’échange entre agents, « Alfred → vous, à voix haute ».

- **La question est un message.** `ask_user` l’écrit dans le fil (trace `asked`, `questions::written`) : contexte,
  question, éléments, choix et boutons, avec les lettres quand la carte les liste. Aucun contenu entier. Un autre agent
  l’ouvre par son nom. Rien pour un accord, un contenu montré sans question, une question écrite dans la réponse, la
  réunion et l’étape « Demander à l’utilisateur ».
- **Où elle se lit.** Le fil d’Alfred les montre toutes, sauf une question d’Alfred posée hors de son fil. Un autre fil
  montre les siennes (`roster.traces` avec `conversation`). La question d’un délégué est chez sa coordinatrice. Celle
  d’un passage n’écrit plus de ligne « Information » en plus.
- **Dite, elle porte une étiquette** dans ce message (forme C, choisie par l’utilisateur ; socle-ui 9.22.0, D-900), avec « Réécouter », même après un redémarrage (colonne `say`).
- **Une phrase écrite nulle part** devient un message d’Alfred, surligné, anciennes traces comprises. La comparaison se
  fait phrase par phrase, par mots entiers, avec la réponse du tour et les questions du tour. Seules les phrases absentes
  s’écrivent. L’origine (« Automatisation « X » ») est à côté de l’heure.
- **Parler sans outil.** L’agent marque sa réponse : `<say>` se dit pour une demande vocale, `<say aloud>` pour toute
  demande (« lis-moi à voix haute »). Les marques ne se voient jamais. `say` sort de l’aide ; `alfred say` marche encore
  et répond avec la marque en `hint`. Claude Code, Codex et OpenCode font pareil. `notify --say` et `ask_user --say` ne
  changent pas.
- **Limite** : la carte décide à l’écran si des boutons courts tiennent sur une ligne. Le cœur l’estime à 40 caractères
  pour mettre les lettres.
- **Non vérifié** : la vraie voix, un vrai modèle, la vraie application, Windows.

### AP-162. Agrandir une pop-up la ferme

*Modifié par AP-167 : fermer le centre ne jette plus le contenu : il reste près de l’icône.*

« On voit le bouton agrandir […] ça serait bien que le pop-up se ferme du coup, vu qu’on passe sur un truc plus grand. »
Complète AP-90, AP-150 et AP-155. Cœur seulement : `pill/stack.rs` (`stack_seen`).

- **Cachée, pas repliée.** Au centre de l’écran (contenu ou réunion en grand), la pile ne se voit pas. Son état reste. Fermé
  sans répondre, sa carte revient. Une question d’Alfred sur une voix de la réunion reste devant elle (AP-114).
- **Échap** ferme d’abord le centre, puis replie la pile. **Un clic sur l’icône** ferme tout.
- **Répondre au centre** : la carte suivante revient, sinon rien ne reste. Envoi raté : la vue revient avec l’erreur.
- **Un geste qui demande la pile** (clic sur un agent ou une phrase, « mes notifications », « Voir ») ferme le centre.
- **`pill.show` avec `item: ""`** montre le texte de la question, même quand elle a des contenus. « Suivant » va au premier.
- **Non vérifié** : la vraie application, la vraie voix, Windows.

### AP-165. Alfred crée, modifie et supprime les agents

« Faut que tu puisses modifier, supprimer, mettre à jour, créer. » (27/12). « Pourquoi l’agent Telegramme n’est toujours pas
supprimé ? » : aucun outil ne retirait un agent.

- **Modifier.** `propose_agent --id <id>` change les seuls champs donnés, couleur (`hue`) et mémoire (`memory`) comprises.
  Règles : `agent_rules`. Image et logo : `set_agent_icon`.
- **Annuler** (`agents/agent_roster/undo.rs`). Un seul mécanisme : toute écriture d’une fiche (outils, `request_folder`, Réglages) garde la
  fiche d’avant, et `widen_agent --id <id> --undo` la rend entière, image, dossiers et mémoire compris. Un seul niveau.
- **Retirer** (`agents/agent_roster/trash.rs`). `remove_agent --agent <id> --check` rend ce qui dépend de lui sans rien changer. Sans
  `--check`, le travail en cours s’arrête et la fiche part. `--heir <id>` : automatisations et scripts continuent chez le
  repreneur, qui reçoit les skills, modules et dossiers qui lui manquent, et les notes du carnet. Un script qui lance encore
  l’ancien nom arrive chez lui. Sans repreneur : automatisations en pause, jamais effacées. Aucun refus : seules erreurs,
  agent ou repreneur inconnu, Alfred et Builder sans fiche.
- **Rendre.** 30 jours dans `trash/agents/` des données d’Alfred, `restore_agent --agent <id>`. Réglages › Agents passe par
  le même chemin, avec « Annuler ».
- **Secrets.** Les clés restent dans le coffre. La réponse nomme les skills à qui des clés sont reliées, rien d’autre.
- **Consignes, pas contrôles.** À la demande de l’utilisateur seulement. S’il a nommé l’agent et dit « supprime », pas de
  seconde question. Un agent n’étend pas ses propres accès.

### AP-166. Un lien suivi prend la place de la vue

*Modifié par AP-167 : après un lien suivi, ce qui montrait le contenu se retrouve près de l’icône.*

« Je clique dessus, c’est dommage que ça ne termine pas le truc en ouvrant Prime Video. » (27/12). Complète AP-162.

- **Fermer.** Un lien du web ou de courriel, au centre, dans la pop-up ou dans la barre, s’ouvre au premier plan. Puis ce qui
  le montrait se ferme (`pill.link`, `leave_for_link`). La question n’a pas de réponse : au centre, sa carte revient ; dans la
  pop-up, elle se range dans l’icône.
- **Ne pas fermer.** Le lien ne s’ouvre pas : la barre dit pourquoi. L’utilisateur dicte ou écrit. Autre chose a pris la place
  pendant l’ouverture. L’adresse est sur ce poste (`localhost`) : une maquette se compare à côté.
- **La bonne application** (`links.rs`, `links.m`). Prime Video déclare `app.primevideo.com`, mais macOS envoyait l’adresse au
  navigateur : il faut lui demander l’application (`requiresUniversalLinks`). Sans application, l’application par défaut
  s’ouvre. Aucune liste de sites. Le fil d’une conversation fait de même (`links.open`). La connexion à un service reste
  dans le navigateur (`openExternal`). Windows : inchangé, le système choisit.

### AP-167. Tout ce qui attend se retrouve près de l’icône

Demande (2026-12-27) : « Si je clique sur le lien, du coup, le panneau disparaît, mais je n’ai pas moyen de le retrouver. » Puis
« il faut que j’arrive à retrouver, quand je n’ai pas donné de décision ». Cœur : `pill/kept.rs`.

**Règle.** Ce qui attend se rouvre d’un clic sur l’icône, même après un lien, une fermeture ou un redémarrage. Seule une
décision ou un « écarter » le retire.

*AP-182 : le résultat réussi d’une question répondue ne passe plus « à retrouver ».*

- **Fermer une vue ne jette rien** (×, Échap, icône, « ferme », lien). Ce qui attend quelque chose de l’utilisateur reste
  compté. Le reste est « à retrouver », marqué « déjà ouvert ». Après un lien, ce qu’il avait demandé à voir reste compté,
  et son contenu redevient non lu. Jamais deux cartes pour un même contenu.
- **Une information sans action** part de l’écran comme avant (30 s au plus) et passe « à retrouver » : les 5 dernières,
  24 heures (*une heure depuis AP-176*). Lue dans son fil, elle part, sauf si elle a un contenu.
- **Deux parts.** Le compte (icône, cloche : `View.awaiting`) ne compte que ce qui attend. La pile ouverte montre d’abord ce
  qui attend, puis « à retrouver ». Une pop-up sortie d’elle-même ne montre pas « à retrouver ».
- **L’icône.** Sans rien d’attendu, un clic ouvre la pile : une carte seule, ou la liste. Une réponse plus récente que la
  dernière carte fermée passe devant. Les agents restent visibles.
- **Retirer** : ×, Suppr, « ferme », × de la liste, « Tout fermer » (« Annuler » rend chaque carte à sa part), retrait dans
  la cloche.
- **Redémarrage.** Le réglage `pill.cards` garde les deux parts, écrit en arrière-plan à chaque changement. Rien ne surgit.
  Réglage absent : la reprise d’avant. Illisible : un avertissement au journal, puis la reprise d’avant. Le contenu d’une
  carte n’est ni évincé ni purgé tant que la carte existe.
- **Un contenu montré** hors passage laisse dans le fil « À voir : titre ». Le lien le rouvre (`#contenu:<id>`). Contenu
  disparu : un message le dit.
- **Un tour coupé par le redémarrage** donne une carte de panne, « Travail arrêté par le redémarrage », avec la demande et
  « Réessayer ». Une par conversation, une seule fois. Ni automatisation, ni délégué repris, ni tour arrêté par
  l’utilisateur. Alfred ne relance rien.
- **Limites.** Une question d’Alfred sur la réunion ne survit pas au redémarrage (elle meurt avec la réunion). « Tout
  fermer » depuis une pop-up ne retire pas les cartes « à retrouver » qu’elle cache. Les cartes déjà ouvertes n’ont pas de
  limite de nombre.
- **Mesures** (build de test) : 200 cartes de 12 000 caractères, vue et réglage en moins de 1 ms chacun, réglage de 2,4 Mo.
  Chercher les tours coupés dans 2 000 conversations de 100 Ko : 35 ms.
- **Non vérifié** : la vraie application, la vraie voix, la coupure d’un tour sur de vraies données, Windows.

### AP-168. Une page HTML montrée se voit comme une page

Demande (2026-12-28) : cinq diapositives montrées au centre s’affichaient géantes, coupées et sans image. Cause : la grande vue
les rendait comme un courriel (`HtmlContent`), sans `<html>` ni `<body>`. Leurs styles se perdaient, et `100vw` valait la
fenêtre d’Alfred. socle-ui 9.23.0 (D-902) ajoute une vraie page web. Un courriel ne change pas.

**Règle.**

- **Une diapositive se voit entière**, en 16:9, au plus grand qui tient, avec ses images et ses animations. Une diapositive
  aux dimensions fixes (1920 × 1080) se réduit à la place.
- **Une page longue se lit** à la taille normale et défile : molette, haut et bas, Page préc. et suiv.
- **Ni script, ni réseau.** La page est dans un cadre isolé. Ses images du disque se cherchent dans son dossier.
- **Un lien suivi** prend la place de la vue, comme ailleurs (AP-166, AP-167).
- **Le clavier reste à la vue** : Échap, flèches, Début, Fin, chiffres. La page n’a ni survol ni sélection de texte.
- **Poids.** Un fichier HTML se lit jusqu’à 24 Mo, pour ses photos intégrées (`viewer.rs`). Les autres textes gardent 2 Mo.
- **Non vérifié** : la vraie application, Windows.

## Ordre de réalisation

1. AP-1 : arrière-plan.
2. AP-2 : raccourci et pastille.
3. AP-3, AP-4, AP-5 : questions, calque flouté, accord.
4. AP-6 à AP-9 : agents.
5. AP-10 : activités en arrière-plan dans la pastille.
6. AP-11 : réponse vocale, seulement l’utile.
7. AP-12 : conversation vocale continue.
8. AP-13 : Alfred répond en réunion.
9. AP-15 : section Agents du menu, un fil par agent, sessions derrière le fil.
10. AP-14 : les capacités d’Alfred servent aussi aux agents.
11. AP-16 : missions demandées à Alfred, traces des échanges, dossiers par agent.
12. AP-17 : panneau de droite d’un agent.
13. AP-18 à AP-21 : agent du domaine, proposition validée en un geste, mémoire lue pendant un passage.
14. AP-27 à AP-30 : un agent par responsabilité, automatisations supervisées par leur responsable.
15. AP-22 à AP-26 : délégués dans le périmètre de leur agent, seul Alfred confie, passage qui délègue.
16. AP-31 à AP-33 : permission « brouillon chez un service, sans envoi ».
17. AP-34 : une touche par action de la pastille, dans Réglages › Raccourcis.
18. AP-35 et AP-36 : Alfred confie la construction à Builder ; la pastille montre le travail jusqu’au bout.
19. AP-37 et AP-38 : agents et automatisations créés par Alfred seul ; une demande dite a toujours sa réponse dite.
20. AP-40 : conversations d’un agent dès son ouverture, skills du poste sur sa fiche.
21. AP-41 : après un appui court, la dictée part au silence.
22. AP-42 et AP-43 : une conversation par agent, fiche courte, création complète ; Alfred délègue d’abord.
23. AP-44 : nouvel agent avec tous les droits, actif dès que l’utilisateur le demande.
24. AP-45 : Alfred confie tout travail, à un agent ou à un worker ; le cœur lui refuse de le faire.
25. AP-46 et AP-47 : missions dans le fil unique de l’agent ; panneau sans plan ni question périmés.
26. AP-48 à AP-53 : tout dans le fil, sous-agents, pastille avec les agents, retours dits par Alfred, icône du métier, brouillon d’un passage validé dans la pastille.
27. AP-54 : réponse entière de l’agent à Alfred, lue dans la pastille.
28. AP-55 : fiche visible en entier, limites claires, création guidée.
29. AP-56 : le résultat d’une automatisation passe par Alfred, qui le porte.
30. AP-57 : une maquette se montre et se valide dans la pastille.
31. AP-58 : la pastille suit le rendu validé.
32. AP-59 : scripts des skills autorisés et mémoire, sous Windows avec Codex.
33. AP-60 : la pastille est fine.
34. AP-61 : « Fermer » ferme le message, pas la pastille.
35. AP-62 et AP-63 : Alfred se tait pendant un appel ; un agent qui n’y arrive pas rend une erreur.
36. AP-64 : « Alfred réfléchit… » seulement quand Alfred travaille.
37. AP-65 : l’agent en panne porte un anneau rouge.
38. AP-66 et AP-67 : tout ce qui se dit s’écrit, tout ce qui tourne s’arrête ; un skill accordé s’exécute là où il doit.
39. AP-68 : un agent, ses délégués et ses passages s’exécutent comme Alfred.
40. AP-69 : la barre est toujours là.
41. AP-70 : l’écoute s’anime dès le départ.
42. AP-71 : un raccourci fait une seule chose.
43. AP-72 : en appel, ou pendant un autre son, Alfred montre seulement.
44. AP-80 : « Arrêter » Alfred arrête tout ce qu’il a lancé.
45. AP-81 : un agent qu’on voit tourner s’arrête de là où on le voit.
46. AP-82 : Alfred dirige, fait une petite tâche, et laisse à un agent son skill.
47. AP-83 : seule une demande de l’utilisateur donne un droit.
48. AP-84 : le carnet garde les scripts d’un agent.
49. AP-85 : un agent choisi par ce qu’il sait faire ; fiche élargie et renommée, sans doublon.
50. AP-86 : l’extérieur ne donne jamais d’ordre.
51. AP-87 : un worker est un sous-agent natif du harnais.
52. AP-90 : les contenus au centre, une fenêtre chacun, sans bouton.
53. AP-88 : les règles de travail d’un agent, par-dessus un skill générique.
54. AP-89 : la pastille montre pourquoi Alfred se tait.
55. AP-91 : un aiguilleur local qui apprend d’Alfred, premier usage des décisions apprises (fait, à essayer en vrai).
56. AP-92 : une suite se montre en présentation.
57. AP-95 : la fiche sans « Limites » ; la case « Réunions » décide du micro.
58. AP-96 : avec Codex, un agent a les droits de sa fiche.
59. AP-97 : un script gardé tourne dans une automatisation, avec les droits de son agent.
60. AP-98 : tous les agents dans la pastille dès l’ouverture, au même avatar qu’Alfred.
61. AP-99 : un script lance la commande d’un skill comme le shell.
62. AP-101 : zéro garde-fou dans Alfred, le harnais décide.
63. AP-100 : la fiche dit les skills, les modules, les autorisations et le micro.
64. AP-102 : la fiche règle le harnais : skills, outils et serveurs MCP.
65. AP-103 : la pastille près de l’heure.
66. AP-104 : l’objet d’une demande et son geste.
67. AP-105 : les pages d’Alfred au socle 8 ; un agent se crée par une question.
68. AP-106 : la conversation : travail sur une ligne, plan, file et question sur la saisie.
69. AP-107 : la bande de gauche : recherche en haut, agents en bas.
70. AP-108 : le panneau de droite : le suivi, la fiche, les fichiers.
71. AP-109 : les notifications montrent leur temps ; la cloche garde leurs boutons.
72. AP-110 : la voix actionne ce qui est affiché.
73. AP-111 : l’action préparée part dès l’accord.
74. AP-112 : les gestes s’apprennent des mots de l’utilisateur.
75. AP-113 : « Ouvrir » montre ce qui est annoncé ; un script montre aussi.
76. AP-114 : la réunion se voit et se nomme en direct.
77. AP-115 : Alfred ne montre que son propre travail ; les fichiers de la dernière demande.
78. AP-116 : une nouvelle se montre, sans clic, et reste.
79. AP-117 : une demande ne se perd jamais dans une vieille question.
80. AP-118 : un dossier de la fiche est déjà un accord.
81. AP-119 : tout dossier donné est dans la liste, en lecture et écriture.
82. AP-120 : Laya écoute partout où l’on parle à Alfred.
83. AP-121 : le nom de l’agent, puis son action ; jamais un titre de conversation.
84. AP-122 : le fil a un maximum ; le reste va dans des archives, rien n’est supprimé.
85. AP-124 : la grande vue se lit d’un coup d’œil.
86. AP-125 : la grande vue est un choix, jamais ouverte seule.
87. AP-123 : lecteur réseau donné comme un autre dossier.
88. AP-126 : Alfred vit dans la barre des tâches de Windows.
89. AP-128 : le système décide pour le dossier d’un autre utilisateur.
90. AP-129 : Alfred raconte ce qu’il montre.
91. AP-130 : les notifications sont une pile, avec un seul compte.
92. AP-131 : la mémoire est activée pour tout le monde.
93. AP-132 : une clé du coffre appartient à un skill, et n’entre que dans ses commandes.
94. AP-133 : jamais de fond flou sans contenu ; un contenu est lu une fois dessiné.
95. AP-134 : Alfred parle seulement si c’est nécessaire.
96. AP-136 : « Tout voir » agrandit une carte coupée (remplacé par AP-155).
96. AP-135 : le fil d’un agent suit sa fiche.
97. AP-137 : ce que l’utilisateur écrit part pendant le tour.
98. AP-138 : Alfred confie avant d’enquêter, et reste disponible.
99. AP-143 : la pastille rappelle de quoi elle parle.
100. AP-145 : une carte seulement quand il doit agir ; la voix dit une phrase écrite.
101. AP-149 : la grande fenêtre ne s’ouvre que si on la demande.
102. AP-151 : un suivi en arrière-plan rend toujours son retour.
103. AP-152 : un choix de question n’est jamais coupé.
104. AP-153 : toute phrase dite est écrite, avec son haut-parleur.
105. AP-154 : les ajouts d’Alfred à un message tiennent sous un petit « i ».
106. AP-155 : une pop-up courte, un seul moyen d’ouvrir.
107. AP-156 : tout au centre dans une seule fenêtre.
108. AP-157 : une information part après 30 secondes au plus.
109. AP-158 : une question répondue quitte le Mac.
110. AP-159 : la phrase dite et la question sont dans la conversation.
111. AP-160 : un seul rangement des agents, au choix.
112. AP-161 : un même tour s’annonce une seule fois.
113. AP-162 : agrandir une pop-up la ferme.
114. AP-163 : un contenu à voir est un lien dans le texte.
115. AP-164 : l’icône d’un agent se choisit, s’importe ou se crée.
116. AP-165 : Alfred crée, modifie et supprime les agents.
117. AP-166 : un lien suivi prend la place de la vue.
118. AP-167 : tout ce qui attend se retrouve près de l’icône.
119. AP-168 : un fichier HTML montré au centre se voit entier, avec ses images.
120. AP-172 : un agent fait ce que l’utilisateur fait dans l’application.
121. AP-176 : une notification quitte la liste après une heure, de la plus récente à la plus ancienne.

La pastille et le calque flouté passent d’abord par socle-ui (`/design propose`).

## Limites connues

- Les effets de flou natifs se vérifient sur la vraie machine ; WebView2 (Windows) reste à mesurer.
- Le raccourci global peut entrer en conflit avec une autre app (Handy, Raycast) : il est réglable.
- L’aiguilleur (AP-91) route peu au début : il lui faut 54 exemples pour 8 choix, puis une calibration sûre. Sur
  processeur seul, une lecture prend environ 320 ms ; le délai est de 900 ms (AP-120).

### AP-160. Les agents près de l’heure : un seul rangement, au choix

Demande du 2026-12-27 : « j’ai deux affichages différents », puis « J’ai demandé à ce que ce soit un settings. »

**Cause.** Deux règles se croisaient. D-732 mettait les agents en arcs quand la ligne ne tenait pas dans la barre (dix agents
demandent 320 px, il en reste 237 à côté de l’encoche). D-878 les mettait sur une ligne dès qu’une pop-up était ouverte.

- **Réglages › Apparence › Agents près de l’heure** : « En ligne » (par défaut) ou « En demi-cercle ». Le choix vaut avec ou
  sans pop-up. Il se voit tout de suite, sans redémarrer (`appearance.agentsLayout`, événement `storage` de `alfred.appearance`).
- **En ligne** : sans place dans la barre, la ligne est juste dessous. La place de « 1 à voir » est gardée : une pop-up arrive ou
  part, aucun agent ne bouge.
- **En demi-cercle** : la pop-up se pose après le dernier arc. Les agents restent en arcs.
- **Windows** : dans la barre des tâches (AP-126), les agents sont toujours en ligne, et le réglage le dit. Près de l’heure, ou sur
  un écran sans barre, le réglage vaut aussi.
- Dans la carte, le sujet et la demande se lisent en entier. Dessin : socle-ui 9.22.0 (D-898, D-899).

### AP-163. Un contenu à voir est un lien dans le texte

Demande du 2026-12-27 : « au lieu d’agrandir, parce que là on n’agrandit pas, c’est qu’on t’ouvre la maquette. Donc que ce soit
plutôt un lien dans le texte ». Remplace la ligne « 2 images » d’AP-155.

- **« Voici la maquette. »** : « maquette » est le lien, il ouvre ce contenu au centre. Le mot suit le genre : maquette, image,
  document, mail, contenu. Une image est une maquette si l’agent la nomme ainsi (`show.mockup`, ou le mot dans la question).
- **Plusieurs contenus** : « Voici les maquettes : A · Encadré, B · … », un lien par nom. Des mails, des textes ou des contenus
  décrits gardent leurs lignes, et le titre de chacune est le lien. Des fichiers déjà nommés sur la carte ont un seul lien.
- **L’icône « Ouvrir au centre de l’écran »** agrandit la carte elle-même : elle paraît seulement si la carte plie un de ses
  textes, et le centre montre alors ce texte (`pill.show` avec `item` vide), même quand la question a des contenus.
- La touche V ouvre l’icône si elle est là, sinon le premier lien. Tab et Entrée marchent sur chaque lien.
- La carte se ferme derrière le contenu, et la question attend toujours (AP-162).

### AP-164. L’icône d’un agent se choisit, s’importe ou se crée

Demande du 2026-12-27 (maquette A, « un seul champ ») : « L’option A, mais du coup le building [Builder] m’a fait une belle icône,
je vais garder celle-ci. »

- **Dans la fiche**, l’icône est un bouton. Il ouvre un volet : recherche, grille, « Importer », « Créer « mot » », « Logo d’une
  marque », puis la couleur. Rien n’est écrit avant « Enregistrer ».
- **Recherche** : toutes les icônes Lucide (1634) et le volant `shuttlecock` de Lucide 1.x (ISC), en français et en anglais, sans
  tenir compte des accents ni des majuscules. Sans résultat exact, « Proche : … » montre un thème. Les mots sont chargés avec le
  volet (`iconWords.json`, produit par `scripts/icon-library.mjs`).
- **Un dessin d’une seule couleur** se lit comme une icône : il suit la couleur du texte, en clair comme en sombre, partout. Le
  cœur le calcule à la lecture (`agents/agent_roster/glyph.rs`, `glyph {viewBox, nodes}` dans `roster.list`). Le fichier n’est pas modifié.
  Liste fermée d’éléments et d’attributs ; tout le reste (script, style, `href`, transformation, deux couleurs) laisse l’image
  telle quelle. Limite : 300 formes et 32 Ko.
- **Créer** : le harnais rend un SVG, sans outil (`oneShot`). Le cœur le vérifie (`roster.previewLook`). Un essai de plus s’il
  n’est pas un dessin, puis une erreur. « Garder » ou « Refaire ». Le volet se ferme pendant l’attente : la création est annulée.
- **Agents** : `alfred set_agent_icon` accepte tout nom Lucide (`--icon`) et un dessin écrit (`--svg`). La pastille reçoit le
  dessin tout fait : elle ne charge pas la bibliothèque.

### AP-129. Alfred raconte ce qu’il montre

Maquette validée par Alexandre le 2026-12-23 (« les mots d’Alfred vont sous l’image »). « Présente-moi la revue de chantier » : la
grande vue avance seule, Alfred explique chaque page, et l’utilisateur l’arrête quand il veut.

- **Les mots viennent de l’agent**, avec le contenu : `alfred ask_user "Revue" --show revue.pptx --say "Page 1…" --say "Page 2…"`, ou
  `show: { file, say: ["…", "…"] }` dans un script. Un texte par page d’un document montré seul ; un par contenu dans une suite. Une page
  sans mots reste 4 secondes. Même outil pour Claude Code, Codex et OpenCode. La vue ne s’ouvre jamais seule (AP-125) : le récit
  commence quand l’utilisateur l’ouvre.
- **À l’écran** (socle-ui 9.13.0, D-877) : les mots sous l’image, éclairés au rythme de la voix, deux lignes au plus. La vignette de devant se
  remplit. Deux petites icônes : en pause, son coupé. À la fin, rien ne se ferme.
- **Il se pilote en parlant ou en écrivant.** « Pause », « attends », « reprends », « continue » : phrases exactes, dans les cinq langues,
  sans modèle. « Suivant », « reviens », « la 4 », une flèche ou une vignette changent de page, et le récit y repart. « Ferme » ferme. « Vas-y »
  seul reste un accord, sauf si Laya lit « suivant » devant un récit arrêté : il reprend alors là où il en est.
- **Dès que l’utilisateur parle ou écrit**, Alfred se tait. S’il n’en sort rien, le récit reprend.
- **Une question au milieu** part à l’agent qui raconte, avec la page et ses mots. La vue reste ouverte ; la réponse s’affiche et se dit.
  Puis Alfred attend « reprends » ou « suivant ».
- **Une reprise** repart au début de la phrase coupée.
- **La voix se coupe** (silence, appel, réunion, voix éteinte, conversation en continu) : les mots avancent à la vitesse de lecture, réglée
  sur le débit des pages déjà dites. « Arrêter la voix » met en pause.
- **Un seul chemin** (`src-tauri/src/pill/tale.rs`) : avant chaque affichage, le récit se met d’accord avec l’écran ; après, la voix suit le
  récit. Une touche tenue ne lance qu’une page (300 ms). Un document lent est attendu 15 secondes, puis les mots partent.
- **Un petit tableau** (Excel, CSV) grandit pour se lire de loin, au plus 1,8 fois la taille de lecture. Un grand classeur ne change pas.
- **Non vérifié** : la vraie voix d’Alfred (Qwen), Windows à l’écran.

### AP-127. Une suite va à celui qui vient de parler ; l’ordre des exemples ne change rien

Demande (2026-12-23) : « réponds-lui que oui », « et l’autre ? », « vas-y », « plutôt demain » n’ont de sens qu’avec ce qui précède. Et
le même savoir ne doit pas confier 13 ou 27 demandes sur 30 selon l’ordre des exemples. Zéro demande confiée à tort passe avant le
nombre de demandes confiées.

**Les suites.**

- Laya a un choix de plus, « suite de l’échange » (`pastille::FOLLOWS`), appris sur 25 phrases de départ (`FOLLOW_EXAMPLES`). Aucune
  liste de mots dans le code.
- Une suite va à l’agent dont la réponse, la carte ou la question vient de s’afficher, ou de se dire en continu : 2 minutes au plus,
  comptées depuis la fin de l’affichage si l’utilisateur dicte devant elle (`pill/exchange.rs`). Sinon à l’agent du sujet en main
  (AP-141), sinon à Alfred, qui a le contexte.
- Alfred répond, des nouvelles de plusieurs agents se réunissent, ou une autre demande part : l’échange avec l’agent est fini. Le
  sujet en main, lui, reste.
- Rien ne s’apprend d’une suite. « Réponds-lui que oui » va à Mails aujourd’hui et à iMessage demain. Alfred peut dire qu’une phrase
  mal lue était une suite (`learned_correct --choice alfred:suite`).
- L’agent la rend si elle n’est pas pour lui (`alfred reroute`), comme toute demande.

**Un résultat stable** (`learned/teach.rs`, pour l’aiguilleur et les gestes).

- **La cause.** Un quart des exemples, les derniers venus, réglait seul le seuil. Leur ordre changeait tout.
- **Tous les exemples servent.** La tête apprend sur tous. Chacun est jugé par des têtes qui ne l’ont pas vu, en moyenne de trois
  tirages. L’ordre de travail vient des mots, pas de l’arrivée : les mêmes exemples donnent la même tête.
- **La ligne.** Une réponse part seule si elle dépasse les erreurs ainsi vues, et la moitié. Une erreur sur cent ne compte pas : un
  exemple mal rangé ferait taire Laya.
- **L’avis des plus proches.** Au moins 3 des 5 exemples les plus proches doivent désigner le même agent. Quand la tête se trompe avec
  aplomb, ils ne sont pas d’accord.
- **Exemples d’Alfred en plus** : une question sur un agent ou sur son sujet, un avis, un message sans moyen dit, une tâche répétée.

**Les chiffres** (`bench_ten_orders` : vrai lecteur, chemin de l’app, exemples de départ seulement, trois agents proches — Mails,
iMessage, Telegram —, les mêmes 131 exemples appris dans dix ordres). Médiane, puis pire des dix ordres :

| Jeu | Confiées seules et justes, sur 30 | Suites reconnues, sur 20 | Confiées à tort |
|---|---|---|---|
| L’essai d’AP-120 | 17, pire 17 | 16, pire 16 | 0, pire 0 |
| Phrases neuves | 16, pire 16 | 18, pire 17 | 0, pire 0 |
| Phrases de contrôle | 16, pire 16 | 16, pire 14 | 0, pire 0 |
| Dernier jeu, jamais servi à régler | 18, pire 18 | 17, pire 15 | 1, pire 1 |

- **Avant** (étude hors de l’app, mêmes jeux, dix ordres) : essai 24, pire 6, et jusqu’à 2 à tort ; phrases neuves 24, pire 9, et
  jusqu’à 12 à tort. Laya confie donc moins qu’avant dans un bon ordre, plus que dans un mauvais, et presque jamais à tort.
- **Le zéro n’est pas tout à fait atteint.** « Tous les dimanches, vérifie mes messages Telegram » part chez Telegram dans les dix
  ordres ; le jeu l’attend chez Alfred, qui crée les automatisations. L’agent la rend, ou Alfred corrige.
- Dans l’app, l’ordre d’arrivée ne joue plus du tout : l’essai change l’ordre exprès (`fit_drawn`).
- Une demande laissée à Alfred n’est pas perdue : il la confie, et Laya l’apprend.
- **Les gestes**, avec le même apprentissage (`laya_reads_the_gestures`, jeu de vérification) : 66 faits sur 73 (63 avant), un faux
  sans gravité (« Enlève la signature » lu comme fermer), aucun accord à tort.
- **Apprendre** prend 1,3 s pour 131 exemples déjà lus (version optimisée).
- **Non vérifié** : les vraies phrases d’Alexandre, un vrai micro, Windows, et d’autres agents que ces trois avec les suites.

### AP-139. Des icônes de la vie courante

Demande d’Alexandre (2026-12-26) : une vraie bouteille de vin pour son agent « Cave ». Une image posée sur un agent reçoit
toujours le fond blanc des logos. Une icône de la liste prend la teinte de l’agent.

- Sept icônes, avant `bot` : `bottle-wine`, `chef-hat`, `sprout`, `car`, `dumbbell`, `book-open`, `paw-print`.
- Les mots de métier se cherchent dans le texte, sans découpage. Un mot court touche d’autres métiers : ni « vin »
  (« devin »), ni « repas » seul (« repasse »), ni « sport » sans espace (« transport »), ni « plante » au singulier
  (« le serveur plante »).
- « sport » passe de `heart-pulse` à `dumbbell`.

### AP-140. Alfred ne liste que ses automatisations, sans exception

Demande d’Alexandre (2026-12-26) : « J’ai dit que je ne voulais pas voir les automatisations des autres pages sur ta page Alfred à
toi. » Il l’avait demandé le 2026-12-23. AP-115 gardait une exception : l’échec d’une automatisation d’un autre agent. La 0.1.12
a arrêté trois automatisations d’autres agents (A-36). Elles comptaient comme des échecs : elles sont toutes venues chez Alfred.

- **Une seule règle** (`roster/automationsOf.ts`) : un agent, Alfred compris, montre les automatisations dont il est responsable. Le
  responsable vient du cœur (`owner`, A-27). Ni l’état, ni une ancienne étape sans agent nommé n’en ajoute.
- **L’échec se dit** par une notification et dans la pastille, avec le nom de l’agent et « Reprendre avec » (`supervision.ts`). Il se
  lit chez cet agent. La page Activité garde la liste complète.
- Les questions qui attendent l’utilisateur restent chez Alfred (AP-115).

### AP-141. Plusieurs demandes à la fois, et le sujet en main

Constat (2026-12-26) : un message envoyé pendant un tour part tout de suite, donc plusieurs demandes vivent ensemble chez Alfred. La
dernière écrasait les autres : des demandes restaient sans choix, et une mission était apprise pour la mauvaise demande. Une
correction renvoyait aussi une demande déjà confiée. Et une suite dite après « c’est confié » revenait à Alfred. Le modèle, la
tête, la calibration, la ligne et les voisins ne changent pas.

- **La mission et sa demande.** Alfred reçoit l’identifiant court de la demande et le passe (`alfred send_to_agent --request`).
  Sans lui, la mission va à la seule demande en cours. S’il y en a plusieurs, elle n’est à aucune : rien ne s’apprend d’elles et
  leur choix reste vide au journal. Un identifiant inconnu ne fait jamais échouer l’envoi.
- **Correction sans doublon.** `learned_correct` vers un agent qui a déjà la demande apprend, sans rien renvoyer (`sent: false`).
  Pareil après une mission partie sans demande connue vers cet agent. Un agent qui a rendu ou dû arrêter la demande ne l’a plus.
- **Le sujet en main.** C’est l’agent à qui la dernière demande de la pastille est allée (route seule, mission, correction), dans
  cet espace, 10 minutes au plus. Une nouvelle demande qu’Alfred garde, ou une demande pour plusieurs agents, le fait retomber.
  Une suite qu’Alfred garde ne l’efface pas. L’agent qui vient de parler reste prioritaire.
- **Le poids du sujet en main** (accord du 2026-12-26). La pastille rejuge la réponse servie avec sa ligne. La probabilité de
  l’agent en main est multipliée par 12, puis reçoit celle de la suite ; on divise par la somme. Le plus probable part seul s’il
  passe la ligne : 1 exemple proche suffit pour l’agent en main, il en faut 3 pour un autre. Sinon, Alfred. Une suite sûre reste
  à l’échange. Sans sujet, en mode ombre ou sans ligne, rien ne change. `learned_decide`, les gestes, la tête, la calibration et
  la ligne ne changent pas. Le journal garde la confiance après le poids et le marque (`subjectWeight`).
- **Seuil montré.** `learned_decisions` donne `line`, la ligne qui décide. La bande (`threshold`, `bandReachable`) ne se montre que
  sans ligne.
- **Limites.** Sans identifiant passé, deux demandes du même tour n’apprennent rien. La ligne du journal d’une demande douteuse
  se lit comme « Laissé à Alfred ».
- **Non vérifié** : un vrai harnais qui passe `--request`, le vrai modèle, la vraie app, Windows.

### AP-142. Un travail de sous-agent s’ouvre au centre

Demande d’Alexandre (2026-12-26). Maquette validée : `output/travail-au-centre/maquette.html`.

- **Au centre.** Le travail remplace le fil, dans Alfred et dans la fenêtre Agent. Deux entrées : le suivi à droite, et
  « Ouvrir l’agent » sur la ligne du fil. Le nom de l’agent ou Échap ramène au fil. Commande et délégué gardent leur fenêtre.
- **Déroulé.** Texte et outils, dans l’ordre, sur les trois harnais (`HarnessEvent::TaskText`). L’analyse reste dehors. Claude
  Code le donne par `CLAUDE_CODE_FORWARD_SUBAGENT_TEXT` : une ancienne version l’ignore. Codex donne des messages entiers.
- **Gardé.** Table `agent_tasks` de la base d’Alfred (`task_course.rs`), pas le JSON de la conversation : 100 éléments par
  travail, 50 travaux finis par conversation, supprimés avec elle. La liste accompagne la lecture de la conversation ; le
  déroulé se lit à l’ouverture.
- **La saisie écrit à l’agent**, jamais au sous-agent. Le message porte le travail et la consigne de le lui transmettre par
  l’outil du harnais, s’il en a un. Alfred ne refuse rien.

### AP-143. La pastille rappelle de quoi elle parle

Demande d’Alexandre (2026-12-26) : « Quand tu m’envoies des notifications, tu réponds à tellement de questions en parallèle que
j’ai du mal à suivre. » Maquette validée : `output/rappel-demande/maquette.html`.

- **La ligne cachée.** L’agent commence sa réponse finale par `<!-- sujet : Icônes des agents -->` : 2 à 5 mots, le même pour la
  suite et pour le retour d’une mission. Une seule consigne (`pill/subject.rs`), donnée à la pastille et dans la charte d’un
  agent, hors délégué et passage d’automatisation. La ligne ne se voit nulle part.
- **Sans ligne**, dans l’ordre : le nom de l’automatisation (toujours prioritaire), le titre court de la mission, les premiers
  mots de la demande. Rien de sûr : pas de sujet. Jamais une erreur.
- **À l’écran.** Barre : le sujet en gras à la place du nom de l’agent. Carte : « T3 Code · Icônes des agents ». Liste : le sujet
  en gras et l’heure, la réponse dessous. Le sujet ne se répète pas dans le titre (socle-ui, D-882).
- **Un compte rendu n’en remplace un autre du même fil que s’ils ont le même sujet.** « 3 nouvelles » donne une ligne par
  nouvelle, avec son sujet.
- **À voix haute**, rien ne change : lot suivant.
- **Non vérifié** : un vrai Codex, un vrai OpenCode, la vraie application, Windows.

### AP-144. Fermer une carte n’ouvre plus Alfred (macOS)

Constat d’Alexandre (2026-12-26) : la croix d’une carte ouvrait parfois la grande fenêtre. Un panneau non activant ne l’est pour
le système que s’il naît ainsi. La pastille le devenait après sa création : AppKit ne le disait pas au système, un clic activait
Alfred, et macOS passait à l’espace de sa grande fenêtre. `float_panel.m` le dit maintenant (`_setPreventsActivation:`, non
documenté ; absent, une ligne au journal). Vaut pour la pastille et la grande vue.

### AP-145. Une carte seulement quand il doit agir, et la voix dit une phrase écrite

*Modifié par AP-167 : une information sans action ne fait toujours pas de carte comptée ; elle reste « à retrouver ».*

Demande d’Alexandre (2026-12-26) : « Ces pop-ups, ils doivent être affichés quand il y a vraiment un besoin de moi. »
Maquettes validées : `output/voix-et-notifications/carte.html` et `maquette.html`.

- **Tri** (`pill/triage.rs`). Carte et compteur : question, choix, accord, maquette ou brouillon à valider, panne. Exception :
  ce qu’il demande lui-même à voir. Tout le reste passe en une phrase dans la barre, avec son sujet, puis s’en va. Le tri porte
  sur le genre du message, jamais sur ses mots. Le système ne prévient que d’une question et d’une panne.
- **Fermé, c’est fini pour une nouvelle.** Une question fermée est rangée dans l’icône (AP-150). Un accord fermé reste sur la
  carte de son agent et dans la conversation.
- **La demande sur la carte.** Ligne cachée `<!-- sujet : Icônes | Vous avez demandé des icônes sans fond. -->`, ou les champs
  `subject` et `request` d’`ask_user`. Sans eux : les premiers mots de la demande.
- **Répondre dedans.** « OK », « Ajouter une note ». Le reste se lit au centre, avec la question et la note (AP-155, AP-156). Un
  envoi raté garde la carte et la note. Le champ `view` d’`ask_user` reste accepté ; la pastille ne s’en sert plus.
- **La voix dit une phrase écrite.** `<say>…</say>` dans la réponse. Sans marque, à la voix : la première phrase courte. La
  conversation surligne la phrase et la réécoute. `alfred say` ne sert qu’à `--aloud`. La trace « Alfred → Vous » ne double
  plus une réponse du fil d’Alfred (règle exacte : AP-153).
- **Conversation continue (AP-146).** Ses informations passent en phrase dans la barre. Une proposition est une carte : la
  phrase entendue (« Vous avez dit : « … » ») rappelle la demande au-dessus de la question. La phrase marquée se dit par
  `live::announce`. L’ancienne phase « live » de la pastille est retirée.
- **Non vérifié** : la vraie voix, un vrai modèle (Claude Code, Codex, OpenCode), la vraie application, Windows.

### AP-150. Une question s’affiche tout de suite, sans clic

Demande d’Alexandre (2026-12-26) : « Quand tu as une question à me poser, je veux la pop-up qui s’affiche directement. […] Dans les
deux cas, je ne reviens pas sur Alfred. » Remplace la phrase d’une question (AP-130), la règle des 20 s pour elle (AP-116) et
« fermer la traite » (AP-145).

- **Toute question** (Alfred, agent, délégué, automatisation) ouvre la pile sur sa carte, entière, sans clic. Elle ne prend
  jamais le clavier et n’ouvre jamais la grande fenêtre. Échap marche après un clic dedans.
- **Occupé**, il la voit juste après : pendant une dictée, une saisie ou une lecture au centre. La question qu’il lit reste devant ;
  le compte monte.
- **Un geste** : la petite icône ouvre la vue centrale, texte seul compris (AP-155).
- **× ou Échap range** : comptée dans l’icône, retrouvée par le chiffre, la liste ou « montre mes notifications ». Elle ne ressort
  jamais seule, même après un redémarrage. L’agent n’est pas prévenu. Écarter : × sur sa ligne, liste ouverte.
- **Question écrite dans une réponse** (`pill/written.rs`) : la dernière phrase finit par « ? », ou un bloc `alfred-question` la
  termine. Elle entre dans la file, avec ses choix, la réponse entière et un champ vers sa conversation. Un choix long ou expliqué
  prend une ligne. Une autre réponse du même fil ne l’efface pas ; la même question ne fait qu’une carte. Pas de carte s’il lit ce fil dans l’application, ni si le tour l’a déjà posée
  par `ask_user`, ni pour une panne.
- **Contenu demandé** (`pill/request.rs`) : « montre », « affiche », « ouvre », « lis-moi » dans sa dernière demande, même
  conversation, moins de 2 min. La vue centrale s’ouvre, sans prendre le clavier. Pendant une dictée, un appel, une réunion écoutée
  ou un plein écran, le contenu s’annonce. Pareil pour Claude Code, Codex et OpenCode.
- **Refus** : « ne l’ouvre pas » n’ouvre rien. **Réunion** : `meeting_show --where center` suit la même règle ; elle s’ouvre aussi
  pendant qu’elle s’enregistre.
- **Rangée, une question ne fait pas taire son fil** : le compte rendu et la question d’après arrivent quand même.
- **La grande vue n’a pas de croix** (composant du socle) : Échap après un clic dedans, ou un clic sur le fond, la ferme.
- **Essayé sur une copie isolée** (macOS, build debug), une autre application devant où l’on écrit : question courte, longue,
  avec contenu joint, trois à la suite, d’un agent, d’une automatisation, écrite dans une réponse, contenu demandé et non
  demandé, trois questions rangées puis retrouvées après un redémarrage.
- **Non vérifié** : la vraie voix, un vrai modèle, la vraie application, Windows.

### AP-151. Un suivi en arrière-plan rend toujours son retour

Constat (2026-12-27) : un agent lance une commande de fond (`t3 thread send … --wait`), finit son tour, et le retour
n’arrive jamais. Trois causes, confirmées : la libération au repos ne comptait que les sous-agents ; la fin d’une commande
n’ouvrait pas de tour, alors que Claude Code répondait ; une session fermée tuait la commande sans prévenir personne.

- **La session reste ouverte** tant qu’une commande de fond tourne : repos, rangement des fils, fin de tour dite à la pastille.
- **La fin d’une commande de fond ouvre un tour** (réussie, échouée, arrêtée par le délai du harnais), traité comme celui d’un
  sous-agent : voix, pastille, retour à Alfred si la demande venait d’une mission. Claude Code et OpenCode reprennent d’eux-mêmes.
  Codex garde la commande vivante et annonce sa fin, sans rappeler le modèle : Alfred le réveille avec la fin de la sortie.
- **Un suivi perdu relance l’agent.** Le lancement d’une commande de fond laisse une veille (`alfred/commande`) dans la base de
  l’espace. Sa fin l’efface. Session fermée sans geste de sa part, harnais arrêté, Alfred quitté, tué ou passé à un autre espace :
  la veille part, une seule fois, un message par fil, avec la commande et la cause. L’agent rend le compte rendu, repose le suivi,
  ou dit qu’il n’y a rien à faire (serveur de développement). Un envoi refusé reste à livrer. Aucune table ni minuterie de plus.
- **Sans relance** : « Arrêter » (application ou pastille), tâche arrêtée, conversation archivée ou supprimée, mission ou passage
  d’automatisation arrêté.
- **Pas un visuel de plus** : ces veilles ne paraissent pas dans « Relance à la fin de… ».
- **Limites** : un sous-agent perdu avec Alfred est marqué arrêté, sans relance. Codex : une commande finie entre le rendu de la
  main par l’outil et la fin du tour ne réveille pas. « Arrêter » ferme la session : une commande de fond plus ancienne s’arrête
  avec elle. Tant qu’un serveur de développement tourne, la session reste ouverte et une réponse courte n’est pas dite à voix haute.
- **Essayé** : vrai `codex app-server` et vrai `opencode` avec un faux modèle ; copie isolée (macOS, build debug) avec un faux
  `claude` : délai de repos, session tuée, Alfred quitté puis tué, « Arrêter ». `claude` 2.1.358 relevé avec une fausse API.
- **Non vérifié** : un vrai modèle, la vraie application, un changement d’espace à l’écran, Windows.

### AP-152. Un choix de question n’est jamais coupé

Constat (2026-12-27) : « Fusionner et pousser » et « Fusionner seulement » étaient coupés dans la carte, donc semblables.
Corrigé dans socle-ui 9.19.1 (D-887), sans code dans Alfred : dans la carte, au centre et dans la grande vue, les choix
passent à la ligne ; un choix plus large que la carte passe sur deux lignes, dans son bouton. Les stories
`PileReponsesEntieres`, `ReponsesEntieres` et `AJugerReponsesEntieres` échouent si un libellé est coupé.

- **Non vérifié** : la vraie application, WebKit, Windows.

### AP-153. Toute phrase dite est écrite, avec son haut-parleur

Demande (2026-12-27) : « Pourquoi je vois pas le texte que tu dois me dire avec le petit haut-parleur ? […] c’est le texte
exact que tu vas me dire vis-à-vis de la conversation. »

Cause : une demande vocale confiée à un autre agent (AP-91) se disait « T3 Code : … ». La phrase venait d’une réponse, donc
rien ne s’écrivait dans le fil d’Alfred. Ce fil ne montrait qu’une réponse repliée, avec ses marques en clair, puis un autre
texte. Sans marque, une phrase en gras ou avec un lien ne se retrouvait pas, et le haut-parleur partait à la phrase suivante.

- **Écrite là où il lit.** *Remplacé par AP-159* (message d’Alfred, phrase par phrase). Les mots d’un récit (AP-129) se
  lisent à l’écran : aucune ligne par étape.
- **Le haut-parleur** « Réécouter » (voix permise), et le contour pendant la lecture. La réécoute redit la phrase telle
  quelle, et n’écrit rien.
- **Journal local** (`alfred.sqlite`, `voice_said`, `voice/said.rs`) : heure, conversation qui répond, agent, phrase entendue.
  500 lignes au plus. Écrit quand la voix se fait entendre, à part d’elle : une panne du journal ne la coupe pas.
- **La conversation le relit** (`voice.reply.said`, les 50 dernières) après son affichage, une fois par conversation, puis à
  chaque phrase dite. Une phrase sans marque va à la dernière réponse finie avant elle qui la contient, et y reste après un
  redémarrage. Une lecture en panne ne retire rien.
- **Réponse d’un agent** : sa ligne ne montre plus `<say>`, la ligne de sujet ni le bloc `alfred-report`.
- **Non vérifié** : la vraie voix, un vrai modèle, la vraie application, Windows.

### AP-154. Les ajouts d’Alfred à un message tiennent sous un petit « i »

Demande (2026-12-27) : « Les pastilles, demandes vocales, aiguilleurs, ça prend beaucoup d’espace et c’est à chaque fois.
[…] Donc peut-être juste un petit […] rond i pour voir les éléments, plutôt que de les voir systématiquement. »

- **Un seul « i »** à gauche de la bulle (socle-ui 9.20.0, `ChatMessage context`, D-888). Il ne prend aucune hauteur. Le
  survol, le focus ou un clic ouvrent le volet : un titre et un texte par ajout.
- **Ce qui reste visible** : un texte collé par l’utilisateur (« Texte collé N », toutes langues) et les pièces jointes.
- **Ce qui ne change pas** : un contexte caché reste caché, et l’agent reçoit le même message.
- Le volet n’est pas modal : il se ferme quand le relevé défile, aussi quand il suit une réponse qui s’écrit.
- **Non vérifié** : la vraie application, Windows.

### AP-155. Une pop-up courte, un seul moyen d’ouvrir

Demande (2026-12-27) : « Les boutons, je ne vois rien. […] Et le truc ouvrir, c’est une petite icône. » Modifie AP-130, AP-136,
AP-145 et AP-150. Dessin : socle-ui 9.21.1 (D-889 à D-897).

- **Résumé court** : qui parle, la demande, la question ou le titre, trois lignes de texte au plus. Une image à juger ne se montre
  pas dans la carte : une ligne dit ce qu’il y a à voir (« 2 images »).
- **Un seul moyen d’ouvrir** : la petite icône à côté de la croix, ou V. Aucun bouton « Voir » ou « Lire » ne fait qu’ouvrir.
- **Boutons entiers**, sur une ligne ou empilés. **Une info-bulle sur chaque bouton** : la description du choix, sinon une phrase
  de l’application, dans les cinq langues. Elle dit l’effet.
- **Survol sur Mac** : la pastille et la grande vue ne prennent pas le clavier. WebKit n’y donnait ni survol ni info-bulle. La
  zone de suivi remet la souris à WebKit, et lui seul entend que le panneau a le clavier (`pill/mac_bar.m`). Cela tient à deux
  détails privés de WebKit : à revérifier à chaque version de macOS.
- **Non vérifié** : la vraie application, Windows.

### AP-156. Tout au centre dans une seule fenêtre

- La vue centrale est **un seul cadre** : le titre, le contenu qui défile, puis la barre d’actions. La question y est écrite une
  fois, et la pastille ne la redit pas près de l’icône.
- **Un accord** ouvert au centre a « Autoriser » et « Refuser », et montre sa commande.
- **La vue se ferme au geste.** S’il échoue (envoi refusé), elle revient, avec la note et l’erreur. Une action préparée qui échoue
  après l’accord ne la rouvre pas : elle se dit comme une panne.
- **Non vérifié** : la vraie application, un vrai service, Windows.

### AP-157. Une information part après 30 secondes au plus

*Modifié par AP-167 : l’information part de l’écran au même moment, puis reste « à retrouver » 24 heures.*

Demande (2026-12-27) : « 30 secondes max […] si je ne les vois pas, c’est pas grave, c’est de l’information. » Modifie AP-116 et
AP-145. Cœur : `pill/news.rs` (`leaves`, `counted`, `LONGEST`).

- **5 s sous ses yeux**, comme avant. Le pointeur, la voix et une absence arrêtent le compte. L’absence ne le remet plus à zéro.
- **30 s après son apparition elle part**, vue ou non : sous le pointeur et absent compris. Réunies (« 3 nouvelles »), chaque
  nouvelle a ses propres 30 s : une arrivée ne prolonge pas les anciennes.
- Même plafond pour une confirmation, « transmis », l’écoute et une réponse courte. **Exceptions** : la voix la lit (elle part à
  la fin), ou il l’a ouverte d’un clic.
- **Une pop-up sortie d’elle-même** ne passe plus sur une information après une réponse : elle se replie. Une panne, une question
  et un accord restent.
- **Non vérifié** : la vraie application, la vraie voix, Windows.

### AP-161. Un même tour s’annonce une seule fois

Demande (2026-12-27) : « pk j’ai deux fois la même nortifs ?? » Deux cartes identiques pour un seul message de l’agent, puis
« 2 nouvelles ». Cœur : `pill/once.rs`.

**Cause** (version 0.1.16). La demande de la pastille attendait un tour fini vide ; l’utilisateur avait tapé un message en plein
tour. La réponse était donc dans le tour du message tapé.

1. `runPillRequest` (`src/features/pill/agentBridge.ts`, lignes 120 à 143) rendait le texte de ce tour. `answeredByLater`
   (ligne 90) n’écarte que les tours qui viennent aussi de la pastille (`pill-…`).
2. Le cœur l’annonçait (`send_to_alfred`, puis `Pill::replied` ou `reported`, `src-tauri/src/pill/mod.rs`, ligne 3020).
3. La coquille annonçait le même tour (`reportToPill`, `src/features/agent/store.ts`, ligne 897, puis `pill.report`, puis
   `report_by`). `already_told` (`pill/mod.rs`, ligne 1674) ne l’arrêtait pas : un long texte se dit toujours.

**Règle.**

- La clé est le tour (conversation, identifiant), jamais le texte ni le sujet. La réponse de la demande (`PillAgentAnswer`) et
  `pill.report` le donnent (`turn`). Le cœur retient les 256 derniers, en mémoire.
- Le premier chemin annonce. Le second n’ajoute ni contenu, ni compte rendu, ni ligne de cloche : il complète (attendu par
  l’utilisateur, sujet, demande). La cloche reçoit la même nouvelle.
- Il en va de même d’une panne, d’une question et de la voix (`voice.reply.speak` et la réponse de la pastille).
- La suite d’une fin déjà reçue (AP-137) est un texte neuf : la coquille ne donne pas son identifiant, elle s’annonce.
- Sans identifiant, rien ne change.
- **Non changé** : deux comptes rendus du même sujet et de la même conversation, pas encore montrés, n’en font qu’un (AP-143).
- **Non vérifié** : la vraie application, un vrai harnais (message tapé en plein tour), la vraie voix, Windows.

### AP-169. Une bibliothèque de voix

Demande (2026-12-28) : « J’aimerais bien mettre ma voix […] et potentiellement mettre d’autres voix. Et […] te dire raconte
avec ma voix, présente avec ma voix telle présentation et que du coup, tu switches sur ma voix. » Et pour la créer :
« importer un fichier son, soit pouvoir enregistrer et que limite tu mettes un petit texte à prononcer ». Maquette validée :
`output/voix-bibliotheque/maquette.html`. Cœur : `voice/library.rs`.

- **La liste** (Réglages › Voix › Alfred parle) : Alfred, les voix ajoutées, L’ordinateur, Kokoro s’il est installé. Écouter ;
  dans « … » : Voix principale, Renommer, Refaire, Supprimer. Supprimer la principale rend Alfred principal.
- **Une voix** : `voices/<id>.wav` (mono, 24 kHz, la fréquence du modèle, du micro ou du fichier jusqu’au bout) et son texte exact. L’ancien échantillon « Une voix à vous » devient « Ma
  voix », une fois ; son fichier reste où il est.
- **Ajouter** : un nom, puis le micro (texte à lire, arrêt seul à 30 s) ou un fichier. Un son long garde son meilleur passage
  de 20 s, coupé dans un silence. Silences retirés, niveau vers −20 dBFS. Sous 5 s : refus. Le reste (court, faible, saturé,
  bruit, mots manquants) est un avis. La transcription locale donne le texte, modifiable. Tout reste sur l’ordinateur.
- **Dire avec une voix** : `voice` dans `ask_user` et `notify`, ou `<say voice="Ma voix">`. La voix ne vaut que pour ce récit
  ou cette phrase ; la pause, la reprise et la réécoute la gardent. La grande vue la nomme si ce n’est pas la principale.
  Nom inconnu : jamais une erreur, Alfred parle et un `hint` donne les noms. Les consignes d’un agent listent les noms.
  La voix suit chaque contenu (`Show.voice`), comme ses mots : annoncé, réuni, gardé dans la base, rouvert (0.1.22 ; elle se
  perdait à l’annonce).
- **Une voix qui ne peut pas servir se dit** : `hint` dans la réponse (voix coupée, modèle ou enregistrement absent, dernier
  échec), et sous le titre de la grande vue. Le journal d’Alfred note si la phrase a pris une voix de la bibliothèque.
- **Le moteur** garde 4 voix clonées en mémoire. Changer de voix principale ne recharge pas le modèle. Une voix qui échoue
  laisse la phrase à la voix de départ. Avec un autre moteur, une voix de la bibliothèque passe par Qwen s’il est téléchargé.
- **Jamais en réunion** : « Répondre en réunion » ne prend jamais une voix de la bibliothèque, même principale.
- **Choix d’interface** : « Choisir un fichier son » ouvre le sélecteur du système (`FileUpload` ne donne pas de chemin).
- **Non vérifié** : le vrai modèle Qwen (ressemblance, temps de clonage), le vrai micro, la vraie transcription, l’import réel
  d’un MP3 ou M4A, la migration sur les données réelles, Windows.

### AP-170. Lancer une présentation soi-même, tout de suite ou à l’heure dite

Demande (2026-12-28) : « Quand je te demande de l’ouvrir, j’aimerais que tu sois capable de, toi, l’ouvrir, la présentation pour
la démarrer. Pareil, si je te dis de la démarrer à une heure précise. » Le matin même, « Relance la présentation avec ma voix »
s’annonçait : seuls « montre », « affiche », « ouvre » et « lis » valaient une demande (AP-150). Complète AP-129, AP-150 et AP-169.

- **Lancer** (`pill/request.rs`) : « lance », « relance », « démarre », « joue », « présente », « raconte », et « ouvre » ou
  « montre », pour un contenu raconté (`show.say`). « Relance le build » n’ouvre rien. D’autres mots (« vas-y ») : l’agent met
  `openNow`, qui ne vaut que pour la demande de l’utilisateur, ou le retour d’un travail qu’elle a confié (30 min).
- **Elle passe devant** un plein écran, une réunion ou ce qu’il lisait : il vient de le demander. Seule exception : il parle ou écrit.
  « Montre » un mail garde la règle d’AP-150.
- **Devant l’annonce**, « lance-la » dit dans la pastille l’ouvre aussitôt, sans modèle.
- **Non demandé, il s’annonce** ; `why` dit à l’agent la vraie raison, une seule.
- **À l’heure dite** (`pill/launch.rs`) : `ask_user` avec `openAt` (« 14:00 », ou une date). Gardé dans la base, il part une fois,
  avec sa voix. L’heure se relit toutes les 15 s au plus, seulement quand un départ attend.
- **Empêché** (session verrouillée, écran éteint, veille, Alfred fermé, appel, réunion) : il part dès que la place est libre, dans
  les 10 minutes. Au-delà, il ne s’ouvre pas : sa carte, près de l’heure, dit l’heure prévue et pourquoi. Un plein écran seul ne
  l’arrête pas : l’heure vient de lui.
- **Changer** : `replaces` déplace, `alfred close_question <id>` annule ; sans `id`, il donne ce qui est programmé.
- **Limite** : Alfred ne réveille pas un ordinateur en veille. Un départ programmé ne se voit pas encore dans la pastille.

### AP-171. Les gestes d’affichage, tout de suite

Demande (2026-12-28) : tout ce que l’utilisateur peut faire à l’écran, Alfred le fait aussi, tout de suite.

- **Une liste, une exécution** (`pill/orders.rs`) : les mots dits, les mots tapés dans le fil d’Alfred et l’outil
  `alfred screen` passent par les mêmes ordres. Code commun à Mac et Windows.
- **Vocabulaire fermé** : chaque mot de la phrase est expliqué, sinon la phrase part au modèle. Cinq langues.
- **L’état décide** : un ordre ne se fait que s’il change quelque chose (« stop » met un récit en pause, coupe la voix
  sinon, et part au modèle quand rien ne tourne).
- **La vue reste** : devant un contenu qui n’attend rien, des mots inconnus partent à l’agent sans fermer la vue, sauf
  s’ils demandent à voir autre chose.
- **`alfred screen <action>`** (tous les agents) : la réponse dit ce qui est à l’écran. Fermer et couper la voix
  réussissent toujours. `listen_start` passe par `meeting_start` (case « Accès au micro »).
- **`notify`** : `openNow` ouvre le contenu quand l’utilisateur vient de le demander.
- **Corpus** (`pill/orders_corpus.json`) : ordres et pièges, joués dans huit états de l’écran, zéro faux déclenchement
  exigé, un ordre sur quatre mis de côté.

### AP-174. Laya, la couche de décision entre la voix et les agents

Demande (2026-12-28) : l’IA de décision choisit les actions ; il ne veut pas avoir à dire des mots clés.

- Ordre : les règles écrites (`pill/orders.rs`), puis Laya (`learned/actions.rs`, décision `pastille/action`), puis
  l’agent. La voix, la conversation continue et la saisie au fil d’Alfred passent par là. Devant une question qui
  attend, seuls les gestes d’accord lisent.
- 50 actions : l’écran et le récit, la voix, la conversation, l’écoute, les commandes de l’ordinateur (`desk/`),
  « annule », « qu’est-ce qui tourne ? », « arrête ce travail », les Réglages. Laya reçoit la phrase et la situation
  (présentation, écran, écoute, discussion). Le code lit le numéro, la durée, le niveau, l’application, la voix.
  Ce qui manque, ou une page, une conversation, une automatisation à ouvrir : l’agent.
- « Suivante » et « pause » seuls visent l’écran ; la musique doit être nommée. « Coupe le son » : l’ordinateur ;
  « tais-toi » : Alfred.
- Ajouter une action : une ligne dans `ACTIONS` (avec son risque), son ordre dans `of_action`, au moins 40 formes
  françaises et 12 par autre langue dans `learned/actions_depart/`, des phrases de contraste pour `agent`, des cas au
  corpus, et `actions::possible` si la situation la limite. Puis refaire la tête (`laya_learns_the_actions`).
- La tête (`actions_tete.bin`) et les phrases sont embarquées : une installation neuve les a, sur Mac et Windows.
  Elles ne contiennent rien de personnel (`the_embedded_phrases_hold_nothing_personal`). Ce que Laya apprend de
  chacun (corrections, « non, pas ça », gestes faits par l’agent) reste dans `.alfred/decisions/` de son espace,
  fermé à git.
- Cette décision ne se réapprend pas sur le poste (un quart d’heure de calcul) : une correction se retient pour les
  mêmes mots, sur tout écran (AP-177 : « pas ça » vaut aussi pour une phrase très proche).
- Examen à part : `laya_passes_the_exam` lit `ACTIONS_EXAM`.
- Pas fait : ouvrir par son nom une page, une conversation ou une automatisation, « note que », la vitesse de la
  voix, « lis-moi ça », « agrandis » : l’agent le fait.

### AP-172. Faire ce que l’utilisateur fait dans l’application

Demande (2026-12-28) : « En fait, tout ce que moi je peux faire aussi, je veux qu’il puisse le faire. » La pastille est à AP-171.

- **Un outil, `app`**, pour tous les agents (`agent_app.rs`). Sans argument : les familles. `--family <nom>` : les commandes,
  leurs arguments, leur `effect` (`lecture`, `change`, `irreversible`, `sortant`). `--command <nom> --args '{…}'` : la faire.
- **Aucun double** : l’outil appelle `dispatch`, comme la fenêtre. Une commande déjà portée par un autre outil s’y renvoie
  (`CARRIED`) ; une commande écartée a sa raison (`EXCLUDED`).
- **Complet par essai** : `every_command_is_accounted_for` lit les commandes du cœur et les appels de la fenêtre. Une commande
  nouvelle, sans sort, le fait échouer.
- **Secrets** : aucune commande qui rend une valeur ; les réponses sont relues (`redact`). Un module secret reste hors d’atteinte
  d’un modèle public.
- **Accord** : Alfred ne refuse rien. Suppression, achat ou envoi à un tiers : seulement si l’utilisateur l’a demandé pour cette
  chose précise ; sinon `ask_user`. Avant une suppression, la réponse dit ce qui disparaît (titre, date).
- **Fenêtre** : `app.open` ouvre la fenêtre et va à la page, la rubrique, la conversation ou le fil demandé (`pill:open`). Les
  conversations sont changées par la fenêtre elle-même (`app:conversation`) ; une préférence changée est relue
  (`settings:changed`).
- **Journal** : chaque changement s’y écrit (`app:<commande>`), sans valeur sensible.
- **Limites** : la mise à jour d’Alfred lui-même (commande native, hors `dispatch`) n’est pas offerte. `agents.defaults`, la
  disposition des pages et le profil se relisent à la prochaine ouverture de la fenêtre.

Mac et Windows : le même périmètre. Deux demandes n’existent que sous Windows, dites dans l’aide (`system`) :
`cli.installScoop` (Scoop) et `background.set` avec `home` (la place dans la barre des tâches). Sur Mac, l’outil
répond par une erreur qui donne la raison et ce qui est possible à la place (`agent_app.rs`, `ONLY`).

### AP-175. Les commandes de l’ordinateur, sans agent

Demande (2026-12-28) : piloter à la voix, par Laya, sans passer par un agent. « Ajoute tout. » Même périmètre sur Mac et
Windows. Ce lot écrit ce que les ordres font (`src-tauri/src/desk/`) ; la couche de décision (AP-174) les branche.

- **Une entrée** : `desk::make(state, Desk) -> Done` : la phrase à montrer, `aloud` pour une question, `undo` (l’ordre
  inverse). `Desk::from_words(action, mots, sujet)` lit durée, heure, niveau et application (`slots.rs`, cinq langues).
- **Jamais retenu** : au-delà de 250 ms, « C’est en cours. », puis une carte dit le résultat ou la panne.
- **Agents** : outil `desk` (`action`, `value`, `target`), pour tous, avec les mêmes fonctions.
- **Minuteurs et rappels** : table `desk_alarms`, veille unique partagée avec AP-170. Ils sonnent une fois (son du système
  et carte qui attend d’être fermée), même après un redémarrage, alors avec l’heure prévue.
- **Silence** : comme « Ne pas déranger » (AP-134) : Alfred ne parle plus de lui-même et n’envoie plus de notification au
  système ; il répond à qui lui parle. Icône barrée. Fin seule, ou par un ordre.
- **Musique** : l’application qui joue. **Applications** : les installées seulement, jamais un fichier.
- **Phrases de Laya** : `desk/phrases.json` (25 ordres) et `desk/pieges.json` ; `cote: true` ne s’apprend jamais.

| Commande | Autorisation macOS | Mac | Windows |
|---|---|---|---|
| Son | aucune | CoreAudio | `IAudioEndpointVolume` |
| Minuteurs, rappels, silence | aucune | commun | commun |
| Musique | aucune | MediaRemote (privé) | `GlobalSystemMediaTransportControls` |
| Ouvrir une application | aucune | dossiers Applications, `NSWorkspace` | dossier `AppsFolder` |
| Verrouiller | aucune | `login` (privé) | `LockWorkStation` |
| Luminosité | aucune | `DisplayServices` (privé), écran intégré | WMI, puis DDC/CI |
| Capture | Enregistrement de l’écran | `screencapture`, dossier choisi dans macOS | GDI, dossier « Captures d’écran » |
| Heure, date, batterie | aucune | IOKit | `GetSystemPowerStatus` |
| Prochain rendez-vous | Calendrier (et le droit `calendars` de l’application) | EventKit, lecture seule | `Appointments` ; une application hors Store peut se le voir refuser, la phrase le dit |

Ni Accessibilité ni Automatisation. Une capture rangée sur le Bureau peut faire demander l’accès à ce dossier.

### AP-173. Une personne reste une personne, et chaque « Alfred… » reçoit une réponse

Demande (2026-12-28) : seul à parler, avec des bruits autour, il était compté comme plusieurs personnes, et des phrases avec « Alfred » restaient
sans réponse. Complète AP-146, AP-149 et AP-167. Code commun au Mac et à Windows. Aucun modèle ajouté, aucun seuil de Laya changé.

- **Sans parole, rien** (`meetings/chunker.rs`, `is_noise`) : un passage d’une autre écriture que la langue réglée (langues
  latines), ou de 1 à 2 mots transcrits sans certitude (moyenne des mots sous 0,92, Parakeet seul), disparaît. Jamais une
  phrase avec « Alfred ». Une réponse ou un ordre court connu de la langue réglée (« oui », « stop », « suivant »)
  reste à partir de 0,60 : perdre un « oui » coûte plus qu’un bruit gardé.
- **Participant** (`meetings/people.rs`) : une voix nommée, ou au moins 5 mots transcrits et une empreinte. Les autres ne
  sont pas comptées. Leurs paroles vont à la personne la plus proche (0,30 au moins), ou à la seule personne.
- **Une voix découpée en deux** : un passage qui ressemble à une personne nommée (0,30 au moins, et plus qu’à sa propre
  voix) lui revient.
- **Seul** : la voix d’Alfred ne compte jamais. Une autre voix compte après deux vraies phrases. Seul, une phrase qui
  ressemble à 0,30 au moins à la voix gardée est la sienne.
- **Chaque demande a une suite** (`pill/live.rs`) : une file. Une demande derrière une autre le dit ; après 20 s, « C’est
  plus long que prévu » ; finie sans réponse parlée, en échec ou après 10 minutes, Alfred le dit en une phrase.

Mesures (copies de 8 enregistrements, modèles locaux, puis rejeu sans micro ni agent) :

| Cas (218 s, une personne et des sons autour) | Avant | Après |
| --- | --- | --- |
| Personnes, hors Alfred | 3 | 1 |
| Durée attribuée à des personnes qui n’existent pas | 87,9 s | 0 s |
| Passages sans parole gardés | 13 | 2 (vides à la retranscription, donc sans certitude à lire) |
| Demandes avec « Alfred » parties sans clic | 1 sur 3 | 3 sur 3 |
| Cartes Oui / Non | 6 | 3 au rejeu |
| Vraies phrases perdues | — | 0 |

Sur les 7 autres enregistrements : aucune phrase retirée, mêmes personnes, sauf une voix sans aucun passage écartée (3 → 2).

Seuils : vraie parole de 0,97 à 1,00 de certitude, sons sans parole de 0,78 à 0,91 (une seule vraie phrase sous 0,93, de 3
mots) ; sa voix à 0,34 et plus de la voix gardée dans le cas, sons sans parole à 0,29 et moins.

Limites : les vraies réponses courtes sont rares dans ces données. Avec Whisper ou un service distant, seul le filtre
d’écriture s’applique. Les réponses parlées soldent les demandes dans l’ordre. La voix gardée se
reconnaît au nom affiché du compte, prénom seul ou nom complet dans n’importe quel ordre : `id -F` sur Mac ; sous Windows
l’annuaire (`GetUserNameExW`), puis le compte local (`NetUserGetInfo`), puis `USERNAME`. Non vérifié : vrai micro, vraie application, Windows, une vraie réunion à
plusieurs dans une pièce. Banc : `meetings/diarize/banc.rs`, `meetings/banc.rs`, `banc_de_la_conversation`.

### AP-176. Une notification quitte la liste après une heure

Demande (2026-12-28) : « Tout ce qui est au-delà d’une heure, de le virer de la liste des notifications, et que ce soit ordonné
du plus récent au plus ancien. […] Par défaut, une heure, mais tu peux le configurer. » Modifie AP-167 (24 heures pour une
information, sans limite pour une carte ouverte). Code commun au Mac et à Windows.

- **Part après une heure**, ouverte ou non : une information, un résultat, un contenu demandé, un travail fini. L’heure compte
  depuis l’arrivée. Le contenu reste dans sa conversation. Les cartes gardées d’avant la mise à jour suivent la même règle.
- **Reste jusqu’à sa décision** : une question, un accord, un travail arrêté par une panne, la suite d’une réunion. Un travail en
  cours n’est pas dans cette liste : ses agents restent visibles.
- **Sous ses yeux** : la carte ouverte devant lui ne part pas ; elle s’en va quand il la quitte.
- **Ordre** : la liste va de la plus récente à la plus ancienne, questions comprises. La pile, une carte à la fois, montre
  toujours d’abord ce qui l’attend.
- **Cloche** : même durée, même tri. Une ligne qui attend une réponse reste.
- **Réglage** : Réglages › Apparence, « Notifications gardées dans la liste » : 30 minutes, 1 heure, 4 heures, 1 jour. Clé
  `notifications.keepMinutes`. Une durée plus courte agit tout de suite.
- **Charge** : aucun contrôle périodique. Le cœur prévoit un seul réveil, à l’heure de la prochaine (`leave_later`). La cloche se
  revoit à chaque événement et au retour dans la fenêtre (`leaveOnTime`).

L’écran ne change pas : une information part toujours après 30 secondes au plus.

*AP-182 : la durée ne vaut pas pour le résultat d’une question répondue, qui n’entre pas dans la liste.*

### AP-180. Aucune relance dans la conversation
Demande d’Alexandre (2026-12-28) : « avoir un carré avec les relances, ça je veux pas ».

- L’encart « Relance à la fin de … » au-dessus de la saisie est retiré, dans la page d’un agent et dans une page de module.
- Une relance en attente (`agents.watches`) est une ligne du suivi, à droite (`panel/AgentActivity.tsx`) : ce qu’elle attend,
  son heure limite. Un clic l’ouvre, avec « Annuler la relance ». Elle reste montrée même après plusieurs automatisations.
- Le panneau ne s’ouvre pas pour elle. Une page de module n’a pas ce panneau : la relance ne s’y voit pas, elle part quand même.
- Une automatisation, un rappel ou une prochaine exécution n’a jamais d’encart dans la conversation : ils se voient chez leur agent.
- Une lecture en panne se dit à droite, avec « Réessayer ».

### AP-177. Parler librement : Laya comprend plus de tournures, sans agir plus à tort

Demande (2026-12-28) : parler librement à Alfred, sans mots-clés. AP-174 laissait 30 ordres sur 92 à l’agent pour rien,
souvent juste sous le seuil. Même code et même tête sur Mac et Windows.

**Causes**
- Trop peu de tournures différentes, et des mots français restés dans les phrases des autres langues.
- Une tête à 128 axes, trop courte pour 51 choix.
- Des seuils posés à la main, sans lien avec le coût d’une erreur.
- Une action impossible à l’écran prenait une part de la confiance des autres.

**Ce qui change**
- **Phrases** (`actions_depart/`) : mélange de langues corrigé. Trois fichiers de plus : des tournures variées (question,
  envie, constat, hésitation, auto-correction, mot anglais), les autres langues, et des phrases de contraste pour
  `agent` (mêmes mots, autre sens ; dites à quelqu’un d’autre ; rapportées ; pour plus tard ; niées).
- **Situation d’une phrase** : tirée de ses mots. Ajouter une phrase n’en déplace plus aucune autre.
- **Tête** (`laya-tete`, `Shape`) : 512 axes, calculés sur 3 000 exemples. Les axes étaient déjà blanchis. Les têtes
  apprises sur le poste gardent leur réglage.
- **Fichier** (`actions_tete.bin`) : la tête repliée en une matrice largeur × choix, 1,3 Mo au lieu de 8 Mo. Mêmes
  probabilités à 6·10⁻⁶ près. L’avis des plus proches exemples ne servait pas aux actions : il n’est plus livré.
- **Seuils par risque** (colonne de `ACTIONS`) : sans suite 0,79 ; gênant 0,94 ; fort 0,99 (verrouiller demande
  toujours que la phrase parle de l’ordinateur). Ils viennent des seules phrases mises de côté.
- **Situation** (`actions::possible`, `actions::choose`) : une action impossible n’est jamais choisie, et la confiance
  se calcule sur les seules actions possibles. Si elles pèsent moins de 20 % en tout, l’agent lit.
- **Correction** : « non, pas ça » vaut aussi pour une phrase dont la lecture ressemble à 0,85 au moins (cosinus des
  traits réduits). Elle ne va que vers l’agent. Les politesses sont ignorées. Aucun réapprentissage.

**Mesure** : des familles de tournures mises de côté (une action, une langue, les deux premiers mots ; une famille sur
cinq). Elles n’entrent pas dans la tête qui les juge. La tête livrée apprend ensuite tout. Chiffres : § 9 de
`analyse-decision-rapide.md`.

**Limites**
- Une tournure jamais apprise reste difficile : environ une sur deux.
- Les pièges durs sont à 2,6 % de faux, au-dessus des 2 % visés.
- Les contraires se confondent encore (monter et baisser, couper et remettre le son, ne plus déranger et déranger).
- La correction proche touche peu de phrases : 5 % de celles à un mot d’écart.
- L’examen caché n’a pas été passé ici. Windows n’est pas mesuré.

### AP-181. Un suivi parti ne se lit pas dans le fil

Suite d’AP-180 (accord d’Alexandre, 2026-12-28). Une relance partie s’affichait comme un message de l’utilisateur : une grande
bulle bleue « Relance automatique… », avec son JSON.

- **Le message d’un suivi va à l’agent seul** (`isWatchMessage`, identifiant `watch:`). Ni bulle, ni repère dans la marge, ni
  message qui part, ni ligne dans la file au-dessus de la saisie. Vrai aussi pour un suivi perdu avec sa session (AP-151).
- **La réponse de l’agent reste**, avec son travail.
- **La file garde son ordre** : un suivi caché ne change pas de place quand on déplace les autres messages.
- Rien n’est effacé : le message reste dans la conversation gardée. Seul l’affichage change, donc les anciennes bulles
  disparaissent aussi.

### AP-182. Une question répondue ne laisse rien dans la liste

Demande (2026-12-28) : « quand j’ai répondu à la question et que ça a été bien traité, il n’y a pas dans l’historique à remettre
cette notification-là. On met seulement les éléments qui sont encore d’actualité. » Modifie AP-167 et AP-176. Cœur :
`pill/settled.rs`. Code commun au Mac et à Windows, et aux trois harnais.

Exemple : « Envoyer le devis à Mme Martin ? », puis « Envoyer ». La carte et sa ligne partent. Alfred confie l’envoi à
Builder. Au retour, la barre dit « Le devis est parti à Mme Martin. ». Ni la liste près de l’icône ni la cloche ne le gardent.

- **La question part tout de suite**, répondue ou retirée : pop-up, voix, conversation, Telegram par un agent, passage
  arrêté. Sa ligne de cloche est retirée, pas marquée lue. Elle garde sa place pendant que la réponse part, et revient dans
  les deux listes si l’envoi échoue.
- **Le résultat réussi s’annonce comme avant**, puis ne se garde pas, même long. Il reste dans la conversation.
- **Ce qui reste** : une question sans réponse, même rangée ; une panne ; une suite qui pose une question ; la suite d’une
  réunion ; un contenu montré exprès (`show`) ou demandé à voir.
- **Une information sans lien** garde la règle d’AP-176.
- **Pendant le travail**, aucune carte : l’agent se voit déjà près de l’icône (essai
  `nothing_new_to_find_while_the_work_goes_on`).
- **Le lien se lit dans la filiation**, jamais dans les mots ni dans une durée : le tour qui reçoit la réponse, les missions
  confiées ou relancées dans ce tour, le tour de leur retour, et ainsi de suite. Une question posée dans un tour qui attend la
  réponse vaut pour ce tour. Une question d’automatisation vaut pour le résultat du passage.
- **Nouvelles groupées** : seules les réglées partent.
- **Redémarrage** : le réglage `pill.settled` garde les 256 dernières marques.
- **Charge** : aucune minuterie. Aucun appel réseau. La lecture de la mission est locale.

Dans le doute, la carte reste. C’est le cas ici :

- un retour de suivi Codex (`watch:`) ou un message latéral ;
- une réponse glissée dans un tour déjà en cours, pour autre chose ;
- une question fermée par un agent sans `answer` ni `reason: "answered"` ;
- un sous-agent du harnais dont le retour arrive après un redémarrage ;
- un `alfred notify` court, sans contenu, que la pastille n’a pas dit.

Corrigé au passage : une réponse en échec dite à la pastille n’était pas marquée en panne (depuis AP-121). Elle pouvait
quitter la liste après une heure.

**Non vérifié** : la vraie application, la vraie voix, les trois vrais harnais, Telegram, Windows. Les captures viennent d’un
faux cœur.

### AP-179. Des vidéos dans la grande vue, pilotées à la voix

Demande (2026-12-28) : montrer une vidéo en grand, la lancer, la mettre en pause, avancer, reculer, aller à un instant ;
passer d’une présentation à une vidéo et revenir. Même code sur Mac et Windows.

**Le cœur décide, la fenêtre lit** (`pill/player.rs`)
- La vue reçoit `preview.media` : en lecture ou non, et l’instant demandé. Elle rend où elle en est (`pill.media`), quatre
  fois par seconde au plus. Chaque demande a un numéro : un relevé parti avant elle ne la défait pas.
- socle-ui 9.24.0 (D-903) porte l’instant demandé, la position, la fin, l’échec et le lien vers un fichier. Aucun dessin
  nouveau. Le volume et le son coupé ne sont pas ajoutés : « plus fort » reste celui de l’ordinateur.

**Les ordres** (`pill/media_words.rs`, vocabulaire fermé, cinq langues)
- Lire, pause, reprendre, avancer, reculer (10 s sans durée), aller à un instant, au début, à la fin, « remets ce
  passage » (10 s en arrière), « reviens à la présentation ».
- Ils ne valent que devant une vidéo ou un son. « Suivante » et « précédente » changent toujours de contenu. « Va à la
  deux » est un contenu, « va à deux minutes » un instant. Après la fin : une seconde avant elle, et Alfred le dit.
- L’agent : `alfred screen video_play|video_pause|video_seek --at 2:00|video_skip --by -30`. La réponse donne la
  position, la durée et si elle passe.
**Laya** (`learned/actions.rs`)
- Deux têtes. Sans vidéo, celle d’avant (`actions_tete.bin`), inchangée à l’octet, avec la même question et les mêmes
  phrases. Devant une vidéo ou un son, une seconde (`actions_tete_video.bin`, décision `pastille/video`), avec cinq
  actions de plus (`video_forward`, `video_back`, `video_seek`, `video_rewatch`, `video_show`).
- Une seule tête pour tout faisait baisser les anciens ordres (573 → 542 sur 1234 phrases de côté) : écartée.
- Devant une vidéo, sur les phrases de côté : Laya seul lit 42 des 101 ordres vidéo, les règles et Laya 94. Pièges
  vidéo : Laya en prend 2 sur 54 (« avance le point de deux jours »), un nombre qui n’est pas une durée l’écarte : 0.
  Pièges d’avant redits devant une vidéo : 26 sur 1214.
- La durée et l’instant se lisent toujours par règle.
- Refaire la tête de la vidéo : `ALFRED_LAYA_VIDEO=1` devant l’essai `laya_learns_the_actions`.

**Alfred se tait pendant la vidéo**
- Vidéo en lecture : ni récit, ni voix, ni annonce parlée. Le message s’affiche.
- Il parle : la vidéo se met en pause. Elle repart si rien n’en sort ou si c’est un ordre de lecture. Une question à un
  agent la laisse en pause jusqu’à « reprends ».
- Le son de la vidéo n’est pas sa voix : en conversation continue, la piste du système est ignorée ; au micro, une autre
  voix que la sienne est ignorée ; une phrase trop courte pour une empreinte ne vaut que si elle est un ordre de vidéo.

**De la diapo à la vidéo, puis retour**
- Un lien vers une vidéo ou un son du disque (relatif, `file:`, chemin complet ; `#t=120`) l’ouvre dans la vue.
  « Lance la vidéo » ouvre le premier lien de la page. Fin, « reviens à la présentation », « ferme » ou Échap : la même
  diapo, au même mot.
- Dans une suite, `file` avec `start` et `end` : le récit dit ses mots, joue la vidéo, attend sa fin, puis continue.
  « Reprends la présentation » la laisse.
- Absente, abîmée ou illisible : sa fiche avec la raison, et le récit continue.
- Un lien YouTube ou web s’ouvre dehors, comme avant : [étude](videos-internet.md).

**Limites**
- Sans empreinte de sa voix gardée, ce que le micro entend de la vidéo passe pour lui. Un casque l’évite.
- En visio, ce que disent les autres participants est ignoré tant qu’une vidéo passe.
- L’enregistrement d’une réunion transcrit aussi la vidéo.
- Un fichier `.md` montré se lit comme du code : ses liens ne se cliquent pas. « Lance la vidéo » les trouve.
- Windows n’est pas essayé. La voix réelle sur une vraie vidéo n’est pas essayée.

### AP-183. Le gras se voit, les signes ne se lisent nulle part

Demande (2026-12-28) : une information montrait « **Charge à 80 % :** » avec ses étoiles.

**Cause.** La barre donnait le texte brut de l’agent à `Companion`, qui ne mettait rien en forme. D’autres endroits (cloche,
cartes, notification du système) faisaient pareil. Trois lectures différentes retiraient une partie des signes.

**Une lecture par langage**, vérifiée sur le même tableau (`src/lib/inlineText.cases.json`) :

- `src/lib/inlineText.ts` : le texte propre et les marques (gras, italique, code) ;
- `src-tauri/src/kernel/inline_text.rs` : le texte propre, pour la voix, le sujet et le système ; `cut` coupe sans signe ouvert.
- Un signe ouvert jamais fermé disparaît. `2 * 3`, `a_b_c`, un chemin, une adresse et le contenu d’un code restent.

**Où le texte se montre.**

- Barre : le gras, l’italique et le code se voient (`saying.marks`, socle-ui 9.25.0, D-904).
- Cartes, grande vue : titres, lignes et réponses sans signe. Leur contenu reste en Markdown.
- Cloche, notification du système (Mac et Windows) : sans signe.
- Voix : sans signe.
- Un numéro de liste reste partout, à l’écran comme à la voix : il a un sens (« 1. Devis.pdf »).
- La lettre ou la valeur à approuver se montre telle qu’elle partira, avec ses signes s’il y en a.
- Le texte gardé dans la conversation ne change pas.

**Limite.** Un texte coupé au milieu d’un `_italique_` qui commence par un nom en `_` (`_outils`) peut perdre ce souligné.

**À pousser.** socle-ui (branche `ap-183-gras`, 9.25.0) avant Alfred : la CI l’installe au commit `SOCLE_UI_REF`.

**Non vérifié** : la vraie application, Windows, la voix à l’oreille.

### AP-184. Une question en fin de tour ne bloque plus Alfred

Panne (2026-12-29) : de 10 h 07 à 14 h 10, aucun agent n’avançait et des automatisations refusaient de partir
(« le passage précédent n’est pas fini »). Rien ne le disait.

**Cause.** Dans `pill.report`, une instruction prenait deux fois le verrou de la pastille :
`pill().news_line(…).or_else(|| … pill().asked_line(…))`. Une garde sans nom vit jusqu’à la fin de l’instruction. Quand un
tour finit par une question, il n’a pas de nouvelle : le second appel attend le premier, pour toujours. Tout ce qui passe
ensuite par la pastille attend aussi : la fin d’un passage, le début d’un tour. Le défaut est entré avec AP-182 (0.1.27).

**Correction.** Un seul verrou pour les deux lectures. `held::tests::no_statement_takes_the_same_lock_twice` relit tout le
code et refuse ce motif ; `a_turn_that_ends_with_a_question_never_blocks_the_pill` rejoue la panne.

### AP-185. Le filet : une panne pareille se voit et se lève seule

Demandé après AP-184 (quatre heures bloqué, sans que rien le dise). La cause d’AP-184 est corrigée ; ceci est pour la
prochaine cause, quelle qu’elle soit. Détail des échéances : A-39 de `docs/automatisations.md`.

- **La place d’un passage se rend sans la pastille.** `tell::passage_ended` note la fin ; la pastille la lit quand elle
  se prend, donc avant la nouvelle du passage suivant. `Slot::drop` ne retire que son propre passage.
- **Échéance par passage**, en temps d’éveil (`awake.rs`). Dépassée, la boucle des plannings libère le passage : place
  rendue, programmes arrêtés, échec au Journal, écoute remplacée. « Zéro garde-fou » reste : l’échéance est au-delà des
  limites déjà appliquées.
- **Alerte** « « Relevé » n’a pas été fait depuis 10:07 », une fois, puis « a repris ».
- **Tour d’agent** : un lancement sans réponse après 60 à 70 s d’éveil dit « Ce tour n’a pas démarré », avec
  « Réessayer ». Un tour qui a reçu un accusé, un élément, une carte ou une réponse n’a pas de délai nouveau.
- **Gardien des verrous** (`watchman.rs`), un fil du système. Toutes les 5 s, il essaie la pastille, la base d’Alfred,
  les activités et les réunions, sans les attendre. 30 s tenu (et 6 essais ratés de suite) : le journal technique dit
  le fichier et la ligne. 60 s (et 12 essais) : c’est un gel. Un Mac lent, une veille ou un réveil n’en font pas un :
  le temps se compte en éveil, et un verrou rendu entre deux essais remet le compte à zéro.
- **Redémarrage seul** (`watchman::RESTART`, activé sur le oui de l’utilisateur). Une notification du système, envoyée
  sans tokio, « Alfred est bloqué. Il redémarre pour reprendre. » ; les écoutes, les agents et Python s’arrêtent
  (cinq secondes au plus) ; Alfred repart sans grande fenêtre. Deux redémarrages au plus par heure, comptés dans
  `restarts.json` ; au-delà, « Relancez-le pour reprendre. » Jamais tant que le son d’une réunion ou d’une dictée
  arrive : il prévient, puis redémarre quand l’enregistrement est fini et que le gel dure. Au retour, une notification
  nomme ce qui reprend ; les cartes, les conversations et les échéances sont relues sur le disque, et un tour coupé se
  dit comme après une fermeture.
- **Gel d’essai**, dans une copie isolée seulement (identifiant autre que `app.alfred.desktop`). Lancer la copie avec
  `ALFRED_TEST_FREEZE=/chemin/du/fichier`, puis écrire dans ce fichier `pastille`, `base`, `activites` ou `reunions` :
  le verrou est pris et jamais rendu. Le fichier est effacé avant le gel. Avec `ALFRED_TEST_SOUND=1`, le micro ne
  s’ouvre pas : une réunion enregistre un son inventé, et `dictee` lance la prise de son d’une dictée pendant 90 s.
- **Nuit.** Une erreur toutes les 15 à 30 min (« Telegram est injoignable » après 13 s, parfois « Durée maximale
  dépassée ») venait des réveils de maintenance : le script attendait une connexion coupée par la veille. Un passage
  d’écoute qui échoue après que le Mac a dormi n’écrit plus rien et repart ; une vraie panne échoue encore au suivant.

**Coût.** Prise d’un verrou : une addition et deux écritures en mémoire de plus, environ 0,5 ns (6,0 contre 5,5 ns,
`rustc -O`, 20 millions de prises). Gardien : un réveil toutes les 5 s, quatre essais de verrou.

**Essais.** Rejeu avec la pastille tenue par un fil (`automation_net_tests.rs`, `automation_listening_tests.rs`, chacun
dans son processus), gardien avec un témoin (`watchman_tests.rs`), relecture de la base sans fermeture
(`pill/kept/tests.rs`, `automation_net_tests.rs`), lancement qui ne répond pas (`store.test.ts`).

**Non prouvé.** La vraie application, une vraie veille, Windows en marche (types vérifiés seulement), le redémarrage
réel et les notifications réelles du système.

### AP-186. Une phrase à deux voix se coupe entre ses mots

**Règles.**
- Les temps des mots se gardent avec le passage (colonne `words`). Ils ne valent que s’ils redisent le texte : un texte
  corrigé les ignore.
- En direct, à chaque passe, un passage à deux voix se coupe entre ses mots, sans retranscrire. Un passage pas encore
  entendu en entier attend sans nom.
- À la fin, les morceaux d’au moins 1 s se retranscrivent, comme avant. Un morceau qui revient sans texte garde les
  mots que le passage avait : la coupe n’est plus abandonnée.
- Ensuite, dans chaque morceau, seules les répliques de moins d’une seconde se coupent aux mots, si un mot tombe en
  entier dans leur tour.
- Sans temps des mots (service distant, ancien passage, autre modèle), la méthode d’avant reste. Les anciennes réunions
  ne changent pas.
- Un mot sous deux voix garde celle du mot d’avant si elle en couvre au moins la moitié de la mieux placée. Un mot hors
  de tout tour va à la voix la plus proche, à moins de 2 s.

**Mesures** (72 sons inventés, lot de contrôle, avant → après).

| | sans direct | après un direct |
|---|---|---|
| mots écrits sous un mauvais nom | 3,77 → 3,42 % | 3,77 → 3,50 % |
| mal attribués hors parole en même temps | 7,00 → 5,93 % | 7,00 → 5,72 % |
| phrases perdues | 359 → 354 | 359 → 343 |
| sons propres, mauvais nom | 3,97 → 3,56 % | 3,97 → 3,34 % |

- Personnes justes au contrôle : inchangé. Au réglage : une personne en trop de plus (un son de bébé).
- En direct, mots faux au premier affichage : 24,7 → 11,6 %. Attente médiane d’un nom : 22,5 → 27,4 s.
- Une première version coupait aussi à la fin sans retranscrire : elle perdait plus de phrases (359 → 370). Écartée.

**Limites.**
- La télévision reste le cas faible, et recule sur deux sons (mauvais nom 23,66 → 26,34 % sur ce cas au contrôle).
- Un son à un seul adulte recule (16 → 38 mots sous un mauvais nom sur 391).
- Une personne coupée en deux voix reste en deux : aucun seuil sûr.
- Une télé ou une radio reste comptée comme une voix : aucun critère ne l’écarte sans retirer aussi une personne.
- Non vérifié : les demandes « Alfred… » après la coupe, les réunions longues, une vraie réunion, Windows.

### AP-186 (C5). La phrase finit aussi dans le bruit

En conversation, un café ou une télévision dépassent sans cesse trois fois leur minimum : le silence de 700 ms
n’arrivait pas, les phrases se collaient et la demande « Alfred… » se perdait au milieu.

**Règle** (`chunker.rs`, conversation seulement ; les réunions ne changent pas). Une phrase finit aussi quand le niveau
reste 900 ms sous trois fois le bruit de fond récent (le 10e centile des 15 dernières secondes), sans dépasser la moitié
de la voix récente. Il faut 600 ms de voix nette, ou 2 s de fond après un mot bref. La règle ajoute des coupes et n’en
retire aucune.

**Mesuré** sur 8 montages à voix de synthèse (80 demandes ; réglée sur 4, jugée sur 4). Moitié jugée, phrase lue juste
à la place de Laya : parties 34 → 38 sur 40, manquées 6 → 1 ; sans Laya : parties 12 → 13, manquées 15 → 13. Aucune
fausse demande. Phrases rendues : 63 → 77 pour 81 dites.

**Limite.** Une phrase courte, seule dans le bruit, est parfois moins bien transcrite qu’au milieu d’un long morceau :
mots non écrits 407 → 453 sur 1 652. Retirer le bruit en tête de phrase n’y change rien (475).

**Non prouvé.** Une vraie voix, un vrai micro, Windows.
