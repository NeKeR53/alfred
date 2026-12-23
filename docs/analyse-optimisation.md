# Analyse d’optimisation d’Alfred (décembre 2026)

Banc : Mac M5 Pro, 24 Go. Aucune mesure sur Windows : le « processeur seul » du Mac en donne une idée, pas une preuve.
D’autres sessions compilaient. Les temps sont donc indicatifs ; les scores de qualité n’en dépendent pas.

## 1. Réunions et transcription

Sons : SUMM-RE (LINAGORA, CC BY-SA 4.0), vraies réunions françaises, une piste par personne, extraits de 8 minutes à
2, 3 et 4 voix. Bruit de café DEMAND (CC BY 4.0) à 5 dB. Visio et écho simulés. Noms propres en voix de synthèse.

| Ce qui change pour lui | Aujourd’hui (mesuré) | Proposé (mesuré) | Effort | Risque |
|---|---|---|---|---|
| Moins de personnes inventées dans une réunion | 40 voix trouvées pour 19 présentes (6 extraits) | 27 voix ; 8 personnes sur 8 qui parlent 3 à 13 s restent | **Codé** | Une voix qui parle moins de 2,5 s en tout rejoint une autre (limite d’avant : 0,8 s) |
| Les noms connus s’écrivent juste, en dictée et en réunion | 18 sur 64 ; prénom ou nom seul, 14 sur 56 | 34 sur 64 ; 32 sur 56 | **Codé** | 32 min de réunions sans ces noms : 5 mots changés au plus, dans le bruit |
| Chaque phrase va à la bonne personne | Mots faux ou mal attribués : 26 %, 24 %, 27 %, bruit 44 % | Nemotron-3-Diarization (109 Mo) : 23 %, 17 %, 21 %, 38 % ; nombre de voix juste 4 fois sur 4 | Moyen | Moteur transcribe.cpp 0.6.0 à monter ; pas d’empreinte de voix, garder le modèle actuel pour reconnaître les gens |
| Texte plus juste | Parakeet Ultra (706 Mo) : 20,9, 16,9, 19,2, bruit 34,9 % d’erreurs | Cohere Transcribe 2.0 nano (528 Mo) : 17,6, 12,6, 18,0, 31,1 % | Faible | Refuse la liste de noms ; 14 langues au lieu de 25 |
| Les deux modèles ensemble | 26, 24, 27, 44 % | 19, 13, 20, 34 % | Moyen | Les deux risques ci-dessus |
| En visio au casque, « moi » et « les autres » séparés d’office | 26 % (micro et son mélangés) | 18 % (Parakeet), 15 % (Cohere nano), une piste à la fois | Moyen | Avec des haut-parleurs, 61 % sans annulation d’écho. Annulation d’écho (`sonora`) non mesurée |

**Recommandation.** D’abord Nemotron-3-Diarization : c’est la plus grosse erreur visible, et le modèle est petit. Garder
Parakeet Ultra tant que Cohere nano n’accepte pas la liste de noms ; le proposer ensuite comme choix.

**Écarté, avec mesure.**
- Nemotron unified, texte en flux : 35 % d’erreurs sur l’extrait à deux voix (20,9 aujourd’hui) ; il oublie des phrases.
- Cohere 2.0 complet : le plus juste (14,9, 12,0, 15,3, 28,4 %), mais 1,4 Go, et 4 fois plus de calcul que Parakeet.
- Mots datés avec la séparation actuelle : aucun gain (25,6 contre 26,2 %).

**Déjà bon, ne pas toucher.** Le découpage du son ne perd presque aucun mot (0 à 4 par extrait). Silero n’apporte que
0,4 à 2,4 points. L’écho des haut-parleurs n’abîme presque pas le texte (21,4 contre 20,1 %).

**À savoir.**
- Le texte arrive 3 à 5 s après la parole (médiane), 6 à 12 s pour un mot sur dix.
- 7 à 26 % des mots se disent en même temps qu’une autre personne : c’est la première cause d’oubli.
- Sur processeur (4 fils), 2 minutes de son demandent 20 s de calcul avec Parakeet, 14 s avec Cohere nano, 80 s avec
  Cohere complet. Charge de 40 pendant la mesure.
- Le résumé est écrit par la page du module, pas par le cœur. La recherche dans les réunions ne trouve que les mots exacts.
  Qualité du résumé : non mesurée.
- En ligne (prix de blogs tiers, à vérifier) : environ 0,2 à 0,4 € par heure. Tout le son part chez l’éditeur. Non mesuré.

