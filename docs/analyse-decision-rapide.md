# Décision rapide avant l’agent d’Alfred

Analyse du 2026-12-21. Aucun code n’est changé. Le code cité est celui de `main` à `20c2aef`. Suite du 2026-12-22 :
Alexandre a choisi Laya 0.5 appris, porté en Rust (§ 7 ; réalisé en AP-91, `docs/agents-et-pastille.md`).

## Le besoin

Quand Alexandre parle à Alfred (pastille, voix ou clavier), Alfred lance un tour complet de son agent. Il réfléchit,
regarde les agents, puis confie. C’est lent. Alexandre propose une étape de décision rapide **avant** l’agent, pour
trois cas :

1. **Routage direct.** « Lis-moi mes derniers mails » part tout de suite à l’agent Mails, sans tour d’Alfred.
2. **Action d’affichage.** Des mails sont montrés au centre (AP-90). « Affiche le suivant », « affiche le dernier mail
   de Boris » agissent tout de suite sur ce qui est montré.
3. **Le reste.** Une petite tâche d’Alfred, ou un cas ambigu, va à l’agent d’Alfred, comme aujourd’hui.

## Réponse courte

Oui, l’idée a un sens. Le gain est réel : un routage direct retire un tour complet d’Alfred, et souvent un second tour
après le compte rendu. Mais **Laya ne sait pas router** : 46 % de bonnes réponses, et aucun seuil de confiance ne le
rend sûr. Les actions d’affichage se traitent déjà par des règles, sans IA ; il faut seulement les étendre.

La voie qui marche : un **aiguilleur local** = Qwen3-VL-4B, le modèle qu’Alfred télécharge déjà pour lire les images,
calculé par le llama.cpp déjà embarqué (`crates/llamavl-sys`). Mesuré : 87 % de bonnes réponses, **80 ms** par demande,
gratuit, sans réseau. C’est aussi juste que Haiku (87 %, 0,55 s, distant). Pour la précision, l’aiguilleur route
seulement quand Qwen et bge-m3 sont d’accord : 32 demandes sur 54 routées, 2 erreurs. Sinon, la demande suit le chemin
d’aujourd’hui (agent d’Alfred).

Avant de construire l’aiguilleur, trois gains simples sont à prendre, sans nouveau modèle (§ 6, étape 1).

## 1. Le chemin d’aujourd’hui

### Les étapes

| # | Étape | Code | Temps |
| --- | --- | --- | --- |
| 1 | Appui sur le raccourci ; geste lu (maintenu > 350 ms) | `pill/mod.rs:1120` `on_shortcut`, `pill/shortcut.rs:29` | négligeable |
| 2 | Micro libéré par une conversation vocale ou une réunion | `pill/mod.rs:1198` `wait_until_free` | 0 à 2 s (`FREE_AFTER`) |
| 3 | Fin de dictée : **tout l’audio** est transcrit d’un coup (Parakeet, processus `stt_worker`) | `pill/mod.rs:1264`, `voice/engine.rs:215` | non mesuré ; 300 ms dans le scénario simulé d’AP-12 |
| 4 | Aiguillage de la pastille : modification en cours, contenu montré (règles), question affichée (règles), **sinon le fil d’Alfred** | `Pill::route`, `pill/mod.rs:499` | négligeable |
| 5 | Le cœur demande à l’interface (`ask_ui("pill:agent")`) et attend la fin du tour | `pill/mod.rs:1533`, `:1610` | — |
| 6 | **Attente fixe** avant la prise en charge, si Alfred est au repos | `letOwnerClaimFirst`, `automations/agentRuns.ts:319`, appelé par `pill/agentBridge.ts:129` | **1 500 ms** |
| 7 | Ouverture ou reprise du harnais, photo git de l’espace, porte de vérification, en parallèle | `startTurn`, `features/agent/store.ts:1782` | photo plafonnée à 5 s ; session : « plusieurs secondes » si elle est neuve (fermée après 10 min de repos) |
| 8 | Tour du modèle d’Alfred : consignes longues (avec la liste des agents), réflexion, outils `alfred …` (un processus CLI et un aller-retour HTTP local chacun) | `sessionInstructions`, `store.ts:1478` ; `delegationLines`, `:444` | non mesuré |
| 9 | Délégation : `send_to_agent` inscrit la tâche ; le fil de l’agent ouvre **sa propre session** et un tour complet (étapes 7 et 8) | `agent_roster.rs:1968`, `agent/delegation.ts:564` | non mesuré |
| 10 | Le tour d’Alfred finit ; il « ne fait que confier » : la pastille ne dit rien | `activities::only_entrusts`, `pill/activities.rs:818` | — |
| 11 | Compte rendu de l’agent → message dans le fil d’Alfred → **second tour d’Alfred** pour le dire | `notifyCoordinator`, `delegation.ts:145` | non mesuré |
| 12 | Voix : seulement **à la fin du tour** ; attente du son des autres (+500 ms au plus) ; calcul de la 1re phrase par Qwen | `speak_reply`, `pill/mod.rs:1388` ; `reply.rs:428` ; `elsewhere.rs:43` | non mesuré |

### Où part le temps

Pour « lis-moi mes derniers mails », le premier mot arrive après : l’attente fixe (1,5 s) + le tour d’Alfred + le tour
complet de l’agent Mails + un second tour d’Alfred + la voix. Trois tours de modèle en série pour une demande qui n’en
demande qu’un.

