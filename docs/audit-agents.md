# Audit des agents d’Alfred

Audit du 2026-12-21, sur le commit `a23b930`, en lecture seule. Les corrections faites ensuite sont dans la dernière
section. Les numéros de ligne sont ceux de `a23b930`.

Trois niveaux de certitude :

- **Prouvé** : lu dans le code, du départ à l’arrivée.
- **Déduit** : conséquence logique du code, non exécutée.
- **Non vérifiable ici** : demande un vrai Codex, un vrai `olk`, ou un Windows réel.

## 1. Modèle visé

| Rôle | Ce qu’il fait | Ce qui le borne |
| --- | --- | --- |
| Alfred | Il orchestre : agent capable, sinon petite tâche lui-même, sinon worker. Il propose un agent si le besoin revient. | Il ne lance pas le skill d’un agent mandaté. Il ne construit pas. |
| Agent | Tout ce que ses skills et ses accès permettent, aussi en automatisation. | Les limites posées par l’utilisateur dans sa fiche. |
| Worker, délégué | Les droits de celui qui le lance. | Il ne parle à aucun agent, il ne délègue pas. |

## 2. Matrice réelle des droits (`a23b930`)

Sources : `agents/session.rs`, `agents/claude.rs`, `agents/codex/mod.rs`, `agents/opencode/mod.rs`,
`agents/opencode/enclosure.rs`, `agent_skill_fence.rs`, `harness_commands.rs`, `agent_capabilities.rs`,
`agents/delegation.rs`, `automations.rs`.

### Autonomie que reçoit chaque rôle (prouvé)

| Rôle | Autonomie | Origine | Écart |
| --- | --- | --- | --- |
| Alfred | `ask` | `DEFAULTS`, `store.ts:97` | aucun |
| Agent sans le droit `espace` | `ask` | `agent_roster.rs:1183` | aucun |
| Agent **avec** le droit `espace` (défaut d’AP-44) | `workspace` | `threadActions.ts:36`, `agent_roster.rs:1183` | **un droit en plus enferme l’agent** |
| Délégué d’un agent | `workspace` | `capped_autonomy`, `delegation.rs` | **plus limité que son agent** |
| Worker d’Alfred | `workspace`, sauf Autonomie totale | `widest_mode`, `delegation.rs:309` | **plus limité qu’Alfred** |
| Passage d’automatisation | `workspace`, imposé | `agentRuns.ts:269`, `automations.rs:1920` | **plus limité que l’agent dans son fil** |

### Ce que chaque autonomie permet

| | Claude Code | Codex macOS | Codex Windows | OpenCode |
| --- | --- | --- | --- | --- |
| **`ask`** : réseau | oui | non, puis carte | oui | oui |
| **`ask`** : shell | carte | dans le bac à sable, sinon carte | libre | libre |
| **`ask`** : écrire hors du dossier | carte | carte | libre | carte |
| **`workspace`** : réseau | `alfred` seulement | `alfred` seulement | `alfred` seulement | oui |
| **`workspace`** : shell | dans le bac à sable | dans le bac à sable, sortie refusée d’office | idem | libre, dossier extérieur refusé |
| **`workspace`** : écrire hors du dossier | refusé | refusé | refusé | refusé |
| **`auto`** | tout | tout | tout | tout |
| **`strict`** | carte à chaque action | carte, lecture seule | lecture seule sans carte | carte à chaque action |

Prouvé pour les réglages envoyés aux harnais. Leur effet réel est non vérifiable ici pour Codex et OpenCode.

### Ce qui dépend du rôle

| Capacité | Alfred | Agent | Délégué, worker | Automatisation |
| --- | --- | --- | --- | --- |
| Script et commande de skill | ouverts par AP-67 | ceux de sa fiche, hors bac à sable | comme son agent | comme son agent |
| Commande enchaînée, sortie vers un fichier, script écrit par l’agent | selon `ask` | bloqué en `workspace` | **bloqué** | **bloqué** |
| Commande `alfred` | tout, sauf construire et 8 outils de travail (AP-45) | capacités de sa fiche | capacités, sans parler ni créer | fonctions, mémoire en lecture, `notify`, `ask_user` |
| Lire hors du dossier | oui | shell : oui ; outils du cœur : ses dossiers (AP-16) | comme son agent | comme son agent |
| Envoi par une fonction | carte, sauf Autonomie totale | carte, sauf droit `exterieur` | comme son agent, sans carte possible | comme son agent, sans carte possible |
| Envoi par la CLI d’un skill (`olk send`) | consigne seulement | consigne seulement | consigne seulement | consigne seulement |
| Mémoire commune | lit et note | lit et note à la demande | lit | lit |
| Carnet | le sien | le sien | lit celui de l’agent | lit celui de l’agent |

