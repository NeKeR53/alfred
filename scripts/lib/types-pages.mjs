// Les types qu’une page peut écrire : socle-ui installé, `@alfred/kit` et `@alfred/sdk`, ouverts une fois par script.
import ts from "typescript";

export const ROOT = `${process.cwd()}/`;
export const SOCLE = `${ROOT}node_modules/socle-ui/`;
export const KIT = "@alfred/kit";
export const ENTRIES = {
  "socle-ui": "dist/index.d.ts",
  "socle-ui/markdown": "dist/entries/markdown.d.ts",
  "socle-ui/markdown-editor": "dist/entries/markdown-editor.d.ts",
};

export function openTypes() {
  const program = ts.createProgram(
    [...Object.values(ENTRIES).map((file) => SOCLE + file), `${ROOT}src/kit/index.tsx`, `${ROOT}src/sdk/index.ts`],
    {
      jsx: ts.JsxEmit.ReactJSX,
      lib: ["lib.es2023.d.ts", "lib.dom.d.ts", "lib.dom.iterable.d.ts"],
      module: ts.ModuleKind.ESNext,
      moduleResolution: ts.ModuleResolutionKind.Bundler,
      skipLibCheck: true,
      strict: true,
      noEmit: true,
      target: ts.ScriptTarget.ES2022,
    },
  );
  /** Déclaré par le socle, le kit ou le SDK, donc pas par React ni le navigateur. */
  const ours = (node) => /\/socle-ui\/dist\/|\/src\/(kit|sdk)\//.test(node?.getSourceFile().fileName ?? "");
  return { program, checker: program.getTypeChecker(), ours };
}
