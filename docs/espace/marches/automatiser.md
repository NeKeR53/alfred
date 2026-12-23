# Faire tourner une action toute seule
Quand : « tous les matins », « chaque heure », « quand X arrive », « préviens-moi si… », « lance ceci quand un service appelle ».

L’action est une fonction qui existe (sinon `alfred guide fonction` d’abord), une capacité d’Alfred ou un agent.

## Étapes

1. Choisis le déclencheur, `trigger` :
   - à heure fixe → `{"kind": "cron", "cron": "0 8 * * 1-5"}` (heure locale) ;
   - quand un état partagé change (nouveau ticket) → `{"kind": "state", "state": "<module>/<état>"}` ;
   - appel d’un service ou d’un programme → `{"kind": "webhook"}` ;
   - relevé régulier qui sert le module lui-même → pas une automatisation : `alfred declare_schedule`.
2. Choisis l’action, `action` : des étapes dans l’ordre, `{"kind": "steps", "steps": […]}`. Une étape a une seule de ces clés :
   - `"function": "<module>/<fonction>"`, avec `input` ;
   - `"capability"` : `shell.notify` (`title`, `description`, `show`), `ai.decide` (`text`, `question` ; rend `answer`), `ai.oneShot` (`instruction`, `context`) ;
   - `"agent": {"id": "<agent>", "instruction": "…"}`, en dernière étape : pour juger ou rédiger. L’agent manque : `alfred guide agent`.
3. Relie les étapes : `"$prev.total"` lit la sortie de l’étape d’avant, `"$steps.1.total"` celle de la première. La référence est **tout** le texte : `"$prev.message"` marche, `"Il y a $prev.total notes"` ne marche pas. La fonction compose le message et le rend. `"when": "$prev.total > 0"` : l’étape ne part que si.
4. `alfred create_automation --json -`. Demandée par l’utilisateur, elle est active tout de suite : rien à valider.
5. Compte rendu : ce qui part, quand, et « quand je suis ouvert » (fermé, rien ne tourne).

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

## Relève puis montre

« Chaque heure, montre-moi les nouveaux mails de Paul. » Un script suffit, sans agent : `ask_user` avec `show` pose une carte, « Ouvrir » le montre en grand. Garde-le : `alfred notebook_write --path scripts/mails-de-paul.ts --text -` lit l’entrée standard.

```ts
// Montre les nouveaux mails d’une personne. input : { de }
const suivi = "mails-montres.md";
const { notes } = await api.alfred.notebook_read();
const lu = notes.some((n) => n.path === suivi) ? (await api.alfred.notebook_read({ path: suivi })).content : "";
const vus = lu.split("\n").filter(Boolean);
const releve = await api.skills.outlook(["list", "--from", input.de, "--json"]);
if (releve.code !== 0) {
  await api.alfred.notify({ title: "Mails non relevés", body: releve.stderr, failed: true });
  return { montres: 0 };
}
const nouveaux = releve.json.filter((m) => !vus.includes(m.id)).slice(0, 20);
if (nouveaux.length > 0) {
  const show = nouveaux.map((m) => ({
    label: m.subject,
    fields: [
      { label: "De", value: m.from },
      { label: "À", value: m.to },
      { label: "Date", value: m.date },
    ],
    body: m.body,
  }));
  await api.alfred.ask_user({ question: `Nouveaux mails de ${input.de}`, show });
  await api.alfred.notebook_write({ path: suivi, text: [...vus, ...nouveaux.map((m) => m.id)].slice(-500).join("\n") });
}
return { montres: nouveaux.length };
```

Essaie-le (`alfred run scripts/mails-de-paul.ts --input @entree.json`), puis : `"action": {"kind": "script", "function": "scripts/mails-de-paul.ts", "input": {"de": "Paul"}}`.

Un mail met ses adresses et sa date dans `fields` (« De », « À », « Cc », « Date », « Pièces jointes »), jamais en double dans `body`. Son texte passe tel quel, HTML compris. Plusieurs mails se lisent en liste.

Un élément de liste (mail, message, ticket) ne se montre qu’une fois, même sans le demander. Retiens les identifiants montrés, jamais une durée : ce qui arrive quand Alfred est fermé se montre ensuite. Un agenda, un bilan, un état du jour : à chaque passage, sans suivi.

## Tâche qui juge ou rédige

« À chaque mail reçu, prépare-moi un brouillon. » Un agent en répond : celui de la décision ou du service où l’on écrit (ici, l’agent Mails).

1. `alfred agents` : un agent couvre le domaine → étends-le ; aucun → `alfred guide agent`.
2. Déclencheur `state` si le module publie un état, sinon `cron` toutes les 10 à 15 minutes. Dernière étape `agent` ; `owner` : cet agent.
3. Demande seulement ce qui change le résultat (quel compte, « il envoie seul, ou il demande avant ? »).

## Pour aller plus loin

- Conditions, script gardé, question à l’utilisateur (`ask`), webhook : `docs/alfred/guides/fonction.md`, « Automatisation ».
- Notification et compteur du menu depuis une page : `docs/alfred/sections/SDK-8.md`.
- État de tes automatisations : `alfred list_automations`.
