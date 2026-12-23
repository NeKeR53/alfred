# Agir dans les applications du poste : Cua Driver, Laya et un LLM

Analyse et essais du 2026-12-23. Aucun code d’Alfred n’est changé. Demande d’Alexandre : « ajouter l’intégration de Cua Driver.
J’aimerais passer par Laya pour automatiser des clics et LLM pour clavier. Possible ? »

## Réponse courte

**Oui pour Cua Driver et pour le clavier. Pas tel quel pour Laya.**

- **Cua Driver convient.** Il lit une fenêtre en 20 à 100 ms et clique en 4 à 50 ms, sans prendre la souris, sous Windows. Sur Mac, il
  marche aussi, avec des clics plus lents. Il convient mieux qu’une lecture faite par Alfred lui-même (§ 3).
- **Le LLM écrit bien.** Le texte se pose d’un coup dans le champ, puis se relit. Dans une page web cachée, il faut passer la fenêtre
  devant un court instant.
- **Laya ne sait pas encore choisir un bouton.** Seule, elle se trompe 150 fois sur 229, et sa confiance n’aide pas à trier. Aidée par des règles, par bge-m3 et par
  un apprentissage, elle en fait 46 justes et 1 faux, mais laisse 182 consignes au LLM. Claude Sonnet en fait 188 justes et 10 faux.
- **Conseil** : construire d’abord avec le LLM qui choisit. Chaque clic vérifié devient un exemple. Laya prend la main quand la
  mesure le permet, pas avant.

## 1. Ce qui est mesuré

Tout vient de machines de CI (Windows x64, Windows ARM, macOS 15), avec Cua Driver 0.84.1, sur des fenêtres ouvertes par l’essai.
Rien n’a tourné dans une application d’Alexandre. **Son PC Windows et ses vraies applications ne sont pas mesurés.**

### Qui choisit le bon clic ?

229 consignes inventées, 23 écrans (13 pages inventées, 10 vrais écrans Windows et web publics), 32 éléments en moyenne, 99 au plus.
32 consignes n’ont pas de bonne réponse : il faut alors s’abstenir. Un clic faux compte plus qu’un doute.
Jeu d’essai : `docs/bancs/clics.json`.

| Qui choisit | Justes | Faux | Laissés | Temps |
| --- | --- | --- | --- | --- |
| Règle stricte : la consigne est exactement le libellé | 31 | **0** | 198 | négligeable |
| Règle souple : mots en commun | 45 | 6 | 178 | négligeable |
| Laya seule, liste entière | 77 | 150 | 2 | 2,2 s |
| bge-m3 réduit la liste à 6, puis Laya seule | 108 | 118 | 3 | 0,9 s |
| Règles + bge-m3, appris, sans Laya (confiance 0,95) | 38 | 3 | 188 | — |
| Règles + bge-m3 + **Laya**, appris (confiance 0,95) | 46 | **1** | 182 | 0,9 s |
| Le même, confiance 0,8 | 76 | 10 | 143 | 0,9 s |
| Claude Haiku | 166 | 30 | 33 | 0,9 s |
| **Claude Sonnet** | **188** | 10 | 31 | 0,8 s |

- **Temps de Laya** : estimé d’après la vitesse du lecteur sur un petit processeur Windows à 2 cœurs (environ 195 jetons par seconde), pour
  430 jetons (liste entière) ou 169 (liste courte), sans compter bge-m3. Une carte graphique ferait mieux ; non mesuré ici.
- **Temps du LLM** : appel seul, en médiane ; 1,7 s (Sonnet) et 3 s (Haiku) au 95e centile. Un tour complet d’agent prend plus.
- **Sonnet se trompe surtout quand il faut s’abstenir ou ouvrir d’abord un autre élément** : « Imprime ce mail » ouvre « Plus d’actions ».
  Deux passages donnent 8 et 10 faux.
- **Laya apporte un peu** : à confiance égale, 46 justes et 1 faux avec elle, 38 et 3 sans elle. L’écart est trop petit pour être sûr.
- **1 faux sur 47 clics ne prouve pas un taux de 1 sur 100.** Il faut des centaines de vrais clics pour le dire.

### La vraie question : une liste qui change à chaque écran

