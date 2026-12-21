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
- `pages[].perInstance` (facultatif) : besoin client (`clients[].id`, ou `dépendance/besoin`) dont la page montre un compte ; `sections[].perInstance` le donne à toutes les pages de la section. Voir « Des pages qui montrent un compte ».
- `sections[].hiddenByDefault` (facultatif) : `true`, la section n’entre pas au menu quand le module arrive dans un espace : `"sections": [{ "id": "principal", "label": "Jira", "icon": "ticket", "hiddenByDefault": true }]`. Ses pages s’ouvrent par Ctrl+K (« Hors menu »), par la fiche du module ou par `shell.navigate`, et l’utilisateur la met au menu s’il la veut (« Afficher dans le menu », dans le « … » de la page ou la fiche du module). Dans la configuration, sa case est décochée. Ne vaut qu’à l’arrivée : posé sur une section déjà dans l’espace, il ne la masque pas ici (`set_visibility` le fait, si l’utilisateur le demande).
- `sections[].instancesAs` (facultatif, ancienne forme) : ne sert qu’à reprendre le menu d’un espace d’avant. Voir « Ancienne forme ».
- `uses` informe l’utilisateur ; il n’accorde rien. L’accès est demandé à l’utilisateur au premier usage.
- `requires` : modules dont celui-ci appelle les fonctions (`"module/fonction"`) et dont ses fonctions utilisent les clients (`client("module/besoin")`), accordés d’office. Un module importé d’un marketplace importe ses dépendances avec lui, depuis le même marketplace, masquées du menu, et un module dont un autre dépend ne se retire pas.
- `clients[].auth` : `none`, `bearer`, `apiKey`, `basic`, `oauth2` ou `clientCredentials`. Dans le module, `client("jira")` désigne le client que l’utilisateur a relié à ce besoin, sinon `clients/jira.json`.
- **Configuration (onboarding)** : un module importé d’un marketplace ouvre un panneau de configuration, à part des Réglages (l’utilisateur peut aussi le lancer pour tout module, depuis son menu « … » ou le bouton « Configurer » de la page d’attente, et tu l’ouvres avec `open_onboarding`). Il va de la page vers le compte, pour quelqu’un qui n’y connaît rien : il présente le module en une phrase (`setup.welcome`) avec ses pages ; puis « Quelles pages voulez-vous ? », une carte par section du module, cochée une fois, ou décochée si la section est `hiddenByDefault` (l’utilisateur en coche, en décoche, en ajoute une deuxième, les renomme) ; puis, pour chaque page qui a besoin d’un compte (d’après les besoins de ses onglets), « À quel compte Jira se connecter pour « Jira » ? » : les comptes déjà connectés de l’espace qui sont du bon type, y compris ceux d’un autre module, ou « Connecter un nouveau compte », un assistant guidé (nom, façon de se connecter parmi tes `methods`, adresse vérifiée aussitôt, jeton ou « Se connecter avec … », test immédiat). Après le premier compte d’une page, il propose un onglet de plus pour un autre compte. Un besoin qu’aucune page ne demande a sa propre étape. Il écrit les mêmes pages, onglets et comptes que la fiche du module. Le module reste « à configurer » tant que chaque besoin non facultatif n’a pas un compte prêt **et testé avec succès** depuis sa dernière modification, mais il sert dès qu’un service est prêt. Tant qu’un service non facultatif de ses `uses.clients` n’est pas prêt, une page ne se charge pas : Alfred montre à sa place une page d’attente qui nomme, compte par compte, ce qui manque à cette page-ci (à ajouter, à connecter, à tester ; « utilisé par le module … » pour un service d’une dépendance), avec un seul bouton « Configurer » qui ouvre le parcours sur le premier de ces comptes ; la vraie page s’affiche d’elle-même dès que ses comptes sont prêts, même si d’autres services du module attendent encore. Un service seulement pas encore testé est testé d’office ; un service facultatif qui manque ne retient pas la page, qui doit alors montrer ce qu’elle peut sans lui. Déclare donc `uses.clients` sur chaque page, et qu’une page qui combine plusieurs services montre ce qu’elle peut quand l’un d’eux échoue, au lieu d’une erreur pour toute la page. Pour un module destiné à être partagé, renseigne :
  - `setup.welcome` : texte d’accueil en mots simples (ce que fait le module, ce qu’il faut avoir sous la main) ;
  - `clients[].help` : une phrase qui dit où trouver la clé ou quel compte utiliser ;
  - `clients[].optional: true` : le module marche sans ce service ;
  - `clients[].client` : modèle du service, de la même forme que `clients/<id>.json` mais **sans** `secret` ni `instances` (`baseUrl`, `auth` sans `secret` ou `methods`, `headers`, `testPath`, adresses OAuth et `scopes`) ; `schemes` pour un service joint par un outil, pas par le web (broker MQTT : `["mqtt", "mqtts", "ws", "wss"]`, SDK.md, section 6). Le parcours le crée tel quel : l’utilisateur n’indique plus que son compte. Donne toujours un `testPath` qui demande l’authentification ;
  - sur chaque méthode (`methods[]`), l’aide de l’assistant, toute facultative : `label` en clair (« Prefect Cloud », « Serveur de l’entreprise »), `urlExample` (adresse d’exemple du compte), `help` (consigne de trois lignes au plus : où créer le jeton, quels droits lui donner), `tokenPage` (page du service où créer le jeton, ouverte par « Créer mon jeton » ; `{url}` y devient l’adresse du compte) et, pour `oauth2`, `clientId` : l’identifiant public d’une application que tu as déclarée chez le service ; l’assistant propose alors « Se connecter avec … » dans le navigateur (PKCE), sans rien faire saisir. Voir SDK.md, section 6.

  ```json
  "setup": { "welcome": "Range vos mails importants. Il vous faut un compte Gmail." },
  "clients": [{
    "id": "gmail", "label": "Gmail", "help": "Connectez-vous avec votre compte Google.",
    "client": { "baseUrl": "https://gmail.googleapis.com", "testPath": "/gmail/v1/users/me/profile",
      "auth": { "type": "oauth2", "authorizationUrl": "https://accounts.google.com/o/oauth2/v2/auth",
        "tokenUrl": "https://oauth2.googleapis.com/token", "scopes": ["https://www.googleapis.com/auth/gmail.readonly"] } }
  }]
  ```
