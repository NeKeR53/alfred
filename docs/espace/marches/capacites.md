# Capacités sans page
Quand : transcription d’un fichier, document, recherche, notification, tâche de fond.

Ces commandes appellent les services d’Alfred que le SDK donne aux modules. Rien à construire, rien à installer.

## Étapes

1. Choisis la commande dans le tableau : ses options utiles y sont.
2. Lance-la, avec un chemin absolu. Toutes te sont ouvertes, quelle que soit ta fiche ; seule l’écoute du micro suit la case « Accès au micro ».
3. Dis le résultat en phrases courtes. Jamais d’identifiant technique dans la réponse.
4. « Aucun modèle … n’est choisi » est la réponse : l’utilisateur le choisit dans Réglages › Modèles. Dis-le en une phrase, sans chercher un autre programme.

| Besoin | Commande |
| --- | --- |
| Écouter, montrer ou nommer une réunion | `alfred guide reunion` |
| Transcrire un fichier audio ou vidéo | `alfred transcribe_audio /chemin/entretien.m4a` |
| Lire un vocal ou un mémo, sans réunion | `alfred transcribe_audio /chemin/vocal.ogg --textOnly true` |
| Lire un PDF, un Word, un classeur, une image | `alfred read_document /chemin/contrat.pdf` ; `--ocr true` relit tout par l’OCR |
| Montrer un fichier entier : PDF, Word, Excel, PowerPoint, CSV, HTML, son, vidéo | `alfred ask_user "Revue" --show /chemin/revue.pptx` ; `--show` se répète pour une suite |
| Décrire une image, répondre sur une image | `alfred look_at_image /chemin/plan.png --question "Combien de pièces ?"` |
| Chercher des mots dans les données des modules | `alfred search "facture acme"` (`--module`, `--index`) |
| Chercher par le sens | `alfred semantic_search "clients mécontents"` |
| Dire le résultat d’une demande faite à la voix | sans outil : `<say>C’est fait.</say>` dans ta réponse écrite |
| Dire une phrase que l’utilisateur a demandé à entendre | sans outil : `<say aloud>C’est fait.</say>` dans ta réponse écrite |
| Présenter à voix haute : la vue avance seule, tes mots se lisent et se disent | `alfred ask_user "Revue" --show revue.pptx --say "Page 1…" --say "Page 2…"`, deux ou trois phrases par page |
| Montrer un texte mis en forme : titres, tableaux, cases, images | `alfred ask_user "Bilan" --show bilan.md`, un fichier Markdown |
| Montrer un mail, un ticket, un document | `alfred ask_user "Mail de Paul" --show @mail.txt` : en grand s’il vient de le demander, sinon annoncé |
| Prévenir l’utilisateur | `alfred notify "Import terminé" --body "42 factures" --tone success` |
| Dans un passage : montrer un retour | `alfred notify "Paul attend une réponse" --body "Devis du portail"` ; `--say "…"` seulement si l’utilisateur a demandé à l’entendre |
| Dans un passage : dire que le travail n’a pas pu se faire | `alfred notify "Connexion à la messagerie refusée" --failed` |
| Lancer une fonction en tâche de fond | `alfred job_start factures/importer --input '{"mois":"2026-12"}'` |
| Enchaîner ces commandes dans un script, le garder, le lancer seul | `alfred guide script` |
| Suivre ou arrêter une tâche de fond | `alfred jobs`, `alfred jobs <id>`, `alfred job_cancel <id>` |

Alfred : l’agent du métier d’abord (`alfred send_to_agent`) ; aucun ne couvre la demande : une ou deux commandes rapides, lance-les toi-même ; sinon confie ces étapes à un worker.

## Exemple complet

```
alfred transcribe_audio /chemin/entretien.m4a
alfred meetings
alfred meeting_read
alfred notify "Entretien transcrit" --body "32 minutes, 2 voix" --tone success
```

## Ce que l’utilisateur fait dans l’application

`alfred app` liste les familles (automatisations, réunions, conversations, voix, réglages, comptes…). Puis :

```
alfred app --family automations
alfred app --command automations.setEnabled --args '{"id": "…", "enabled": false}'
alfred app --command app.open --args '{"settings": "voix"}'
```

## Pour aller plus loin

- Après `transcribe_audio`, le texte et les voix finissent en arrière-plan : `alfred meetings` montre l’état (`transcribing`, `diarizing`, `ready`).
- Une tâche de fond lance une fonction faite pour cela : elle rend `{ state, done }` à chaque étape (`alfred guide fonction`). Une fonction qui écrit attend une carte en « Accord à chaque action » seulement, comme `alfred run`.
- Les données des modules se lisent aussi par `alfred api` puis `alfred run` (`alfred guide lire`), et une table par `alfred db_query`.
