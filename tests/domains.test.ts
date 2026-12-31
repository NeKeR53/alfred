// L’interface suit le découpage du cœur (docs/domaines.md, « L’interface »), sur le modèle de
// `src-tauri/src/layering.rs`. `tests/domains.json` range chaque dossier de `src/` ; ce test relit les imports hors
// essais : aucun écart, aucun cercle entre fonctionnalités, aucune citation d’un domaine d’au-dessus (`order`), aucun
// fichier de plus de 1 000 lignes. Aucune exception.
import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { posix } from "node:path";
import ts from "typescript";
import { describe, expect, it } from "vitest";

interface Map_ {
  kernel: string[];
  platform: string[];
  shell: string[];
  assembly: string[];
  domains: Record<string, string[]>;
  /** Les domaines, du plus bas au plus haut : un domaine ne cite que ceux d’avant lui. */
  order: string[];
}

const read = (path: string) => readFileSync(path, "utf8");
const map: Map_ = JSON.parse(read("tests/domains.json"));

function walk(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const path = `${dir}/${name}`;
    if (statSync(path).isDirectory()) return name === "generated" ? [] : walk(path);
    return /\.tsx?$/.test(name) && !/\.test\.|\.test-helper\.|\.d\.ts$|testCore|settingsHarness/.test(name)
      ? [path]
      : [];
  });
}

function resolve(from: string, spec: string): string | null {
  if (!spec.startsWith(".")) return null;
  const base = posix.join(posix.dirname(from), spec);
  return (
    ["", ".ts", ".tsx", "/index.ts", "/index.tsx"]
      .map((end) => base + end)
      .find((path) => existsSync(path) && statSync(path).isFile()) ?? null
  );
}

/** Imports, ré-exports, `import()` et types importés d’un fichier. */
function imports(file: string, source: string): { spec: string; names: string[] }[] {
  const found: { spec: string; names: string[] }[] = [];
  const visit = (node: ts.Node) => {
    if ((ts.isImportDeclaration(node) || ts.isExportDeclaration(node)) && node.moduleSpecifier) {
      const bindings = ts.isImportDeclaration(node) ? node.importClause?.namedBindings : node.exportClause;
      const names =
        bindings && (ts.isNamedImports(bindings) || ts.isNamedExports(bindings))
          ? bindings.elements.map((element) => (element.propertyName ?? element.name).text)
          : [];
      found.push({ spec: (node.moduleSpecifier as ts.StringLiteral).text, names });
    } else if (
      ts.isCallExpression(node) &&
      node.expression.kind === ts.SyntaxKind.ImportKeyword &&
      node.arguments[0] &&
      ts.isStringLiteralLike(node.arguments[0])
    )
      found.push({ spec: node.arguments[0].text, names: [] });
    else if (ts.isImportTypeNode(node) && ts.isLiteralTypeNode(node.argument))
      found.push({ spec: (node.argument.literal as ts.StringLiteral).text, names: [] });
    ts.forEachChild(node, visit);
  };
  visit(ts.createSourceFile(file, source, ts.ScriptTarget.Latest, true));
  return found;
}

/** Dossier de premier niveau, ou fonctionnalité. */
const unit = (file: string) => {
  const parts = file.split("/");
  return parts[1] === "features" ? parts[2] : parts[1];
};
const featureNames = Object.values(map.domains).flat();
const isFeature = (name: string) => featureNames.includes(name);
const rank = (feature: string) => map.order.findIndex((domain) => map.domains[domain]?.includes(feature));
const CONTRACT = /^src\/features\/[^/]+\/(api|light)\.ts$/;
const CORE = /^src\/features\/[^/]+\/core\.ts$/;

