# Faire tourner une action toute seule
Quand : « tous les matins », « chaque heure », « quand X arrive », « préviens-moi si… », « lance ceci quand un service appelle ».

L’action est une fonction qui existe déjà (sinon `alfred guide fonction` d’abord). Rien ne tourne quand Alfred est fermé : dis-le.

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

## Pour aller plus loin

- Étapes avec conditions (`when`, `stopIf`, `$prev`), script, agent sans surveillance, webhook : `docs/alfred/guides/fonction.md`, « Automatisation ».
- Notification et compteur sur l’entrée du menu : `docs/alfred/sections/SDK-8.md`.
- Autre besoin : l’index d’AGENTS.md, section 2.
