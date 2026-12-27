import { defineConfig } from "vitest/config";
import { reactWithCompiler } from "./reactCompiler";
import { alias } from "./vite.config";

export default defineConfig({
  plugins: [reactWithCompiler()],
  resolve: { alias },
  test: {
    environment: "jsdom",
    include: ["tests/**/*.test.{ts,tsx}", "src/**/*.test.{ts,tsx}"],
    // Le crochet des outils React avant `react-dom`, que `setup.ts` charge : budgets de rendu.
    setupFiles: ["./tests/support/reactCommits.ts", "./tests/setup.ts"],
    restoreMocks: true,
    clearMocks: true,
    // jsdom fournit `localStorage` aux tests ; celui, expérimental, de Node ne sert pas et avertit à chaque worker.
    execArgv: ["--no-experimental-webstorage"],
    // Les fichiers déjà compilés se relisent sur le disque. La clé tient au contenu du fichier, à cette configuration et
    // à celle de React Compiler. La CI repart toujours de zéro.
    experimental: { fsModuleCache: !process.env.CI, fsModuleCachePath: ".cache/vitest" },
  },
});
