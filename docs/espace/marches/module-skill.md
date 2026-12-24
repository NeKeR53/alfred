# Donner à un skill un secret du coffre
Quand : un script d’un skill a besoin d’un compte ou d’un secret gardé au coffre d’Alfred ; l’utilisateur demande un module pour un skill.

Pour une page : `alfred guide page-skill`. Un skill qui a déjà sa connexion (`gh`, `gog`, le trousseau du système) n’a pas besoin de module.

## Étapes

1. Le skill reste un skill : ne déplace, ne recopie et ne modifie rien de `skills/<nom>/`, ni son `SKILL.md`, ni ses fichiers. Ce qu’Alfred ajoute (pages, vues, consignes) va dans le module. Le module s’appuie sur un seul skill.
2. Chaque script du skill (à sa racine ou dans `scripts/`, `.py`, `.sh`, `.ps1`, sauf `_x.py`) devient seul une fonction du module : son nom (`make_slides.py` → `make-slides`), sa docstring ou son commentaire de tête, ses options argparse ou click. On l’appelle comme à la main : `{ "args": ["plan.md", "--sortie", "x.pptx"], "stdin": "…" }`. N’écris jamais de `alfred.skill.json` : il fait partie du skill, et seul son auteur l’écrit. S’il en a un, Alfred y lit : `functions` (forme de `module.json`, `runtime` bash, pwsh ou python, `file` dans le dossier du skill, entrée JSON sur stdin), `python`, `needs` (`id`, `label`, `help`, `optional`) et `cli`, les outils en ligne de commande du skill (`{ "gws": { "version": ">=0.4", "install": { "mac": "…" }, "allow": ["gmail"] } }`) : les pages les appellent par `cli("gws", [...])`, sans fonction. Une précision ne s’écrit que là : une fonction de même `id` dans `module.json` remplace celle du skill, avec son propre fichier. Une fonction python peut avoir `"kernel": true` : son script définit `main(input)` et tourne dans le noyau Python du module ; il garde un bloc `if __name__ == "__main__":` qui lit le JSON de stdin et écrit `main(...)` sur stdout.
3. Crée `modules/<id>/module.json` avec `"skill": "<nom>"`, `name`, `description` et `setup.welcome`, sans page. Plugins → Skills, « Créer un module pour ce skill », fait la même chose.
4. Un script joint ses services par `import alfred` (`alfred.clients`), avec les comptes du module. Une clé seule n’a pas besoin de module : elle appartient au skill (`alfred guide lire`, « Clé d’un skill »). Un module posé sur ce skill la nomme aussi, sans la recevoir : `{ "args": [...], "secrets": { "TELEGRAM_TOKEN": "telegram" } }`, pour une fonction déduite d’un script. Il tourne dans le dossier du skill. Dans Alfred, pages et agents appellent ses fonctions par le module (`api.<module>.<fonction>`), jamais en lançant le script.
5. Lance `alfred check --module <id>` : un skill absent, un `alfred.skill.json` illisible ou une fonction refusée sont dans `structure` ; un script `kernel` sans bloc `__main__` est dans `skillWarnings`. Les pages de ce skill vont dans ce module : `alfred place_page "…" --skill <nom>` (`alfred guide page`).
6. Le skill est une dépendance du module, jamais une partie : publié, le module part sans lui. Chez qui l’installe, le skill doit être installé à part (Plugins → Skills). Sans lui, le module n’est pas utilisable : ses pages attendent le skill, ses fonctions manquent.

## Exemple complet

Le skill « bonjour », écrit par son auteur, avec son `skills/bonjour/alfred.skill.json` : `{ "functions": [{ "id": "saluer", "runtime": "python", "kernel": true, "effect": "read", "input": { "type": "object", "properties": { "nom": { "type": "string" } } } }] }`. Script `skills/bonjour/scripts/saluer.py` :

```python
import json, sys

def main(input):
    return {"message": "Bonjour " + input["nom"]}

if __name__ == "__main__":
    print(json.dumps(main(json.load(sys.stdin))))
```

 `modules/bonjour/module.json` : `{ "id": "bonjour", "name": "bonjour", "version": "0.1.0", "skill": "bonjour", "setup": { "welcome": "Salue quelqu’un." } }`. La fonction s’appelle `bonjour/saluer` (`api.bonjour.saluer({ nom: "Alexandre" })`). Puis `alfred check --module bonjour`. Hors d’Alfred : `echo '{"nom": "Alexandre"}' | python3 scripts/saluer.py`.
