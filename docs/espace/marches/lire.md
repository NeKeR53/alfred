# Répondre à une question sur des données
Quand : « combien… », « liste-moi… », une question sur les données de l’espace ou d’un service, sans rien construire.

Aucun guide, aucune section, aucun fichier à lire. Pas de plan.

## Étapes

1. `alfred api` : une ligne par fonction et par état partagé de l’espace. Si un module te sert, `alfred api <module>` donne ses types exacts.
2. Un seul `alfred run` qui enchaîne tous les appels et rend un résultat court (filtre et compte dans le code, pas dans ta réponse).
3. Si la lecture échoue faute de compte relié : dis-le en une phrase (« Jenkins n’est pas relié ici : ajoutez votre compte dans Réglages → Modules → Jenkins »). Ne modifie rien.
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

Prends les noms exacts des fonctions et de leurs champs dans la sortie d’`alfred api` : ceux de l’exemple sont à remplacer. Au message suivant (« et depuis une semaine ? »), ne rappelle pas `alfred api` : relance un seul `alfred run` avec le filtre en plus.

## Seulement si besoin

- Données d’exemple, sans compte : `alfred run - --examples`.
- Garder le calcul comme fonction réutilisable (l’utilisateur le demande, ou il revient souvent) : `alfred guide fonction`.
- Table d’un module : `alfred db_query <module> "SELECT …"`.
