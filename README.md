# Alfred

Alfred est une application de bureau (Tauri 2, React 19) livrée vide : l’utilisateur la construit en parlant à un agent
de code (Claude Code, Codex ou OpenCode). Pages, fonctions, tables, clients, webhooks et planifications vivent dans un
dossier d’espace sous git, rangé par modules ; chaque tour d’agent y fait un commit que l’on peut annuler.

## Développement

Prérequis : Node.js, pnpm, git, Rust stable et les dépendances système de Tauri 2.

socle-ui (le design system, dépôt NeKeR53/app-design) n’est pas dans ce dépôt. Sur un poste sans yalc, une fois
après chaque changement de `SOCLE_UI_REF` (`.github/workflows/ci.yml`), le récupérer et le construire au commit
épinglé, comme la CI :

```bash
node scripts/socle-fetch.mjs
pnpm install
pnpm tauri dev
```

`pnpm dev` et `pnpm build` refusent une socle-ui plus ancienne que celle du dépôt, et donnent ces commandes : `git pull`
seul ne la met pas à jour.

L’interface est servie sur `http://localhost:14730` et le backend écoute sur le port `14731`. En développement, un
navigateur ouvert sur `http://localhost:14730` passe par le même backend (pont HTTP réservé au développement).

Vérifications :

```bash
npx tsc -b
pnpm exec biome check src
pnpm exec vitest run
cd src-tauri && cargo test --lib && cargo clippy --all-targets
```

## Construction

```bash
pnpm tauri build
```

La signature et la notarisation sont décrites dans [docs/publication.md](docs/publication.md).

## Documents

- [DESIGN.md](DESIGN.md) : règles de présentation, reprises de l’application OneApp.
- [docs/espace/AGENTS.md](docs/espace/AGENTS.md) : guide de l’agent, recopié dans chaque espace.
- [docs/espace/SDK.md](docs/espace/SDK.md) : SDK des pages et des fonctions (`@alfred/sdk`).
- [docs/publication.md](docs/publication.md) : livrer une version signée.
- [docs/modeles.md](docs/modeles.md) : modèles locaux, cache Hugging Face, passage par un Artifactory.