- **Le moteur de Laya l’accepte.** Il reçoit n’importe quelle liste d’options, sans réapprendre.
- **La tête apprise d’Alfred ne l’accepte pas.** Elle apprend des étiquettes fixes (les neuf gestes, les agents). Un bouton nouveau
  n’a pas d’étiquette.
- **Une solution est possible** : une tête qui note chaque élément au lieu d’apprendre son nom. Je l’ai essayée en Python.
  Seule, avec 229 exemples, elle échoue : 23 justes et 134 faux. Avec une liste réduite et des règles, elle donne la ligne « appris »
  du tableau. Elle est toujours mesurée sur un écran jamais vu.

### Lire, cliquer, écrire

| Geste (Windows x64) | Application native | Page web (Edge) |
| --- | --- | --- |
| Lire la fenêtre | 70 ms (20 éléments) | 17 à 27 ms (25 à 47 éléments), 150 ms (786 éléments) |
| Cliquer en arrière-plan | 4 ms, 20 sur 20 ; souris et focus gardés | 20 à 55 ms, 16 sur 16 reçus ; **l’application d’Alexandre perd le focus** si la page est visible (10 fois sur 10) |
| Poser un texte d’un coup | 3 ms, 20 sur 20, accents et « € » justes | 11 à 17 ms, 5 sur 5 ; refusé si la page est couverte |
| Frapper au clavier | marche en arrière-plan | premier plan seulement : 31 à 113 ms, 8 sur 8, puis le focus revient |
| Fenêtre couverte | tout marche | le clic et la frappe au premier plan marchent |
| Fenêtre réduite | lire et écrire marchent ; clic refusé | lire marche, avec un arbre peut-être ancien ; clic refusé |

- **Mac** : TextEdit lu en 20 ms, texte accentué écrit et relu en arrière-plan (0,6 s). Clic reçu par Safari en 0,7 s.
  **La frappe dans une page web n’est pas tranchée sur Mac** : le seul essai visait l’étiquette, pas le champ. À refaire.
- **Un gros écran coûte plus** : Gestionnaire des tâches, 2 130 éléments, 0,5 s sur x64 et 1,4 s sur ARM.
- **Certaines fenêtres sont muettes** : `services.msc` rend un arbre vide. Un jeu, un bureau distant ou un canevas aussi, sans doute.

## 2. Ce qui marche seulement en partie

1. **Un ancien repère peut cliquer sur autre chose.** Essai : « Valider » devient « Supprimer » entre la lecture et le clic. Cua Driver
   clique, et la fiche reçoit « Supprimer ». Alfred doit relire l’élément juste avant et comparer rôle et libellé.
2. **La réponse de Cua Driver ne suffit pas.** Il dit souvent « envoyé, effet non vérifié » pour un clic reçu. Sur Safari, il a même
   dit « sans effet » pour un clic reçu. Recliquer ferait deux clics. Alfred doit relire l’écran.
3. **Frapper pendant qu’Alexandre tape est risqué dans une page web.** Sur quatre essais, deux lettres étrangères sont entrées dans le
   champ et une frappe s’est perdue. En natif, aucun mélange (80 lettres sur 80 au bon endroit).
4. **Un clic qui ouvre une question** bloque 4 s dans une application WinForms. La question elle-même n’a pas été lue.
5. **Une longue frappe au premier plan s’arrête après 2 s.** Poser le texte d’un coup évite ce problème.
6. **Une application lancée en administrateur** ne se pilote pas depuis un programme normal.

## 3. Cua Driver, vérifié dans ses sources

