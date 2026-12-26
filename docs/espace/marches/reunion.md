# Réunion
Quand : écouter une réunion, la montrer, dire qui parle, la réécouter, écrire son compte rendu.

## Étapes

1. L’utilisateur demande l’écoute : `alfred meeting_start --title "Point équipe"`. Jamais sans sa demande ; elle vaut accord.
2. Dis en une phrase que l’écoute tourne, puis termine ton tour. La transcription s’écrit et s’affiche sans toi.
3. À sa demande, montre la réunion, nomme les voix ou réponds à ses questions avec les commandes du tableau.
4. Il demande la fin : `alfred meeting_stop`. La transcription et les voix se terminent en arrière-plan ; `alfred meetings` donne l’état (`transcribing`, `diarizing`, `ready`).
5. Il demande un compte rendu : lis tout (`alfred meeting_read`), écris-le (`alfred meeting_summary`), montre-le (`alfred meeting_show --view summary`). Ne le recopie pas.

| Besoin | Commande |
| --- | --- |
| Montrer la réunion | `alfred meeting_show` (une carte ici), `--where center` (en grand s’il vient de le demander, sinon une notification), `--where closed` |
| Lire la transcription | `alfred meeting_read` (la réunion en cours, sinon la plus récente) |
| Dire qui parle | `alfred meeting_name "Paul"` (celui qui vient de parler), `--who "Locuteur 2"`, `--who 12:03` |
| Corriger une seule phrase | `alfred meeting_name "Claire" --only 12:03` |
| Réunir deux voix, annuler | `alfred meeting_join "Locuteur 3" "Paul"`, `alfred meeting_undo` |
| Faire réécouter une voix | `alfred meeting_play --who "Locuteur 2"` |
| Voir les voix, ici et gardées | `alfred meeting_voices` |
| Dire qui est présent | `alfred meeting_people --count 4`, `--people '["Paul","Claire"]'` |
| Corriger ou oublier une voix gardée | `alfred voice_rename "Pol" "Paul"`, `alfred voice_forget "Paul"` |
| Retrouver une réunion | `alfred meetings`, `alfred meetings --text "budget"` |

## À savoir

- `waiting_for_consent` : l’écoute démarre seule dès l’accord, ne la relance pas. `notice` dit ce qui manque (modèle, son du système) : dis-le. Un agent écoute si « Accès au micro » est coché sur sa fiche.
- N’invente jamais un nom : demande, ou laisse « Locuteur 2 ». Un nom vaut même avant la séparation des voix.
- `--remember true` garde la voix pour les prochaines réunions. C’est une donnée biométrique : seulement si l’utilisateur l’a dit clairement. Sinon, omets-le : Alfred lui pose la question.
- Ce que l’utilisateur dit à Alfred n’entre pas dans la transcription. La visio l’entend, sauf s’il y coupe son micro.
- Un long texte vient par parties : `next` donne la suite. Lis-le pour une question, jamais en boucle.

## Exemple complet

```
alfred meeting_start --title "Comité produit"
```

Plus tard, à la demande de l’utilisateur :

```
alfred meeting_name "Paul"
alfred meeting_stop
alfred meeting_read
alfred meeting_summary "Le budget de mars est validé." --decisions '["Dépenses de mars validées"]' --actions '[{"task":"Envoyer le devis","owner":"Paul"}]'
alfred meeting_show --view summary
```
