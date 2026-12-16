# Thèmes : forme, règles et traduction d’une demande

Les étapes sont dans `alfred guide theme`. Ce guide donne le détail.

## Où vit un thème

- Thèmes prêts : livrés avec l’application (`neutre`, `contraste-eleve`, `ardoise`, `sable`, `foret`). On les lit, on ne les modifie pas ; leur nom est réservé.
- Thèmes de l’utilisateur : un fichier JSON par thème, `<name>.json`, dans le dossier des thèmes des données de l’application (`folder` dans `alfred theme list`). Ils valent pour tous les espaces. Ne l’écris jamais toi-même : `alfred theme save` vérifie, écrit et met l’écran à jour.
- Thème actif : une préférence de l’utilisateur, changée par `alfred theme use` ou dans Réglages → Apparence → Thème.
- L’utilisateur peut aussi l’ouvrir dans l’éditeur : Réglages → Apparence → Thèmes, le modifier, l’exporter ou le supprimer.

## Forme d’un thème (`socle-theme/1`)

```json
{
  "format": "socle-theme/1",
  "name": "bleu-nuit",
  "label": "Bleu nuit",
  "light": { "surface": "…", "fg": "…", "accent": "…" },
  "dark": { "surface": "…", "fg": "…", "accent": "…" },
  "fonts": { "sans": "…", "mono": "…" },
  "signature": { "navIndicator": "bar", "tabs": "underline", "tableHeader": "tinted", "buttonSecondary": "outline", "focusRing": "thick" },
  "typography": { "headingWeight": "700" }
}
```

- `name` : minuscules sans accent, chiffres et tirets, 64 caractères au plus. C’est le nom du fichier.
- `label` : le nom montré à l’utilisateur, en français, avec ses accents.
- `light` et `dark` : toujours les deux, chacun avec ces 15 couleurs en hexadécimal à 6 chiffres :

| Token | Rôle |
| --- | --- |
| `surface` | fond des pages |
| `surface-side` | fond du menu de gauche et des zones latérales |
| `surface-raised` | fond des cartes, menus, fenêtres |
| `field` | fond des champs |
| `hover`, `selected` | survol, élément choisi |
| `line`, `line-strong` | traits fins, traits marqués |
| `fg`, `fg-2`, `fg-3` | texte principal, secondaire, discret |
| `accent` | couleur de marque : boutons principaux, éléments actifs |
| `accent-fg` | texte posé sur `accent` |
| `accent-text` | accent écrit en texte sur le fond (liens) |
| `info` | messages d’information (souvent l’accent) |

  Facultatif : `success`, `warning`, `danger`, `danger-fg`, `running`, `scrim`, `tree-line`, `focus`, `highlight`, `table-head-bg`, les `side-*` (menu de gauche), `primary`, `primary-fg`, les `tip-*` (infobulles), `shadow-sm`/`md`/`lg`, `chart-1` à `chart-8`, `chart-seq-1` à `chart-seq-5`. Absents, ils suivent le thème ou gardent leur valeur neutre, déjà lisible.
- Pas de `radius` : les arrondis sont fixes, les mêmes pour tous les thèmes. Un thème qui en donne est signalé par `alfred theme check` ; retire la clé.
- `fonts.sans` et `fonts.mono` : une des piles sûres, recopiée telle quelle. Rien d’autre ne se charge.
  - Segoe : `"Segoe UI Variable Text", "Segoe UI Variable", "Segoe UI", system-ui, sans-serif`
  - Inter : `"Inter", "Inter Variable", system-ui, sans-serif`
  - Mono : `ui-monospace, "SF Mono", "Cascadia Code", Consolas, monospace`
  - Police du système : n’écris pas `fonts`.
- `signature` : variantes, chacune facultative ; absente, le rendu neutre (`fill`, `pill`, `plain`, `fill`, `thin`).
- `typography.headingWeight` : graisse des titres, `"600"` par défaut, `"700"` pour des titres plus marqués.

Une valeur qui n’est ni une couleur simple, ni une pile de polices simples est refusée : jamais d’`url()`, de `var()` ni de texte libre.

## Traduire une demande vague

| L’utilisateur dit | Tu changes |
| --- | --- |
| une couleur (« bleu nuit », « vert sapin ») | `accent`, `accent-text`, `info` dans cette teinte ; fonds et textes légèrement teintés de la même couleur |
| « sombre », « nuit » | les fonds de `dark` profonds et teintés ; `light` reste clair : l’utilisateur choisit le mode dans Réglages |
| « chaud », « doux » | fonds crème ou sable, accent ocre, brique ou terre |
| « froid », « sobre », « pro » | gris bleutés, accent acier ou marine |
| « arrondi », « carré », « net » | rien : les arrondis sont fixes, un thème ne les change pas. Dis-le |
| « compact » | rien dans le thème : la densité est un réglage (Réglages → Apparence → Densité, compacte par défaut). Dis-le |
| « gros texte », « plus lisible » | `--textScale 1.1` à `1.2` sur `alfred theme use`, et peut-être `contraste-eleve` |
| « marqué », « affirmé » | `signature` : `navIndicator: "bar"`, `tabs: "underline"`, `tableHeader: "tinted"` ; `headingWeight: "700"` |
| « comme Windows » | police Segoe |

Pars toujours d’un thème prêt (`alfred theme read`), puis change ce que la demande touche. Une demande qui n’a qu’une couleur : garde tout le reste du thème de départ.

## Contrastes

Chaque texte doit atteindre 4,5:1 (WCAG AA) sur chaque fond où il est posé :

- `fg`, `fg-2` sur `surface`, `surface-side`, `surface-raised` ; `fg` aussi sur `field` ; `fg-3` sur `surface` et `surface-raised` ;
- `accent-text` sur `surface` et `surface-raised` ; `accent-fg` sur `accent` ;
- les contrôles de l’éditeur : texte sur l’accent, accent clair, texte du menu de gauche.

`alfred theme check` les calcule et nomme chaque paire en défaut avec son rapport. Pour corriger :

- en clair, fonce le texte (ou éclaircis le fond) ; en sombre, éclaircis le texte (ou fonce le fond) ;
- un accent trop clair pour du texte blanc : fonce `accent`, ou mets `accent-fg` presque noir ;
- garde la teinte, change la luminosité par pas de 10 % environ, puis relance `alfred theme check`.

## Activer, revenir en arrière

- `alfred theme use <name>` : l’écran change tout de suite, dans toutes les fenêtres. La réponse donne `previous` et `undo`, la commande pour revenir au thème d’avant.
- L’accent de l’espace (Réglages → Apparence → Accent) passe avant celui du thème. La réponse le signale (`note`) : `--accent default` rend l’accent du thème, seulement si l’utilisateur le veut.
- Remplacer un thème existant de l’utilisateur : `replace: true` dans `alfred theme save`, seulement s’il l’a demandé. Le supprimer : il le fait dans Réglages → Apparence → Thèmes.