| Point | Constat |
| --- | --- |
| Licence | [MIT](https://github.com/trycua/cua/blob/main/LICENSE.md). L’extension facultative `cua-perception` contient de l’AGPL-3.0 : ne pas la prendre. |
| Télémétrie | **Active par défaut**, vers PostHog, sans texte ni nom d’application. `DO_NOT_TRACK=1` la coupe avant le premier lancement ; vérifié (« Telemetry: disabled »). La recherche de mise à jour se coupe aussi. |
| Maturité | [0.84.1](https://github.com/trycua/cua/releases) du 22 décembre. 17 versions stables en 8 jours : figer une version. |
| Signature | Windows : « Cua AI, Inc. ». Mac : Developer ID et notarisation. Sommes SHA-256 publiées, contrôlées à chaque essai. |
| Antivirus | Defender du jour : aucune menace sur 0.84.1. Une ancienne version non signée a été [signalée](https://github.com/trycua/cua/issues/2769). Un antivirus d’entreprise n’est pas essayé. |
| Droits | Windows : aucun droit administrateur. Mac : Accessibilité, et Enregistrement de l’écran pour les images ; demandés au nom d’Alfred. |
| Taille | 35 Mo sous Windows, 27 Mo sur Mac. |
| Installateur | **À éviter.** Sous Windows, il ajoute une tâche cachée avec droits élevés et se branche seul dans Claude Code et Codex. |

**Livraison conseillée** : le programme seul, à une version figée, somme et signature contrôlées, téléchargé à la première activation.
Alfred le lance, le coupe et le met à jour. Ni installateur, ni tâche planifiée.

**L’autre voie : Alfred lit lui-même l’accessibilité.** Alfred utilise déjà cette interface sous Windows (`pill/stage_windows.rs`).
Essayée en C# : le texte et le clic passent aussi, mais la lecture prend 125 à 168 ms, contre 17 à 70 ms avec Cua Driver (essai simple, sans
optimisation). Il faudrait
surtout refaire Chromium, les fenêtres couvertes et le Mac. Garder cette voie en secours, derrière la même interface.

## 4. Le point de branchement

**Un service du cœur, avec des outils `alfred …`.** Cua Driver reste derrière, invisible pour l’agent.

| | Service du cœur + outils `alfred` | Serveur MCP dans la fiche |
| --- | --- | --- |
| Claude Code, Codex, OpenCode | même chemin, déjà en place | trois réglages |
| Laya, relecture, apprentissage, arrêt | possibles | impossibles : l’agent parle seul à Cua Driver |
| Action préparée (AP-111) | possible | impossible |
| Contexte de l’agent | quelques outils courts | 60 outils, 210 Ko de descriptions (4 outils en mode groupé) |

La fiche garde son rôle : l’outil coché est donné, l’outil non coché est retiré par le harnais. Alfred ne refuse rien.
Rien n’empêche Alexandre d’ajouter le serveur MCP à un harnais pour un essai.

## 5. La boucle

1. **Lire** la fenêtre visée : éléments, rôles, libellés.
2. **Choisir** : la règle stricte si la consigne est exactement un libellé unique ; sinon Laya quand elle a fait ses preuves ; sinon le LLM. Le LLM
   répond par le repère **et** le libellé ; si les deux ne vont pas ensemble, c’est un doute. Un doute ne clique pas.
3. **Vérifier** que l’élément est encore là, avec le même rôle et le même libellé.
4. **Agir**, sans prendre la souris quand c’est possible.
5. **Relire** et comparer. Rien n’a changé : relire encore, jamais recliquer à l’aveugle.
6. **Apprendre** : un clic du LLM vérifié devient un exemple pour Laya. « Non, pas ça » le corrige, comme en AP-112.

**Clavier.** Le LLM de l’agent écrit : il connaît déjà la demande. Alfred pose le texte d’un coup, puis relit le champ et compare
lettre par lettre. Il frappe au premier plan seulement si le champ refuse. Le champ se choisit par son rôle **et** son libellé : un champ
et son étiquette portent souvent le même nom (mon premier essai s’y est trompé).

**Mot de passe.** Cua Driver le signale sous Windows et ne le relit jamais en clair. Comportement proposé : Alfred n’y écrit rien de
lui-même et le dit. Il écrit si Alexandre le demande pour ce champ.

| Cas | Comportement proposé |
| --- | --- |
| L’écran a changé | nouvelle lecture, nouveau choix |
| Fenêtre réduite | lire et écrire en natif ; pour cliquer, la rouvrir et le dire |
| Pas d’arbre | le dire ; l’image de la fenêtre vient plus tard, si elle est utile |
| Alexandre tape ou bouge la souris | l’arrière-plan natif continue ; le premier plan attend une pause |
| **Alexandre veut arrêter** | « Stop », Échap ou le bouton de la pastille : le programme est coupé. Mesuré : 17 à 28 ms, une frappe de 600 lettres arrêtée net à 45. |

Un arrêt ne défait pas ce qui est déjà fait. Alfred le dit.

## 6. Un clic qui envoie, paie ou supprime

L’action préparée s’étend au clic. L’agent remplit, puis pose la question avec ce qui est **relu à l’écran** : destinataire, montant, objet.
À l’accord, Alfred relit la fenêtre. Si tout est pareil, il clique tout de suite. Si un point a changé, il repose la question.

Alfred ne bloque pas un clic direct : le mode du harnais décide, comme pour toute commande (`docs/garde-fous.md`). La question vient
d’une consigne à l’agent. Une liste de mots (« Envoyer », « Payer », « Supprimer ») aide à la poser ; elle ne reconnaît pas tout, une icône
sans nom par exemple.

## 7. Plan par lots

1. **Essai sur le PC d’Alexandre.** Lecture seule, dans les applications qu’il choisit : l’arbre est-il complet, en combien de temps ?
   L’antivirus accepte-t-il le programme ? Ce lot décide de la suite.
2. **Lire, cliquer, écrire.** Service du cœur, programme figé, outils `alfred`, relecture avant et après, arrêt immédiat. Le LLM de l’agent
   choisit. Windows d’abord, Mac ensuite. Entrée au catalogue et essai « zéro garde-fou ».
3. **Voir et arrêter.** La pastille montre l’application, l’action en cours et l’arrêt. **Maquette à valider avant tout code.**
4. **Action préparée pour un clic** (AP-111).
5. **Laya.** Elle choisit d’abord en silence, à côté du LLM, et apprend de ses clics vérifiés. Elle agit quand la mesure atteint le seuil choisi (question 2).
6. **Image**, seulement si le lot 1 montre des applications sans arbre.

## 8. Risques

- **Une page peut donner un ordre à l’agent.** Un texte lu à l’écran n’est pas une demande d’Alexandre. La consigne le dit ; cela ne suffit
  pas toujours. L’action préparée limite l’effet.
- **Vie privée.** Le LLM reçoit les libellés de la fenêtre lue : objets de mails, noms. C’est déjà vrai pour ce qu’un agent lit. Laya
  reste sur le poste.
- **Droit Accessibilité sur Mac.** La version publiée est signée sans identité (`release.yml`, `signingIdentity: "-"`). macOS peut
  redemander le droit à chaque mise à jour.
- **Cua Driver change vite.** Chaque nouvelle version repasse les essais avant d’être prise.
- **Jeux et anti-triche.** Un bannissement est [rapporté](https://github.com/trycua/cua/issues/8102), avec un service élevé non signé. Fermer le
  programme quand il ne sert pas.

## 9. Questions pour Alexandre

1. **Quelles applications d’abord ?** Conseil : deux ou trois, celles de tous les jours qui n’ont pas de service en ligne. Pour les mails,
   Jira ou GitLab, les outils actuels restent plus sûrs et plus rapides qu’un clic.
2. **Quand Laya a-t-elle le droit de cliquer seule ?** Conseil : au plus 1 clic faux sur 100, mesuré sur ses vrais clics, et jamais pour
   envoyer, payer ou supprimer.
3. **Un clic qui envoie, paie ou supprime : toujours demander ?** Conseil : oui, par l’action préparée. Un seul mot suffit alors.
4. **Alfred peut-il passer une fenêtre au premier plan ?** Conseil : oui, un court instant, après une pause au clavier, et seulement pour
   les pages web.
5. **Mac : prendre une signature Developer ID** (compte Apple payant) ? Conseil : pas maintenant. Commencer par Windows ; décider au
   moment du Mac.

## Limites de l’essai

- Les consignes sont inventées et écrites par une seule personne. Les pages sont simples.
- Après une première lecture des résultats, deux consignes ont reçu une seconde bonne réponse (deux boutons faisaient la même chose), pour
  toutes les méthodes.
- Les seuils de confiance du tableau sont choisis après lecture des résultats. Les chiffres appris sont donc un peu optimistes.
- Le LLM est appelé seul, hors d’un agent. Codex et OpenCode ne sont pas comparés pour ce choix.
- La saisie web sur Mac reste à refaire. Le passage a été annulé pour laisser les machines Mac à la livraison.
- Vraies applications, antivirus d’entreprise et PC d’Alexandre : non essayés.
