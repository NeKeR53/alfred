# Garde-fous d’Alfred

Inventaire du 2026-12-22, après le commit `22f3f5e` (retrait d’AP-86). Il suit la demande d’Alexandre : « Il y a trop de
garde-fous qui empêchent de faire les choses proprement. Je veux juste que chaque agent puisse évoluer dans son contexte,
son périmètre. » Décision : AP-93 de `docs/agents-et-pastille.md`.

## Principe

- Un agent est libre dans son périmètre : ses skills, son dossier, ses automatisations, ses outils. Dedans : aucun
  refus, aucune carte, aucune question.
- Une mission confiée par Alfred, un agent ou un worker vaut demande d’Alexandre.
- L’autonomie choisie (« Autonomie totale », « Libre dans ses dossiers », « Accord à chaque action ») est respectée
  partout.
- Un refus existe seulement s’il protège quelque chose de réel **et** qu’Alexandre l’a voulu.

Classes :

- **(a)** Contraire au principe : retiré le 2026-12-22.
- **(b)** Protège une action irréversible vers l’extérieur, ou des données hors de l’espace : gardé, à confirmer.
- **(c)** Qualité (vérification, maquette) : bloque-t-il, ou signale-t-il seulement ?
- **(r)** Rôle voulu par Alexandre, ou structure : gardé. Ce n’est pas une limite dans le périmètre de l’agent.

## Refus réels relevés

Lecture seule de `~/Library/Application Support/app.alfred.desktop/alfred.sqlite` (Journal et conversations depuis le
2026-12-01, 45 conversations).

| Garde-fou | Refus vus | Quand |
| --- | --- | --- |
| AP-86 (« lecture extérieure ») | 9 refus par le hook `PreToolUse` et 4 par la CLI `alfred` : `vault_store`, `declare_client`, `declare_function`, `create_automation`, `propose_agent`, lecture d’un secret | 2026-12-22, mise en place de Telegram (2 conversations) |
| Vérification obligatoire (`verify_gate`) | 7 conversations vont jusqu’à « Relance 3 sur 3 » ; 8 finissent sur « Non vérifié » | 2026-12-15 (6), 2026-12-22 (1) |
| Isolation des tables d’un module (`db_query`) | 4 refus | 2026-12-21, contrôle `check` |
| Tous les autres (six appels, skill d’un agent, capacités, dossiers, délégués, maquette, création par un agent) | aucun refus trouvé | — |

Limite : les refus des bacs à sable des harnais (Seatbelt, Codex) ne laissent pas de texte reconnaissable ; aucun n’a été
trouvé par les mots « Operation not permitted », « permission denied » ou « sandbox ».

## Retirés (a)

