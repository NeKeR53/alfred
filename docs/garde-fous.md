# Garde-fous d’Alfred

Inventaire du 2026-12-22, commencé après le commit `22f3f5e` (retrait d’AP-86). Il suit la demande d’Alexandre : « Il y a trop de
garde-fous qui empêchent de faire les choses proprement. Je veux juste que chaque agent puisse évoluer dans son contexte,
son périmètre. » Décision : AP-93 de `docs/agents-et-pastille.md`.

## Règle (Alexandre, 2026-12-22, troisième réponse : elle remplace les deux premières)

> « En fait, on a juste les garde-fous du harnais en tant que tels et on ne rajoute pas de garde-fous nous à notre niveau
> dans Alfred. »

> « On ne valide pas un agent, on ne valide pas une automatisation : si je l’ai demandé, c’est que je la veux. »

- Le harnais (Claude Code, Codex, OpenCode) garde ses protections : son bac à sable et ses modes d’accord. Alfred les
  règle ; il n’en ajoute pas.
- Alfred règle le bac à sable selon la fiche : les dossiers et les skills de l’agent. C’est la frontière de l’agent. Le
  bac à sable d’OpenCode, écrit par Alfred faute d’en avoir un, reste : « je ne veux pas que tu me retires le bac à sable ».
- Créé = actif. Un agent, une automatisation ou une correction marche dès qu’elle est écrite, quel que soit celui qui
  l’écrit (Alexandre, Alfred, Builder, un agent, un délégué, un passage), avec les trois harnais et dans les trois modes
  d’autonomie.
- Un rôle (Alfred confie, Builder construit, un agent fait son métier) est une consigne, jamais un refus.
- Règle pour la suite : aucun nouveau garde-fou dans Alfred sans demande d’Alexandre.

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

## Le refus de Builder du 2026-12-22

Alexandre a demandé à Builder un module Telegram et son automatisation. Builder a refusé deux fois. Les deux causes sont
corrigées.

1. **« Refusé : … est écrite dans un contenu lu »** (fil de Builder `902ca011`). Cause : le hook `PreToolUse` d’AP-86. Le
   guide des fonctions contient le gabarit exact `declare_function --json - <<'EOF'` ; le hook a cru que l’ordre venait
   de ce guide. AP-86 est retiré par `22f3f5e`, mais l’app du Mac tournait encore avec un binaire plus ancien. Le Mac
   doit être reconstruit pour avoir la correction.
2. **« L’automatisation n’est pas mon travail »**. Cause : la consigne d’AP-37 et le refus `refuses_team`
   (`agent_roster.rs`). Builder n’a pas de fiche, donc il a toutes les permissions : c’était un défaut. `refuses_team`
   est retiré ; la consigne de Builder dit de faire lui-même l’automatisation ou l’agent demandé, sans renvoyer vers
   Alfred.

Autre refus dans la frontière, corrigé : les passages de l’automatisation Telegram (`auto-2e16b`, `auto-44e020`) ne
pouvaient pas lire le carnet de leur agent (« Commande inconnue ou hors de cette conversation »). Le passage a
maintenant les outils de son agent (`tool_scope`, `eb94f10`), et la CLI vérifie ses capacités par le même périmètre.

Refus vus mais justes, hors de la frontière : l’accès de macOS à `chat.db` de Messages (autorisation du système, TCC) ;
le passage Telegram qui « n’a pas le droit de lire votre messagerie » (les mails ne sont pas dans ses skills ; une autre
session lui fait confier la demande à Alfred).

Refus d’un script gardé, corrigé le 2026-12-22 (AP-97) : `alfred run` exigeait « Services en ligne », même pour un script
qui n’appelle que des skills ; un passage ne lisait aucun état partagé. La case de la fiche juge maintenant chaque appel à
un module, pas le lancement du script.

## Retirés, premier passage (`eb94f10`, `4bbf986`)

