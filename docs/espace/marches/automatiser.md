# Faire tourner une action toute seule
Quand : « tous les matins », « chaque heure », « quand X arrive », « préviens-moi si… », « lance ceci quand un service appelle ».

L’action est une fonction qui existe (sinon `alfred guide fonction` d’abord), une capacité d’Alfred ou un agent. Rien ne tourne quand Alfred est fermé : dis-le.

## Étapes

1. Choisis le déclencheur, `trigger` :
   - à heure fixe → `{"kind": "cron", "cron": "0 8 * * 1-5"}` (heure locale) ;
   - quand un état partagé change (nouveau ticket) → `{"kind": "state", "state": "<module>/<état>"}` ;
   - appel d’un service ou d’un programme → `{"kind": "webhook"}` ;
   - relevé régulier qui sert le module lui-même → pas une automatisation : `alfred declare_schedule`.
2. Choisis l’action, `action` : des étapes dans l’ordre, `{"kind": "steps", "steps": […]}`. Une étape a une seule de ces clés :
   - `"function": "<module>/<fonction>"`, avec `input` ;
   - `"capability"` : `shell.notify` (`title`, `description`), `ai.decide` (`text`, `question` ; rend `answer`), `ai.oneShot` (`instruction`, `context`) ;
   - `"agent": {"id": "<agent>", "instruction": "…"}`, en dernière étape : pour juger ou rédiger. L’agent manque : `alfred guide agent`.
3. Relie les étapes : `"$prev.total"` lit la sortie de l’étape d’avant, `"$steps.1.total"` celle de la première. La référence est **tout** le texte : `"$prev.message"` marche, `"Il y a $prev.total notes"` ne marche pas. Le message se compose dans la fonction, qui le rend. `"when": "$prev.total > 0"` : l’étape ne part que si.
4. `alfred create_automation --json -`. Demandée par l’utilisateur, elle est active tout de suite : rien à valider.
5. Compte rendu : ce qui part, quand, et « quand je suis ouvert ».

## Exemple complet

« Préviens-moi chaque matin à 8 h s’il y a des notes urgentes. » La fonction `memo/resumer-urgentes` lit la base et rend `{ total, message }` : `return { total, message: total + " notes urgentes" }`.

```
alfred create_automation --json - <<'EOF'
{"name": "Rappel des notes urgentes", "trigger": {"kind": "cron", "cron": "0 8 * * 1-5"},
 "action": {"kind": "steps", "steps": [
   {"function": "memo/resumer-urgentes", "input": {}},
   {"capability": "shell.notify", "when": "$prev.total > 0", "input": {"title": "Notes urgentes", "description": "$prev.message"}}]}}
EOF
```

Compte rendu : « C’est fait : rappel chaque matin de semaine à 8 h, quand je suis ouvert. »

## Tâche qui juge ou rédige

« À chaque mail reçu, prépare-moi un brouillon. » Un agent en répond : celui de la décision ou du service où l’on écrit (ici, l’agent Mails).

1. `alfred agents` : un agent couvre le domaine → étends-le ; aucun → `alfred guide agent`.
2. Déclencheur `state` si le module publie un état, sinon `cron` toutes les 10 à 15 minutes. Dernière étape `agent` ; `owner` : cet agent, qui reçoit chaque compte rendu.
3. Demande seulement ce qui change le résultat (quel compte, « il envoie seul, ou il demande avant ? »). Le reste est ton choix.

## Pour aller plus loin

- Conditions, script gardé, question à l’utilisateur (`ask`), webhook : `docs/alfred/guides/fonction.md`, « Automatisation ».
- Notification et compteur du menu depuis une page : `docs/alfred/sections/SDK-8.md`.
- État de tes automatisations : `alfred list_automations`.