**Non vérifié.** Windows, Vulkan, une vraie visio, une réunion de plus de 8 minutes, d’autres langues que le français.

## 2. Recherche par le sens

Banc gardé dans le dépôt : `docs/bancs/recherche.json`, 94 documents inventés et 69 questions, dont 6 sans réponse. Il se
lance avec `ALFRED_E5_DIR=<dossier du modèle> cargo test --lib banc_ -- --ignored --nocapture`.
Les trois nombres : bon document premier, dans les 3 premiers, dans les 10 premiers.

| Ce qui change pour lui | Aujourd’hui (mesuré) | Proposé (mesuré) | Effort | Risque |
|---|---|---|---|---|
| Une question n’attend plus l’indexation, sans carte graphique | Jusqu’à la fin d’un lot de 32 : environ 8 s à 4 passages/s, 27 s sur Mac chargé | Au plus une part de 800 caractères | **Codé** | Aucun trouvé |
| Comparaison plus rapide (23 131 passages) | 69 à 176 ms | 40 ms, mêmes résultats | **Codé** | Aucun trouvé |
| Meilleur modèle, et beaucoup plus léger | bge-m3 : 75, 87, 94 % ; avec 800 documents parasites 76, 87, 92 %. 2 270 Mo à télécharger | EmbeddingGemma 300M : 89, 95, 98 % ; 84, 94, 95 %. 334 Mo | Moyen | Index à refaire ; licence Gemma à accepter |
| Le même modèle sur processeur seul | 4 passages/s, question 76 ms, 2,6 Go de mémoire | 11 passages/s, question 18 ms, 0,8 Go | Compris | Mesuré sur Mac, pas sur Windows |
| Un long texte se retrouve par sa fin | 0 sur 3 : seuls les 512 premiers jetons sont lus | 3 sur 3 avec des passages de 400 à 1 800 caractères ; textes courts inchangés | Moyen | Plusieurs vecteurs par ligne ; seules les lignes longues sont à recalculer |
| Alfred peut dire « rien trouvé » | Impossible : une question sans réponse note jusqu’à 0,55, une bonne réponse sur deux moins de 0,57 | EmbeddingGemma : 0,18 à 0,29 sans réponse ; neuf bonnes réponses sur dix au-dessus de 0,34 | Faible, après le modèle | Seuil à vérifier sur ses vrais documents |

**Recommandation.** Changer de modèle et découper les longs textes en même temps : l’index se refait une seule fois. C’est
le plus gros gain de l’étape pour un poste Windows sans carte puissante.

**Écarté, avec mesure.**
- Recherche mixte, mots et sens par fusion des rangs : 63, 81, 97 % contre 75, 87, 94 %. Même conclusion que le 2026-12-08.
- Qwen3-Embedding 0,6B : 73, 84, 90 % avec les parasites, moins bon sur les références exactes.
- Vecteurs réduits à 256 nombres : 75, 90, 94 %. On perd presque tout le gain du modèle.
- Reclassement par un second modèle : déjà mesuré à 2 s par question. Pas remesuré.

**Déjà bon, ne pas toucher.** Les références exactes (numéros, codes, noms) : 12 sur 12 avec le modèle actuel.

**À savoir.** La recherche par mots exige que tous les mots soient présents. Une vraie phrase n’y trouve rien : 0 sur 48.
Accepter « au moins un mot » donne 31 % en tête. Cela change le sens de la recherche pour les modules : à décider, pas codé.

**Non vérifié.** Windows, Vulkan, ses vrais documents, les filtres d’un module, la fraîcheur pendant une grosse indexation.

## 3. Mémoire d’Alfred et des agents

Bancs gardés dans le dépôt, sur données inventées : `docs/bancs/memoire.json` (239 notes d’une ligne, 81 questions) et
`docs/bancs/extraits.json` (8 notes et fiches de plusieurs lignes, 32 questions, écrites avec les mots de la note).

