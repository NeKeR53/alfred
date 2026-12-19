# Agents et pastille — décisions

Décidé le 2026-12-19 avec Alexandre, puis délégué sans autre question. Chaque décision donne sa raison. Modèle inspiré
d’Argos (`~/Workspace/Argos`, Assistant / Agents / Workers), sans son visuel. Maquette validée :
`docs/maquettes/pastille.html`.

## Le modèle : trois couches, un seul socle

| Couche | Rôle |
| --- | --- |
| Capacités (skills et CLI) | Les mains. Un skill installé expose ses fonctions à tout le monde. |
| Pages (modules) | Les yeux. Une page croise plusieurs sources pour une tâche ; elle ne recopie pas un service. |
| Agents | La tête. Ils lisent, préparent et proposent. |

Les trois couches partagent les mêmes fonctions et la même mémoire.

## Décisions

### AP-1. Alfred vit en arrière-plan

- Fermer la fenêtre principale ne quitte pas Alfred : la fenêtre se cache. Une icône reste dans la barre des menus
  (macOS) ou la zone de notification (Windows), avec un menu : Ouvrir Alfred, Parler à Alfred, Quitter.
- « Quitter » (menu de l’icône, Cmd+Q) arrête vraiment Alfred.
- Réglage « Ouvrir Alfred à l’ouverture de session » (plugin autostart), éteint par défaut ; au démarrage automatique,
  Alfred part caché.
- Réglage « Garder Alfred en arrière-plan quand je ferme la fenêtre », allumé par défaut.

Raison : les automatisations, la pastille et les propositions n’ont de sens que si Alfred tourne sans sa fenêtre. Un
démon séparé (comme Argos) coûterait cher : le cœur Rust vit déjà dans le processus Tauri. On le fera seulement si un
vrai besoin apparaît.

**Réalisé (2026-12-19).**

- Icône : `src-tauri/src/background.rs`, fonction `tray-icon` de Tauri 2. Menu Ouvrir Alfred, Parler à Alfred,
  Quitter Alfred, dans les cinq langues (`src-tauri/locales`), refait quand la langue change. macOS : icône
  monochrome « template » (`icons/tray-template.png`, un smoking à nœud papillon), un clic ouvre le menu. Windows :
  l’icône en couleur ; clic gauche ouvre Alfred, clic droit le menu.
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
- Un appui court (sans maintien) ouvre la pastille en saisie au clavier.
- La pastille est une fenêtre à part : transparente, sans bordure, toujours au premier plan, sans icône dans le Dock
  ni la barre des tâches, et elle ne vole pas le focus pendant la dictée.
- Elle se ferme d’elle-même quand rien n’attend (Échap la ferme aussi).
- Ce que tu dis part dans une conversation « Pastille » de l’agent Alfred, visible ensuite dans la page Agent.

Raison : parler à Alfred sans quitter ce qu’on fait, sans ouvrir la grande fenêtre.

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

### AP-4. « Montre-moi » : le calque flouté

- Un élément peut porter un contenu à montrer (un mail préparé, un texte, un ticket). « Montre-moi » ouvre un calque
  plein écran sur l’écran actif : tout ce qui est derrière est flouté par l’effet du système (macOS : vibrancy ;
  Windows : Acrylic), le contenu s’affiche au centre, avec ses sources reprises de la mémoire.
- Actions dans la pastille : Envoyer (ou l’action de l’élément), Modifier, Annuler ; ou à la voix (« envoie »).
- Après l’action, le calque et la pastille se ferment. Une action qui s’annule garde 5 secondes « Annuler » ; une
  action irréversible attend un « Envoie » explicite.

Raison : voir avant d’agir, sans perdre ce qu’on faisait.

### AP-5. Une action vers l’extérieur attend l’accord

L’agent lit et prépare librement. Tout envoi ou changement chez un service (mail, ticket, message) passe par une
proposition (`ask_user` avec l’action) et attend ton accord, sauf réglage contraire de l’agent.

Raison : même logique que les automatisations (A-3) et les clients.

### AP-6. Des agents à la place des conversations à gauche