- `functions[].effect` : `read` (ne fait que lire chez le service ou dans la base) ou `write` (crée, modifie, envoie, supprime). Absent, la fonction compte comme une écriture.
- `functions[].draft` : `true` seulement si la fonction crée ou modifie un brouillon chez le service **sans jamais rien envoyer** ni créer d’autre objet (un ticket n’est pas un brouillon). Va avec `effect: "write"`, sinon `check` le refuse. Un agent dont la fiche a la permission « Créer un brouillon chez un service » (`brouillon`) l’appelle alors sans carte d’accord. Alfred croit cette déclaration : ne la mets pas en cas de doute, ni sur une fonction qui envoie selon son entrée (fais deux fonctions).
- `functions[].tests` : cas de test (voir « Tests d’une fonction »). Dans un connecteur (module `jira` qui détient le client `jira`), une lecture s’écrit par exemple :

  ```json
  {
    "id": "lister-tickets",
    "description": "Tickets d’un projet Jira, filtrés par statut.",
    "effect": "read",
    "input": { "type": "object", "required": ["projet"], "properties": { "projet": { "type": "string" }, "statut": { "type": "string" } } },
    "output": { "type": "object", "required": ["tickets"], "properties": { "tickets": { "type": "array", "items": { "type": "object", "required": ["cle", "titre"] } } } },
    "uses": { "clients": ["jira"] },
    "tests": [{ "name": "Tickets ouverts du projet ALF", "input": { "projet": "ALF", "statut": "Open" }, "expect": { "nonEmpty": ["tickets"], "equals": { "tickets.0.statut": "Open" } } }],
    "examples": [
      { "name": "Deux tickets ouverts", "input": { "projet": "ALF", "statut": "Open" }, "output": { "tickets": [{ "cle": "ALF-12", "titre": "Export PDF des factures", "statut": "Open" }, { "cle": "ALF-15", "titre": "Relance automatique", "statut": "Open" }] } },
      { "name": "Aucun ticket fermé", "input": { "projet": "ALF", "statut": "Done" }, "output": { "tickets": [] } }
    ]
  }
  ```