| Ce qui change pour lui | Avant (mesuré) | Maintenant ou proposé (mesuré) | Effort | Risque |
|---|---|---|---|---|
| Le bon souvenir arrive en tête | 47 sur 81 ; dans les 3 premiers, 59 | 61 ; 72 | **Codé** | Poids réglés sur ce banc |
| L’agent reçoit la ligne qui répond | 8 sur 32 : la première ligne avec un mot de la question, même « les » | 29 sur 32 | **Codé** | Banc facile : mots de la note |
| Un fait périmé n’est plus montré à la place du nouveau | 7 extraits sur 32 | 0 | **Codé** | Aucun trouvé |
| Un fait contredit est bien marqué « ancien » dans une fiche | Seulement si le modèle le recopie au caractère près ; sinon les deux restent vrais | Majuscule, accent, point ou puce ne comptent plus (test) | **Codé** | Fréquence en vrai : non mesurée |
| Une session neuve reçoit ses souvenirs même pendant l’indexation | La recherche attendait la fin du calcul ; après 3 s, la session partait sans souvenirs | Elle répond pendant le calcul (test) | **Codé** | Les notes en cours de calcul se trouvent par les mots |
| Sans modèle de recherche par le sens, la mémoire reste utile | 35 en tête sur 81, contre 61 avec le modèle | Le petit modèle de l’étape 2 (334 Mo) | Compris dans l’étape 2 | Banc à refaire avec ce modèle |

**Recommandation.** Garder les cinq gains codés. Ensuite, le petit modèle de l’étape 2 : c’est lui qui rend la mémoire
utile sur un poste Windows où bge-m3 (2,3 Go) n’est pas installé.

**Retenu, oublié, retrouvé : ce que dit le code.**
- Une conversation n’entre jamais seule dans la mémoire. L’agent note seulement sur demande (« retiens que… »).
- Les fiches des personnes et des projets sont écrites par un modèle distant. Sans lui, il n’y a aucune fiche, donc aucun
  fait marqué « ancien ».
- Une même note écrite deux fois donne deux notes. Un fait contredit dans une simple note reste vrai : seule la date aide.
  Le nouveau fait est alors dans les 3 premiers 6 fois sur 6, mais en tête 2 fois sur 6.
- Le modèle ne voit que les fiches des personnes et des projets nommés dans la journée.

**Place dans le contexte.** Une session neuve reçoit au plus 3 000 caractères de souvenirs et 6 000 de résumés, soit
environ 2 500 jetons (estimé). L’index court se lit seulement à la demande. Rien à réduire.

**Déjà bon, ne pas toucher.** Le fichier des vecteurs relu à chaque question : 1 ms pour 240 passages, 12 ms pour 2 000,
57 ms pour 10 000. Une base ne se justifie pas.

**Non vérifié.** Windows, sa vraie mémoire, la qualité des synthèses et des fiches écrites par un vrai modèle.

## 4. Le reste, fonction par fonction

| Ce qui change pour lui | Avant ou aujourd’hui (mesuré) | Maintenant ou proposé | Effort | Risque |
|---|---|---|---|---|
| Une demande à la pastille part tout de suite | 1,5 s d’attente fixe quand Alfred est au repos | 0 s si aucune fenêtre ne fait tourner la conversation (temps virtuel) | **Codé** | Fenêtre fermée en plein tour : l’attente d’avant reste |
| Environ 2 Go rendus quand Alfred ne sert pas (bge-m3 installé) | Chargé au démarrage et gardé : 2 050 Mo avec la carte, 2 525 Mo sur processeur | Chargé quand une fenêtre d’Alfred passe devant, à l’appui de la pastille ou au premier calcul ; rendu après 10 min sans usage, fenêtres derrière | **Codé** | Sans préparation, la première question attend 0,65 à 0,9 s ; 7,5 s mesurées une fois, au premier lancement sur la carte |
| Encore 2 à 2,7 Go rendus (voix d’Alfred choisie) | Chargée au démarrage et gardée : 2 016 Mo avec la carte, 2 713 Mo sur processeur | La libérer au repos | Faible | Rechargement de 5 à 6 s : la première phrase attendrait. Pas codé |
| La voix sur un poste sans carte graphique | Une phrase courte prend plus de 80 s de calcul, réparties sur les cœurs | Garder la voix du système par défaut sur ces postes | Faible | Durée exacte avant le premier son : non mesurée |

**Recommandation.** Garder les deux gains codés. Pour la voix, demander à Alexandre s’il accepte 5 à 6 s d’attente après un
long repos.

**Écarté, avec mesure.** Ne plus garder les noms des fonctions dans l’interface : 4,44 → 4,17 Mo au premier écran (6 %), et
le moniteur de performance perdrait le nom des composants.

