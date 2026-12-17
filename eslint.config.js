// ESLint ne sert qu’à React Compiler : toute la mise en forme et le reste des règles sont à Biome (`biome.json`).
// Les règles du compilateur d’eslint-plugin-react-hooks font tourner babel-plugin-react-compiler sur chaque fichier.
// Toute fonction qu’il refuse est une erreur : syntaxe qu’il ne sait pas compiler (`todo`, `unsupported-syntax`),
// lecture ou écriture de `ref.current` pendant le rendu (`refs`), mutation des props ou de l’état (`immutability`),
// règles des hooks… Le test `tests/reactCompilerBailouts.test.ts` le vérifie aussi avec le plugin de build.
// Même périmètre que `reactCompiler.ts`. Les dépendances des hooks restent à Biome (`useExhaustiveDependencies`).
import tsParser from "@typescript-eslint/parser";
import reactHooks from "eslint-plugin-react-hooks";

const compilerRules = [
  "component-hook-factories",
  "config",
  "error-boundaries",
  "gating",
  "globals",
  "hooks",
  "immutability",
  "incompatible-library",
  "invariant",
  "preserve-manual-memoization",
  "purity",
  "refs",
  "rule-suppression",
  "set-state-in-render",
  "static-components",
  "syntax",
  "todo",
  "unsupported-syntax",
  "use-memo",
  "void-use-memo",
];

export default [
  { ignores: ["**/*", "!src/", "!src/**/*.ts", "!src/**/*.tsx", "!src/**/"] },
  {
    files: ["src/**/*.{ts,tsx}"],
    ignores: ["src/runtime/**", "src/kit/**", "src/sdk/**", "src/**/*.test.{ts,tsx}", "src/**/*.test-helper.{ts,tsx}", "src/**/settingsHarness.tsx"],
    languageOptions: { parser: tsParser, parserOptions: { ecmaFeatures: { jsx: true } } },
    plugins: { "react-hooks": reactHooks },
    rules: Object.fromEntries(compilerRules.map((rule) => [`react-hooks/${rule}`, "error"])),
  },
];