- Un **agent** : un nom, une mission en une phrase, des consignes, les skills autorisés (parmi les installés), le
  modèle, des déclencheurs facultatifs (rattachés aux automatisations existantes) et ce qu’il peut faire sans demander.
- La page Agent montre à gauche la liste des agents ; sous chaque agent, ses conversations.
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

Alfred confie une mission à un agent ; l’agent rend compte plus tard, comme un message. Entre agents, seulement des
questions et des informations, jamais d’ordres, avec un plafond de messages par paire. Chaque niveau pilote seulement
celui du dessous.

Raison : repris d’Argos (D13, D40), qui l’a éprouvé.

### AP-9. Mémoire : commune, plus un carnet par agent

- La mémoire d’Alfred est commune : tous les agents la lisent ; chaque écriture porte le nom de l’agent.
- Chaque agent a un carnet privé pour son métier.
- Chaque agent est une source réglable dans Réglages › Mémoire, comme l’est déjà « agent ».

Raison : un assistant personnel ne doit pas faire redire les mêmes faits à chaque agent.

**AP-6 à AP-9 réalisés (2026-12-19).**

- Fiche : `src-tauri/src/agent_roster.rs`. `agents/<id>/agent.json` (id, nom, mission, skills, harnais, modèle,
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
- Menu de gauche : une section par agent qui a des conversations, Alfred d’abord (`agentZoneSections`,
  `src/shell/agentZone.ts`) ; chaque section a son « + ». Une section vide reste cachée (règle du socle). Une
  conversation d’un agent retiré ou à valider revient sous Alfred. Fenêtre Agent détachée : la liste groupe par
  agent.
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
- `ask_agent` et `tell_agent` : questions et informations seulement, 4 000 caractères, plafond de 20 messages par
  paire en 10 minutes (`_alfred_agent_lateral` dans la base de l’espace). La coquille dépose le message
  (`src/features/roster/lateral.ts`) : une réponse dans la conversation qui a posé la question, le reste dans une
  conversation « Échanges avec … » de l’agent visé, créée au premier message.
- Mémoire : `memory_note` signe avec la source de l’agent (`agent` pour Alfred, `agent:<id>` sinon) ; chaque agent
  est une source réglable dans Réglages › Mémoire. Carnet privé : `<espace>/.alfred/agents/<id>/carnet/*.md` (local,
  jamais versionné), 200 Ko par note.
- Déclencheurs : une automatisation agentique nommée dans une fiche validée lance la conversation avec cet agent.
- Tests : 8 tests Rust (fiche, accord, Builder, lien et charte, carnet, plafond, mission, signature) ; Vitest :
  sections par agent, Builder caché hors profil créateur, Réglages avec un service muet, fiche qui s’enregistre sans
  skills ni automatisations, dépôt d’un message entre agents. Essai dans le navigateur avec le faux cœur : choix
  d’agent, section du menu, validation, création, service muet, palette.

**Limites (AP-6 à AP-9).**

- Les skills autorisés sont donnés dans les consignes : le harnais peut toujours lire un autre skill de l’espace.
- Un message entre agents est marqué remis quand la coquille le prend : un dépôt en échec est notifié, pas rejoué.
- `exterieur` est dit dans la charte ; l’accord des actions vers l’extérieur dépend d’AP-5, pas encore codé.
- Supprimer une fiche garde son carnet ; ses conversations reviennent à Alfred.
- Non vérifié : la vraie application, Windows, un vrai harnais (charte reçue, outils filtrés, rapports).

## Ordre de réalisation

1. AP-1 : arrière-plan.
2. AP-2 : raccourci et pastille.
3. AP-3, AP-4, AP-5 : questions, calque flouté, accord.
4. AP-6 à AP-9 : agents.

La pastille et le calque flouté passent d’abord par socle-ui (`/design propose`).

## Limites connues

- Les effets de flou natifs se vérifient sur la vraie machine ; WebView2 (Windows) reste à mesurer.
- Le raccourci global peut entrer en conflit avec une autre app (Handy, Raycast) : il est réglable.
