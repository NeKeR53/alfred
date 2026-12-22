# Fiche d’un agent : ce qu’il utilise, où il travaille, son mode

**Statut : VALIDÉ par Alexandre (2026-12-22), réalisé : AP-100 de `docs/agents-et-pastille.md`.** Planche : `maquette.png` (`maquette.html`, autonome) ;
la seule fiche : `fiche.png`. `/design check` : prévu (`ComboBox` multiple, `Select`, `Checkbox` de socle-ui 7.14.3).

Remplace la première proposition du même jour, où un module non attaché était refusé. Nouvelle règle d’Alexandre : « Zéro
garde-fou dans Alfred. […] C’est le harnais qui décide, pas Alfred. »

## La règle

| Champ | Ce qu’il dit | Qui l’applique |
| --- | --- | --- |
| Skills | Les skills accessibles ; un skill non coché ne l’est pas | Le harnais, par sa configuration |
| Modules | Avec quoi l’agent travaille | Personne : c’est un guide, écrit dans ses consignes |
| Dossiers | Où il travaille | Le harnais |
| Autorisations | Ce qu’il fait sans demander | Le harnais |
| Accès au micro | S’il peut lancer l’écoute | Alfred : la seule exception, confirmée par Alexandre |

- Un module non attaché n’est pas refusé. L’agent part des siens et peut en utiliser un autre si la demande le veut.
- « Attache Gmail à Photos », dit à Alfred ou à Builder : la fiche change tout de suite, sans validation.
- « Accès à Alfred » disparaît. Tout agent a les documents, la voix, les images, la recherche, les notifications, les
  automatisations et les tâches de fond.
- « Tous les modules » n’existe plus : un champ vide n’interdit rien.

## Le mode de permission

Aujourd’hui, il n’est pas sur la fiche. Il se règle sous la saisie d’une conversation (« Autonomie »), et un agent prend
celui d’Alfred (AP-68). La création de module le nomme « Autorisations » : la fiche reprend ce nom, avec les libellés de la
conversation : « Ne jamais demander », « Demander hors de ses dossiers », « Toujours demander », « Seulement dans son
dossier ». D’office : « Celles d’Alfred », donc rien ne change pour les agents existants.

## Cas

| Cas | Résultat |
| --- | --- |
| Agent neuf | Nom et mission suffisent. Skills et modules vides, autorisations d’Alfred. |
| Agent créé par Alfred | Il reçoit les skills et les modules de la demande. |
| Fiche existante | Champ « Modules » vide. Elle ne perd aucun accès. La case du micro reprend « Réunions ». |
| Module désinstallé | Il reste sur la fiche, avec une ligne qui le dit. |
| Module secret | Hors de cette planche : la règle des modèles secrets reste, sauf avis contraire. |

## Tranché

Agent neuf : « Accès au micro » coché. Fiche existante : son réglage actuel.
