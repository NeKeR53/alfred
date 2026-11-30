# Modifier un module importé
Quand : un module venu d’un marketplace (`readOnly` ou `origin` dans `space_overview`, écriture refusée « lecture seule »).

## Étapes

1. Ajouter un onglet ou un panneau suffit-il ? Alors ne touche pas au module : `place_page` le range d’office dans le module local `<id>-ajouts` (`alfred guide page`).
2. Sinon, demande l’accord une fois : `alfred edit_module --module <id> --reason "Renommer la colonne Analysé"`. Une carte s’affiche chez l’utilisateur.
3. Sur « Autoriser », fais la tâche comme pour un module à toi (`alfred guide corriger` ou `alfred guide page`). Sur refus ou sans réponse, n’écris rien dans ce module : propose une page dans un module à toi.
4. Ne modifie jamais `origin` ni `published`.

## Exemple complet

`alfred edit_module --module jenkins --reason "Renommer l’état Nouveau en Non lu"` → `editable: true`. Puis lecture de `modules/jenkins/pages/echecs.tsx`, modification, `alfred check --module jenkins`.
