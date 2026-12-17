/** Fichiers que compile React Compiler (`reactCompiler.ts`) : tout `src/`, hors runtime des pages et tests. */
import { fileURLToPath } from "node:url";

/**
 * Chemin comparable sous macOS, Linux et Windows : barres obliques, et sous Windows sans casse (`C:` ou `c:`). Sous
 * Windows, `URL.pathname` donnait `/D:/…/src/` et Vite des chemins `D:/…` : aucun fichier ne passait par le
 * compilateur, ni dans les tests ni dans l’app.
 */
function comparable(path: string, windows: boolean): string {
  const slashed = path.replace(/\\/g, "/");
  return windows ? slashed.toLowerCase() : slashed;
}

/** Le fichier passe-t-il par React Compiler, pour un dossier `src/` donné ? */
export function compiledUnder(srcDir: string, filename: string, windows = process.platform === "win32"): boolean {
  if (/\.test(-helper)?\.tsx?$|settingsHarness\.tsx$/.test(filename)) return false;
  const root = comparable(srcDir.endsWith("/") || srcDir.endsWith("\\") ? srcDir : `${srcDir}/`, windows);
  const file = comparable(filename, windows);
  const pageRuntime = ["runtime/", "kit/", "sdk/"].map((folder) => `${root}${folder}`);
  return file.startsWith(root) && !pageRuntime.some((folder) => file.startsWith(folder));
}

let srcDir: string | undefined;

export function compiledByReact(filename: string): boolean {
  srcDir ??= fileURLToPath(new URL("./src/", import.meta.url));
  return compiledUnder(srcDir, filename);
}

/** Options de babel-plugin-react-compiler (`reactCompiler.ts`), lues aussi par `tests/reactCompilerBailouts.test.ts`. */
export const reactCompilerOptions = { target: "19", sources: compiledByReact } as const;
