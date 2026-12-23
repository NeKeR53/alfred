# Capacités sans page
Quand : réunion, transcription, document, recherche, notification, tâche de fond.

Ces commandes appellent les services d’Alfred que le SDK donne aux modules. Rien à construire, rien à installer.

## Étapes

1. Choisir la commande dans le tableau ci-dessous. `--help` après son nom donne ses options.
2. Lancer la commande. Toutes te sont ouvertes, quelle que soit ta fiche ; seule l’écoute du micro suit la case « Accès au micro ».
3. Dis le résultat en phrases courtes. Jamais d’identifiant technique dans la réponse.

| Besoin | Commande |
| --- | --- |
| Écouter une réunion (micro et son du système) | `alfred meeting_start --title "Point équipe"` |
| Lire la transcription en cours ou finie | `alfred meeting_read` (la réunion en cours, sinon la plus récente) |
| Arrêter l’écoute | `alfred meeting_stop` |
| Retrouver une réunion | `alfred meetings`, `alfred meetings --text "budget"` |
| Transcrire un fichier audio ou vidéo | `alfred transcribe_audio /chemin/entretien.m4a` |
| Lire un PDF, un Word, un classeur, une image | `alfred read_document /chemin/contrat.pdf` ; `--ocr true` relit tout par l’OCR |
| Montrer les pages d’un PDF ou d’un PowerPoint | `alfred document_pages /chemin/revue.pptx` rend les images ; puis `ask_user`, une page par élément (`show.image`) |
| Décrire une image, répondre sur une image | `alfred look_at_image /chemin/plan.png --question "Combien de pièces ?"` |
| Chercher des mots dans les données des modules | `alfred search "facture acme"` (`--module`, `--index`) |
| Chercher par le sens | `alfred semantic_search "clients mécontents"` |
| Dire une phrase à voix haute | `alfred say "C’est fait."` |
| Montrer un mail, un ticket, un document | `alfred ask_user "Mail de Paul" --show @mail.txt` l’ouvre en grand |
| Prévenir l’utilisateur | `alfred notify "Import terminé" --body "42 factures" --tone success` |
| Dans un passage : faire dire un retour par Alfred | `alfred notify "Paul attend une réponse" --body "Devis du portail" --say "Paul attend votre réponse sur le devis."` |
| Dans un passage : dire que le travail n’a pas pu se faire | `alfred notify "Connexion à la messagerie refusée" --failed` |
| Lancer une fonction en tâche de fond | `alfred job_start factures/importer --input '{"mois":"2026-12"}'` |
| Lancer ton script gardé, ou le mettre dans une automatisation | `alfred run scripts/<nom>.ts --input '{…}'` ; `alfred guide automatiser` |
| Suivre ou arrêter une tâche de fond | `alfred jobs`, `alfred jobs <id>`, `alfred job_cancel <id>` |

Alfred, dans sa conversation avec l’utilisateur, confie les documents, les images, les recherches et les tâches de fond (`alfred send_to_agent`) ; il garde les réunions, la voix et les notifications.

## Réunions

- `meeting_start` se lance seulement si l’utilisateur le demande. Sa demande vaut accord : pas de carte. Un agent ou sa tâche déléguée l’a si « Accès au micro » est coché sur sa fiche ; sinon, l’erreur dit quelle case cocher. En « Accord à chaque action », un autre agent qu’Alfred attend une carte, une fois par conversation. La commande rend la main en 5 s. Avec `waiting_for_consent`, l’écoute démarre toute seule dès l’accord : dis-le en une phrase et termine ton tour, sans la relancer. Un refus arrête tout. `notice` signale ce qui manque (modèle de transcription, son du système) : dis-le à l’utilisateur.
- La pastille montre « J’écoute la réunion » tant que l’écoute tourne. L’utilisateur peut l’arrêter d’un clic.
- Pendant l’écoute, la transcription arrive par morceaux de 30 secondes environ. Elle s’écrit sans toi : une fois l’écoute lancée, dis-le en une phrase et termine ton tour. `meeting_read` se lit une fois, quand l’utilisateur pose une question sur la réunion, jamais en boucle. Un long texte vient par parties : `next` donne la commande de la suite.
- Après `meeting_stop` ou `transcribe_audio`, la transcription et la séparation des voix finissent en arrière-plan. `alfred meetings` montre l’état (`transcribing`, `diarizing`, `ready`).
- Un compte rendu demandé par l’utilisateur : lis la transcription, puis écris-le dans ta réponse ou dans un fichier de ton dossier de travail.

## Exemple complet

```
alfred meeting_start --title "Comité produit"
```

Plus tard, à la demande de l’utilisateur :

```
alfred meeting_stop
alfred meeting_read
```

Puis un compte rendu court : décisions, actions avec leur responsable, questions ouvertes.

## Pour aller plus loin

- Une tâche de fond lance une fonction faite pour cela : elle rend `{ state, done }` à chaque étape (`alfred guide fonction`). Une fonction qui écrit attend une carte en « Accord à chaque action » seulement, comme `alfred run`.
- Les données des modules se lisent aussi par `alfred api` puis `alfred run` (`alfred guide lire`), et une table par `alfred db_query`.