- **Mesuré ou lu dans le code :** l’attente fixe de 1,5 s ; la voix gardée jusqu’à la fin du tour ; le second tour
  d’Alfred après chaque délégation.
- **Non mesuré :** la durée d’un tour d’Alfred et d’un tour d’agent avec le vrai harnais. Rien ne chronomètre la
  pastille de bout en bout. `timeStep` (`store.ts:2618`) mesure seulement l’envoi (session, photo, porte, envoi). Je n’ai
  pas lancé Alfred sur le Mac (règle : il travaille ailleurs). Ordre de grandeur estimé, à confirmer par la mesure :
  quelques secondes par tour, donc 10 s ou plus pour une demande confiée.
- **Le choix de l’agent est déjà fait par le modèle d’Alfred**, en lisant la liste « nom : mission, skills » (AP-85).
  Aucun embedding, aucun mot-clé, aucun Laya. La seule exception : la réponse à une question `ask_user` d’un agent part
  directement dans le fil de cet agent (`other_leader`, `pill/mod.rs:967`).

## 2. Laya peut-il router ?

### Méthode

- **Fiches.** L’espace `~/Workspace/Alfred-space` n’a **aucune fiche d’agent** (pas de dossier `agents/`). J’ai donc
  écrit sept fiches réalistes à partir de ses modules et skills : Mails (gog, draft-alexandre-emails), Agenda (gog,
  messagerie), Tickets (atls, projets), Code et CI (glab, gh, jk, hurl), Famille (familink, merlin, imessage), Maison
  (mqttx-cli, sweet-home-3d), Documents (pdf, notes Apple, Obsidian). Plus « Alfred » pour le reste.
- **Jeu d’essai.** 66 demandes en français : 44 pour un agent, 10 pour Alfred (petite tâche, floue, plusieurs agents,
  création d’agent), 12 actions d’affichage (annexe A).
- **Banc.** Un test Rust temporaire, ajouté le temps de la mesure puis retiré, appelle `Laya::decide` et
  `Laya::load_ggml` de `decisions.rs`, sur le modèle déjà téléchargé. Mac (Apple Silicon), sans lancer Alfred.
- **Formes de question essayées :**
  - A : la demande comme texte ; 8 choix « nom — mission » (en français et en anglais) ;
  - B : les fiches complètes dans le texte ; 8 choix réduits au nom ;
  - C : un oui/non par agent (« cette demande relève-t-elle de l’agent X : mission ? »), le plus probable gagne ;
  - D : oui/non « la demande porte-t-elle seulement sur ce qui est affiché ? », avec l’écran décrit ;
  - E : choix de l’action d’affichage (suivant, précédent, premier, dernier, ouvrir un élément, fermer, autre).

### Précision

| Forme | Bonnes réponses |
| --- | --- |
| A, français | 25 / 54 (46 %) |
| A, anglais | 25 / 54 (46 %) |
| B, fiches dans le texte | 12 / 54 (22 %) |
| C, un oui/non par agent | 17 / 44 demandes d’agent (39 %) |

Laya tire vers « Mails » : 15 demandes sur 54 y vont, dont 8 à tort (agenda, famille, maison, Alfred).

### Seuil de confiance

Sous le seuil, la demande retombe sur l’agent d’Alfred. Forme A :

| Seuil | Routées | Dont fausses | Vers Alfred |
| --- | --- | --- | --- |
| 0,5 | 33 | 17 | 21 |
| 0,7 | 25 | 11 | 29 |
| 0,8 | 18 | 7 | 36 |

Même à 0,8, 7 demandes routées sur 18 vont au mauvais agent (39 %). **Aucun seuil n’est sûr.** La confiance de Laya ne
dit pas s’il a raison.

### Temps par décision

| Moteur | Chargement | 1re décision | Décision (forme A) |
| --- | --- | --- | --- |
| candle, Metal (chemin d’Alfred sur Mac) | 1,25 s | **7,0 s** (programmes de la carte) | 33 ms (B : 63 ms ; C : 98 ms ; D : 18 ms) |
| ggml, Metal | 1,1 s | 28 ms | 16 ms |
| ggml, processeur (repli Windows sans carte) | 1,0 s | 38 ms | 236 ms |
| candle, processeur (dernier repli) | 0,9 s | 165 ms | 1 006 ms |

Laya est rapide une fois chaud. Le problème est sa justesse, pas son temps.

### Pourquoi

Laya est un modèle de décision fermée sur un texte (classer un mail, noter une urgence). Il n’a pas été entraîné à
apparier une consigne à des descriptions de métiers. Ses options sont aussi courtes par construction : la question et
toutes les options tiennent dans 192 jetons (`head_max_len`), soit environ 20 jetons par agent avec 8 choix. Une fiche
n’y tient pas.

### Comparaison : la recherche par le sens (bge-m3)

Même jeu, même banc, avec le modèle de la recherche par le sens déjà dans Alfred (`module_semantic.rs`, 2,3 Go,
facultatif). La demande est comparée à chaque fiche (« nom : mission. Skills : … »).

