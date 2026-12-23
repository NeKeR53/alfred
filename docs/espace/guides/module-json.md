# Où sont les choses

Guide de l’espace de travail Alfred, partie à lire pour cette tâche. Le reste est dans `AGENTS.md`.

```
alfred.json                  navigation et liaisons de l’utilisateur (ne pas modifier)
AGENTS.md, CLAUDE.md         ce guide (géré par Alfred)
docs/alfred/                 DESIGN.md et SDK.md (gérés par Alfred), et chacune de leurs sections dans sections/
clients/<id>.json            clients (écrits par `declare_client`) : adresse et authentification (ou méthodes et instances), jamais de secret
modules/<module>/
  module.json                manifeste du module
  pages/<page>.tsx           page, panneau ou onglet des Réglages
  functions/<fonction>.ts    fonction (.sh, .ps1 ou .py pour un script)
  migrations/NNNN_nom.sql    structure des tables, appliquée dans l’ordre des noms
  lib/…                      code partagé, importé par chemin relatif (compilé par `check`)
  vendor/                    librairies npm (écrites par `set_libraries`, ne pas modifier)
  icons/<section>.svg        logo d’une entrée du menu (écrit par `set_section_icon`)
.alfred/                     base SQLite, fichiers des modules et sauvegardes (ne pas toucher)
```

Les identifiants sont en minuscules, chiffres et tirets, 64 caractères au plus. Le nom du dossier fait foi pour l’identifiant du module.

## `module.json`

`place_page`, `declare_function`, `declare_webhook` et `declare_schedule` l’écrivent. Tu le modifies à la main pour `requires`, `clients`, `uses`, `search`, `semantic`, `history`, `events`, `sync`, `memory`, `python` ou un titre. Champs en camelCase ; **un champ mal orthographié est ignoré sans erreur** (sauf dans `python`, où `check` le signale). N’écris jamais `origin`, qui marque un module installé. L’`icon` d’une section est un nom Lucide (`list-checks`) ou le chemin d’un logo du module (`icons/principal.svg`) : ce dernier, pose-le avec `set_section_icon`, qui télécharge et nettoie l’image ; une image absente ou illisible s’affiche comme l’icône par défaut et `check` la signale dans `structure`.

```json
{
  "id": "suivi",
  "name": "Suivi",
  "version": "0.1.0",
  "description": "Tâches de l’équipe, synchronisées avec Jira.",
  "requires": [{ "module": "annuaire", "minVersion": "1.0.0" }, { "module": "jira" }],
  "sections": [{ "id": "principal", "label": "Suivi", "icon": "list-checks", "color": "blue" }],
  "pages": [
    {
      "id": "taches",
      "title": "Tâches",
      "icon": "list-checks",
      "description": "Tâches en cours et leur échéance.",
      "placement": { "kind": "tab", "section": "principal" },
      "uses": { "functions": ["synchroniser", "jira/lire-ticket"] }
    },
    { "id": "detail", "title": "Détail", "placement": { "kind": "panel", "page": "suivi/taches", "role": "detail" } },
    { "id": "preferences", "title": "Suivi", "placement": { "kind": "settings" } }
  ],
  "functions": [
    {
      "id": "synchroniser",
      "description": "Récupère les tickets Jira ouverts (par le connecteur jira) et met à jour la table des tâches.",
      "input": { "type": "object", "properties": { "projet": { "type": "string" } } },
      "output": { "type": "object", "required": ["importees"], "properties": { "importees": { "type": "integer" } } },
      "effect": "write",
      "tool": true,
      "uses": { "functions": ["jira/lister-tickets"] },
      "tests": [
        { "name": "Importe le projet de test", "input": {}, "target": { "field": "projet", "label": "Projet de test" }, "expect": { "has": ["importees"] } }
      ]
    },
    {
      "id": "recevoir-ticket",
      "description": "Enregistre un ticket envoyé par le webhook de Jira.",
      "input": { "type": "object" },
      "output": { "type": "object" },
      "tool": false
    }
  ],
  "webhooks": [{ "id": "ticket-cree", "description": "Jira signale un nouveau ticket.", "function": "recevoir-ticket" }],
  "schedules": [
    { "id": "matin", "description": "Synchronisation de 8 h 30.", "function": "synchroniser", "at": "08:30" },
    {
      "id": "frequente",
      "description": "Synchronisation du projet ALF.",
      "function": "synchroniser",
      "everyMinutes": 15,
      "input": { "projet": "ALF" }
    }
  ]
}
```

