# Ce que lit un agent constructeur

Date : 23 décembre 2026. But : un modèle ouvert modeste (classe Qwen 35B) construit du premier coup, et reste libre de
composer ses pages. Mesures faites avec le banc (`scripts/banc/README.md`), sur Qwen4-35B-A3B dans OpenCode.

## Le parcours de lecture

| Quand | Quoi | Avant | Maintenant |
|---|---|---|---|
| Au départ | consignes d’OpenCode et ses outils | 6 000 jetons | 6 000 jetons (à OpenCode) |
| Au départ | guide de l’espace (`AGENTS.md`, index compris) | 23,9 Ko | 21,3 Ko |
| Au départ | consignes de Builder et de la conversation (`store.ts`, `agent_roster.rs`) | 7,2 Ko, en partie répétées du guide | 6,7 Ko, sans répétition |
| Au départ | total reçu avant le premier mot, mesuré | 13 161 jetons | 12 379 jetons |
| À la demande | marche de l’intention (`alfred guide <intention>`) | 16 marches, 1 à 5 Ko | 18 marches (`agent` et `autre-module` manquaient) |
| À la demande | options d’un composant | spec de 5 à 30 Ko, AI.md de 220 Ko | fiche de 1 à 7 Ko, `alfred guide <Composant>` |
| À la demande | page entière | aucune hors DESIGN.md, section 14 | six pages, `alfred guide exemples` |
| Rarement | `SDK.md` (196 Ko), `DESIGN.md` (101 Ko), `PLACEMENT.md` (56 Ko) | entiers ou par section | par section |

## Une source par sujet

| Sujet | Source | Contrôle |
|---|---|---|
| Options et types d’un composant | types de socle-ui installé → `docs/espace/composants.json` | `gen-composants --check` |
| Forme de ce qu’une page écrit (options, appels du SDK) | les mêmes types → `src-tauri/src/formes.json` | `gen-formes --check` ; `check` les compare à la page, avec la ligne et la bonne option |
| Exemples des guides | `docs/espace/exemples/`, blocs de code des marches | `tests/guideExamples.test.ts` les compile |
| Étapes d’une intention | `docs/espace/marches/` | `docs.rs` : commandes et fichiers cités existent |
| Composants interdits | `docs/espace/coquille.json` | `gen-coquille --check` |

## Défauts trouvés et corrigés

- **Faux.** Un refus de `place_page` avant l’accord, retiré depuis le 22 décembre, restait écrit à quatre endroits.
- **Contradictoire.** L’auto-revue demandait des `Card variant="metric"` et des `PageSection framed`, que `check`
  refuse. Un exemple partait de la recette `TrackingBoard`, écartée.
- **Confus.** « Code Mode » nommait `alfred run`. OpenCode a un outil du même nom : le modèle y perdait son premier appel.
- **Manquant.** Créer un agent, se servir des données d’un autre module, ranger une clé donnée par l’utilisateur.
- **Muet.** Une option inventée était ignorée. Une référence dans un texte d’automatisation (« Il y a $prev.total
  notes ») partait telle quelle. `check` et `create_automation` le disent maintenant ; ils ne refusent rien de plus.
- **Trop long.** Le plan de mise en page demandait cinq réglages avant la première ligne ; il en demande deux.
- **Trompeur.** `check` annonçait une « bande vide » de 214 px sur une page juste, et la capture montrait ce vide. Le
  socle ne met pas en page une section hors de l’écran (D-573) ; dans le cadre invisible, chacune comptait 240 px. Un
  agent refaisait alors une page qui était bonne. L’examen et la capture dessinent maintenant toute la page.
- **Trop lourd.** Relier un service faisait lire 25 000 jetons : `module-json.md` (23 Ko, dont deux tiers de cas rares) et
  les sections 3 et 6 du SDK, pour un `get`. Les cas rares ont leur guide (`module-json-plus.md`) ; la marche « Relier
  un service » donne l’appel, son retour et le piège du statut HTTP.
- **Deviné.** Le modèle déclarait la sortie d’un service avant d’avoir vu une réponse, puis recommençait.
  `validate_client` avec `path` rend maintenant un extrait de la vraie réponse.
- **Approximatif.** Après `declare_function`, l’essai proposé disait `api.module.fonction` ; le modèle écrivait
  `api.guichet.lister-billets`, une soustraction. L’outil donne maintenant l’appel exact (`api.guichet.listerBillets`).
- **Bavard.** L’auto-revue demandait neuf objets `{ ok, pourquoi }` : 4 600 jetons écrits pour dire neuf fois oui. Une
  phrase courte par critère suffit (« oui : la liste prend toute la page ») ; l’ancienne forme reste lue.
- **Trop tôt.** Juste après l’écriture d’un `module.json`, l’examen disait que la page n’existait pas. Il relit
  l’espace avant de conclure.

## Liberté de composition

Une page dit à quelle question elle répond, puis choisit sa forme. `// Recette : aucune (ta composition, en une phrase)`
vaut une recette. Les six exemples ont six formes : liste, panneau, chiffres, décisions, frise, écriture. Restent fixes :
les composants de socle-ui, aucune carte, l’interface avant les données.

## Avant et après, au banc

Même modèle, même demande, même juge. Passage arrêté le 23 décembre à 3 h 40 : le poste manquait de mémoire. Un seul
essai par version est jugé : ces chiffres montrent une direction, pas un taux de réussite.

| Demande « page simple » (Livres) | Avant | Après |
|---|---|---|
| Résultat | la page marche | la page marche |
| Fin | coupé à la limite, sans compte rendu | terminé, vérifié, compte rendu rendu |
| Requêtes avant la première ligne de code | 25 | 12 |
| Contexte à la première ligne de code | 57 564 jetons | 34 669 jetons |
| Contexte à la fin | 58 897 jetons | 50 913 jetons |
| Écarts au socle | 0 | 0 |

La limite de l’essai « avant » (25 minutes) comptait à tort une attente en cours ; le banc ne la compte plus, et borne
désormais un essai par les jetons écrits. Cet essai est à refaire.
