# Publier ou partager un module
Quand : « publie », « partage ce module », « mets-le sur le marketplace », « envoie-le à l’équipe ».

Tu ne publies rien toi-même. Ni `git`, ni écriture dans un marketplace.

## Étapes

1. `alfred check --module <module>` : la publication demande un module sans erreur. Corrige ce qui bloque (`alfred guide corriger`).
2. Dis à l’utilisateur comment publier : « Ouvrez la page Création, puis le module, et Publier »
3. Partager des données (pas le module) avec l’équipe : c’est le partage en équipe, réglé par l’utilisateur sur la page du module (Réglages › Modules, « … ») (`docs/alfred/guides/donnees.md`, « Données partagées en équipe »).

## Exemple complet

« Publie le module Mémo. » → `alfred check --module memo` → `ok: true`. Réponse : « Le module Mémo est prêt. Pour le publier : page Création, Mémo, puis Publier. »