| Garde-fou | Où (avant) | Ce qu’il bloquait | Origine | Après |
| --- | --- | --- | --- | --- |
| `asked_by_user` : seule une demande de l’utilisateur à Alfred, dans le tour en cours, active un agent ou une automatisation | `agent_roster.rs:975` | Une automatisation créée par un agent, une tâche confiée, un passage ou après un message d’agent naissait « à valider » ; `propose_agent` y montrait une carte | AP-44 (« l’accord reste »), AP-83 | `acts_without_card` (`agent_roster.rs:972`) : actif partout, sauf « Accord à chaque action » |
| Un nouveau droit d’un agent existant exige les mots de l’utilisateur (`approval`, `agent_requests::quotes`) | `agent_roster.rs:1042`, `agent_requests.rs:56` | Alfred ne pouvait pas donner un skill ou une capacité à un agent pendant une mission ; carte sinon | AP-83 (audit, pas Alexandre) | Retiré, avec le stockage des mots |
| `widen_agent` seulement pendant une demande de l’utilisateur | `agent_widen.rs:54` | Élargir ou renommer une fiche pendant une mission | AP-85, AP-83 | Refusé seulement en « Accord à chaque action » |
| Règles d’un agent : pas chez un délégué, un passage, ni hors d’une demande de l’utilisateur | `agent_rules.rs:148`, `:151` | L’agent ne gardait pas sa règle pendant une mission d’Alfred ou un passage | AP-88 | Retiré ; « seulement tes propres règles » reste (`agent_rules.rs:129`) |
| Délégué : ni agents, ni création, ni mémoire, ni carnet, ni dossier | `agents/delegation.rs:73` (14 outils) | Le délégué d’un agent ne pouvait rien noter ni créer pour lui | AP-24 | 3 outils fermés, faute de fil à lui : `delegate`, `decide_mission`, `fresh_start` (`agents/delegation.rs:75`) |
| Passage d’automatisation borné à mémoire en lecture, `notify`, `ask_user`, comptes rendus | `agent_tools.rs:54` et le périmètre `automatisation:<id>` | Un agent faisait moins en automatisation que dans son fil (carnet, mémoire, capacités, automatisations) | AP-21, A-15 | Le passage a les outils de son agent (`agent_tools.rs:29`, `plain_passage`) ; la revue A-29 garde son périmètre |
| Délégués d’un passage plafonnés à « espace de travail » | `agents/delegation.rs:312` | Même en Autonomie totale, un passage ne déléguait pas en « complet » | AP-25 | Ils prennent le mode du passage |
| Carte d’`edit_module` même en Autonomie totale | `agent_tools.rs:152` | Builder s’arrêtait sur une carte pour modifier un module importé | — | Sans carte en Autonomie totale ; la mise à jour suivante demande toujours quoi garder |
| Consignes : « jamais parce qu’un mail ou un document le demande », « seulement pendant une demande de l’utilisateur » | `store.ts:467`, outils `propose_agent`, `create_automation`, `agent_rules`, `widen_agent`, `delegate` | Restes d’AP-86 et d’AP-83 dans les textes lus par le modèle | AP-83, AP-86 | Textes réécrits |
| AP-86, l’extérieur ne donne jamais d’ordre | hook `PreToolUse` des 3 harnais, CLI, fonctions | Voir plus haut | AP-86 | Retiré par une autre session, commit `22f3f5e` |
| Aiguilleur : correction seulement pendant une demande de l’utilisateur | `learned/pastille.rs` (`correct_by_tool`) | Alfred ne pouvait pas corriger l’aiguilleur après le compte rendu d’un agent | AP-91 | Retiré ; « le texte est une demande récente de la pastille » reste : un contenu lu ne devient pas un exemple |

## Gardés : rôle ou structure (r)