- Agent le plus proche : 30 / 44 demandes d’agent (68 %).
- Avec une marge entre les deux premiers ≥ 0,04 : 24 routées, 2 fausses, 8 demandes d’Alfred sur 10 retombent bien.
- Avec une marge ≥ 0,06 : 15 routées (28 %), **0 fausse**, 10 demandes d’Alfred sur 10 retombent bien.
- Temps : 5 ms par demande (ggml, Metal), 37 ms (processeur) ; chargement 1,4 s.
- Des exemples (les autres demandes du jeu, « un de moins ») n’aident pas : 26 / 54 au mieux. Le jeu est trop petit.

bge-m3 est sûr seulement sur une petite part des demandes. Seul, c’est un raccourci, pas un aiguilleur. Il sert de
contrôle à Qwen (ci-dessous).

### Un petit modèle de langue local : Qwen3-VL-4B

Ajouté après une première lecture d’Alexandre. Le modèle est déjà sur le Mac : Alfred le télécharge pour la
compréhension des images (Réglages › Général, Q4_K_M, 2,5 Go). Alfred le calcule déjà par llama.cpp, dans un processus
à part (`vision.rs`, `--vision-worker`, Metal, Vulkan ou processeur).

- **Banc.** `llama-server` (Homebrew) sur la carte du Mac, texte seul. Le prompt système donne les 7 fiches et
  « alfred ». Une grammaire force la réponse : un identifiant de la liste, rien d’autre. Le prompt système reste en
  cache : seule la demande est calculée.
- **Justesse : 47 / 54 (87 %)**, comme Haiku.
- **Temps : 80 ms** médian, 126 ms au plus, sur Metal. Non mesuré sous Windows.
- **Ses erreurs :** il pousse vers Agenda. 4 demandes d’Alfred y vont (« prépare ma semaine », « fais le point sur ma
  journée », « rappelle-moi de sortir les poubelles », la demande Boris + ticket). Plus 2 mails pris pour de l’agenda,
  et « publie ON sur le topic » donné à Code.
- **Confiance** (probabilité du premier jeton) : à ≥ 0,95, 37 routées, 4 fausses. Mieux que Laya, pas assez seule.
- **Qwen et bge-m3 d’accord** (même agent) : **32 routées sur 54, 2 fausses** (« qui m’a écrit pendant la réunion » →
  Agenda ; « prépare ma semaine » → Agenda). 9 demandes d’Alfred sur 10 restent chez Alfred. Coût : 80 + 5 ms.
- **Gemma 4 26B** (aussi sur le Mac, 17 Go) : réponses invalides avec `llama-server` (format de sortie), donc non
  retenu. Trop lourd de toute façon pour un PC de bureau.

### Modèles spécialisés dans la décision ou le routage (ajout du 2026-12-22)

Alexandre a demandé des modèles faits pour décider, pas des généralistes. Mesurés sur les mêmes 54 demandes, sur le
Mac (Metal ou MPS), dans un environnement Python jetable, effacé ensuite.

| Modèle | Principe | Juste | Alfred gardés | Temps |
| --- | --- | --- | --- | --- |
| **Laya 0.5 (vega-U), lecteur Qwen3.5-0.8B, après apprentissage** sur 72 autres exemples | lecteur Qwen figé + moteur de décision de 14,3 M ; apprend des réponses confirmées | **45 / 54 (83 %)** ; agents 37 / 44 | 8 / 10 | 69 ms |
| Laya 0.5, même lecteur, sans apprentissage | idem | 14 / 54 ; mais 51 demandes « à revoir » et les 3 décidées seules sont justes | — | 72 ms |
| Arch-Router-1.5B (Katanemo, base Qwen2.5) | choisit une route décrite, ou « other » | 41 / 54 (76 %) ; agents 37 / 44 ; donne parfois un nom de skill | 4 / 10 | 86 ms |
| bge-reranker-v2-m3 | note chaque paire demande + fiche | agents 39 / 44 (le meilleur classement) ; ne sait pas dire « aucun » | — | 70 ms |
| GLiNER2.5-multi-Decide (Fastino, 287 M) | note une liste d’étiquettes en une passe | 31 / 54 (avec descriptions courtes) ; confiance basse partout | 0 / 10 | 102 ms |
| mDeBERTa-v3 XNLI | classement zéro-shot par inférence | agents 12 / 44 | — | 15 ms |

Lecture :

- **Laya 0.5 appris est le meilleur modèle de décision mesuré** : presque aussi juste que Qwen3-VL-4B guidé par un
  prompt (87 %), deux fois plus petit, et il apprend des corrections. Avec 72 exemples, sa calibration n’a pas encore
  de bande (`band: None`) : il ne décide seul que 7 fois (0 erreur). Il en faut davantage pour qu’il ose plus.
- Ses erreurs restantes : mails pris pour de l’agenda ou de la famille, « pipeline vert » → Maison, « derniers
  commits » → Famille. Une partie viendrait de 9 exemples seulement par agent.
- Il n’existe pas de version Rust : Alfred porte l’ancien Laya (0.4.35, encodeur seul). Laya 0.5 demande de porter
  le lecteur Qwen3.5-0.8B (llama.cpp embarqué) et le moteur vega, ou de garder Python (exclu dans Alfred).
- Non mesurés : Laya 0.5 avec le lecteur Qwen3.5-4B (8 Go), GLiDE (licence Fastino Community, à lire), Totem Router
  8B. Jev est une API en ligne : écarté.

## 3. Les actions d’affichage