- `functions[].examples` : données d’exemple d’une fonction de connecteur (voir « Données d’exemple » dans `fonction.md`), rendues à la place du service en mode exemple.
- `memory` : `{ "help": "Le texte de chaque transcription." }`. Le module sait envoyer des fichiers dans la mémoire (`memory.addFile`, SDK.md, section 13) ; ses réglages montrent « Envoyer dans la mémoire », éteint au départ.
- `webhooks[].function`, `schedules[].function` : identifiant d’une fonction **du même module**, sans préfixe.
- `schedules` : `everyMinutes` (au moins 1), `everySeconds` (au moins 5) **ou** `at` (« HH:MM », heure locale, une fois par jour), un seul des trois ; `input` est passé à la fonction (`{}` par défaut).

### Outils en ligne de commande : le champ `cli`

```json
"cli": { "gws": { "command": "gws", "version": ">=0.4", "install": { "mac": "brew install gws", "windows": "winget install gws" }, "allow": ["gmail", "drive"] } }
```

Les programmes du poste dont le module dépend ; ses pages les appellent par `cli("gws", [...])` (SDK.md, section 16). `command` : le nom du programme, sans chemin (par défaut la clé). `version` : `>=0.4`, `^1.2`, `~1.2` ou `1.2.3`, comparée à `--version`. `install` (`mac`, `windows`, `linux`) : montrée et copiée dans les Réglages du module, jamais lancée. `allow` (facultatif) : les premiers arguments permis. Les Réglages du module montrent chaque outil (trouvé ou non, version) ; l’utilisateur y choisit le programme s’il n’est pas trouvé, gardé par Alfred, pas dans `module.json`. `check` signale dans `cliProblems` un outil introuvable ou trop vieux, sans bloquer. L’agent d’une conversation du module lance ces outils (bornés à `allow`) sans demande, et nulle part ailleurs. Un skill déclare les siens dans `alfred.skill.json`, même forme : ils s’ajoutent au module.

`account` (facultatif) : comment l’outil reçoit un compte du module, quand la page en nomme un (`cli("hurl", args, { account: "recette" })`). Sans `account` dans l’appel, rien n’est ajouté.

```json
"cli": { "hurl": { "account": {
  "client": "api",
  "env": { "HURL_VARIABLE_base_url": "{url}", "HURL_HEADER": "{headers}", "HURL_SECRET_token": "{token}" },
  "file": { "arg": "--load-options", "name": "options.json", "content": { "hostname": "{host}", "port": "{port|number}", "password": "{password}" } }
} } }
```

- `client` : un besoin de `clients` du module.
- `env` : variables de l’outil. Une variable dont le texte devient vide n’est pas posée. `check` refuse les variables du système (`PATH`, `HOME`, `ALFRED_*`, `LD_*`, `DYLD_*`, proxys, certificats).
- `file` (facultatif) : un fichier JSON lisible par l’utilisateur seul, écrit dans un dossier temporaire et effacé après l’appel. Alfred ajoute `[arg, chemin]` à la fin des arguments. Une clé dont le texte devient vide est retirée.
- Espaces réservés : `{url}` (adresse du compte), `{host}`, `{port}`, `{scheme}`, `{header}` (nom de l’en-tête d’authentification), `{credential}` (sa valeur, « Bearer … »), `{headers}` (`Nom:valeur`, séparés par `|`), `{username}`, `{password}`, `{token}` (valeur brute : jeton, clé d’API, jeton OAuth), `{insecure}` (`true` si le compte accepte un certificat non vérifié, sinon vide) et `{param}` pour chaque paramètre de la méthode du compte, valeur par défaut comprise. Un paramètre nommé `host`, `port` ou `scheme` passe avant l’adresse. `"{port|number}"`, seul dans son texte, donne un nombre dans `file`. Un autre nom est une erreur au lancement.

