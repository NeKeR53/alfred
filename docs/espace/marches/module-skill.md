# Créer un module pour un skill
Quand : un skill de l’espace (`skills/<nom>/SKILL.md`) doit joindre un service avec un compte, ou ses scripts doivent passer par les accords et le journal d’Alfred.

## Étapes

1. Le skill reste un skill : ne déplace et ne recopie rien de `skills/<nom>/`. Le module s’appuie sur un seul skill.
2. Décris ce que le skill expose dans `skills/<nom>/alfred.skill.json` : `functions` (forme de `module.json`, `runtime` bash, pwsh ou python, `file` dans le dossier du skill, par défaut `scripts/<id>.<ext>`), `python` et `needs` (`id`, `label`, `help`, `optional`).
3. Crée `modules/<id>/module.json` avec `"skill": "<nom>"`, `name`, `description` et `setup.welcome`, sans page. Plugins → Skills, « Créer un module pour ce skill », fait la même chose.
4. Un script ne lit jamais de secret : il joint ses services par `import alfred` (`alfred.clients`), avec les comptes du module. Il tourne dans le dossier du skill.
5. Lance `alfred check --module <id>` : un skill absent, un `alfred.skill.json` illisible ou une fonction refusée sont dans `structure`. Des pages viennent ensuite sur ce module (`alfred guide page`).
6. Publié, le module emporte son skill (`.skill/<nom>/`), posé dans `skills/<nom>/` chez qui l’installe, sauf si un skill de ce nom y est déjà. N’écris jamais dans `.skill/`.

## Exemple complet

`skills/bonjour/alfred.skill.json` : `{ "functions": [{ "id": "saluer", "runtime": "python", "effect": "read", "input": { "type": "object", "properties": { "nom": { "type": "string" } } } }] }`, script `skills/bonjour/scripts/saluer.py`. `modules/bonjour/module.json` : `{ "id": "bonjour", "name": "bonjour", "version": "0.1.0", "skill": "bonjour", "setup": { "welcome": "Salue quelqu’un." } }`. La fonction s’appelle `bonjour/saluer`. Puis `alfred check --module bonjour`.
