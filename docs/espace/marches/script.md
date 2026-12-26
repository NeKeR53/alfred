# Écrire un script (Code Mode)
Quand : « fais-moi un script qui… », « relève X et préviens-moi », un travail de plusieurs appels, à garder ou à relancer.

Un script TypeScript enchaîne skills, modules et commandes d’Alfred. Il n’a besoin d’aucun module à lui. Tout ce qu’il faut est ici.

## Étapes

1. Lis le `SKILL.md` du skill : ses scripts, leurs arguments, leur sortie. Pour les données d’un module : `alfred api --cherche "mots"`, puis `alfred api <module>`.
2. Écris le corps d’une fonction asynchrone : `await`, `return` et `console.log` permis ; ni `import`, ni disque, ni réseau direct. Ce qui change se lit dans `input`. Première ligne : `// ce qu’il fait, et son input`.
3. Écris-le, avec l’outil de fichiers de ton harnais, dans ton carnet : `.alfred/agents/<toi>/carnet/scripts/<nom>.ts`. Un essai jetable : `.alfred/tmp/essai.ts`, puis `alfred run .alfred/tmp/essai.ts`.
4. Essaie-le : `alfred run scripts/<nom>.ts --input '{"jours": 7}'` rend `result`, `logs` et `calls`. Relance-le : un élément déjà annoncé ne revient pas.
5. Il doit partir seul : `alfred create_automation --json "@<fichier>"`, comme dans l’exemple. S’il faut un agent pour juger ou rédiger, le script le lance par `return { why, launch }`. Autres déclencheurs : `alfred guide automatiser`.

## Ce que `api` offre

| Appel | Rend |
| --- | --- |
| `api.skills.<script>(["--jours", "7"], { stdin })` | `{ code, stdout, stderr, json }` ; `json` : la sortie lue en JSON |
| `api.run("python", ["-m", "paquet"], { cwd, stdin })` | pareil, pour un programme ; arguments à part, sans ligne de shell |
| `api.<module>.<fonction>({ … })` | la sortie de la fonction |
| `api.states.get("<module>/<état>")` | l’état partagé |
| `api.alfred.<commande>({ … })` | la réponse de la commande `alfred` |

- `<script>` est le nom du **script** : `scripts/suivre.py` → `api.skills.suivre([…])`, ou `api.skills.<skill>(["suivre", …])`. Avec un tiret : `api.skills["lire-mails"]`. Un paquet Python ou un programme installé garde son nom : `api.skills.gog`.
- Skill et programme ne lèvent rien : un `code` non nul est une erreur, lis `stderr`. Module et commande `alfred` lèvent leur erreur.
- Commandes utiles : `notify({ title, body, show })` prévient ; `ask_user({ question, show: { label, fields, body } })` montre en grand ou demande, sans attendre ; `notebook_read({ path })` rend `{ content }` ; `notebook_write({ path, text })` ; `transcribe_audio({ path, textOnly: true })` rend `{ text }` ; `read_document({ path })` rend `{ text }` ; `tell_agent({ agent, text })` écrit à un autre agent.
- Limites : 60 s en tout, 20 000 caractères montrés par `alfred run` (une automatisation reçoit la sortie entière). Des appels indépendants partent ensemble : `Promise.all`.

**Clé d’un skill.** Le script nomme une clé du coffre, sans la voir : `await api.skills.envoyer([texte], { secrets: { TELEGRAM_TOKEN: "telegram" } })`. À gauche la variable que lit le script du skill, à droite le nom de la clé. Elle n’entre que dans les commandes de son skill : ni `api.run`, ni ton terminal, ni un autre skill. `alfred api` liste tes clés. Il en manque une : `alfred vault_store --json '{"id":"telegram","label":"Bot Telegram","kind":"token","skill":"telegram"}'`, puis l’utilisateur la colle dans Réglages › Comptes. Ne la demande jamais dans la conversation.

## Exemple complet

« Relève mes colis et préviens-moi chaque matin des livraisons. » Le skill `colis` a `scripts/suivre.py`.

`.alfred/agents/colis/carnet/scripts/colis-livres.ts` :

```ts
// Annonce les colis livrés, une seule fois chacun. input : { jours }
const suivi = "colis-annonces.md";
const { notes } = await api.alfred.notebook_read();
const vus = notes.some((n) => n.path === suivi) ? (await api.alfred.notebook_read({ path: suivi })).content.split("\n") : [];
const releve = await api.skills.suivre(["--jours", String(input.jours ?? 7)]);
if (releve.code !== 0) throw new Error(releve.stderr);
const livres = releve.json.filter((c) => c.etat === "livré" && !vus.includes(c.numero));
if (livres.length > 0) {
  await api.alfred.notify({ title: "Colis livrés", body: livres.map((c) => c.numero).join(", ") });
  await api.alfred.notebook_write({ path: suivi, text: [...vus, ...livres.map((c) => c.numero)].filter(Boolean).join("\n") });
}
return { livres: livres.length };
```

```
alfred run scripts/colis-livres.ts --input '{"jours": 7}'
```

`.alfred/tmp/colis-livres.json` :

```json
{"name": "Colis livrés", "trigger": {"kind": "cron", "cron": "0 8 * * *"},
 "action": {"kind": "script", "function": "scripts/colis-livres.ts", "input": {"jours": 7}}}
```

```
alfred create_automation --json "@.alfred/tmp/colis-livres.json"
```

Compte rendu : ce qui part, quand, et « quand je suis ouvert » (fermé, rien ne tourne).
