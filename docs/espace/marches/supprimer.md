# Supprimer une page
Quand : « supprime la page… », « enlève l’onglet… ». Seulement à la demande de l’utilisateur.

## Étapes

1. Trouve sa référence « module/page » (dans le message, sinon `alfred space_overview` une fois).
2. `alfred delete_page <module/page>`. Un module resté sans page ni fonction disparaît avec son dossier, tables comprises : préviens l’utilisateur avant, en une phrase, si c’est le cas.
3. Masquer sans supprimer : `alfred set_visibility "page:<module>/<page>" true` (elle reste ouvrable par Ctrl+K, « Hors menu » ; l’utilisateur la remet au menu par son « … » ou Réglages → Ordre du menu).

## Exemple complet

« Supprime la page Mémo. » → « Je supprime Mémo et ses notes. » → `alfred delete_page memo/memo` → « La page Mémo est supprimée. »