Particularités prouvées :

- Un agent à fiche sous **OpenCode** tourne dans un bac à sable dans tous les modes, même `auto` (`enclosure.rs`).
  Alfred n’en a pas. Sous Windows, ce bac à sable ne lit pas le profil de l’utilisateur. Un `olk` qui y range ses
  identifiants devrait échouer (déduit ; non vérifiable ici).
- L’accord avant un envoi est tenu par le cœur pour une **fonction**. Pour la CLI d’un skill, seule la consigne le
  tient. C’est une limite connue, pas une régression.

## 3. Défauts et restes historiques

Gravité : **grave** (la demande échoue ou un droit est mal donné), **moyen** (mauvais choix, travail perdu),
**faible** (texte ou nom trompeur).

| N° | Constat | Où | Certitude | Effet | Gravité |
| --- | --- | --- | --- | --- | --- |
| 1 | Le droit `espace` devient `workspace` : il enferme l’agent. Héritage du temps où `workspace` voulait dire « sans carte ». | `agent_roster.rs:1183`, `threadActions.ts:36`, `Composer.tsx:185`, `AgentDetails.tsx:124` | prouvé | Mails échoue là où Alfred réussit. | grave |
| 2 | Délégués, workers et passages en `workspace`. | `delegation.rs:273-315`, `agentRuns.ts:269` | prouvé | Une automatisation ne peut pas faire ce que l’agent fait dans son fil. | grave |
| 3 | Dès qu’un message d’agent arrive chez Alfred, son **fil principal** est inscrit comme « conversation d’échanges ». `asked_by_user` rend alors faux pour toujours. | `lateral.ts:60`, `agent_roster.rs:957`, `:1603` | prouvé | Après une seule demande de mission, « crée-moi un agent » n’est plus jamais une demande de l’utilisateur : carte à chaque fois, automatisation à valider. | grave |
| 4 | À l’inverse, un tour lancé par le **compte rendu** d’un worker compte comme une demande de l’utilisateur. | `asked_by_user`, `agent_roster.rs:954` | prouvé | Un mail piégé, résumé par un worker, peut mener à un agent actif avec tous les droits, sans accord. | grave |
| 5 | Étendre un agent existant dans cette conversation active aussitôt de **nouveaux skills et droits**. | `propose_or_create`, `agent_roster.rs:999` | prouvé | Contraire à « aucun nouveau droit sans accord ». | grave |
| 6 | La charte demande de garder ses scripts dans `scripts/<nom>.ts`. Le carnet refuse tout ce qui n’est pas `.md`, et ne les liste pas. | `shared_lines:1254`, `note_path:1338`, `notes_of:1347` | prouvé | AP-59 n’a jamais pu marcher par `notebook_write`. | grave |
| 7 | Alfred choisit sur le nom et la mission. Ce que les skills savent faire n’est ni dans ses consignes, ni dans `alfred agents`, ni dans le refus. | `delegationLines`, `store.ts:432` ; `list_for_agent:1787` ; `refuses_hands_on:1685` | prouvé | « Lis mon calendrier » part à un worker, ou crée un doublon, alors que `olk` de Mails le couvre. | moyen |
| 8 | Aucun outil pour élargir ou renommer une fiche sans toucher aux droits. Aucune annulation. | `agent_roster.rs:1725` | prouvé | Pas de renommage proactif possible. | moyen |
| 9 | `alfred agents` ne montre que les automatisations de `triggers`. Celles dont l’agent est `owner`, ou qu’une étape lui confie, n’y sont pas. | `agent_roster.rs:1790` | prouvé | Alfred recrée une automatisation qui existe. | moyen |
| 10 | Table `_alfred_agent_exchanges` et commande `roster.lateral.attach` : elles ne servent plus qu’à causer le défaut 3. AP-15 a remplacé les conversations d’échanges par le fil unique. | `agent_roster.rs:1428`, `:1573`, `:1603` ; `lateral.ts:60` | prouvé | Code mort nuisible. | moyen |
| 11 | Une lecture en panne de la base rend « Alfred » comme agent d’une conversation. | `agent_of`, `agent_roster.rs:411` | déduit | Une panne pourrait lever une clôture. Jamais vu. | moyen |
| 12 | Le refus de construire envoie l’agent « à Alfred ou à Builder ». Alfred ne construit plus (AP-35). | `agent_roster.rs:1630` | prouvé | L’agent demande au mauvais endroit. | faible |
| 13 | Commentaires « Builder et Alfred construisent », « l’utilisateur la marque » (coordinatrice), « conversation d’échanges ». | `agent_roster.rs:1623`, `:1542` ; `delegation.rs:3` | prouvé | Trompe le lecteur du code. | faible |
| 14 | `page_skills_only` sert aussi aux agents à fiche. | `session.rs` et les trois pilotes | prouvé | Nom trompeur. Comportement juste. | faible |
| 15 | Commentaire de `policy` posé sur `page_policy` ; commentaire « None sous Windows » périmé. | `codex/mod.rs:85`, `opencode/mod.rs:594` | prouvé | Trompe le lecteur du code. | faible |
| 16 | Les décisions remplacées restent écrites comme actives : AP-8 (conversations d’échanges), AP-20, AP-43, AP-45, A-3, A-10, A-14, A-15. | `docs/agents-et-pastille.md`, `docs/automatisations.md` | prouvé | Une session suivante peut les remettre. | faible |

