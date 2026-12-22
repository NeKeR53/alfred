# Faire tourner une action toute seule
Quand : « tous les matins », « chaque heure », « quand X arrive », « préviens-moi si… », « lance ceci quand un service appelle ».

L’action est une fonction qui existe déjà (sinon `alfred guide fonction` d’abord), ou un script gardé de ton carnet (`"function": "scripts/<nom>.ts"`). Rien ne tourne quand Alfred est fermé : dis-le. Métier d’Alfred, pas de Builder.

## Étapes

1. Choisis le déclencheur :
   - à heure fixe ou selon un planning, demandé par l’utilisateur → automatisation `cron` ;
   - quand un état partagé change (nouveau ticket, build en échec) → automatisation `state` ;
   - appel d’un service ou d’un programme → automatisation `webhook` ;
   - relevé régulier qui sert le module lui-même (pas une demande de l’utilisateur) → `declare_schedule`.
2. `alfred create_automation --json -` avec `name`, `trigger` et l’action : `function` (+ `input`) pour une seule fonction, `action` (`steps`, `script` ou `agent`) sinon. Des étapes peuvent appeler une capacité d’Alfred (`ai.decide`, `ai.oneShot`, `shell.notify`) et finir par un agent qui ne part que si le résultat le demande (`when`).
3. Demandée par l’utilisateur, elle est active tout de suite. Sinon elle attend dans la page Activité : suis `next`.
4. `alfred list_automations` seulement si tu dois vérifier son état.

## Exemple complet

« Préviens-moi chaque matin à 8 h des notes urgentes. » La fonction `memo/rappeler-urgentes` existe (elle appelle `notify`).

```
alfred create_automation --json - <<'EOF'
{"name": "Rappel des notes urgentes", "trigger": {"kind": "cron", "cron": "0 8 * * 1-5"},
 "function": "memo/rappeler-urgentes", "input": {}}
EOF
```

Compte rendu : « C’est fait : rappel chaque matin de semaine à 8 h, quand je suis ouvert. »

Planification du module (relevé toutes les 10 minutes) : `alfred declare_schedule --module memo --id relever --description "Relève les notes" --function relever --every-minutes 10`.

## Tâche qui juge ou rédige : l’agent de sa responsabilité

Découpe par responsabilité, pas par source : l’agent de la décision ou du service où l’on écrit. « Mail reçu → ticket Jira si besoin » : l’agent Jira, qui lit le mail par un skill ; l’agent Mails fait brouillons et réponses. Une question fermée suffit (`ai.decide`, `ai.oneShot`) : aucun agent ; le doute (certitude basse) part à l’étape agent. `owner` : le responsable, qui reçoit chaque compte rendu ; `supervision.exceptions` le réveille sur échec.

« À chaque mail reçu, prépare-moi un brouillon avec ce que tu sais de moi. » → l’agent Mails.

1. `alfred agents`. Un agent couvre déjà le domaine (mission, consignes, ce que ses skills savent faire, automatisations) → tu l’étends, jamais de doublon ; nom ou mission trop étroits : `alfred widen_agent`. Aucun → un nouvel agent. Deux agents possibles → demande lequel.
2. Règle la technique seul :
   - déclencheur : un état partagé du module (nouveaux mails) s’il en publie un → `state` ; sinon `cron`, toutes les 10 à 15 minutes ;
   - action `agent` : la consigne dit quels mails comptent, de chercher le contexte dans la mémoire (`memory_search`, `memory_read`) et ce qu’il produit ;
   - `modules` : ceux de sa mission. `autonomy` et `microphone` : seulement si l’utilisateur en parle. Les consignes disent ce qu’il fait : « prépare un brouillon, n’envoie rien » (une fonction `draft` du module, `alfred api`). « Pas d’envoi sans mon autorisation » : écris-le en clair dans ses `instructions`, seulement sur demande. Il prévient par `notify`.
3. Questions : seulement celles qui changent le résultat, une à la fois, avec ta recommandation (`ask_user`), en sautant ce que tu sais : sur quoi (compte, dossiers, ce qui compte) ; quand ; « il envoie seul, ou il demande avant ? ». Demande précise : aucune. Skills, icône, accès et modèle : ton choix, sans demander.
4. `alfred create_automation` avec l’action `agent` ou une étape agent et `owner`, puis `alfred propose_agent` : nouvel agent, tout réglé (`name`, `mission` avec les comptes, `instructions`, `skills`, `modules`, `triggers`, `icon` de son métier), ou agent existant (`id`, mission ou consignes complétées, `triggers` avec l’automatisation ajoutée, skills et modules en plus si besoin).
5. L’utilisateur l’a demandé, ou a dit oui à ta proposition : l’agent et ses automatisations sont actifs tout de suite, dans tout mode. Rien n’est à valider : ne le demande pas.
6. Compte rendu selon la réponse (`next`) : actif, ou ce qui manque pour qu’il le soit.

## Pour aller plus loin

- Étapes avec conditions (`when`, `stopIf`, `$prev`), script, agent sans surveillance, webhook : `docs/alfred/guides/fonction.md`, « Automatisation ».
- Notification et compteur sur l’entrée du menu : `docs/alfred/sections/SDK-8.md`.
- Autre besoin : l’index d’AGENTS.md, section 2.
