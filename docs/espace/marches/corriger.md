# Corriger ou changer une page qui existe
Quand : renommer, ajouter une colonne, un bouton ou un champ, changer un texte dans une page qui existe. Un bug : `alfred guide deboguer`.

Une correction courte n’a pas de plan : l’annonce suffit.

## Étapes

1. Annonce en une ou deux phrases ce que tu vas changer.
2. Ouvre le fichier de la page, `modules/<module>/pages/<page>.tsx`, et le fichier de `lib/` qu’elle importe pour la partie à changer. Un « Dossier de la page » dans le message donne déjà ces fichiers, `module.json` résumé, l’erreur et la console. Une page connue par son titre seulement : `alfred space_overview` donne « module/page ».
3. Modifie. Une colonne de plus en base : une nouvelle migration `modules/<module>/migrations/<numéro suivant>_<nom>.sql` (`ALTER TABLE … ADD COLUMN …`), jamais une migration déjà appliquée.
4. `alfred verify <module/page>` : `check`, capture, console. S’il signale ton changement, corrige-le et relance `verify`. Ce qu’il signale hors de ta tâche se dit en une phrase, sans le corriger.
5. Un compte rendu court, avec la phrase `report` de `verify` telle quelle.

## Exemple complet

Demande : « Renomme l’action Tout marquer comme lu en Tout lire. »

1. « Je renomme l’action dans la page Rapports d’échec. »
2. Lecture de `modules/jenkins/pages/echecs.tsx`.
3. Modification : `label: "Tout lire"`.
4. `alfred verify jenkins/echecs` → `verified: true`.
5. « L’action s’appelle maintenant Tout lire. Vérifié : `check` sans erreur ; capture prise, console sans erreur. »

## Pour aller plus loin

- Option d’un composant : sa spec, `docs/alfred/socle/specs/<Composant>.md`.
- Règles d’écriture d’une page : `docs/alfred/guides/regles-page.md`.
- Autre besoin : l’index d’AGENTS.md, section 2.
