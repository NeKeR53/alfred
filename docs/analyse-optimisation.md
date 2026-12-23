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
