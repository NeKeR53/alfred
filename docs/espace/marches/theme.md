# Changer le thème
Quand : « un thème bleu nuit », « plus chaud ».

Un thème change les couleurs, la police et quelques variantes de toute l’application. Ce n’est pas une page : aucun module, aucun fichier de l’espace. Forme d’un thème, traduction d’une demande vague et règles de contraste : `docs/alfred/guides/theme.md`.

## Étapes

1. `alfred theme list` : le thème actif, les thèmes prêts et ceux de l’utilisateur. Un thème qui existe déjà et convient : passe à l’étape 5.
2. Pars du thème prêt le plus proche : `alfred theme read ardoise` (froid, bleuté), `sable` (chaud), `foret` (vert), `contraste-eleve` (lisible avant tout). Garde son JSON comme base.
3. Écris le thème : `name` (minuscules et tirets), `label` (le nom montré), `light` ET `dark` complets, en hexadécimal à 6 chiffres ; `fonts`, `signature`, `typography` si la demande en parle. Les arrondis sont fixes : si la demande en parle, dis-le.
4. `alfred theme check --json "@<fichier>"` avec `{"theme": …}`. Chaque problème dit la couleur et le fond fautifs : corrige-les tous, puis relance jusqu’à `ok`.
5. `alfred theme save --json "@<fichier>"` avec `{"theme": …, "use": true}` : enregistré et activé, l’écran change tout de suite. Un thème existant seul : `alfred theme use <name>`.
6. Dis à l’utilisateur ce que tu as changé, et comment revenir en arrière : le thème d’avant (`previous` dans la réponse), ou Réglages › Apparence › Thème. S’il ne voit pas l’accent du thème, l’espace a son propre accent (`note`) : propose `--accent default`.

## Exemple complet

« Fais-moi un thème bleu nuit. » → « Je prépare un thème Bleu nuit, clair et sombre. »

`.alfred/tmp/bleu-nuit.json` :

```json
{"use": true, "theme": {"format": "socle-theme/1", "name": "bleu-nuit", "label": "Bleu nuit",
 "light": {"surface": "#ffffff", "surface-side": "#eef2f8", "surface-raised": "#ffffff", "field": "#eef2f8",
  "hover": "#e2e8f2", "selected": "#d3ddec", "line": "#dbe2ec", "line-strong": "#bfcadb", "fg": "#141c2b",
  "fg-2": "#44506a", "fg-3": "#56627a", "accent": "#1f3f7a", "accent-fg": "#ffffff", "accent-text": "#1f3f7a",
  "info": "#1f3f7a"},
 "dark": {"surface": "#0f1626", "surface-side": "#141d30", "surface-raised": "#1a2439", "field": "#1f2a42",
  "hover": "#25314b", "selected": "#2e3b58", "line": "#243049", "line-strong": "#3a4866", "fg": "#e6ecf5",
  "fg-2": "#a9b6cc", "fg-3": "#8f9cb4", "accent": "#7ea2e6", "accent-fg": "#0b1220", "accent-text": "#9db9ee",
  "info": "#7ea2e6"},
 "signature": {"navIndicator": "bar"}}}
```

```
alfred theme save --json "@.alfred/tmp/bleu-nuit.json"
```

Réponse : `saved`, `active: "bleu-nuit"`, `previous: "neutre"`. Compte rendu : « J’ai créé et activé le thème Bleu nuit, en clair et en sombre. Pour revenir à l’ancien, dites-le-moi, ou choisissez Neutre dans Réglages › Apparence › Thème. »

## Pour aller plus loin

- Tous les tokens, les polices sûres, les variantes `signature`, les contrastes : `docs/alfred/guides/theme.md`.
- Le mode clair ou sombre et la densité sont des choix de l’utilisateur (Réglages › Apparence) : un thème donne toujours les deux modes.
