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
