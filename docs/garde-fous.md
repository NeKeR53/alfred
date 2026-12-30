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
- Alfred règle le bac à sable selon les dossiers de la fiche. Le
  bac à sable d’OpenCode, écrit par Alfred faute d’en avoir un, reste : « je ne veux pas que tu me retires le bac à sable ».
- Créé = actif. Un agent, une automatisation ou une correction marche dès qu’elle est écrite, quel que soit celui qui
  l’écrit (Alexandre, Alfred, Builder, un agent, un délégué, un passage), avec les trois harnais et dans les trois modes
  d’autonomie.
- Un rôle (Alfred confie, Builder construit, un agent fait son métier) est une consigne, jamais un refus.
- **Quatrième réponse, la même en plus net (AP-101) :** « Je te dis zéro garde-fou, juste je dis les skills que je veux utiliser, et
  après c’est les permissions du harnais. […] C’est le harnais qui décide, pas Alfred. »
- **Précision du même jour (AP-102) :** « Je veux que tout ce qu’on est capable de faire au niveau du harnais, donc OpenCode,
  Codex ou Claude Code, on puisse le faire. Donc fournir des outils, fournir des skills, limiter à des dossiers, des
  permissions. […] Et c’est pas Alfred qui bloque. » La fiche règle le harnais. Un skill coché est donné et marche en
  entier ; un skill non coché est retiré par le harnais.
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
| `ask_user` avec des `items` et des `choices` : « pas les deux » | `pill/questions.rs` (`parse`) | L’agent devait recommencer, alors que la pastille sait montrer des éléments avec des boutons | — | Retiré : les choix deviennent des boutons, après les `actions` (`spread`) |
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

**Micro (« OK micro », 2026-12-22).** La case « Accès au micro » de la fiche décide (AP-100, avant « Réunions »). Cochée : l’écoute part sans carte. Décochée :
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

## Retirés, troisième passage (AP-101)

Inventaire du code du 2026-12-22 : cœur, CLI `alfred` et interface. L’interface n’avait aucun refus à un agent.

| Garde-fou retiré | Où (avant) | Après |
| --- | --- | --- |
| Capacités non cochées : outil caché et refusé | `agent_capabilities.rs`, `agent_cli.rs`, `code_mode.rs` | Tout est ouvert ; « Accès au micro » décide encore du micro |
| Skills non cochés fermés (Claude Code, OpenCode) | `agent_skill_fence.rs`, `claude.rs`, `enclosure.rs` | Alfred ne refuse rien ; depuis AP-102, le harnais les retire lui-même |
| `read_document`, `look_at_image`, `transcribe_audio` bornés à l’espace et aux dossiers | `agent_folders.rs` | Tout chemin |
| Un délégué ne délègue pas, ne pose pas de question, n’a pas d’activité | `delegation.rs`, `agent_tools.rs` | Mêmes outils que sa coordinatrice |
| Un passage ou une fiche ne choisit ni harnais, ni modèle, ni module, ni agent | `delegation.rs` (`Perimeter::check`) | Au choix. Un mode au-dessus du sien est ramené au sien |
| Un worker hors d’une conversation marquée, refusé | `delegation.rs` | Il part ; la réponse conseille un sous-agent natif |
| 50 tâches par lot, 50 appels par script, étapes d’une automatisation | `delegation.rs`, `code_mode.rs`, `automations.rs` | Aucun plafond |
| Agent d’automatisation : 120 minutes au plus | `automations.rs` | 24 h : une durée, pas un droit |
| 20 messages en 10 minutes par paire d’agents | `agent_roster.rs`, `agent_missions.rs` | Un `hint` ; le message part |
| Alfred ne questionne pas, un agent n’écrit pas à Alfred, seul Alfred décide d’une mission | `agent_roster.rs`, `agent_missions.rs` | Ouvert à tous |
| Un agent n’écrit que ses règles ; seul Alfred corrige l’aiguilleur et ses exemples | `agent_rules.rs`, `learned/` | Ouvert à tous |
| Revue : seulement corriger son automatisation, avec une raison | `agent_tools.rs`, `automations/supervision.rs` | Tous les outils ; sans raison aussi |
| Automatisation de l’utilisateur non supprimable par un agent ; Builder non responsable | `automations.rs` | Permis ; le Journal garde le contenu supprimé |
| Script proche d’un script gardé, refusé ; `--save` refusé à un agent sans la case | `kept_scripts.rs`, `code_mode.rs` | Gardé, avec un `hint` |
| 5 questions par conversation, 20 en tout ; 20 attentes d’événement ; 8 activités dans la pastille | `pill/`, `watches.rs` | Aucun plafond ; la 9ᵉ activité remplace la plus ancienne |
| Écriture d’un script dans un passage : carte que personne ne voit | `code_mode.rs` | Elle part |
| Module non secret au modèle propre, fermé aux autres modèles | `ai_secret.rs` | Ouvert |

### Réseau de Claude Code en « Seulement dans son dossier »