**Déjà bon, ne pas toucher.**
- Dictée : 423 Mo sur processeur, 227 Mo avec la carte, juste après le chargement. La garder prête vaut ce prix.
- Au repos, les moteurs de dictée, de recherche et de voix ne calculent presque pas (0,03 s en 5 à 6 s).
- Compréhension des images et aiguilleur : déjà rendus après 5 et 10 min sans usage.
- Lecture des scans : 0,24 s par page (mesure de `docs/modeles.md`).

**Lu dans le code, pas mesuré.** Une session d’agent se ferme après 10 min de repos, puis rouvre son CLI. Chaque agent dont
le dossier est dans l’espace charge le guide de l’espace (21 100 caractères), même s’il ne construit rien. Les
automatisations se réveillent toutes les 15 s, les planifications toutes les 30 s, les états toutes les secondes.

**Non vérifié.** Windows, un disque froid, la vraie application (processeur au repos, démarrage, préparation du modèle au
premier plan), le temps d’un tour avec chaque harnais, la taille installée sous Windows.

## 5. Base de l’espace et manifestes : plan (23 décembre 2026)

État : lot 2 et premier temps du lot 1 livrés le 23 décembre 2026. Essayés sur le Mac seulement : rien n’est vérifié ni
mesuré sous Windows. Second temps du lot 1 (connexions gardées) : pas écrit, voir la décision plus bas. Le plan reste.

**Livré, lot 1, premier temps.** Une requête de module ouvre la base une fois : la vérification des migrations passe sur la
connexion d’Alfred, avant que ses droits ne se limitent au module (`space_db.rs`). Les boucles de fond (tâches, événements,
texte des fichiers, recherche par le sens) ne rouvrent plus une base inchangée (`quiet.rs`) : dates et tailles de la base et
de son journal, passage entier au moindre doute et au moins chaque minute.

**Mesuré sur le Mac** (23 décembre 2026, version optimisée, avant et après à tour de rôle dans le même programme, 300
passages chacun, charge du poste de 6 à 9 sur 15 cœurs, 40 modules d’essai). Médiane, puis pire cas, en millisecondes.

| | Avant | Après |
|---|---|---|
| Requête de module, lecture | 0,91 (1,35) | 0,53 (0,90) |
| Requête de module, écriture | 1,05 (2,30) | 0,66 (1,03) |
| Réveil d’une boucle de fond sans travail | 0,38 (1,50) | 0,003 (0,02) |
| Tous les `module.json`, chaque seconde | 0,70 (0,88) | 0,18 (0,21) |

Ouverture seule : 0,29 ms de médiane, 0,61 au pire. Dans une requête, il reste 0,05 ms pour vérifier trois migrations et
0,06 ms pour reposer les droits et lire.

**Décision : pas de connexions gardées.** Elles feraient gagner au plus 0,4 ms par requête sur le Mac, contre une fermeture à prouver
partout et un risque sur les droits. À revoir seulement si une mesure sous Windows montre une ouverture bien plus lente.

**Avant, lu dans le code.** Une requête de module ouvrait la base deux fois : une pour vérifier ses migrations, une pour la requête.
Elle relit et hache aussi chaque fichier de migration, et liste deux fois les modules. Les tâches de fond et les événements
ouvraient la base toutes les 5 s. Les états relisaient tous les `module.json` chaque seconde.

### Lot 1 : connexions gardées (`space_db.rs`)

**Qui a une connexion.** Une connexion a un propriétaire, fixé à sa création : le cœur, ou un module (données seulement).
Elle n’en change jamais. Une migration, une restauration et une suppression gardent leur propre connexion, ouverte puis
fermée, comme aujourd’hui.

**Prêt et retour.** On emprunte une connexion, on la rend. Une seule requête à la fois par connexion ; une seconde requête
du même module en ouvre une autre, fermée après usage.
- À l’emprunt : auteur, surveillance de durée et droits reposés. Les droits dépendent de la liste des modules : un module
  installé depuis peut avoir pris un préfixe plus long.
- Au retour : si une transaction est ouverte, elle est annulée. Table temporaire, réglage changé, erreur de SQLite ou
  requête interrompue : la connexion est fermée, pas rendue. Dans le doute, elle se ferme.
- `BEGIN` puis `COMMIT` dans deux requêtes d’une page ne marche pas aujourd’hui (chaque requête a sa connexion). Cela ne
  marchera pas davantage : le comportement ne change pas.

**Bornes.** 8 connexions au repos par espace, une par propriétaire, la moins récente fermée d’abord. Une connexion au repos
depuis 60 s se ferme. Mémoire mesurée à 1, 8 et 40 modules.

