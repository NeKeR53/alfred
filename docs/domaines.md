# Domaines du cœur

Le cœur (`src-tauri/src`) suit une architecture hexagonale. Le métier d’un domaine ne connaît ni les autres domaines, ni
la fenêtre : il parle à des contrats. On peut donc changer un domaine, ou faire tourner Alfred sans fenêtre, sans toucher
aux autres.

## La carte

`src-tauri/domains/<domaine>.json` range chaque module de premier niveau dans un domaine. C’est la seule source.

| Domaine | Son métier |
| --- | --- |
| `kernel` | Ce que tout le monde peut citer : erreurs, textes, base du poste, état, événements, ports. |
| `platform` | Outils du système sans métier : git, processus, exécution bloquante isolée, adresses, éditeur. |
| `entry` | Ce qui appelle les domaines : fenêtre, serveur local, outils et ligne de commande des agents, démarrage, assemblage. |
| `space` | L’espace de travail : ses modules, ses pages, son menu, sa base, ses photos et ses copies. |
| `functions` | Faire tourner un module : fonctions, scripts, états, tâches, événements, fichiers, recherche. |
| `studio` | Construire un module : recettes, relecture, maquettes, essais, librairies, droit de créer. |
| `accounts` | Joindre un service : clients, connexions, coffre, accords, dossiers du poste. |
| `documents` | Lire et produire un document ou une image. |
| `ai` | Capacités d’IA et décisions locales : services, modèles téléchargés, apprentissage. |
| `skills` | Skills des agents et Code Mode : dossiers, commandes, clés, scripts gardés. |
| `marketplace` | Partager et mettre à jour des modules. |
| `agents` | Les agents : harnais, fiches, conversations, missions, délégués. |
| `automations` | Déclencheurs, planning, passages. |
| `pill` | Ce qu’Alfred montre et demande hors de sa fenêtre. |
| `voice` | Micro, dictée, lecture à voix haute. |
| `meetings` | Enregistrer, transcrire et résumer une réunion. |
| `memory` | Ce qu’Alfred retient. |
| `desk` | Commandes de l’ordinateur sans agent : son, minuteurs, applications. |

## Qui peut citer qui

```
entry (fenêtre, serveur local, outils des agents, démarrage, assemblage)
  │ cite tout, n’est cité par personne
  ▼
domaines ──▶ contrats des autres domaines (`<domaine>::api`)
  │
  ▼
platform (git, processus, éditeur…) ──▶ kernel (erreurs, textes, état, événements, ports)
```

- Un domaine ne cite jamais le code d’un autre domaine. Il cite son contrat, `<domaine>::api`.
- Un contrat ne cite que le noyau et d’autres contrats.

## Le contrat d’un domaine

- `<domaine>/api.rs` : des traits courts, nommés par l’intention (« demander à l’utilisateur »), pas par le moyen
  (« ouvrir la pastille »), et les données échangées. Ni SQL, ni Tauri, ni HTTP, ni type d’une librairie.
- `<domaine>/provide.rs` : le domaine tient ses traits avec son propre code, et `register` les enregistre.
- `assembly.rs` relie tous les domaines au démarrage.
- L’appelant : `state.port::<dyn pill::api::Attention>().ask(state, …)`. Un essai enregistre un faux à la place.

## Une fonctionnalité a besoin d’un autre domaine

Dans cet ordre :

1. Le code est-il au bon endroit ? Une règle qui parle d’un autre domaine y déménage. Une aide sans métier va au noyau.
2. Est-ce un fait à annoncer ? Le domaine annonce ce qui s’est passé ; celui que cela concerne réagit.
3. Sinon, une question ou un ordre : une méthode dans le contrat du domaine qui répond.

Un nouveau module entre dans un domaine existant. Un nouveau domaine se justifie par un métier à part, et ajoute son
fichier dans `domains/`, son `api.rs`, son `provide.rs` et sa ligne dans `assembly.rs`.

## Ce qui le garde

`src-tauri/src/layering.rs` refuse un module sans domaine, un lien direct de plus entre deux domaines, un contrat impur ou
jamais enregistré. `remaining` liste les liens directs d’avant la règle : la liste ne fait que baisser.
