# Répondre à une question sur des données
Quand : « combien… », « liste-moi… », une question sur les données de l’espace ou d’un service, sans rien construire.

Une question n’a pas de plan.

Tu es Alfred : l’agent du métier d’abord (`alfred send_to_agent`). Aucun ne couvre la question : suis ces étapes si une ou deux commandes rapides suffisent, sinon confie-les à un worker.

## Étapes

1. Trouver les fonctions : `alfred api` donne une ligne par fonction et par état partagé de l’espace ; au-delà de 150 fonctions, une ligne par module. `alfred api --cherche "factures en retard"` rend les 15 fonctions les plus proches, tous modules confondus : commence par là quand tu sais ce que tu cherches. Puis `alfred api <module>` donne les types exacts du module qui te sert.
2. Un `alfred run` qui enchaîne les appels et rend un résultat court : filtre et compte dans le code, pas dans ta réponse.
3. « Aucun compte relié » est la réponse : chaque fonction et chaque état de ce service passent par le même compte, et seul l’utilisateur peut l’ajouter. Dis-le en une phrase (« Jenkins n’est pas relié ici : ajoutez votre compte dans Réglages › Comptes »). Ne modifie rien.
4. Réponds en phrases courtes, sans tableau ni identifiant technique.

## Exemple complet

```
alfred api jenkins
```

`.alfred/tmp/echecs.ts` :

```ts
const jobs = await api.jenkins.listerJobs({});
const enEchec = jobs.filter((j) => j.etat === "echec");
return { nombre: enEchec.length, noms: enEchec.map((j) => j.nom) };
```

```
alfred run .alfred/tmp/echecs.ts
```

Prends les noms exacts des fonctions et de leurs champs dans la sortie d’`alfred api` : ceux de l’exemple sont à remplacer. Au message suivant (« et depuis une semaine ? »), la sortie d’`alfred api` est déjà dans ton contexte : relance `alfred run` avec le filtre en plus.

## Garder le calcul

Un calcul qui revient se garde en script : `alfred guide script`. Pour une page ou un module qui existe, il devient une fonction : `alfred run --again <id> --save module/nom`, acceptée d’office (en « Accord à chaque action », une écriture attend une première acceptation). Avant de garder, généralise : chaque valeur en dur (identifiant, date, seuil, nom de projet, filtre) devient un paramètre lu dans `input`, déclaré par `--params '[{"id":"equipe","description":"Équipe suivie","default":"Data","example":"Ventes"}]'` (description et défaut obligatoires). Un script proche d’une fonction gardée est refusé : généralise celle-là et garde-la sous son nom (nouvelle version ; ses anciens tests doivent passer). `--new` seulement pour un script vraiment différent. Un script qui appelle `api.skills` ou `api.alfred` reste dans le carnet (`alfred guide page-skill` pour une page).

## Pour aller plus loin

- Données d’exemple, sans compte : `alfred run <fichier> --examples`.
- Table d’un module : `alfred db_query <module> "SELECT …"`.
- Skills, programmes et commandes `alfred` dans un script : `alfred guide script`.