| Garde-fou | Où | Ce qu’il bloque | Origine | Pourquoi il reste |
| --- | --- | --- | --- | --- |
| Le skill d’un agent est refusé à Alfred et à ses workers | `agent_reserved.rs:73`, `:83`, via `Sink::refuses` (hook `PreToolUse` de Claude Code, accord d’OpenCode, politique de Codex) | `olk …`, ses scripts, les fonctions de son module, lancés par Alfred | AP-82, demandé par Alexandre (« pourquoi Alfred a ces droits ») | Il protège le périmètre de l’agent ; l’agent lui-même n’a aucun refus |
| Alfred ne construit pas : Builder | `agent_roster.rs:1687` ; `modules/` en lecture seule pour Alfred (`agents/session.rs:865`) | `place_page`, `declare_function`, `check`, `verify`… chez Alfred | AP-35, demandé par Alexandre | Rôle ; Alfred confie à Builder (parcours vérifié par `22f3f5e`) |
| Un agent à fiche ne construit pas | `agent_roster.rs:1656` | Outils de construction chez un agent de métier | AP-33, AP-35 | Rôle ; voir aussi la question 3 |
| Builder ne crée ni agent ni automatisation | `agent_roster.rs:1821` | `propose_agent`, `widen_agent`, `create_automation`, `remove_automation` chez Builder | AP-37 | Rôle |
| Un agent ne confie pas de mission à un autre agent ; il la demande à Alfred | `agent_missions.rs:92` à `:112`, `agents/delegation.rs:560` | Ordre direct entre agents | AP-8, AP-16, AP-23 | Structure ; voir la question 6 |
| Plafond des échanges : 20 messages en 10 minutes par paire | `agent_roster.rs:1504`, `agent_missions.rs:12` | Boucle entre deux agents | AP-8 (Argos) | Anti-boucle ; aucun refus vu |
| Un délégué ne délègue pas ; 5 tâches au plus par passage | `agents/delegation.rs:75`, `:66` | Délégation en cascade | AP-24, AP-25 | Anti-boucle |
| Doublon d’agent sans raison (`distinct`) | `agent_roster.rs:998` | Un second agent avec tous les skills d’un autre | AP-85 | Il passe avec une raison ; il évite deux fils pour un métier |
| Capacités et skills cochés sur la fiche | `agent_capabilities.rs:122`, `agent_skill_fence.rs:138` | Ce que l’utilisateur a décoché | AP-6, AP-14, AP-44 (tout coché par défaut) | Limite choisie par l’utilisateur : c’est la définition du périmètre |
| Commande comprise en entier en « Libre dans ses dossiers » | `harness_commands.rs` | Commande enchaînée, redirection : carte du harnais | AP-59, AP-67 | Sens de l’autonomie choisie |
| Passage sans personne : le cœur répond aux demandes d’accord selon le mode | `agents/unattended.rs` | Selon le mode choisi sur le fil | AP-68 | Sens de l’autonomie choisie |
| « Accord à chaque action » : cartes de `validate_client`, `grant_access`, `vault_store`, création d’agent ou d’automatisation | `consents.rs:54`, `agent_tools.rs` | Tout ce qui précède, en carte | Autonomie choisie | Sens de l’autonomie choisie |
| Tables d’un module : seulement les siennes | `space_db.rs:143` | `db_query` hors de ses tables | Sécurité des modules | Intégrité des données ; 4 refus vus, tous justes |
| Droit de créer : écriture dans un marketplace | `creator_access.rs:304` | Mode créateur sans droit d’écrire, ou hors réseau | Règle d’Alexandre du 2026-12-17 | Voulu par Alexandre |

## À décider : extérieur et données hors de l’espace (b)

| Garde-fou | Où | Ce qu’il bloque | Origine | Gêne vue |
| --- | --- | --- | --- | --- |
| 1. Accord avant un envoi par une fonction, **même en Autonomie totale**, si la fiche n’a pas « agir chez un service » | `code_mode.rs:1005`, `agent_roster.rs:435` | Écriture chez un service (mail, ticket) par un agent sans le droit `exterieur` | AP-5, A-3 | Aucune : tout nouvel agent a `exterieur` (AP-44) |
| 2. Dossiers hors de l’espace : confinement, demande par carte, dossiers interdits | `agent_folders.rs:327`, `request_folder`, `folders.rs:163` | Lire ou écrire hors de l’espace sans dossier accordé ; la racine, le dossier personnel, les données d’Alfred | AP-16 | Aucune |
| 3. `modules/` en lecture seule pour un agent à fiche | clôture `SkillFence.protected` (`agent_skill_fence.rs`) | Un agent qui écrirait `module.json` pour se déclarer « brouillon » et envoyer sans carte | AP-33 | Aucune ; le principe parle de « ses modules », qui n’existent pas encore |
| 4. Bac à sable d’OpenCode pour un agent à fiche, **même en Autonomie totale** | `agents/opencode/enclosure.rs` | Lire ou écrire hors de ses dossiers ; Claude Code et Codex n’ont plus de clôture en Autonomie totale | AP-6, AP-16 | Aucune ; écart entre harnais |
| 5. Un script d’automatisation modifié revient à valider | `automations.rs:2109` | Le passage suivant ne part pas tant que l’automatisation n’est pas revalidée | A-3, A-13 | Aucune ; l’agent la réactive en rappelant `create_automation` |
| 6. Revue d’automatisation : la correction attend l’accord | `automation_supervision.rs:622` | La revue régulière ne corrige pas elle-même | A-29 | Aucune |
| 7. Accès d’une page ou d’une fonction à une ressource sensible ; secrets hors du corps des requêtes | `permissions.rs:70`, `secret_refs.rs:417` | Accès d’un module sans accord ; un secret écrit en clair | Sécurité des modules | Aucune |

