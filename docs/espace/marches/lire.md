# Répondre à une question sur des données
Quand : « combien… », « liste-moi… », une question sur les données de l’espace ou d’un service, sans rien construire.

Une question n’a pas de plan.

Tu es Alfred, dans sa conversation avec l’utilisateur : ne suis pas ces étapes, confie la question (`alfred send_to_agent`).

## Étapes

1. Trouver les fonctions : `alfred api` donne une ligne par fonction et par état partagé de l’espace ; au-delà de 150 fonctions, une ligne par module. `alfred api --cherche "factures en retard"` rend les 15 fonctions les plus proches, tous modules confondus : commence par là quand tu sais ce que tu cherches. Puis `alfred api <module>` donne les types exacts du module qui te sert.
2. Un `alfred run` qui enchaîne les appels et rend un résultat court : filtre et compte dans le code, pas dans ta réponse.
3. « Aucun compte relié » est la réponse : chaque fonction et chaque état de ce service passent par le même compte, et seul l’utilisateur peut l’ajouter. Dis-le en une phrase (« Jenkins n’est pas relié ici : ajoutez votre compte dans Réglages › Comptes »). Ne modifie rien.
4. Réponds en phrases courtes, sans tableau ni identifiant technique.

## Exemple complet

```
alfred api jenkins
```

```
alfred run - <<'EOF'
const jobs = await api.jenkins.listerJobs({});
const enEchec = jobs.filter((j) => j.etat === "echec");
return { nombre: enEchec.length, noms: enEchec.map((j) => j.nom) };
EOF
```

Prends les noms exacts des fonctions et de leurs champs dans la sortie d’`alfred api` : ceux de l’exemple sont à remplacer. Au message suivant (« et depuis une semaine ? »), la sortie d’`alfred api` est déjà dans ton contexte : relance `alfred run` avec le filtre en plus.

## Garder le calcul

Un calcul qui revient se garde en script : `alfred notebook_write --path scripts/<nom>.ts --text -`, puis `alfred run scripts/<nom>.ts`. Pour une page ou un module qui existe, il devient une fonction : `alfred run --again <id> --save module/nom`. Elle est acceptée d’office ; en « Accord à chaque action », une écriture attend une première acceptation (page Activité). Avant de garder, généralise : chaque valeur en dur (identifiant, date, seuil, nom de projet, filtre) devient un paramètre lu dans `input`, déclaré par `--params '[{"id":"equipe","description":"Équipe suivie","default":"Data","example":"Ventes"}]'` (description et défaut obligatoires). Un script proche d’un script gardé est refusé : généralise celui-là et garde-le sous son nom (nouvelle version ; ses anciens tests doivent passer). `--new` seulement pour un script vraiment différent. Une fonction écrite à la main : `alfred guide fonction`.

## Pour aller plus loin

- Données d’exemple, sans compte : `alfred run - --examples`.
- Table d’un module : `alfred db_query <module> "SELECT …"`.

## Commande d’un skill dans un script

Un script lance aussi une commande, comme l’agent dans son shell : `await api.run("python", ["-m", "olk", "list"])`. Programme et arguments à part, sans ligne de shell ; `{ cwd, stdin }` en troisième argument. Le paquet d’un skill se trouve seul : pas de `cwd`. Par le nom du skill ou de sa commande : `await api.skills.outlook(["list"])`. Les deux rendent `{ code, stdout, stderr, json }` (`json` : la sortie lue en JSON, si elle l’est). Un `code` non nul est une erreur du programme. En « Ne jamais demander », toute commande part ; dans un autre mode, celles des skills de la fiche. `await api.alfred.<commande>({ … })` lance de même une commande `alfred` : `await api.alfred.ask_user({ question: "<titre>", show: { label, body } })` montre un contenu en grand. Un tel script reste dans le carnet (`scripts/<nom>.ts`) : il ne devient pas une fonction de module.

**Clé d’un skill.** Le script nomme une clé du coffre, sans la voir : `await api.skills.telegram(["envoyer", texte], { secrets: { TELEGRAM_TOKEN: "telegram" } })`. À gauche la variable que lit le script du skill, à droite le nom de la clé. Elle n’entre que dans les commandes de son skill : ni `api.run`, ni ton terminal, ni un autre skill. `alfred api` liste tes clés. Il en manque une : `alfred vault_store --json '{"id":"telegram","label":"Bot Telegram","kind":"token","skill":"telegram"}'`, puis l’utilisateur la colle dans Réglages › Comptes. Ne la demande jamais dans la conversation.
