# Corriger ou changer une page qui existe
Quand : renommer, ajouter une colonne, un bouton ou un champ, changer un texte dans une page qui existe. Un bug : `alfred guide deboguer`.

Budget : 10 appels au plus. Pas de plan, l’annonce suffit. Ni guide, ni section, ni recette, ni `PLACEMENT.md`.

## Étapes

1. Annonce en une ou deux phrases ce que tu vas changer.
2. Ouvre en un seul tour le fichier de la page, `modules/<module>/pages/<page>.tsx`, et le fichier de `lib/` qu’elle importe pour la partie à changer. Un « Dossier de la page » dans le message les donne déjà : n’ouvre que ceux à modifier. Une page connue par son titre seulement : `alfred space_overview` une fois, pour trouver « module/page ».
3. Modifie. Une colonne de plus en base : une nouvelle migration `modules/<module>/migrations/<numéro suivant>_<nom>.sql` (`ALTER TABLE … ADD COLUMN …`), jamais une migration déjà appliquée.
4. `alfred verify <module/page>` : `check`, capture, console. S’il signale ton changement, corrige tout d’un coup et relance `verify` une seule fois. Ce qu’il signale ailleurs se dit en une phrase, sans le corriger.
5. Un compte rendu court, avec la phrase `report` de `verify` telle quelle.

## Exemple complet

Demande : « Renomme l’action Tout marquer comme lu en Tout lire. »

1. « Je renomme l’action dans la page Rapports d’échec. »
2. Lecture de `modules/jenkins/pages/echecs.tsx`.
3. Modification : `label: "Tout lire"`.
4. `alfred verify jenkins/echecs` → `verified: true`.
5. « L’action s’appelle maintenant Tout lire. Vérifié : `check` sans erreur ; capture prise, console sans erreur. »

## Seulement si besoin

- Composant mal connu : sa spec seule, `docs/alfred/socle/specs/<Composant>.md`.