Ce tableau dit l’état après ce passage. Le second passage, plus bas, va plus loin.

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
| Builder ne crée ni agent ni automatisation (`refuses_team`) | `agent_roster.rs:1821`, consigne d’AP-37 | `propose_agent`, `widen_agent`, `create_automation`, `remove_automation` chez Builder, alors qu’il a toutes les permissions | AP-37 | Retiré le 2026-12-22 (cause du refus) ; Builder fait l’automatisation ou l’agent demandé |
| `alfred verify` obligatoire : relance de l’agent jusqu’à 3 fois | `verify_gate.rs:337`, `store.ts` | La fin du tour | Demande du 2026-12-14 | Décision 8 : plus de relance ; l’encart « Non vérifié » signale (`src/features/agent/lib/verification.ts`). Reste `verify_code.rs` (empreinte du code d’une page, pour la preuve de `verify`) |
| Six appels de travail par message pour Alfred : refus du 7ᵉ | `agent_roster.rs:1731` (`spends_small_task`) | Le 7ᵉ appel à `run`, `call`, `db_query`… | AP-82 | Décision 10 : un rappel « confie la suite » joint au résultat du 7ᵉ appel, une fois par message (`small_task_reminder`) ; rien n’est refusé |
| Capacités d’un passage lues par l’ancien périmètre | `agent_cli.rs:221` (`scope_of`) | `alfred api`, `alfred run` dans un passage | — | `tool_scope`, comme les autres outils |

## Retirés, second passage : les garde-fous d’Alfred

« Remplacé par le harnais » : un réglage du harnais tient le même rôle. « Supprimé » : rien ne le remplace, sauf une
consigne quand la colonne le dit.

| Garde-fou retiré | Où (avant) | Remplacé ou supprimé |
| --- | --- | --- |
| Skill d’un agent refusé à Alfred et à ses workers : hook de Claude Code, accord d’OpenCode, refus de Codex, fonctions du module | `agent_reserved.rs`, `Sink::refuses`, `code_mode_skills.rs` | Supprimé. Consigne : confier à l’agent |
| Outil `Skill` de Claude Code et liste des skills de Codex retirés à Alfred (`hands_off`) | `agents/claude.rs`, `agents/codex/mod.rs`, `agents/session.rs` | Supprimé, avec la fermeture de ces dossiers qu’Alfred ajoutait au bac à sable de Codex. Le bac à sable natif reste. Alfred a les skills du harnais |
| Outils de construction cachés à Alfred et aux agents (`refuses_build`), `modules/` en lecture seule pour Alfred | `agent_roster.rs`, `agents/session.rs` | Supprimé. Consigne : Builder construit |
| `job_start` et travail à la main refusés à Alfred (`refuses_hands_on`) ; rappel du 7ᵉ appel (`small_task_reminder`) | `agent_roster.rs`, `agent_cli.rs` | Supprimé. Consigne : confier ce qui est long |
| `place_page` refusé sans maquette acceptée | `mockup_gate.rs` | Supprimé. **La consigne reste** chez Builder et dans les guides : montrer la maquette et attendre la réponse avant tout nouveau visuel |
| Seul Alfred confie une tâche à un autre agent (`delegate --agent`) | `agents/delegation.rs` | Supprimé : tout agent confie |
| 5 tâches au plus par passage | `agents/delegation.rs` | Supprimé |
| Second agent avec les skills d’un autre, refusé sans raison (`distinct`) | `agent_roster.rs` | Supprimé. Consigne : étendre l’agent du domaine |
| `widen_agent` refusé en « Accord à chaque action » | `agent_widen.rs` | Supprimé |
| Validations d’agents, d’automatisations et de scripts | liste ci-dessous | Supprimé |

## Validations retirées

| Validation | Avant | Après |
| --- | --- | --- |
| Carte de `propose_agent` (création) | En « Accord à chaque action », une carte ; refusée, la fiche était retirée | La fiche est écrite et active |
| Fiche « à valider » | Une fiche écrite à la main, reçue par git ou changée ne travaillait pas | Une fiche lisible travaille |
| Extension d’un agent (« Modification proposée ») | L’ancienne version travaillait jusqu’à l’accord | La nouvelle version travaille tout de suite |
| Réglages › Agents : « Valider », « Accepter », « Refuser », état et notification « à valider » | `roster.approve`, `roster.decline` | Retirés, textes compris, dans les cinq langues |
| Automatisation « à valider », « Valider et activer » | `automations.validate`, rubrique de la page Activité | Active dès l’enregistrement ; seule la pause de l’utilisateur l’arrête |
| Automatisation qui attend l’accord de son agent (A-33) | Validée avec la carte de l’agent | « À corriger » tant que l’agent n’existe pas ; elle part seule dès qu’il existe |
| Script d’automatisation modifié | Le passage suivant ne partait pas | Il part avec le nouveau code |
| Correction de la revue (A-29) : « Appliquer », « Refuser » | `automations.applyProposal`, `automations.declineProposal` | Appliquée tout de suite ; la version d’avant est au Journal |
| Script gardé d’un agent (`kept_scripts`), changé après son accord | Revenait à valider | Reste accepté. Un nouveau script est accepté tout de suite ; en « Accord à chaque action », celui qui écrit attend une fois |