### Module au-dessus d’un skill : le champ `skill`

`"skill": "<nom>"` désigne un skill de l’espace (`skills/<nom>/SKILL.md`). Un module ne s’appuie que sur un skill, et le skill reste un skill : l’agent le lit toujours par son `SKILL.md`. Le module lui apporte ce qu’Alfred garde pour la sécurité : les comptes et le coffre (ses `clients`), les accords, le journal et les tests. Une page faite à partir du skill va dans ce module (`place_page --skill <nom>`), jamais dans un module à part.

`"skills": ["<nom>", …]` donne en plus d’autres skills de l’espace à l’agent des pages du module, sans leurs fonctions. L’agent d’une page ne voit que ces skills-là : `skill`, puis ceux de `skills`. Ni les autres skills de l’espace, ni ceux du poste ou des plugins de son harnais. Alfred lui donne leurs `SKILL.md` dans ses consignes. Un module sans skill n’en donne aucun à ses pages. `check` signale un skill de `skills` absent. L’agent d’une page lit ces skills et lance leurs scripts sans demande, sauf les scripts des fonctions du module, qui passent par `alfred call`. Il lit et écrit sans demande dans les dossiers que l’utilisateur accorde au module (Réglages › le module › « Dossiers de l’ordinateur ») : ils ne se déclarent pas dans `module.json`.

Chaque script du skill, à sa racine ou dans `scripts/` (`.py`, `.sh`, `.ps1` ; pas `_x.py` ni un sous-dossier), devient de lui-même une fonction du module : `make_slides.py` donne `make-slides`. Alfred lit sa docstring, son `description=` argparse ou son commentaire de tête, et ses options argparse ou click. Elle s’appelle comme le script à la main : `{ "args": ["--titre", "Bilan"], "stdin": "…" }`, sortie JSON ou texte. L’agent d’une page du module la lance sans carte d’accord.

L’auteur d’un skill peut préciser ses fonctions (entrée JSON, `effect`, tests) dans `skills/<nom>/alfred.skill.json`, facultatif. Alfred le lit, jamais ne l’écrit : il fait partie du skill. S’il manque une précision, déclare la fonction dans le `module.json` du module (même `id` : elle passe avant celle du skill). Sa forme :

```json
{
  "functions": [
    { "id": "saluer", "description": "Rend « Bonjour <nom> ».", "runtime": "python", "file": "scripts/saluer.py", "effect": "read",
      "input": { "type": "object", "properties": { "nom": { "type": "string" } }, "required": ["nom"] },
      "output": { "type": "object" }, "tests": [{ "name": "Alexandre", "input": { "nom": "Alexandre" } }] }
  ],
  "python": { "requirements": ["requests>=2"] },
  "needs": [{ "id": "annuaire", "label": "Annuaire", "help": "Compte de l’annuaire.", "optional": true }]
}
```