- `placement` : `tab` (`section` : section du même module, ou `module/section`), `panel` (`page` : toujours `module/page`), `settings`, `conversation` (vue que l’agent ouvre à droite d’une conversation d’Alfred : `alfred guide vue`).
- `pages[].perInstance` (facultatif) : besoin client (`clients[].id`, ou `dépendance/besoin`) dont la page montre un compte ; `sections[].perInstance` le donne à toutes les pages de la section. Voir « Des pages qui montrent un compte » dans `page.md`.
- `sections[].hiddenByDefault` (facultatif) : `true`, la section n’entre pas au menu quand le module arrive dans un espace : `"sections": [{ "id": "principal", "label": "Jira", "icon": "ticket", "hiddenByDefault": true }]`. Ses pages s’ouvrent par Ctrl+K (« Hors menu »), par la fiche du module ou par `shell.navigate`, et l’utilisateur la met au menu s’il la veut (« Afficher dans le menu », dans le « … » de la page ou la fiche du module). Dans la configuration, sa case est décochée. Ne vaut qu’à l’arrivée : posé sur une section déjà dans l’espace, il ne la masque pas ici (`set_visibility` le fait, si l’utilisateur le demande).
- `sections[].instancesAs` (facultatif, ancienne forme) : ne sert qu’à reprendre le menu d’un espace d’avant. Voir « Ancienne forme » dans `page.md`.
- `uses` informe l’utilisateur ; il n’accorde rien. L’accès est demandé à l’utilisateur au premier usage.
- `requires` : modules dont celui-ci appelle les fonctions (`"module/fonction"`) et dont ses fonctions utilisent les clients (`client("module/besoin")`), accordés d’office. Un module importé d’un marketplace importe ses dépendances avec lui, depuis le même marketplace, masquées du menu, et un module dont un autre dépend ne se retire pas.
- `clients[]` : `id`, `label`, `help` (où trouver la clé), `client` (`baseUrl`, `auth` ou `methods`, `testPath` ; jamais de `secret`).
- `clients[].auth` : `none`, `bearer`, `apiKey`, `basic`, `oauth2` ou `clientCredentials`. Dans le module, `client("jira")` désigne le client que l’utilisateur a relié à ce besoin, sinon `clients/jira.json`.
- `functions[].effect` : `read` (ne fait que lire chez le service ou dans la base) ou `write` (crée, modifie, envoie, supprime). Absent, la fonction compte comme une écriture.
- `functions[].draft` : `true` seulement si la fonction crée ou modifie un brouillon chez le service **sans jamais rien envoyer** ni créer d’autre objet (un ticket n’est pas un brouillon). Va avec `effect: "write"`, sinon `check` le refuse. Un agent à qui ses consignes ne permettent que des brouillons sait alors laquelle appeler (`alfred api`). Alfred croit cette déclaration : ne la mets pas en cas de doute, ni sur une fonction qui envoie selon son entrée (fais deux fonctions).
- `functions[].tests` : cas de test. Un connecteur entier (états, fonction, tests, exemples) : `alfred guide service`.
- `functions[].examples` : données d’exemple d’une fonction de connecteur (voir « Données d’exemple » dans `fonction.md`), rendues à la place du service en mode exemple.
- `memory` : `{ "help": "Le texte de chaque transcription." }`. Le module sait envoyer des fichiers dans la mémoire (`memory.addFile`, SDK.md, section 13) ; ses réglages montrent « Envoyer dans la mémoire », éteint au départ.
- `webhooks[].function`, `schedules[].function` : identifiant d’une fonction **du même module**, sans préfixe.
- `schedules` : `everyMinutes` (au moins 1), `everySeconds` (au moins 5) **ou** `at` (« HH:MM », heure locale, une fois par jour), un seul des trois ; `input` est passé à la fonction (`{}` par défaut).

## Cas rares

Dans `module-json-plus.md` : le parcours de configuration d’un module partagé (`setup`, `methods`, `optional`), un outil en ligne de commande (`cli`), un module au-dessus d’un skill (`skill`), une page agent (`agent`).