Un agent, Alfred compris, a tout le réseau, comme avec Codex et OpenCode. Avant, ses commandes ne joignaient que le cœur
d’Alfred. Le bac à sable reste : essai réel du 2026-12-22 avec Claude Code 2.1.355 sur Mac, un site public et le cœur local
répondent, l’écriture hors des dossiers et dans un dossier en lecture seule échoue (« Operation not permitted »). La valeur
`"*"` d’`allowedDomains` n’est pas décrite dans la documentation de Claude Code : l’essai seul le montre. Une page ne joint
toujours que le cœur. Décision de l’orchestrateur, dans un commit à part, facile à annuler.

## Encore là

**Permis par la règle.** Bac à sable et modes des harnais, dossiers en lecture seule de la fiche compris ; cartes d’« Accord à chaque
action » ; carte de `request_folder` ; case « Accès au micro » pour le micro ; erreurs techniques (60 s par script, fichier absent, essai d’un
script gardé en échec).

**Protègent autre chose que l’autonomie d’un agent.** Gardés, avec une recommandation :

| Protection | Où | Recommandation |
| --- | --- | --- |
| Module marqué secret fermé à un modèle public | `ai_secret.rs` | Garder : les données partiraient chez un fournisseur |
| `app` (AP-172) n’offre aucune commande qui rend la valeur d’un secret (coffre, adresses d’automatisation et de webhook, jetons), ni la levée d’un module secret ; ses réponses sont relues | `agent_app.rs` | Garder : un secret lu par un modèle est perdu |
| Coffre, secrets hors du texte, jetons du pont local | `secret_refs.rs`, coffre | Garder : un secret lu par un modèle est perdu |
| Clé d’un skill : elle ne part que dans une commande de ce skill lancée par Alfred en Code Mode, jamais dans `api.run`, le terminal du harnais, un compte ou un autre skill (AP-132) | `skill_keys.rs`, `code_mode_skills.rs` | Garder : demande d’Alexandre du 2026-12-24. Le skill, lui, tourne sans clé comme avant |
| Page tenue à son module, tables d’un module, accès d’un module à une ressource | `agent_tools.rs`, `space_db.rs`, `permissions.rs` | Garder : une page peut venir d’un marketplace |
| Builder et construction liés au profil créateur | `creator_access.rs` | Garder : demande d’Alexandre du 2026-12-17 |
| Module installé en lecture seule jusqu’à `edit_module` | `agent_tools.rs` | Garder : un appel suffit, et la mise à jour sait quoi garder |
| Racine d’un disque du poste, dossier personnel et données d’Alfred non accordables à une fiche | `folders.rs` | Garder : contient le coffre et la base |
| 32 sessions, 32 dossiers par fiche, longueur des textes de la pastille et de `say` | `agents/`, `pill/` | Garder : limites de la machine et de l’écran |

## Retiré le 2026-12-23 : lecteur réseau (AP-123)

Sous Windows, Alfred refusait tout dossier d’un lecteur réseau, à tous les agents et dans tous les modes. La raison écrite était
le bac à sable, mais la plupart des modes n’en ont pas sous Windows. C’était donc une prudence, contraire à la règle : le
refus est levé dans la fiche, par `request_folder` et par `propose_agent`. La racine d’un partage se donne aussi.

Ce qui reste est une limite des bacs à sable, dans deux modes : voir AP-123 dans `agents-et-pastille.md`. Alfred n’y refuse rien.

## Retiré le 2026-12-23 : dossier d’un autre utilisateur (AP-128)

Sur Mac et Linux, Alfred refusait un dossier qui appartient à un autre utilisateur, et un dossier qu’il ne pouvait pas lire. Les
droits du système suffisent : ils valent pour Alfred, donc pour ses agents. Le dossier se donne, et sa ligne dit ce que le
système refuse. Sous Windows, il n’arrête plus l’ouverture d’OpenCode en « Seulement dans son dossier ».

## Demandé le 2026-12-26 : une automatisation lance un script, jamais un agent (A-36)

Alexandre : « Je n’ai pas envie qu’une automatisation lance un agent sur une tâche, je préfère qu’elle lance
obligatoirement un script. […] Il faut qu’il y ait un cas avéré. » C’est une exception à « zéro garde-fou », demandée par
lui. À l’enregistrement, Alfred refuse l’action `agent`, l’étape `agent` et une première étape `ai.decide` ou
`ai.oneShot`, avec la forme à écrire. Les anciennes automatisations se lisent mais ne partent plus. Elle vise la forme de
l’automatisation, jamais un droit : le script lance l’agent qu’il veut, quand il veut.

## Rythme demandé : automatisation « En continu » (A-35)

Alexandre a demandé le 2026-12-24 qu’une écoute ne tourne pas à vide. Alfred laisse 1 s au moins entre deux départs et espace
les essais d’une action en panne ou qui n’attend rien (60 s au plus). C’est un rythme : l’action part toujours, et rien
n’est refusé, ni à un agent, ni à un script. Un agent placé « En continu » marche ; la réponse porte seulement un conseil.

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