- `functions` : la forme des fonctions de `module.json`, plus `file` (chemin dans le dossier du skill ; par défaut `scripts/<id>.<ext>`). `runtime` vaut `bash`, `pwsh` ou `python` : pas de TypeScript. Elles s’appellent `<module>/<fonction>` et tournent dans le dossier du skill.
- `"kernel": true` (python seulement) : le script définit `def main(input):` et tourne dans le noyau Python du module qui s’appuie sur le skill, au lieu d’un processus neuf par appel (moins d’une milliseconde au lieu de 40 environ). Même environnement uv, mêmes accès (`import alfred`, comptes du module), le dossier du skill comme dossier de travail ; ses fichiers voisins s’importent. Un script changé est relu au prochain appel. Le script garde un bloc `if __name__ == "__main__":` qui lit le JSON de stdin et écrit `main(...)` sur stdout : hors d’Alfred, le skill le lance seul. `check` signale un script sans ce bloc dans `skillWarnings`, sans bloquer.
- `python` : comme dans `module.json` ; ignoré si le module a le sien.
- `needs` : les services du skill. Chacun devient un client du module (`clients`), sauf si le module en déclare déjà un de cet `id`.
- `cli` : les outils en ligne de commande du skill, forme de `module.json` ; un outil du module de même nom passe avant.

Rien de cela ne s’écrit dans `module.json` : Alfred l’ajoute à la lecture. Une fonction du module de même `id` passe avant celle du skill. Un script ne reçoit aucun secret : il joint ses services par `import alfred`, avec les comptes du module. `check` signale dans `structure` un skill absent, un `alfred.skill.json` illisible, un champ inconnu ou une fonction refusée (`file` hors du dossier du skill, `runtime` absent). Un skill dont un module se sert ne peut pas être retiré.

Dans Alfred, un skill avec un module passe par lui : pages et agents appellent ses fonctions par `api.<module>.<fonction>` (`alfred run`), qui joint les comptes, demande l’accord avant une écriture et note l’appel au journal ; l’agent ne lance pas ses scripts. Un skill sans module s’utilise comme partout : l’agent lit son `SKILL.md` et lance ses scripts, sans carte d’accord.

Un skill (`skill` et `skills`) est une dépendance du module, jamais une partie. Alfred ne modifie jamais un skill : ni son `SKILL.md`, ni ses fichiers ; ce qu’il faut dire à l’agent va dans le module (description d’une page ou d’une vue). Publié sur un marketplace, le module part sans son skill. À l’installation et à la mise à jour, Alfred n’écrit rien dans `skills/`. Tant qu’un skill dont il dépend manque dans l’espace, le module n’est pas prêt : ses pages montrent « Il manque un skill à cette page » et mènent à Plugins → Skills, où l’utilisateur l’installe.

### Page agent : le champ `agent` d’une page

```json
{
  "id": "questions",
  "title": "Questions",
  "description": "Vos documents répondent, avec leurs sources.",
  "placement": { "kind": "tab", "section": "principal" },
  "agent": {
    "instruction": "Réponds à partir des documents. Cherche avec documents/chercher et cite les fichiers.",
    "functions": ["chercher", { "name": "lister", "input": { "collection": "contrats" } }],
    "folder": { "id": "documents", "path": "contrats" },
    "provider": "claude", "model": "opus", "effort": "high",
    "mode": "accord",
    "suggestions": ["Quels contrats expirent bientôt ?"]
  }
}
```

| Champ | Sens |
|---|---|
| `instruction` | Obligatoire. Rôle de l’agent dans cette page. |
| `functions` | Seules fonctions que l’agent appelle : `"fonction"`, `"module/fonction"` (accord de l’utilisateur), ou `{ name, input }` (entrées imposées). 32 au plus. |
| `folder` | Dossier de travail : un dossier accordé au module, et un sous-dossier. Absent : le dossier du module. |
| `provider`, `model`, `effort` | Choix de départ. `model` et `effort` demandent `provider` (`claude`, `codex`, `opencode`). Un harnais absent cède la place, avec une explication. |
| `mode` | Autonomie de départ : `accord` (défaut, une carte à chaque action) ou `espace-de-travail`. L’autonomie totale ne se choisit que dans la saisie. |
| `suggestions` | Questions d’exemple, 4 au plus : un clic pose la question. |

La page n’a pas de fichier TSX. Elle va dans une section (`tab`), sans `perInstance`. `check` signale une fonction absente, un harnais ou un mode inconnu. Changer `agent` s’applique à la prochaine session, sans recréer la page.
