# Trouver et corriger un bug
Quand : « ne marche pas », une erreur, une page vide, une donnée fausse, une fonction ou une automatisation qui échoue.

Budget : 10 appels au plus. Ne lis ni guide, ni section, ni autre page « pour voir comment ça marche » : les preuves d’abord, puis le seul fichier en cause.

## Étapes

1. Annonce en une phrase ce que tu vas chercher.
2. Les preuves, en un appel :
   - une page : `alfred verify <module/page>` (erreurs de compilation et d’exécution avec fichier, ligne et console, capture, dernières erreurs de la console) ;
   - une fonction, une automatisation, un webhook, une planification : `alfred read_journal --kind function --limit 20` (ou `automation`, `webhook`, `schedule`).
3. Une donnée fausse sans erreur : `alfred page_logs --page <module/page> --levels '["request","error","warn"]' --limit 30` (requêtes avec statut et durée) ; une ligne de table : `alfred db_query <module> "SELECT …"`.
4. Ouvre seulement le fichier que la preuve désigne (`runtimeErrors[].file` et `line`, `pages[].errors`, la pile des `logs`), et le fichier de `lib/` qu’il importe pour la partie en cause. Sans preuve, lis la page et suis le geste de l’utilisateur (le `onPress` du bouton, la fonction qu’il appelle).
5. Corrige. Pour suivre une valeur, un `console.log` provisoire, relu par `alfred verify`, puis retiré.
6. `alfred verify <module/page>` : il doit rendre `verified: true`. Ton compte rendu dit la cause, la correction et reprend `report` tel quel. Sans capture possible, dis-le : jamais « vérifié » sans preuve.

## Exemple complet

« Dans Rapports d’échec, le bouton Supprimer les rapports lus ne fait rien. »

1. « Je cherche pourquoi l’action Supprimer les rapports lus ne fait rien. »
2. `alfred verify jenkins/echecs` → `check` propre, capture prise, `logs` : « ReferenceError: supprimerRapportLus is not defined » (echecs.tsx).
3. Rien d’autre à chercher.
4. Lecture de `modules/jenkins/pages/echecs.tsx` : l’action appelle `supprimerRapportLus` ; la fonction s’appelle `supprimerRapportsLus`.
5. `onPress: supprimerRapportsLus,`.
6. `alfred verify jenkins/echecs` → `verified: true`. « Le bouton appelait une fonction mal nommée. Je l’ai corrigé. Vérifié : `check` sans erreur ; capture prise, console sans erreur. »

## Seulement si besoin

- Erreur dans une fonction de connecteur (statut 401, 404) : `alfred run - --examples` pour comparer avec ses données d’exemple ; compte ou secret : `docs/alfred/guides/service.md`.
- Composant mal employé : sa spec seule, `docs/alfred/socle/specs/<composant>.md`.