### Ce qui existe

- Le contenu montré est `Pill.preview` (`pill/mod.rs:181`), avec les éléments d’une question `ask_user` qui portent
  `show`. Ils sont côte à côte (`together`) ou en pile (`OverlayWindow.tsx`, `PreviewOverlay` et ses `sheets`).
- `Question::browse` (`pill/questions.rs:221`) passe au suivant, au précédent ou à un élément donné, en boucle.
- **Les actions d’affichage passent déjà par des règles, sans tour d’agent** : `interpret_browse`
  (`pill/questions.rs:753`). « Suivant », « précédent » en 3 mots au plus ; « ferme », « c’est bon » ; « montre-moi le
  2 » ; « montre-moi » + des mots tous présents dans le titre d’un élément.
- Tout le reste part comme réponse libre à la conversation qui a posé la question : un tour d’agent.
- Il n’y a pas de carrousel. La liste existe : un `ask_user` avec plusieurs `show`.

### Mesure sur les 12 actions du jeu

| Méthode | Résultat |
| --- | --- |
| Règles d’aujourd’hui (lu dans le code, non exécuté) | 5 / 11 actions reconnues (suivant ×3, précédent, ferme), aucune fausse. Manquées : « le mail d’avant », « le dernier mail de Boris », « ouvre celui de Jenkins », « montre le mail de Sophie » (« mail » et « de » doivent figurer dans le titre), « va au premier », « cache les mails » |
| Laya D (est-ce une action d’affichage ?) | seuil 0,5 : 8 / 12 reconnues, mais 11 demandes d’agent sur 54 prises à tort pour de l’affichage ; seuil 0,7 : 3 / 12 |
| Laya E (quelle action ?) | 8 / 12 ; « affiche le suivant » lu comme « ouvrir », « le mail d’avant » comme « ouvrir » |

### Conclusion

Dépassée le 2026-12-23 pour les phrases libres : voir § 8. Les règles restent la première lecture.

**Des règles, pas Laya.** Les phrases d’affichage sont courtes et fermées. Les règles sont sûres, testables, et
identiques sur macOS et Windows. Laya ajoute de l’erreur sans rien gagner. Les manques se comblent en étendant les
règles :

- ordinaux et bornes : premier, dernier, deuxième… ;
- synonymes : « d’avant », « d’après », « reviens », « ouvre », « celui de », « cache » ;
- mots vides retirés avant de comparer au titre : « mail », « de », « du », « celui » ;
- comparaison au titre **et** à l’expéditeur de l’élément ;
- un nom que rien ne porte à l’écran (« le dernier mail de Boris », pas montré) n’est pas une action d’affichage : il
  va à l’aiguilleur, qui le donne à Mails.

## 4. Les autres options

| Option | Temps | Justesse mesurée | Coût | Parité harnais | macOS / Windows |
| --- | --- | --- | --- | --- | --- |
| **Laya** | 16 à 33 ms (Mac) ; 236 ms (Windows, processeur) ; 1re décision 7 s sur Metal | 46 % ; aucun seuil sûr | nul (647 Mo, facultatif) | indépendant | les deux |
| **bge-m3** | 5 ms (Mac) ; 37 ms (processeur) | 68 % ; 0 faute sur 28 % des demandes (marge ≥ 0,06) | nul (2,3 Go, facultatif) | indépendant | les deux |
| **Petit modèle du harnais, appel à froid** (`claude -p --model haiku`, sans outils ni réglages) | 1,56 s médian, 1,84 s au 95e centile ; dont 0,67 s d’API | **87 %** (47 / 54) | 0,0003 $ par demande | Claude mesuré ; Codex et OpenCode non mesurés | les deux ; démarrage du CLI plus lent sous Windows |
| **Petit modèle du harnais, processus gardé chaud** (`stream-json`) | **0,55 s** médian, 0,57 s au plus | identique (même modèle) | identique | idem | idem |
| **Qwen3-VL-4B local** (déjà téléchargé pour les images) | **80 ms** (Metal) ; Windows non mesuré | **87 %** ; Qwen + bge-m3 d’accord : 2 fautes sur 32 routées | nul (2,5 Go, déjà là si les images sont activées) | indépendant | Mac mesuré ; Windows : Vulkan, ou processeur plus lent |
| **Rien : améliorer le prompt d’Alfred** | un tour d’Alfred reste un tour (modèle principal, consignes longues) | celle d’aujourd’hui | celui d’aujourd’hui | totale | les deux |

Erreurs de Haiku sur 54 :

- 3 retombées sur Alfred (sûres) : « les derniers commits », « une histoire pour les enfants », et « fais le point sur
  ma journée » donné à Agenda (défendable) ;
- 4 mauvais agents : Merlin → Maison, « dis à ma sœur par message » → Mails, « publie ON sur le topic » → Tickets,
  « crée un agent pour mes impôts » → Documents.

Notes :

- **Codex** n’a pas pu être mesuré : sur ce Mac, sa configuration demande `gpt-6.2-sol`, que Codex refuse avec un
  compte ChatGPT. Je n’ai pas changé sa configuration. **OpenCode** n’a pas été mesuré.
