# `module.json` : les cas rares

Guide de l’espace de travail Alfred. La forme courante est dans `module-json.md`.

## Configuration d’un module partagé (`setup`)

Un module importé d’un marketplace ouvre un panneau de configuration, à part des Réglages (l’utilisateur peut aussi le lancer pour tout module, depuis son menu « … » ou le bouton « Configurer » de la page d’attente, et tu l’ouvres avec `open_onboarding`). Il va de la page vers le compte, pour quelqu’un qui n’y connaît rien : il présente le module en une phrase (`setup.welcome`) avec ses pages ; puis « Quelles pages voulez-vous ? », une carte par section du module, cochée une fois, ou décochée si la section est `hiddenByDefault` (l’utilisateur en coche, en décoche, en ajoute une deuxième, les renomme) ; puis, pour chaque page qui a besoin d’un compte (d’après les besoins de ses onglets), « À quel compte Jira se connecter pour « Jira » ? » : les comptes déjà connectés de l’espace qui sont du bon type, y compris ceux d’un autre module, ou « Connecter un nouveau compte », un assistant guidé (nom, façon de se connecter parmi tes `methods`, adresse vérifiée aussitôt, jeton ou « Se connecter avec … », test immédiat). Après le premier compte d’une page, il propose un onglet de plus pour un autre compte. Un besoin qu’aucune page ne demande a sa propre étape. Il écrit les mêmes pages, onglets et comptes que la fiche du module. Le module reste « à configurer » tant que chaque besoin non facultatif n’a pas un compte prêt **et testé avec succès** depuis sa dernière modification, mais il sert dès qu’un service est prêt. Tant qu’un service non facultatif de ses `uses.clients` n’est pas prêt, une page ne se charge pas : Alfred montre à sa place une page d’attente qui nomme, compte par compte, ce qui manque à cette page-ci (à ajouter, à connecter, à tester ; « utilisé par le module … » pour un service d’une dépendance), avec un seul bouton « Configurer » qui ouvre le parcours sur le premier de ces comptes ; la vraie page s’affiche d’elle-même dès que ses comptes sont prêts, même si d’autres services du module attendent encore. Un service seulement pas encore testé est testé d’office ; un service facultatif qui manque ne retient pas la page, qui doit alors montrer ce qu’elle peut sans lui. Déclare donc `uses.clients` sur chaque page, et qu’une page qui combine plusieurs services montre ce qu’elle peut quand l’un d’eux échoue, au lieu d’une erreur pour toute la page. Pour un module destiné à être partagé, renseigne :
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

## Outils en ligne de commande : le champ `cli`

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

## Module au-dessus d’un skill : le champ `skill`

Pour une page sur un skill (`alfred guide page-skill`), ou un secret du coffre (`alfred guide module-skill`) ; sinon le skill suffit (AGENTS.md, section 2). `"skill": "<nom>"` désigne un skill de l’espace (`skills/<nom>/SKILL.md`). Un module ne s’appuie que sur un skill, et le skill reste un skill : l’agent le lit toujours par son `SKILL.md`. Le module lui apporte ce qu’Alfred garde pour la sécurité : les comptes et le coffre (ses `clients`), les accords, le journal et les tests. Une page faite à partir du skill va dans ce module (`place_page --skill <nom>`), jamais dans un module à part.

`"skills": ["<nom>", …]` donne en plus d’autres skills de l’espace à l’agent des pages du module, sans leurs fonctions. L’agent d’une page ne voit que ces skills-là : `skill`, puis ceux de `skills`. Ni les autres skills de l’espace, ni ceux du poste ou des plugins de son harnais. Alfred lui donne leurs `SKILL.md` dans ses consignes. Un module sans skill n’en donne aucun à ses pages. `check` signale un skill de `skills` absent. L’agent d’une page lit ces skills et lance leurs scripts sans demande, sauf les scripts des fonctions du module, qui passent par `alfred call`. Il lit et écrit sans demande dans les dossiers que l’utilisateur accorde au module (Réglages › Modules, page du module, « Ce qu’il peut toucher ») : ils ne se déclarent pas dans `module.json`.

Chaque script du skill, à sa racine ou dans `scripts/` (`.py`, `.sh`, `.ps1` ; pas `_x.py` ni un sous-dossier), devient de lui-même une fonction du module : `make_slides.py` donne `make-slides`. Alfred lit sa docstring, son `description=` argparse ou son commentaire de tête, et ses options argparse ou click. Elle s’appelle comme le script à la main : `{ "args": ["--titre", "Bilan"], "stdin": "…" }`, sortie JSON ou texte. L’agent d’une page du module la lance sans carte d’accord.

L’auteur d’un skill peut préciser ses fonctions (entrée JSON, `effect`, tests) dans `skills/<nom>/alfred.skill.json`, facultatif. Alfred le lit, jamais ne l’écrit : il fait partie du skill. Une précision ne s’écrit que là : une fonction de même `id` dans `module.json` remplace celle du skill, avec son propre fichier. Sa forme :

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

Dans Alfred, un skill avec un module passe par lui : pages et agents appellent ses fonctions par `api.<module>.<fonction>` (`alfred run`), qui joint les comptes et note l’appel au journal ; l’agent ne lance pas ses scripts. Un skill sans module s’utilise comme partout : l’agent lit son `SKILL.md` et lance ses scripts, sans carte d’accord.

Un skill (`skill` et `skills`) est une dépendance du module, jamais une partie. Alfred ne modifie jamais un skill : ni son `SKILL.md`, ni ses fichiers ; ce qu’il faut dire à l’agent va dans le module (description d’une page ou d’une vue). Publié sur un marketplace, le module part sans son skill. À l’installation et à la mise à jour, Alfred n’écrit rien dans `skills/`. Tant qu’un skill dont il dépend manque dans l’espace, le module n’est pas prêt : ses pages montrent « Il manque un skill à cette page » et mènent à Plugins → Skills, où l’utilisateur l’installe.

## Page agent : le champ `agent` d’une page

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
