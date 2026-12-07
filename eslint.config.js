// ESLint ne sert qu’à React Compiler : toute la mise en forme et le reste des règles sont à Biome (`biome.json`).
// Un composant que le compilateur ne peut pas optimiser (lecture de `ref.current` pendant le rendu, mutation des
// props ou de l’état, règles des hooks) est une erreur. Même périmètre que `reactCompiler.ts`.
import tsParser from "@typescript-eslint/parser";
import reactCompiler from "eslint-plugin-react-compiler";

export default [
  { ignores: ["**/*", "!src/", "!src/**/*.ts", "!src/**/*.tsx", "!src/**/"] },
  {
    files: ["src/**/*.{ts,tsx}"],
    ignores: ["src/runtime/**", "src/kit/**", "src/sdk/**", "src/**/*.test.{ts,tsx}", "src/**/*.test-helper.{ts,tsx}", "src/**/settingsHarness.tsx"],
    languageOptions: { parser: tsParser, parserOptions: { ecmaFeatures: { jsx: true } } },
    plugins: { "react-compiler": reactCompiler },
    rules: { "react-compiler/react-compiler": "error" },
  },
];
