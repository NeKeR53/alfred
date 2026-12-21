# Faire tourner une action toute seule
Quand : « tous les matins », « chaque heure », « quand X arrive », « préviens-moi si… », « lance ceci quand un service appelle ».

L’action est une fonction qui existe déjà (sinon `alfred guide fonction` d’abord). Rien ne tourne quand Alfred est fermé : dis-le. Métier d’Alfred, pas de Builder.

## Étapes

1. Choisis le déclencheur :
   - à heure fixe ou selon un planning, demandé par l’utilisateur → automatisation `cron` ;
   - quand un état partagé change (nouveau ticket, build en échec) → automatisation `state` ;
   - appel d’un service ou d’un programme → automatisation `webhook` ;
   - relevé régulier qui sert le module lui-même (pas une demande de l’utilisateur) → `declare_schedule`.
2. `alfred create_automation --json -` avec `name`, `trigger` et l’action : `function` (+ `input`) pour une seule fonction, `action` (`steps`, `script` ou `agent`) sinon. Des étapes peuvent appeler une capacité d’Alfred (`ai.decide`, `ai.oneShot`, `shell.notify`) et finir par un agent qui ne part que si le résultat le demande (`when`).
3. Dis à l’utilisateur qu’elle l’attend dans Réglages → Automatisations : il la valide et l’active lui-même.
4. `alfred list_automations` seulement si tu dois vérifier son état.

## Exemple complet

« Préviens-moi chaque matin à 8 h des notes urgentes. » La fonction `memo/rappeler-urgentes` existe (elle appelle `notify`).

```
alfred create_automation --json - <<'EOF'
{"name": "Rappel des notes urgentes", "trigger": {"kind": "cron", "cron": "0 8 * * 1-5"},
 "function": "memo/rappeler-urgentes", "input": {}}
EOF
```

Compte rendu : « J’ai préparé un rappel chaque matin de semaine à 8 h. Validez-le et activez-le dans Réglages → Automatisations. Il ne tourne que quand je suis ouvert. »

Planification du module (relevé toutes les 10 minutes) : `alfred declare_schedule --module memo --id relever --description "Relève les notes" --function relever --every-minutes 10`.

## Tâche qui juge ou rédige : l’agent de sa responsabilité

Découpe par responsabilité, pas par source : l’agent de la décision ou du service où l’on écrit. « Mail reçu → ticket Jira si besoin » : l’agent Jira, qui lit le mail par un skill ; l’agent Mails fait brouillons et réponses. Une question fermée suffit (`ai.decide`, `ai.oneShot`) : aucun agent ; le doute (certitude basse) part à l’étape agent. `owner` : le responsable, qui reçoit chaque compte rendu ; `supervision.exceptions` le réveille sur échec.

« À chaque mail reçu, prépare-moi un brouillon avec ce que tu sais de moi. » → l’agent Mails.

1. `alfred agents`. Un agent couvre déjà le domaine (même boîte, mêmes comptes, même service : regarde sa mission, ses consignes et les automatisations qui le lancent) → tu l’étends, jamais de doublon. Aucun → un nouvel agent. Deux agents possibles → demande lequel.
2. Règle la technique seul :
   - déclencheur : un état partagé du module (nouveaux mails) s’il en publie un → `state` ; sinon `cron`, toutes les 10 à 15 minutes ;
   - action `agent` : la consigne dit quels mails comptent, de chercher le contexte dans la mémoire (`memory_search`, `memory_read`) et ce qu’il produit ;
   - brouillon seulement, par défaut. Une fonction du module déclare `draft` (`alfred api`) → il crée le brouillon chez le service : `withoutAsking: ["brouillon"]`, tout envoi attend l’accord. Aucune → il le garde dans sa conversation. Il prévient (`notify`, capacité `notifications`). Envoi permis, si l’utilisateur le demande : `["exterieur"]`.
3. Questions : seulement celles qui changent le résultat, une à la fois, avec ta recommandation (`ask_user`) : quelle boîte ou quelles adresses s’il y a un doute, quels mails comptent, brouillon seulement ou envoi permis. Demande précise : aucune.
4. `alfred create_automation` avec l’action `agent` ou une étape agent (elle naît à valider), puis `alfred propose_agent` : nouvel agent, tout réglé (`name`, `mission` avec les comptes, `instructions`, `skills`, `capabilities`, `withoutAsking`, `triggers`), ou agent existant (`id`, mission ou consignes complétées, `triggers` avec l’automatisation ajoutée, skills et capacités en plus si besoin).
5. `propose_agent` montre une seule carte à l’utilisateur : nouvel agent ou agent étendu, ce qui change, le déclencheur, ce qu’il fait, ce qu’il fait sans demander. Un « Autoriser » valide le tout. Ne la redis pas avant.
6. Compte rendu selon la réponse (`next`) : actif, refusé (rien n’a changé) ou en attente dans les Réglages.

## Pour aller plus loin

- Étapes avec conditions (`when`, `stopIf`, `$prev`), script, agent sans surveillance, webhook : `docs/alfred/guides/fonction.md`, « Automatisation ».
- Notification et compteur sur l’entrée du menu : `docs/alfred/sections/SDK-8.md`.
- Autre besoin : l’index d’AGENTS.md, section 2.