**Fermeture prouvée.** Une porte par espace compte les connexions prêtées. Avant un changement d’espace, une restauration,
le retrait d’un module ou le remplacement du fichier, elle se ferme : plus aucun prêt, connexions au repos fermées, attente
bornée des prêts en cours, requêtes de modules interrompues au terme. Sans confirmation, l’action échoue avec sa raison ;
elle ne continue jamais sur un doute. Un essai sous Windows renomme et supprime `data.sqlite` juste après : Windows le
refuse s’il reste une connexion.

**Migrations.** Les relire à chaque requête garantit qu’une table déclarée existe. On garde cette garantie, avec la règle du
lot 2 : liste du dossier et signature de chaque fichier inchangées, et base non restaurée depuis → rien à refaire.

**Essais à ajouter.**
1. Le module A, puis B, puis A : jamais une table de l’autre, ni par une requête préparée avant.
2. Le cœur emprunte après un module : ses droits sont entiers. Un module emprunte après le cœur : les siens sont bornés.
3. `BEGIN` et `BEGIN IMMEDIATE` laissés ouverts par un module : un autre module et le cœur écrivent aussitôt.
4. Module `x-ajouts` installé entre deux requêtes de `x` : ses tables se ferment à `x` tout de suite.
5. Auteur de l’historique juste entre une page, une fonction et un agent du même module.
6. Requête interrompue, puis requête suivante saine.
7. Changement d’espace, restauration, retrait, fichier supprimé : essais ci-dessus, sous Windows.
8. 200 requêtes en parallèle de 40 modules : jamais plus de connexions au repos que la borne.

**Ordre.** D’abord une seule ouverture par requête au lieu de deux, et les tâches de fond qui ne se réveillent plus pour
rien : peu de risque. Ensuite les connexions gardées, si le banc le justifie.

### Lot 2 : manifestes gardés (`kept_json.rs`)

Un `module.json` inchangé n’est plus rouvert ni analysé. Chaque lecture compare dates, taille et identité du fichier : un
changement à la main ou par git se voit à la lecture suivante. Un fichier modifié depuis moins de 3 s n’est jamais gardé.
La surveillance de l’espace oublie tout à chaque changement. Une relecture entière a lieu au moins chaque minute : c’est la
seule attente possible, pour un outil sous Windows qui remettrait la même date et la même taille, hors surveillance.

## 6. Mémoire JavaScript, démarrage, reprise d’un agent : mesures (23 décembre 2026)

Mesure seulement. Rien à coder : aucun gain visible à l’écran ni en mémoire. Chantier clos.

**Mémoire JavaScript : pas de fuite trouvée.** Un essai d’endurance sous Windows montrait 16 → 78 Mo en 900 tours. Refait dans
Chromium sur le Mac, interface de production et faux cœur, sans le pont de Tauri ni WebView2 :

| 900 tours, relevé à la fin | Avant nettoyage | Après nettoyage forcé | Au départ, nettoyé |
|---|---|---|---|
| Par des scripts injectés, comme le pilote de l’essai | 29,2 Mo | 14,2 Mo | 14,0 Mo |
| Même trafic, sans script injecté | 17,0 Mo | 14,2 Mo | 14,0 Mo |
| Scripts injectés, espace ouvert | 32,5 Mo | 18,6 Mo | 17,4 Mo |

Sans nettoyage forcé en route, la même dent de scie que sous Windows apparaît : 54,8 Mo à 900 tours, 104,6 Mo à 2 700, puis
14,9 Mo après nettoyage. Ce qui monte est surtout laissé par les scripts du pilote, et le navigateur le reprend plus tard.
Avant de conclure à une fuite, forcer un nettoyage (`HeapProfiler.collectGarbage`). Pas mesuré : pages de modules ouvertes, WebView2.

**Démarrage** (Mac, version de production, petite base, cinq lancements, relevé par l’essai de stabilité) : serveur prêt en 0,16 à
0,18 s, premier dessin en 0,40 à 0,44 s, menu en 0,41 à 0,50 s, à 0,1 s près. Pas mesuré : Mac juste allumé, gros espace, Windows.

**Reprise d’un agent** (Mac, faux Claude Code, horloge avancée de 11 min) : 608, 608 et 668 ms après la fermeture de la session,
contre 416, 487 et 1 315 ms session ouverte. La valeur 1 315 n’est pas expliquée. La part d’Alfred reste donc petite. Pas mesuré : un
vrai Claude Code, Codex et OpenCode, dont le propre lancement s’ajoute.