(`refuses_team`, `asked_by_user` : retirés par AP-93 le 2026-12-22.) Vérifié et **vivant**, donc à garder : `refuses_tool`, `refuses_build`, `widest_mode`,
`capped_autonomy`, `outside_permission`, `listens_freely`, `agent_missions.rs`, `agent_traces.rs`,
`agent_sessions.rs`. Le marquage à la main d’une coordinatrice (`AgentPage.tsx:182`) fait double emploi, car toute
conversation peut déléguer. C’est un élément visible : il reste.

## 4. Parcours suivis de bout en bout

Lus dans le code. Aucun n’a été joué avec un vrai harnais.

| Parcours | Ce qui se passe à `a23b930` | Verdict |
| --- | --- | --- |
| « Lis mes 10 derniers mails » | Alfred lit la liste des agents dans ses consignes, puis `send_to_agent --agent mails`. La mission va dans le fil de Mails. Le compte rendu revient chez Alfred. Mails est en `workspace` : une commande `olk` simple passe (AP-67), une commande enchaînée ou un fichier de sortie est refusé. | Partiel (1) |
| « Lis mon calendrier », seul agent Mails | La mission de Mails parle de mails. Rien ne dit que `olk` lit aussi le calendrier. Alfred lance un worker, qui n’est pas l’agent mandaté. | Écart (7, 8) |
| Tâche sans agent | Alfred lance toujours un worker, même pour une lecture d’une seconde. Le worker est en `workspace`. | Écart (2) |
| Besoin récurrent sans agent | La consigne demande de proposer un agent avec le résultat. Après accord, `propose_agent` l’active. Si un agent a déjà écrit à Alfred, une carte revient. | Écart (3) |
| Automatisation de Mails avec `olk` | `run_agent` ouvre une conversation neuve, liée à Mails, en `workspace`. Personne ne répond aux cartes. Une sortie du bac à sable est refusée d’office. | Écart (2) |
| Stop | `cancel` arrête le tour affiché. Les missions confiées et leurs délégués continuent. Un passage s’arrête depuis le fil de son agent (AP-66). | Écart |
| Panne | Un agent qui échoue le déclare. Le passage est noté en échec, montré une fois, sans voix (AP-63, AP-65). Un refus du bac à sable reste sans raison lisible. | Partiel |

## 5. Corrections faites

Vérifiées par les tests du cœur et de l’interface. Les numéros AP renvoient à `docs/agents-et-pastille.md`.

