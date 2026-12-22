# Skills et modules d’un agent : proposition

**Statut : PROPOSITION (2026-12-22). Rien n’est codé.** Planche : `maquette.png` (`maquette.html`, autonome).
`/design check` : prévu. `ComboBox` à choix multiple de socle-ui 7.14.3, le composant du champ « Skills ».

## La règle

Un agent utilise les skills et les modules écrits sur sa fiche. Un module attaché donne ses fonctions, ses données, ses
états, sa recherche, ses tâches de fond et ses événements. Un module non attaché est refusé.

- La règle est la même en conversation, dans un script gardé, en automatisation et chez un worker, avec Claude Code,
  Codex et OpenCode. Elle se lit à chaque appel : un module attaché sert tout de suite.
- Le refus nomme le module et le geste : « Le module Gmail n’est pas attaché à Photos. Demandez à Alfred de l’attacher, ou
  ajoutez-le dans Réglages › Agents. »
- « Attache le module Gmail à Photos », dit à Alfred ou à Builder : fait tout de suite, sans validation.
- Alfred et Builder gardent tout.
- La liste règle les accès par Alfred. Le bac à sable du harnais ne change pas.

## Fiche `agent.json`

| `modules` | Sens | À l’écran |
| --- | --- | --- |
| absent | accès d’aujourd’hui, inchangé | « Tous les modules » |
| `["*"]` | tous, même ceux à venir | « Tous les modules » |
| `["gmail"]` | ceux-là | leurs noms |
| `[]` | aucun | champ vide |

L’écran n’envoie `modules` que si le champ a changé : ouvrir puis enregistrer une ancienne fiche ne change aucun droit.
Une ancienne fiche où « Services en ligne » est décochée montre un champ vide. Elle garde la lecture des tables si « Base
de données » est cochée, jusqu’au premier changement du champ.

## Cas

| Cas | Résultat |
| --- | --- |
| Module désinstallé | Il reste sur la fiche, avec une ligne qui le dit. Le reste marche. Réinstallé, il resert. |
| Nom affiché changé | Rien à faire : la fiche garde l’identifiant. |
| Identifiant changé | Comme un module désinstallé : attacher le nouveau. |
| `requires` | Devis attaché utilise CRM tout seul. L’agent n’appelle CRM lui-même que si CRM est attaché. |
| Module créé par l’agent | Attaché à cet agent dès sa création. |
| Module importé, en lecture seule | L’agent l’utilise. Son code reste en lecture seule, comme aujourd’hui. |
| Module secret | L’attacher ne suffit pas : il faut toujours un modèle secret. La liste le marque « Secret ». |
| Agent ouvert par la page d’un module | Inchangé : le périmètre de la page décide. |
| Automatisation existante | Une étape qui appelle une fonction ne change pas. Le script gardé et l’étape agent suivent la fiche. |

## Autres cases d’« Accès à Alfred » (signalées, non changées)

| Case | Avis | Proposition |
| --- | --- | --- |
| Base de données | Double : ce sont les tables des modules | Retirer |
| Recherche, Recherche par le sens | Double : elles cherchent dans les modules | Retirer |
| Tâches de fond | Obscur : une fonction de module qui dure | Retirer |
| Événements | Obscur : attendre un événement d’un module | Retirer |
| Voix | Vague | « Parler à voix haute » |
| Vision | Vague | « Lire des images » |
| Documents | Presque clair | « Lire des documents » |
| Réunions, Automatisations, Notifications | Clair | Garder |

Il resterait six cases. Le catalogue des modules garde ses libellés, « Services en ligne » compris.

## À trancher

1. Agent neuf créé à la main : champ « Modules » vide (recommandé, comme « Skills »), ou « Tous les modules » (AP-44).
   Créé par Alfred, il reçoit les modules de la demande.
2. Retirer les cinq cases en double et renommer les trois vagues, dans le même travail (recommandé) ?