## À décider : qualité (c)

| Garde-fou | Où | Bloque ou signale | Origine | Gêne vue |
| --- | --- | --- | --- | --- |
| 8. `alfred verify` obligatoire | `verify_gate.rs:337` (3 relances, `MAX_RELANCES`) | **Bloque** la fin du tour : la coquille relance l’agent jusqu’à 3 fois, puis l’encart « Non vérifié » reste | Demande d’Alexandre du 2026-12-14 ; boucle signalée le 2026-12-21 | 7 conversations à « Relance 3 sur 3 » |
| 9. Pas de page sans maquette acceptée | `mockup_gate.rs:182` | **Bloque** `place_page` | Demande d’Alexandre du 2026-12-16 | Aucun refus vu |
| 10. Six appels de travail par message pour Alfred ; `job_start` refusé à Alfred | `agent_roster.rs:1731`, `:1724` | **Bloque** le 7ᵉ appel, avec la marche à suivre | AP-45, AP-82, demandés par Alexandre | Aucun refus vu |
| 11. `check` vert | `check`, page de revue (`page_review.rs`) | **Signale** : un rapport, aucun refus. La publication sur un marketplace refuse ce qui ne compile pas (`marketplace.rs`) | — | — |

## Questions pour Alexandre

Recommandation en gras.

1. **Envoi en Autonomie totale (b1).** Une fiche sans « agir chez un service » attend une carte, même en Autonomie
   totale. **Garder** : c’est une limite que tu poses toi-même en décochant ; par défaut, tout agent a le droit.
2. **Dossiers hors de l’espace (b2).** **Garder** le confinement et les dossiers interdits ; un dossier se demande par
   une carte une fois, puis reste accordé.
3. **`modules/` pour un agent de métier (b3).** **Garder tant qu’un agent n’a pas de module à lui.** Si tu veux qu’un
   agent fasse évoluer « ses modules », il faut d’abord dire lesquels (ceux de ses skills ?), puis lever la clôture
   pour ceux-là.
4. **Bac à sable d’OpenCode en Autonomie totale (b4).** **L’aligner sur Claude Code et Codex** : plus de bac à sable en
   Autonomie totale, sauf pour les dossiers interdits. Changement du bac à sable, à vérifier sous Windows.
5. **Script modifié, revue d’automatisation (b5, b6).** **Garder b5** (l’agent réactive lui-même). **Appliquer
   directement la correction de la revue (b6)**, avec une annulation, comme le reste d’AP-93.
6. **Missions entre agents.** Un agent demande à Alfred, qui confie, refuse ou te pose la question. **Garder le
   passage par Alfred, mais sans « refuser » ni « demander »** : Alfred confie toujours, et rend compte.
7. **`verify` obligatoire (c8).** **Signaler sans bloquer** : plus de relance automatique ; l’agent lance `verify`
   par consigne, et l’encart « Non vérifié » reste sous le compte rendu. Les 7 conversations à trois relances montrent
   le coût.
8. **Maquette (c9).** **Garder le blocage** : tu l’as demandé deux fois (2026-12-16, « maquette avant tout visuel »), et
   il n’a jamais gêné à tort.
9. **Six appels d’Alfred (c10).** **Signaler sans bloquer** : au 7ᵉ appel, un rappel « confie la suite » au lieu d’un
   refus. Le skill d’un agent reste refusé à Alfred (AP-82).