Effets sur ce qui existe déjà :

- Une automatisation restée « à valider » dans la base apparaît en pause. Elle ne part pas seule ; « Reprendre » la lance.
- Une fiche ou une correction en attente d’accord n’est pas appliquée. Il faut la redemander.
- Ne sont pas des validations, et restent : une fiche incomplète (sans consigne ni skill), un planning illisible, une
  fonction absente. L’erreur dit quoi corriger.

## Gardé par Alexandre : la carte d’« Accord à chaque action »

Réponse du 2026-12-22 : « selon si tu choisis ce mode, oui ». Le harnais montre ses propres accords. Aucune carte pour un
agent ou une automatisation créés.

Décision suivante, le même jour : la carte d’une écriture chez un service part aussi de « Libre dans ses dossiers ». Seul
« Accord à chaque action » garde les cartes de travail d’Alfred. La même règle vaut pour Alfred, les agents, les workers et
les automatisations, avec Claude Code, Codex et OpenCode. Dans « Libre dans ses dossiers » restent les accords natifs du
harnais pour ce qui sort des dossiers, et les bacs à sable.

| Carte d’Alfred | Mode | Où |
| --- | --- | --- |
| Écriture d’une fonction (`alfred run`, `alfred call`, `job_start`) | « Accord à chaque action » | `code_mode.rs` |
| `edit_module` | « Accord à chaque action » | `agent_tools.rs` |
| `validate_client`, `grant_access`, `vault_store` | « Accord à chaque action » | `consents.rs` |
| `decide_mission --decision demander` ; ailleurs, la mission part sans carte | « Accord à chaque action » | `agent_missions.rs` |
| Première version d’un script gardé qui écrit : pas de carte, « Accepter » dans la page Activité | « Accord à chaque action » | `kept_scripts.rs` |
| `request_folder` : un dossier hors de la fiche | Tous | `agent_folders.rs` |
| `meeting_start` : micro et son de l’ordinateur, une fois par conversation ; jamais pour Alfred | « Accord à chaque action » | `agent_capabilities.rs` |

`request_folder` ne garde pas une action : elle donne à l’agent un dossier que sa fiche n’a pas. Elle reste, sauf avis contraire
d’Alexandre.

**Micro (« OK micro », 2026-12-22).** La case « Réunions » de « Accès à Alfred » décide. Cochée : l’écoute part sans carte. Décochée :
refus, avec le nom de la case. Une tâche déléguée suit la case de son agent. Alfred ne change pas. La pastille montre toujours
l’écoute en cours.

## L’accord avant un envoi est une règle de l’agent

Réponse du 2026-12-22 : « oui, on garde ça. […] ça je l’indique dans l’agent : je lui dis pas d’envoi sans mon autorisation.
C’est pas forcément un truc à mettre dans Alfred. »

- **Où.** Dans les consignes de l’agent, ou dans ses règles de travail (`alfred agent_rules`). Nulle part ailleurs. Le champ
  « Limites » de la fiche est retiré le 2026-12-22 (AP-95), avec `withoutAsking` dans le cœur. « Demander avant d’écrire » est le
  mode d’autonomie.
- **Ce que fait l’agent qui la porte.** Il suit la phrase écrite. Celle qu’Alfred reprend d’une ancienne fiche dit : montrer destinataires, objet et contenu exact, puis attendre l’accord. Sa charte dit que
  consignes et règles passent avant, même pour une mission confiée. Le texte est le même pour Claude Code, Codex et OpenCode.
- **Celui qui ne la porte pas** envoie selon ses permissions et l’autonomie choisie.
- **Nouvel agent.** Sans la règle. Alfred l’écrit dans les consignes si l’utilisateur la demande.
- **Limite.** C’est une consigne : plus rien ne retient un agent qui ne la suivrait pas, sauf les cartes d’« Accord à chaque
  action ».

Contrôles codés retirés :

| Contrôle | Où (avant) | Après |
| --- | --- | --- |
| Commande d’envoi d’un skill : carte, ou refus dans un passage, même en Autonomie totale | hook `PreToolUse` de Claude Code, accords de Codex et d’OpenCode, `Watch::asks`, `approve_send` | Supprimé ; règle dans la charte |
| Écriture chez un service par Code Mode : carte même en Autonomie totale | `write_without_card` | Carte en « Accord à chaque action » seulement, comme pour Alfred |
| Passage d’un agent « brouillon » : carte pour le reste | `code_mode.rs` (AP-32) | Supprimé ; règle dans la charte |
| Pages, fonctions et modules fermés, `modules/` en lecture seule | `refuses_tool`, `protected_dirs` | Supprimé. Les dossiers en lecture seule choisis par Alexandre restent |