| Écart | Correction | Décision |
| --- | --- | --- |
| 1, 2 | Un agent, ses délégués et ses passages prennent le mode d’Alfred. | AP-68 |
| Stop | « Arrêter » coupe missions, workers et leurs suites. | AP-80, AP-81 |
| Skill d’un agent | Refusé à Alfred et à ses workers. Petite tâche permise à Alfred. | AP-82 |
| 3, 4 | La demande se juge au tour en cours, plus à la conversation. | AP-83 |
| 5 | Un nouveau droit demande les mots de l’utilisateur, sinon une carte. | AP-83 |
| 6 | Le carnet garde `scripts/<nom>.ts`. | AP-84 |
| 7, 9 | Alfred voit ce que les skills savent faire, et toutes les automatisations d’un agent. | AP-85 |
| 8 | `widen_agent` élargit, renomme et annule, sans toucher aux droits. Doublon refusé. | AP-85 |
| 10 | Conversations d’échanges et `roster.lateral.attach` retirées. | AP-83 |
| 11 | Un agent illisible n’est plus pris pour Alfred. | AP-83 |
| 12, 13, 15 | Refus et commentaires corrigés. | — |
| 14 | `page_skills_only` devient `given_skills_only`. | — |
| 16 | Décisions remplacées marquées, résumé en tête. | — |
| Mail piégé, envoi par la CLI d’un skill | Une instruction lue dehors est refusée, sans carte. | AP-86 |
| Worker en conversation à part | Le worker est un sous-agent natif ; son résultat tardif remonte, « Arrêter » le coupe. | AP-87 |

## 6. Matrice des droits après correction

*Modifiée par AP-93 (2026-12-22) : création, droits et outils des délégués et des passages. Inventaire à jour : `docs/garde-fous.md`.*

`oui` : sans carte. `mode` : comme le mode d’Alfred (section 2, « Ce que chaque autonomie permet »), sauf limite posée par
l’utilisateur sur le fil.

| | Alfred | Agent | Délégué, worker | Automatisation |
| --- | --- | --- | --- | --- |
| Réseau, shell, fichiers | mode | mode | mode de celui qui le lance | mode ; le cœur répond aux demandes d’accord |
| Script et CLI d’un skill | skills qui ne sont à aucun agent | skills de sa fiche | agent : comme lui ; worker : comme Alfred | skills de sa fiche |
| Commande `alfred` | tout, sauf construire ; six appels de travail par message | capacités de sa fiche | capacités, sans parler ni créer | fonctions, mémoire en lecture, `notify`, `ask_user` |
| Élargir ou renommer un agent | oui, pendant une demande de l’utilisateur | non | non | non |
| Donner un droit à un agent | mots de l’utilisateur, sinon carte | non | non | non |
| Envoi par une fonction | carte, sauf Autonomie totale | carte, sauf droit `exterieur` | comme son agent, sans carte possible | comme son agent |
| Envoi par la CLI d’un skill, après une lecture | si l’ordre le demande, sinon refusé | pareil | pareil, selon la mission | pareil, selon l’automatisation |
| Suivre une instruction lue dehors | jamais | jamais | jamais | jamais |
| Mémoire commune | lit et note | lit et note à la demande | lit | lit |
| Carnet, scripts compris | le sien | le sien | lit celui de l’agent | lit celui de l’agent |

Un worker est un sous-agent natif du harnais : il a les droits et les refus de sa conversation, et s’arrête avec elle
(AP-87). La colonne « Délégué » ne vaut plus que pour une page, une conversation marquée, un passage ou un module à son
modèle.

Différences entre harnais qui restent :

- **Codex, macOS** : hors accès complet, un bac à sable avec réseau (AP-96) ; en sortir demande un accord.
- **Codex, Windows** : accès complet en « Ne jamais demander » et « Demander ». Les deux autres modes ont
  un bac à sable (AP-96).
- **Codex, partout** : un skill non coché est désactivé et absent de sa liste, mais ses fichiers restent lisibles (AP-102).
- **OpenCode, Windows** : sans mode limité, seules les règles de session bornent ses outils.

Reste ouvert :

- Worker = sous-agent natif (AP-87) : les pages `coordinator`, « Répartir le travail », la limite par passage et le travail
  sur un module à son modèle gardent `delegate` en attendant la réponse d’Alexandre.
- Le destinataire et le texte d’un envoi demandé (`olk send`) ne sont retenus que par la règle (AP-86).
- Une instruction reformulée par le modèle en une commande ordinaire n’est pas vue par le cœur (AP-86).
- Une automatisation ne s’arrête pas encore depuis le panneau de droite d’un agent : il faut d’abord une maquette.
- Non vérifié : vrai Codex avec un vrai modèle, vrai `olk`, Windows réel.