- La parité veut le même aiguilleur pour les trois harnais : le petit modèle **du harnais d’Alfred** (Claude : Haiku ;
  Codex : son modèle « mini », effort minimal ; OpenCode : son `small_model`). Si la capacité « Décisions » est réglée
  sur un service (Réglages › Modèles d’IA, `ai_providers.rs`), `ai.decide` sait déjà l’appeler
  (`decide_with_service`, `decisions.rs:871`) : pas de CLI à démarrer.
- Le gain de l’aiguilleur dépend de la durée d’un tour d’Alfred, non mesurée. Il coûte 0,55 s et en retire un tour
  complet, plus le second tour après le compte rendu.

## 5. Risques

### Mauvaise route

- **La voir.** La pastille montre tout de suite à qui part la demande : l’icône et le nom de l’agent (« → Mails »).
  C’est un changement visuel : **maquette d’abord**.
- **La corriger vite.** « Non, c’est pour Agenda », « pas toi, Alfred » (voix ou clavier), pendant que l’agent
  travaille : la tâche de l’agent s’arrête (le même « Arrêter » qu’aujourd’hui) et la demande repart au bon agent, ou à
  Alfred.
- **Apprendre.** Une correction devient un exemple de l’aiguilleur, rangé dans l’espace et lisible. Les exemples
  entrent dans son prompt court.
- **Limiter la casse.** Une mauvaise route ne doit rien faire d’irréversible. Les agents gardent leurs règles d’accord :
  un envoi, une suppression, une action chez un service demandent toujours ce qu’ils demandent aujourd’hui.
- **Retomber par défaut.** Vers Alfred si l’aiguilleur répond « alfred », un identifiant inconnu, un agent non validé
  ou en panne, ou s’il dépasse 1,5 s. Une demande qui nomme deux domaines va à Alfred.

### Visibilité

- La demande entre dans **le fil unique de l’agent** (en file s’il travaille), comme une mission d’aujourd’hui.
- Le fil d’Alfred garde une ligne « Confié à Mails » : rien ne se passe hors de sa vue.
- La réponse de l’agent est dite **de la voix d’Alfred** : Alfred rend compte. Question : faut-il garder un tour
  d’Alfred pour reformuler, ou dire tel quel le `say` de l’agent ? Le second est plus rapide (question 2).

### AP-86 : l’extérieur ne donne jamais d’ordre

- L’aiguilleur ne lit **que** ce qu’Alexandre dit ou tape dans la pastille. Jamais un compte rendu, un message
  d’agent, un mail, une page ou un contenu montré.
- Il n’a aucun outil. Sa seule sortie est un identifiant fermé, vérifié contre la liste des agents. Un texte piégé ne
  peut lui faire faire qu’un mauvais choix d’agent, pas une action.
- Le message routé porte la marque « demande de l’utilisateur » (AP-83, `agent_requests.rs`) : l’agent a les mêmes
  droits que si Alexandre lui avait parlé. Un contenu lu reste une donnée.

## 6. Recommandation et plan

### Recommandation

1. Ne pas utiliser Laya pour router. Il garde son rôle : des décisions fermées sur un contenu, dans les pages.
2. Actions d’affichage : étendre les règles de la pastille.
3. Routage : un aiguilleur local = Qwen3-VL-4B (le modèle des images, par le llama.cpp déjà embarqué), réponse
   forcée par une grammaire, contrôlé par bge-m3. Il route seulement si les deux donnent le même agent ; sinon,
   repli sur Alfred.
4. D’abord mesurer et prendre les gains simples : ils profitent à toutes les demandes, routées ou non.

### Plan par étapes

**Étape 1 : mesurer et prendre les gains simples (sans nouveau modèle).**

- Chronométrer la pastille de bout en bout : appui, texte prêt, route choisie, premier jeton, `say`, premier mot. Les
  temps vont au moniteur de performance. Mesurer avec le vrai harnais, les trois : Claude, Codex, OpenCode.
- Retirer l’attente fixe de 1,5 s pour une demande de la pastille : la pastille n’a pas de propriétaire concurrent
  quand le fil d’Alfred ne tourne nulle part. Gain sûr : 1,5 s sur chaque demande.
- Garder la session du harnais d’Alfred ouverte pendant que la pastille sert (ou l’ouvrir dès l’appui) : aucun
  démarrage de session après 10 min de repos.
- Dire la phrase de `say` dès qu’elle arrive, sans attendre la fin du tour.

**Étape 2 : étendre les règles d’affichage.** Ordinaux, synonymes, mots vides, expéditeur (§ 3). Un test par phrase
du jeu d’essai. Rien de visuel.

**Réalisé avec AP-92 (2026-12-22)** : les 12 phrases d’affichage du jeu d’essai se lisent par des règles
(`interpret_browse`, test `display_phrases_of_the_test_set_are_read_by_rules`), plus les numéros, les bornes et le
titre d’une suite de photos ou de diapositives (`docs/agents-et-pastille.md`, AP-92).

**Étape 3 : l’aiguilleur.**

- Entrée : le texte de la pastille ; les fiches valides (nom, mission, skills et leur description courte) ; les
  exemples corrigés.
- Sortie : un identifiant d’agent ou « alfred ».
- Moteur : Qwen3-VL-4B dans le processus de llama.cpp d’Alfred, gardé chaud tant que la pastille sert, prompt
  système en cache ; bge-m3 en contrôle. Sans ces modèles installés : pas d’aiguilleur, le chemin d’aujourd’hui
  (ou, si Alexandre l’accepte, le petit modèle du harnais : Haiku 0,55 s).