**Reprise des anciennes fiches (AP-95).** Aucune consigne perdue. À la lecture, une fiche qui a encore `withoutAsking` sans
`exterieur` reçoit la phrase en clair dans ses consignes, sauf si elles le disent déjà (`agent_old_limits.rs`). La lecture n’écrit
rien. Le prochain enregistrement garde la phrase et retire l’ancien champ. L’utilisateur voit la phrase, la change ou la retire ; elle
ne revient pas. Limite : un Alfred plus ancien qui enregistre la même fiche partagée remet l’ancien champ, vide ; la phrase est alors
ajoutée à la lecture suivante. Agents d’Alexandre, lus le 2026-12-22 sans rien changer :

| Agent | Limite sur l’ancienne fiche | Ce que disent ses consignes | Effet |
| --- | --- | --- | --- |
| Gmail (`courrier`) | Oui | « Avant tout envoi, montre le message complet » et attends l’accord | Rien à ajouter : ses consignes le disent déjà |
| iMessage | Non | Vers le numéro d’Alexandre : sans demander. Tout autre destinataire : message complet, puis accord | Inchangé ; ses consignes passent avant |
| Telegram | Non | N’écrit qu’au chat autorisé d’Alexandre | Inchangé : il répond sans accord |

## Encore là, à signaler

Ni frontière de la fiche, ni réglage du harnais. Gardés parce qu’ils évitent une boucle, protègent un secret ou suivent une
demande d’Alexandre. Aucun n’a gêné un travail dans l’historique, sauf l’isolation des tables (4 refus, justes).

| Garde-fou | Où | Raison |
| --- | --- | --- |
| 20 messages en 10 minutes par paire d’agents | `agent_roster.rs`, `agent_missions.rs` | Boucle entre deux agents |
| Un délégué ne délègue pas | `agents/delegation.rs` | Cascade sans fin |
| Dossiers interdits : racine, dossier personnel, données d’Alfred | `folders.rs` | Données hors de l’espace, secrets |
| `request_folder` : carte pour un dossier hors de l’espace | `agent_folders.rs` | Alexandre donne la frontière |
| Tables d’un module : seulement les siennes | `space_db.rs` | Intégrité des données |
| Accès d’un module à une ressource sensible ; secrets hors du texte | `permissions.rs`, `secret_refs.rs` | Modules venus d’ailleurs |
| Client d’un service à valider (`validate_client`) | `clients.rs` | Adresse qui reçoit un secret |
| Droit de créer : écriture dans un marketplace | `creator_access.rs` | Demande d’Alexandre du 2026-12-17 |
| Un script gardé doit réussir ses anciens essais | `kept_scripts.rs` | Qualité ; l’erreur dit l’essai qui échoue |
| Commande comprise en entier en « Libre dans ses dossiers » | `harness_commands.rs` | Sens du mode choisi |
| Skills, capacités et dossiers de la fiche | `agent_skill_fence.rs`, `agent_capabilities.rs`, `agent_folders.rs` | Frontière choisie par Alexandre ; tout est coché par défaut |

## Signalent sans bloquer

- `alfred verify` : l’encart « Non vérifié ». Aucune relance.
- `check` : un rapport. La publication sur un marketplace refuse ce qui ne compile pas.

## Décisions d’Alexandre du 2026-12-22

| N° | Garde-fou | Première décision | Après « juste les garde-fous du harnais » |
| --- | --- | --- | --- |
| 1 | Envoi sans « agir chez un service » | Gardé | Consigne de l’agent ; contrôle codé et champ « Limites » retirés |
| 2 | Dossiers hors de l’espace | Gardé | Gardé : frontière |
| 3 | `modules/` en lecture seule pour un agent de métier | Gardé | Retiré |
| 4 | Bac à sable d’OpenCode | Gardé | Gardé |
| 5 | Script d’automatisation modifié à revalider | Gardé | Retiré |
| 6 | Correction de la revue sous accord | Gardé | Retiré |
| 7 | Accès sensibles d’un module, secrets | Gardé | Gardé, signalé |
| 8 | `alfred verify` obligatoire | Signaler | Signaler |
| 9 | Maquette avant une page | Gardé | Verrou retiré, consigne gardée |
| 10 | Six appels d’Alfred | Un rappel | Retiré |
