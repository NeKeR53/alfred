# Banc de construction

Un modèle ouvert modeste reçoit des demandes d’utilisateur, dans un vrai cœur d’Alfred et un espace temporaire. Un juge
sans modèle regarde le résultat : page affichée, fonction appelée, automatisation lancée. Il ne regarde jamais la façon
de faire. La CI ne lance pas ce banc.

## Lancer

```
scripts/banc/binaires.sh                                       # compile `coeur` et `alfred` (une fois par version)
node scripts/banc/banc.mjs --etiquette essai --essais 2        # toutes les demandes, deux fois
node scripts/banc/banc.mjs --etiquette essai --demandes page-simple,fonction --premier 3
node scripts/banc/banc.mjs --etiquette corriges --corriges     # le juge contre des réponses justes, sans modèle
node scripts/banc/lire.mjs essai/page-simple-1                 # relire un essai, même en cours
```

Le modèle (`modeles/`, deux fichiers GGUF) et `llama-server` (`llama/`, version officielle b13368 ou plus récente) sont
dans `~/.cache/alfred-banc/` : environ 35 Go. `lib/modele.mjs` donne la source et les réglages. Supprimer ce dossier les
retire. Un essai prend 20 à 30 minutes sur un Mac de 24 Go, un
passage complet quatre à cinq heures. Un essai s’arrête à 30 000 jetons écrits (`--jetons`) : la charge du poste ne
change pas le budget. Le fichier `~/.cache/alfred-banc/arret` arrête le banc entre
deux essais ; `--reprendre` complète un passage interrompu. Les résultats sont dans
`resultats/<etiquette>.json`, les traces dans `~/.cache/alfred-banc/essais/<etiquette>/`.

Comparer deux versions : figer l’ancienne (`git worktree`, puis `binaires.sh <dossier>`) et la passer par `--code` et
`--binaires`. Même modèle, mêmes demandes.

## Ce que le banc isole

- L’espace, la maison et les réglages sont temporaires. L’Alfred installé et l’espace de l’utilisateur ne servent pas.
- Les données et le service « Guichet » sont inventés. Rien ne sort du poste.
- Le modèle laisse passer les autres travaux : il attend si `/tmp/alfred-mesure-en-cours` existe, si la mémoire manque
  ou si trois compilations Rust tournent (`lib/relais.mjs`). Cette attente n’est pas comptée.

## Ajouter une demande

Une entrée dans `demandes.mjs`, un espace de départ dans `departs/` s’il en faut un, et une réponse juste dans
`corriges/`. Lancer `--corriges` : une demande sans réponse juste acceptée ne mesure rien. Ne pas reprendre le sujet
d’un exemple des guides : le modèle le recopierait.