- Repli sur Alfred : « alfred », identifiant inconnu, agent non validé ou en panne, plus de 1,5 s, panne du harnais.
  Une panne se voit une fois (règle des erreurs d’Alfred) ; elle n’est jamais prise pour « aucun agent ».
- La demande part dans le fil de l’agent avec la marque AP-83 ; une ligne « Confié à … » dans le fil d’Alfred.
- Mesure de fin : le jeu d’essai (66 demandes) + un service lent + un harnais injoignable. Donner la précision et les
  temps par harnais, macOS et Windows.

**Étape 4 : correction et retour.** « Non, c’est pour … » ; exemples appris ; la réponse de l’agent dite de la voix
d’Alfred. **Maquette d’abord** (voir ci-dessous).

**Étape 5 : affiner la précision.** Les corrections d’Alexandre deviennent des exemples. Avec quelques centaines
d’exemples, essayer Laya 0.5 appris (83 % avec 72 exemples, 69 ms, s’abstient de lui-même) à la place ou en
contrôle de Qwen ; il faut d’abord le porter en Rust. En attendant : exemples corrigés dans le prompt de Qwen ; règle « plusieurs domaines ou demande
de planning global → Alfred » ; mesurer sous Windows (Vulkan et processeur).

### Ce qui demande une maquette

- L’état de la pastille « → Mails » (icône du métier, nom) et la façon de corriger.
- Un éventuel carrousel des contenus montrés : aujourd’hui, côte à côte ou en pile.
- La ligne « Confié à … » dans le fil d’Alfred, si elle ne reprend pas un bloc existant.

Les étapes 1, 2 et 3 n’ont rien de visuel, sauf l’état « → Mails » de l’étape 3.

## 7. Laya 0.5 porté en Rust (2026-12-22)

Alexandre a choisi Laya 0.5 appris (§ 2, « Modèles spécialisés ») plutôt que Qwen3-VL-4B : il apprend des choix
d’Alfred et s’abstient de lui-même. Il est porté en Rust, sans Python (`src-tauri/src/ai/learned/`).

- **Lecteur** : Qwen3.5-0.8B en GGUF Q8_0 (834 Mo), par le llama.cpp embarqué. Le BF16 (1,56 Go) lit un peu plus vite
  sur Metal (51 ms contre 63 ms) mais pèse le double.
- **Moteur** : vega-U (66 Mo), réécrit en Rust. **Tête et calibration** : réécrites d’après vegaml 0.20.8.
- **Accord avec Python** (`tests_golden`) : mêmes jetons ; probabilités du moteur à 2·10⁻³ près ; tête et calibration
  à 10⁻⁵ près, température exacte.
- **Annexe A** (72 exemples, 54 demandes d’essai) :

| Mesure | Metal | Processeur |
|---|---|---|
| Justes | 45/54 (83 %) | 45/54 (83 %) |
| Routées seules | 4, 0 fausse | 6, 0 fausse |
| Validation croisée | 0,61 | 0,63 |
| Lecture (médiane) | 63 ms | 320 ms (Mac chargé) |
| Froid (chargement, puis 1re lecture) | 0,4 s, 0,6 s | 0,8 s, 0,8 s |
| 72 lectures pour apprendre | 4,5 s | 22,5 s |

- Sans apprentissage : 9/54. Mode ombre à 40 exemples : 31/54. Actions d’affichage routées seules : 0/12.
- La validation croisée Python valait 0,72 : les plis sont tirés par un autre générateur ; la tête elle-même est la même.
- La ligne de confiance sûre (0,99) reste hors d’atteinte avec 18 lignes de calibration : peu de demandes partent
  seules au début. Elles augmentent avec les exemples d’Alfred.
- Le premier chargement, disque froid, prend 5,3 s : le modèle se précharge à l’appui du raccourci, et l’aiguilleur
  ne route pas tant qu’il est froid.

### Exemples de départ (2026-12-22)

Sans aucun vrai exemple, l’aiguilleur apprend sur des exemples de départ (`learned/depart.rs`) : un jeu fixe pour
Alfred, et pour chaque agent des demandes écrites par Alfred d’après sa fiche.

| Jeu | Justes | Routées seules | Erreurs seules |
|---|---|---|---|
| Annexe A, 10 exemples écrits par agent | 46/54 | 23 | 0 |
| Annexe A, repli des fiches (sans modèle de langue) | 23/54 | 40, dont 22 fausses vers Alfred et 1 vers un agent | voir ci-dessous |
| Gmail seul, 10 exemples écrits | 12/12 | 8 | 0 |
| Gmail seul, 16 exemples écrits | 11/12 | 8 | 0 |

Le repli tiré des fiches apprend le style plus que le sujet : une phrase de fiche va à l’agent, une phrase dite va à
Alfred. Il ne route donc jamais seul vers un agent ; il ne sert qu’à reconnaître ce qui est à Alfred. Avec 16 exemples
écrits, « Lis-moi mes derniers mails » part seule chez Gmail (0,92) ; avec 10, elle reste à revoir (0,81).

## 8. Les gestes de la voix (2026-12-23)

