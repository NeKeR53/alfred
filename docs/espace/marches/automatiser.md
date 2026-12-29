# Faire tourner une action toute seule
Quand : « tous les matins », « chaque heure », « quand X arrive », « préviens-moi si… », « lance ceci quand un service appelle ». Une date ou un rendez-vous : `alfred guide rappel`.

Une automatisation va à l’agent dont c’est le métier (`owner`) : il la montre dans sa liste.

Une automatisation lance un **script**, jamais un agent. Le script cherche le cas avéré et donne à l’agent ce qu’il a trouvé ; il n’appelle jamais l’agent pour aller voir.

## Étapes

1. `trigger` : `{"kind": "cron", "cron": "0 8 * * 1-5"}` (heure locale) ; `{"kind": "state", "state": "<module>/<état>"}` ; `{"kind": "webhook"}` ; `{"kind": "continuous"}` (service à attente longue : 50 s au plus, `{ idle: true }` si rien) ; `once` et `calendar` : `alfred guide rappel`. Pour la seule page d’un module : `alfred declare_schedule`. Une heure `cron` passée pendant la veille part une fois au réveil (`input.event.missed` la dit).
2. Écris le script (`alfred guide script`). Il répond :
   - rien : `return { why: "Aucun nouveau mail." };`
   - un cas à juger ou rédiger : `return { why: "3 nouveaux mails.", launch: { agent: "mails", instruction: "…", context: { mails }, maxMinutes: 15 } };`
   `agent` omis : toi. L’agent ne reçoit que `context`. Rien à juger : pas de `launch`, le script prévient ou montre.
3. Essaie : `alfred run scripts/<nom>.ts`. Lis `result`. À l’essai, aucun agent ne part.
4. `alfred create_automation --json "@<fichier>"`, avec `"action": {"kind": "script", "function": "scripts/<nom>.ts"}`. `scripts/…` est ton carnet ; celui d’un autre agent : `<agent>/scripts/<nom>.ts`.
5. Compte rendu : ce qui part, dans quel cas l’agent part, et « quand je suis ouvert » (fermé, rien ne tourne).

Ne pas repasser, ne pas perdre : le script lit les identifiants traités ; l’agent lancé les marque quand il a fini. S’il échoue, ils reviennent.

## Exemple complet : des mails

Dans `.alfred/agents/mails/carnet/scripts/nouveaux-mails.ts` :

```js
const suivi = "mails-traites.md";
const { notes } = await api.alfred.notebook_read();
const lu = notes.some((n) => n.path === suivi) ? (await api.alfred.notebook_read({ path: suivi })).content : "";
const releve = await api.skills.outlook(["list", "--json"]);
if (releve.code !== 0) throw new Error(releve.stderr);
const mails = releve.json.filter((m) => !lu.split("\n").includes(m.id)).slice(0, 20);
if (mails.length === 0) return { why: "Aucun nouveau mail." };
const instruction = "Prépare un brouillon pour chaque mail joint qui attend une réponse. N’envoie rien. Après chacun, ajoute son id sur une ligne à ta note mails-traites.md (notebook_write, append).";
return { why: `${mails.length} nouveaux mails.`, launch: { agent: "mails", instruction, context: { mails } } };
```

`{"name": "Brouillons", "trigger": {"kind": "cron", "cron": "*/10 * * * *"}, "owner": "mails", "action": {"kind": "script", "function": "mails/scripts/nouveaux-mails.ts"}}`

Disque : `return libre < input.seuil ? { why: "Disque plein.", launch: { instruction: "…", context: { libre } } } : { why: "Rien à faire." };`, avec le seuil de l’utilisateur.

## Relève puis montre

« Chaque heure, montre-moi les nouveaux mails de Paul. » Dans ton carnet, `scripts/mails-de-paul.ts` :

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
    fields: [{ label: "De", value: m.from }, { label: "Date", value: m.date }],
    body: m.body,
  }));
  await api.alfred.ask_user({ question: `Nouveaux mails de ${input.de}`, show });
  await api.alfred.notebook_write({ path: suivi, text: [...vus, ...nouveaux.map((m) => m.id)].slice(-500).join("\n") });
}
return { montres: nouveaux.length };
```

Essaie-le (`alfred run scripts/mails-de-paul.ts --input @entree.json`), puis : `"action": {"kind": "script", "function": "scripts/mails-de-paul.ts", "input": {"de": "Paul"}}`.

Adresses et date : dans `fields`. Un mail, un ticket ne se montre qu’une fois : retiens les identifiants montrés, jamais une durée. Un bilan : à chaque passage.

## Pour aller plus loin

- Ce qu’un script peut appeler : `alfred guide script`.
- Étapes, conditions, question à l’utilisateur (`ask`), webhook : `docs/alfred/guides/fonction.md`, « Automatisation ».
- État de tes automatisations : `alfred list_automations`.
