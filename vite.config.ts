import { readFileSync } from "node:fs";
import { fileURLToPath, URL } from "node:url";
import { defineConfig, type Plugin } from "vite";
import { reactWithCompiler } from "./reactCompiler";

export const alias = {
  "@alfred/sdk": fileURLToPath(new URL("./src/sdk/index.ts", import.meta.url)),
};

/**
 * socle-ui arrive par yalc ou par `scripts/socle-fetch.mjs` : une nouvelle version ne change pas toujours
 * `pnpm-lock.yaml`, et Vite garderait son ancienne copie pré-compilée. La signature de `yalc.lock` nomme le cache ;
 * sans yalc, le commit `SOCLE_UI_REF` de la CI, celui que `socle-fetch` installe. Chaque version a son cache.
 */
function socleSignature(): string {
  try {
    const lock = JSON.parse(readFileSync(new URL("./yalc.lock", import.meta.url), "utf8"));
    const signature = lock.packages?.["socle-ui"]?.signature;
    if (signature) return String(signature);
  } catch {
    // Pas de yalc : socle-ui vient de socle-fetch.
  }
  try {
    const ci = readFileSync(new URL("./.github/workflows/ci.yml", import.meta.url), "utf8");
    const ref = ci.match(/^\s*SOCLE_UI_REF:\s*([0-9a-f]{40})/m)?.[1];
    return ref ? `ref-${ref.slice(0, 12)}` : "npm";
  } catch {
    return "npm";
  }
}

const socleNamesModule = "virtual:socle-component-names";

/** Noms publics exportés par socle-ui : `export { Fs as Table, … }` en fin de module. */
function socleExports(code: string) {
  const exported = /export\s*\{([^}]*)\}\s*;?\s*$/.exec(code)?.[1] ?? "";
  return exported
    .split(",")
    .map((part) => part.trim().split(/\s+as\s+/))
    .map(([local, name = local]) => name)
    .filter((name) => /^[A-Z][a-z]/.test(name));
}

/** Liste des composants de socle-ui, pour que le moniteur de performance sépare ceux du socle de ceux d’Alfred. */
function socleComponentNamesPlugin(): Plugin {
  return {
    name: "alfred-socle-component-names",
    resolveId: (id) => (id === socleNamesModule ? `\0${socleNamesModule}` : undefined),
    async load(id) {
      if (id !== `\0${socleNamesModule}`) return undefined;
      const entry = (await this.resolve("socle-ui"))?.id;
      const names = entry ? socleExports(readFileSync(entry.split("?")[0], "utf8")) : [];
      return `export default ${JSON.stringify(names)};`;
    },
  };
}

/**
 * Release : React de production, le plus rapide ; le moniteur y compte les rendus sans leur durée. Build de
 * diagnostic (`vite build --mode diagnostic`, `pnpm tauri:diagnostic`) : React de profilage, qui chronomètre chaque
 * composant. Dans les deux cas, les noms des fonctions restent à la minification (nom de chaque composant).
 */
function performanceBuildPlugin(): Plugin {
  return {
    name: "alfred-performance-build",
    config(_config, { command, mode }) {
      const version = JSON.parse(readFileSync(new URL("./package.json", import.meta.url), "utf8")).version;
      const profiling = command === "build" && mode === "diagnostic";
      return {
        esbuild: command === "build" ? { keepNames: true } : undefined,
        resolve: profiling
          ? { alias: [{ find: /^react-dom\/client$/, replacement: "react-dom/profiling" }] }
          : undefined,
        define: {
          "import.meta.env.VITE_ALFRED_VERSION": JSON.stringify(version),
          ...(command === "build"
            ? { "import.meta.env.VITE_REACT_PROFILING": JSON.stringify(profiling ? "1" : "0") }
            : {}),
        },
      };
    },
  };
}

/**
 * Un contrat de fonctionnalité (`features/<nom>/api.ts`) reprend des modules de poids très différents. Sans ceci,
 * Rollup garde dans le premier chargement chaque module qu’un contrat cite, même quand rien n’en est utilisé : le
 * formulaire d’un agent partait avec la fenêtre. Un module d’une fonctionnalité n’entre que si quelque chose s’en sert ;
 * aucun n’est importé pour son seul effet (l’inscription à la coquille est dans `src/app/register.ts`).
 */
function featureTreeShakingPlugin(): Plugin {
  return {
    name: "alfred-feature-tree-shaking",
    enforce: "pre",
    async resolveId(source, importer, options) {
      if (!source.startsWith(".")) return undefined;
      const found = await this.resolve(source, importer, { ...options, skipSelf: true });
      return found && /\/src\/features\/.+\.tsx?$/.test(found.id) ? { ...found, moduleSideEffects: false } : undefined;
    },
  };
}

export default defineConfig({
  cacheDir: `node_modules/.vite/socle-${socleSignature()}`,
  plugins: [reactWithCompiler(), socleComponentNamesPlugin(), performanceBuildPlugin(), featureTreeShakingPlugin()],
  resolve: { alias },
  clearScreen: false,
  // Deux entrées : la fenêtre principale (et ses fenêtres de page) et les fenêtres flottantes (pastille et calque
  // « Montre-moi »), qui chargent un bundle à part, sans la coquille.
  build: {
    rollupOptions: {
      input: {
        main: fileURLToPath(new URL("./index.html", import.meta.url)),
        pill: fileURLToPath(new URL("./pill.html", import.meta.url)),
      },
    },
  },
  server: {
    port: 14730,
    strictPort: true,
    // Les worktrees des agents (`.claude/worktrees/<branche>`) sont des copies du dépôt : les surveiller faisait
    // recharger l’app de développement à chaque branche créée, et leur `tsconfig.json` vidait le cache de Vite, qui
    // recompilait ensuite chaque page à sa visite suivante.
    watch: { ignored: ["**/src-tauri/**", "**/.claude/**"] },
    // Les pages chargées à part (`lazy`) sont compilées dès le lancement de `pnpm tauri dev`, pas au premier clic :
    // sans cela, la première visite de Plugins attendait la compilation de ses 27 fichiers par Babel et React Compiler
    // (2 s sur Linux, 0,3 s pour Activité ; 30 ms et 4 ms une fois précompilées). `tauri dev` compile le cœur Rust
    // pendant ce temps : la fenêtre s’ouvre sur des pages prêtes. Sans effet sur la release (`vite build`).
    warmup: {
      clientFiles: [
        "./src/features/modules/page/ModulesView.tsx",
        "./src/features/activity/ActivityPage.tsx",
        "./src/app/SettingsModal.tsx",
        "./src/app/welcome/Accueil.tsx",
      ],
    },
  },
  envPrefix: ["VITE_", "TAURI_ENV_*"],
});