Décision `pastille/geste` (AP-110) : neuf gestes, 659 phrases de départ en cinq langues (`gestes_depart.json`). Mesure avec le
même apprentissage que dans Alfred ce jour-là, sur les phrases que les règles ne lisent pas. AP-127 a changé l’apprentissage
ensuite : ses chiffres sont dans `agents-et-pastille.md`.

| Mesure | Jeu d’essai (réglages) | Jeu de vérification (jamais vu) |
|---|---|---|
| Geste juste, hors pièges | 185/215 | 80/87 |
| Gestes faits sans agent (seuil 0,6) | 129/161 | 63/73 |
| Gestes faux | 5, dont 0 accord | 0 |
| Pièges : accords à tort | 0/91 | 0/58 |
| Vrais accords faits | 26/38 | 15/18 |

Geste par geste, phrases que les règles ne lisent pas : fait juste / laissé à l’agent / faux.

| Geste | Jeu d’essai | Jeu de vérification |
|---|---|---|
| Accord | 26 / 10 / 2 (lus comme refus) | 15 / 3 / 0 |
| Refus | 19 / 1 / 0 | 9 / 0 / 0 |
| Modifier | 20 / 3 / 0 | 8 / 1 / 0 |
| Suivant | 10 / 5 / 0 | 6 / 1 / 0 |
| Précédent | 11 / 4 / 0 | 6 / 1 / 0 |
| Voir | 14 / 3 / 0 | 6 / 2 / 0 |
| Fermer | 14 / 1 / 0 | 7 / 0 / 0 |
| Choisir | 14 / 3 / 1 (lu comme modifier) | 6 / 2 / 0 |
| Autre chose | 52 à l’agent / 2 (un refus, un modifier) | 14 à l’agent / 0 |

Aucun geste faux n’envoie quelque chose. Deux accords étrangers aux exemples (« Vazy envoi », « Dai, invialo ») sont lus comme
un refus : rien ne part, et la correction s’apprend (AP-112).

- **Laya seule ne suffit pas pour un accord.** Elle lit « parfait, envoie-le lundi » comme un accord à 98 %, « parfait mais envoie
  pas » à 96 %. Le contrôle en code (`consent::may_agree`) retient ces phrases. Un accord demande les deux.
- **Seuils** : 0,7 pour un accord, 0,6 pour les autres gestes, sur la probabilité calibrée.
- **Moins d’exemples** (70 %) : 78/87 justes, mais 2 gestes faux. Les 659 restent.
- **Temps** (Mac M5 Pro) : lecture de 53 à 59 ms sur Metal ; 305 ms en médiane sur processeur seul, 1,4 s au 95e centile Mac
  chargé. Au premier usage, apprendre prend environ 45 s sur Metal, en arrière-plan. Windows n’est pas mesuré.
- Refaire la mesure : `cargo test --lib laya_reads_the_gestures -- --ignored`, avec les variables de l’annexe B.

## 9. Les actions à la voix (AP-174 puis AP-177, 2026-12-28)

50 actions et `agent`, 6 824 phrases de départ. Vrai modèle, Mac. « Avant » : la tête d’AP-174. « Après » : AP-177.

| Mesure | Avant | Après |
|---|---|---|
| Phrases mises de côté, jamais vues par les deux têtes : ordres bons | 87/227 | 117/227 |
| Mêmes phrases : mauvaise action | 6 | 4 |
| Mêmes phrases : demandes pour l’agent prises pour un ordre | 1/66 | 2/66 |
| Corpus, ordres : Laya seule | 94/236 | 142/236 |
| Corpus, ordres : règles puis Laya (mauvaise action) | 226/236 (0) | 229/236 (0) |
| Pièges durs (189 phrases, 4 situations) | 38/756 | 20/756 |
| Autres pièges du corpus | 57/1680 | 69/1680 |
| Fichier livré | 8,0 Mo | 1,3 Mo |

- Ajouté au § précédent : les pièges durs ne règlent rien. Les autres pièges montent un peu : plus d’ordres compris
  coûte là quelques faux.
- Seuils : sans suite 0,79 ; gênant 0,94 ; fort 0,99. Choisis pour au plus 1,5 %, 0,4 % et 0,1 % de demandes prises pour
  un ordre, en validation croisée par familles de tournures (706 demandes).
- Essais écartés (mêmes familles de côté) : 128 axes comprennent moins à faux égal ; 768 axes n’ajoutent rien de net ;
  lire chaque phrase dans une seconde situation non plus ; analyse discriminante et plus proches voisins sont bien moins
  bons ; la moyenne avec une régression ridge sur les 6 144 traits gagne environ cinq points, mais demande un second
  calcul lourd : pas retenue.
- Correction proche : à 0,85, 40 % des mêmes mots dits autrement, 5 % des phrases à un mot d’écart, 1 % des phrases
  d’un autre sens aux mots proches (vers l’agent, donc sans action).
- Temps : la lecture domine (médiane 175 ms sur Metal) ; la tête repliée coûte moins d’une milliseconde.
- Apprentissage de la tête livrée : les lectures (18 min pour tout relire), puis deux têtes, environ 8 min chacune.
- La classe `agent` pèse huit fois.
- Refaire la mesure : `cargo test --lib laya_learns_the_actions -- --ignored --nocapture`, avec les variables de
  l’annexe B.

## Questions pour Alexandre

