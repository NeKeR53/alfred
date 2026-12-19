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

## Ordre de réalisation

1. AP-1 : arrière-plan.
2. AP-2 : raccourci et pastille.
3. AP-3, AP-4, AP-5 : questions, calque flouté, accord.
4. AP-6 à AP-9 : agents.

La pastille et le calque flouté passent d’abord par socle-ui (`/design propose`).

## Limites connues

- Les effets de flou natifs se vérifient sur la vraie machine ; WebView2 (Windows) reste à mesurer.
- Le raccourci global peut entrer en conflit avec une autre app (Handy, Raycast) : il est réglable.