function offences(files: { file: string; source: string }[]) {
  const found = new Set<string>();
  const links = new Map<string, Set<string>>();
  for (const { file, source } of files) {
    const from = unit(file);
    for (const { spec, names } of imports(file, source)) {
      const core = names.some((name) => name === "invoke" || name === "onNativeEvent");
      if (isFeature(from) && !CORE.test(file) && spec.startsWith("@tauri-apps")) found.add(`${file} → ${spec}`);
      const target = resolve(file, spec);
      if (!target) continue;
      const to = unit(target);
      if (isFeature(from) && !CORE.test(file) && target === "src/lib/native.ts" && core) found.add(`${file} → cœur`);
      // Un contrat n’offre que ce que tient sa fonctionnalité.
      if (CONTRACT.test(file) && to !== from && !["lib", "i18n"].includes(to)) found.add(`${file} → ${target}`);
      if (from === to) continue;
      let allowed: boolean;
      if (map.kernel.includes(from)) allowed = map.kernel.includes(to);
      else if (map.platform.includes(from)) allowed = [...map.kernel, ...map.platform].includes(to);
      else if (map.shell.includes(from)) allowed = [...map.kernel, ...map.platform, ...map.shell].includes(to);
      else if (map.assembly.includes(from)) allowed = true;
      else {
        allowed = !map.assembly.includes(to) && (!isFeature(to) || CONTRACT.test(target));
        if (isFeature(to)) {
          links.set(from, (links.get(from) ?? new Set()).add(to));
          if (rank(from) < rank(to)) allowed = false;
        }
      }
      if (!allowed) found.add(`${file} → ${target}`);
    }
  }
  return { found: [...found].sort(), cycles: inCycle(links) };
}

/** Les fonctionnalités qui se citent en rond. */
function inCycle(links: Map<string, Set<string>>) {
  const reach = (start: string) => {
    const seen = new Set<string>();
    const todo = [start];
    for (let next = todo.pop(); next; next = todo.pop())
      for (const other of links.get(next) ?? [])
        if (!seen.has(other)) {
          seen.add(other);
          todo.push(other);
        }
    return seen;
  };
  return [...links.keys()].filter((name) => reach(name).has(name)).sort();
}

const files = walk("src").map((file) => ({ file, source: read(file) }));

describe("domaines de l’interface", () => {
  it("chaque dossier de src/ a sa place, une seule", () => {
    const listed = [...map.kernel, ...map.platform, ...map.shell, ...map.assembly, ...featureNames].sort();
    const present = [...readdirSync("src").filter((name) => name !== "features"), ...readdirSync("src/features")];
    expect(listed).toEqual(present.sort());
  });

  it("chaque domaine est rangé dans l’ordre", () => {
    expect([...map.order].sort()).toEqual(Object.keys(map.domains).sort());
  });

  it("aucun lien interdit, aucun cercle", () => {
    const { found, cycles } = offences(files);
    expect(found, "Passe par `api.ts`, `core.ts` ou une prise (docs/domaines.md, « L’interface »).").toEqual([]);
    expect(cycles).toEqual([]);
  });

  it("aucun fichier de plus de 1 000 lignes", () => {
    const long = files.filter(({ source }) => source.split("\n").length > 1001).map(({ file }) => file);
    expect(long, "Un fichier par sujet.").toEqual([]);
  });

  it("refuse chaque écart (contre-épreuve)", () => {
    for (const [file, line] of [
      ["src/shell/store.ts", 'import { a } from "../features/agent/api";'],
      ["src/lib/native.ts", 'import { a } from "../shell/store";'],
      ["src/features/roster/store.ts", 'import { a } from "../agent/store";'],
      ["src/features/roster/store.ts", 'const a = () => import("../agent/AgentPage");'],
      ["src/features/roster/store.ts", 'import { a } from "../../app/AppShell";'],
      ["src/features/roster/store.ts", 'import { invoke } from "../../lib/native";'],
      ["src/features/roster/api.ts", 'export { a } from "../agent/api";'],
      ["src/features/space/store.ts", 'import { a } from "../agent/api";'],
    ] as const)
      expect(offences([{ file, source: line }]).found, `${line} dans ${file}`).toHaveLength(1);
    const circle = [
      { file: "src/features/clients/a.ts", source: 'import { a } from "../vault/api";' },
      { file: "src/features/vault/b.ts", source: 'import { b } from "../clients/api";' },
    ];
    expect(offences(circle).cycles).toEqual(["clients", "vault"]);
  });
});