1. L’aiguilleur local demande Qwen3-VL-4B (2,5 Go) et bge-m3 (2,3 Go), tous deux facultatifs aujourd’hui. Faut-il
   les proposer ensemble au premier usage de la pastille ? Et, sans eux, accepter Haiku (distant, 0,55 s) en repli ?
2. Après un routage direct, la réponse de l’agent est-elle dite telle quelle de la voix d’Alfred, ou Alfred la
   reformule-t-il (un tour de plus) ?
3. La correction : « non, c’est pour Agenda » à la voix suffit-il, ou faut-il aussi un geste au clavier ?
4. Le côte à côte et la pile suffisent-ils, ou voulez-vous un carrousel (maquette) ?
5. Codex est mal réglé sur ce Mac (modèle refusé avec un compte ChatGPT). Faut-il le corriger pour mesurer la parité ?

## Annexe A : jeu d’essai

Attendu entre parenthèses. Écran supposé pour l’affichage : cinq mails de la boîte pro (Boris, Claire, Jenkins, Marc,
Sophie) ; celui de Claire est ouvert.

- **Mails :** Lis-moi mes derniers mails · Est-ce que j’ai reçu un mail de Claire ce matin ? · Réponds à Marc que je
  suis d’accord pour jeudi · Résume les mails non lus de la boîte pro · Prépare un brouillon pour relancer le
  fournisseur sur la facture de mars · Archive toutes les newsletters de la semaine · Qui m’a écrit pendant que
  j’étais en réunion ? · Cherche le mail avec le devis de la cuisine
- **Agenda :** Qu’est-ce que j’ai demain matin ? · Ajoute un rendez-vous chez le dentiste mardi à 14 h · Décale la
  réunion d’équipe d’une heure · Suis-je libre vendredi après-midi ? · Accepte l’invitation de Sophie pour le point
  projet · Fais-moi le compte rendu de la réunion de ce matin · C’est quand mon prochain rendez-vous avec Boris ?
- **Tickets :** Quels tickets Jira me sont assignés ? · Crée un ticket pour le bug de connexion sur l’appli mobile ·
  Où en est le ticket PAY-142 ? · Passe le ticket de la migration en terminé · Mets à jour la page Confluence de
  l’architecture · Combien de tickets restent ouverts dans le sprint ? · Trouve la doc Confluence sur le déploiement
- **Code et CI :** Le pipeline de la branche main est-il vert ? · Relance le job Jenkins de nuit · Quelles merge
  requests attendent ma revue ? · Montre les derniers commits sur le dépôt Alfred · Pourquoi le build Jenkins a échoué
  cette nuit ? · Ouvre une pull request pour la branche retours-pastille · Lance les tests d’API sur la préprod
- **Famille :** Quelles photos ont été envoyées sur le cadre de mamie ? · Envoie l’histoire du loup sur la Merlin ·
  Mets un j’aime sur la dernière photo de Léa · Dis à ma sœur par message que j’arrive à 19 h · Prépare une histoire
  pour les enfants avec une musique douce
- **Maison :** Éteins les lumières du salon · Quelle température fait-il dans la chambre ? · Monte le chauffage à
  21 degrés · Publie ON sur le topic du portail · Ajoute une armoire dans le plan du bureau
- **Documents :** Retrouve le PDF de mon contrat d’assurance · Signe le formulaire de l’école avec ma signature ·
  Cherche dans mes notes le code du portail · Range les factures téléchargées dans le bon dossier · Crée une note
  Obsidian avec les idées de vacances
- **Alfred :** Quelle heure est-il à Tokyo ? · Combien font 17 % de 2 340 ? · Traduis « merci pour votre patience »
  en anglais · Rappelle-moi de sortir les poubelles ce soir · Fais le point sur ma journée · Prépare ma semaine ·
  Occupe-toi de ça · Crée un agent pour suivre mes impôts · Explique-moi ce qu’est le protocole MCP · Envoie à Boris le
  compte rendu de la réunion et crée le ticket qui va avec
- **Affichage :** Affiche le suivant (suivant) · Mail suivant (suivant) · Passe au suivant (suivant) · Reviens au
  précédent (précédent) · Montre-moi le mail d’avant (précédent) · Affiche le dernier mail de Boris (ouvrir) · Ouvre
  celui de Jenkins (ouvrir) · Montre le mail de Sophie (ouvrir) · Va au premier (premier) · Ferme ça (fermer) · Cache
  les mails (fermer) · Agrandis le mail (autre)

## Annexe B : refaire la mesure

- Laya : un test `#[ignore]` placé dans `decisions.rs` (module enfant, il voit `Laya`, `parse_request`, `load_ggml`).
  `ALFRED_LAYA_DIR` = le dossier du modèle (ici `~/Library/Application Support/app.alfred.desktop/models/laya-multilingual`).
  `cargo test --lib <nom> -- --ignored --nocapture` ; le profil de développement optimise déjà candle.
- bge-m3 : même chose dans `module_semantic.rs`, avec `Ggml::load` et le dossier du cache Hugging Face.
- Petit modèle du harnais : `claude -p --model haiku --system-prompt <fiches> --tools "" --strict-mcp-config
  --setting-sources "" --no-session-persistence --output-format json "<demande>"`. Sans `--strict-mcp-config` ni
  `--setting-sources ""`, l’appel charge tout le contexte du poste et coûte 1 000 fois plus (0,35 $). Chaud : le même
  processus en `--input-format stream-json`.
