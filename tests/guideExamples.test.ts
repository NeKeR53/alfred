// Les exemples complets des guides de l’agent se compilent avec le SDK et la version installée de socle-ui : un modèle
// modeste recopie un exemple tel quel, une option fausse y devient une page fausse. Un exemple complet a ses imports et
// un `export default` ; un extrait (`…`) ou un morceau n’est pas contrôlé.
import { readdirSync, readFileSync } from "node:fs";
import ts from "typescript";
import { expect, it } from "vitest";

// TypeScript écrit ses chemins avec `/`, aussi sous Windows.
const root = process.cwd().replaceAll("\\", "/");
const markdown = (folder: string) =>
  readdirSync(`${root}/${folder}`)
    .filter((name) => name.endsWith(".md"))
    .map((name) => `${folder}/${name}`);
const guides = ["DESIGN.md", ...["docs/espace", "docs/espace/guides", "docs/espace/marches"].flatMap(markdown)];

/** Exemples complets, à l’endroit que le guide annonce juste avant (`modules/memo/pages/memo.tsx`), sinon à part. */
function examples() {
  const files = new Map<string, { code: string; from: string }>();
  for (const guide of guides) {
    const text = readFileSync(`${root}/${guide}`, "utf8");
    for (const [index, match] of [...text.matchAll(/^```(tsx?)\n([\s\S]*?)^```/gm)].entries()) {
      const [, extension, code] = match;
      const before = text.slice(0, match.index);
      const section = before.slice(before.lastIndexOf("\n#"));
      const announced = section.match(/modules\/[\w-]+\/[\w/-]+\.tsx?/g)?.at(-1);
      const complete = /^import /m.test(code) && /^export /m.test(code) && !/…\s*$/m.test(code);
      if (!complete) continue;
      const name = guide.replace(/\W+/g, "-");
      const apart = `${root}/.guides/${name}/modules/essai/pages/exemple-${index}.${extension}`;
      const path = `${root}/.guides/${name}/${announced}`;
      const from = `${guide}:${before.split("\n").length}`;
      files.set(announced && !files.has(path) ? path : apart, { code, from });
    }
  }
  // Les pages d’exemple (`alfred guide exemple <nom>`) sont des fichiers entiers.
  for (const name of readdirSync(`${root}/docs/espace/exemples`)) {
    const from = `docs/espace/exemples/${name}`;
    files.set(`${root}/.guides/exemples/modules/essai/pages/${name}`, {
      code: readFileSync(`${root}/${from}`, "utf8"),
      from,
    });
  }
  return files;
}

it("chaque exemple complet des guides se compile", { timeout: 60_000 }, () => {
  const files = examples();
  expect(files.size).toBeGreaterThan(20);
  const { config } = ts.readConfigFile(`${root}/tsconfig.app.json`, ts.sys.readFile);
  const { options } = ts.convertCompilerOptionsFromJson(config.compilerOptions, root);
  options.paths = { "@alfred/sdk": ["./src/sdk/index.ts"], "@alfred/kit": ["./src/kit/index.tsx"] };
  // Un exemple peut importer un fichier du module que le guide ne montre pas : ce qu’il en reçoit n’est pas typé.
  options.noImplicitAny = false;
  const host = ts.createCompilerHost(options);
  const { fileExists, readFile, getSourceFile, directoryExists } = host;
  const folders = new Set([...files.keys()].map((path) => path.slice(0, path.lastIndexOf("/"))));
  host.directoryExists = (path) => folders.has(path) || (directoryExists?.(path) ?? true);
  host.fileExists = (path) => files.has(path) || fileExists(path);
  host.readFile = (path) => files.get(path)?.code ?? readFile(path);
  host.getSourceFile = (path, languageVersion, ...rest) => {
    const example = files.get(path);
    return example
      ? ts.createSourceFile(path, example.code, languageVersion, true)
      : getSourceFile(path, languageVersion, ...rest);
  };
  const program = ts.createProgram([...files.keys(), `${root}/src/vite-env.d.ts`], options, host);
  const errors = [...files].flatMap(([path, { from }]) => {
    const source = program.getSourceFile(path);
    if (!source) return [`${from} : exemple non lu`];
    return [...program.getSyntacticDiagnostics(source), ...program.getSemanticDiagnostics(source)]
      .map((problem) => ({
        line: source.getLineAndCharacterOfPosition(problem.start ?? 0).line + 1,
        text: ts.flattenDiagnosticMessageText(problem.messageText, " "),
      }))
      .filter(({ text }) => !/^Cannot find module '\.{1,2}\//.test(text))
      .map(({ line, text }) => `${from}, ligne ${line} de l’exemple : ${text}`);
  });
  expect(errors).toEqual([]);
});
