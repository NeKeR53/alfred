import react from "@vitejs/plugin-react";
import { compiledByReact } from "./reactCompilerPaths";

/**
 * React Compiler (babel-plugin-react-compiler 1.0) : mémoïse au build les composants et les hooks d’Alfred (rendus,
 * valeurs, fonctions, éléments JSX), sans `useMemo`, `useCallback` ni `memo` écrits à la main. Seulement le code
 * d’Alfred (`src/`), jamais `node_modules`. Le runtime des pages (`src/runtime`, `src/kit`, `src/sdk`) en est exclu :
 * il est servi aux cadres par une carte d’imports qui ne connaît pas `react/compiler-runtime`. Les tests passent par
 * le même compilateur que l’app, mais leurs propres fichiers (`*.test.*`, `*.test-helper.*`, faux stores) restent hors
 * compilation.
 */
export const reactCompilerOptions = { target: "19", sources: compiledByReact } as const;

export function reactWithCompiler() {
  return react({ babel: { plugins: [["babel-plugin-react-compiler", reactCompilerOptions]] } });
}
