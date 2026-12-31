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

interface Import {
  spec: string;
  names: string[];
  /** Ce qui est pris à l’exécution ; `*` : le fichier entier. Vide pour un import de type. */
  values: string[];
}

/** Imports, ré-exports, `import()` et types importés d’un fichier. */
function imports(file: string, source: string): Import[] {
  const found: Import[] = [];
  const visit = (node: ts.Node) => {
    if ((ts.isImportDeclaration(node) || ts.isExportDeclaration(node)) && node.moduleSpecifier) {
      const bindings = ts.isImportDeclaration(node) ? node.importClause?.namedBindings : node.exportClause;
      const named = bindings && (ts.isNamedImports(bindings) || ts.isNamedExports(bindings)) ? bindings : null;
      const elements = [...(named?.elements ?? [])];
      const names = elements.map((element) => (element.propertyName ?? element.name).text);
      const typeOnly = ts.isImportDeclaration(node) ? node.importClause?.isTypeOnly : node.isTypeOnly;
      const values = typeOnly
        ? []
        : named && !(ts.isImportDeclaration(node) && node.importClause?.name)
          ? elements
              .filter((element) => !element.isTypeOnly)
              .map((element) => (element.propertyName ?? element.name).text)
          : ["*"];
      found.push({ spec: (node.moduleSpecifier as ts.StringLiteral).text, names, values });
    } else if (
      ts.isCallExpression(node) &&
      node.expression.kind === ts.SyntaxKind.ImportKeyword &&
      node.arguments[0] &&
      ts.isStringLiteralLike(node.arguments[0])
    )
      found.push({ spec: node.arguments[0].text, names: [], values: ["*"] });
    else if (ts.isImportTypeNode(node) && ts.isLiteralTypeNode(node.argument))
      found.push({ spec: (node.argument.literal as ts.StringLiteral).text, names: [], values: [] });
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
/** Les adaptateurs : `core.ts` d’une fonctionnalité, de la fenêtre principale, et ceux de la coquille par sujet. */
const CORE = /^src\/(features\/[^/]+\/core|app\/core|shell\/core\/[^/]+)\.ts$/;
/**
 * À part : `sdk`, `kit` et `runtime` tournent dans la page d’un module, un document isolé qui n’a ni le cœur, ni Tauri,
 * ni le stockage de l’application. Ils ne parlent qu’à leur fenêtre hôte : ce sont eux l’adaptateur de la page.
 */
const PAGE = /^src\/(sdk|kit|runtime)\//;
/** Ce que tout fichier prend à `lib/native` : les choix de fichier et de dossier, ouvrir au-dehors, et l’erreur du cœur. */
const COMMON = ["AlfredError", "inTauri", "openExternal", "pickFile", "pickFiles", "pickFolder", "pickSaveFile"];
/** Ce que le navigateur offre hors de l’écran : stockage, réseau, son et fils de calcul. */
const BROWSER = [
  "localStorage",
  "sessionStorage",
  "indexedDB",
  "XMLHttpRequest",
  "WebSocket",
  "EventSource",
  "Worker",
  "SharedWorker",
  "Audio",
  "AudioContext",
  "OfflineAudioContext",
  "AudioWorkletNode",
];

/** Les noms du navigateur qu’un fichier emploie, hors noms de propriété et de déclaration. */
function browser(file: string, source: string): string[] {
  const found: string[] = [];
  const global = (node: ts.Expression) => ts.isIdentifier(node) && /^(window|globalThis|self)$/.test(node.text);
  const visit = (node: ts.Node) => {
    if (ts.isTypeNode(node)) return;
    if (ts.isPropertyAccessExpression(node)) {
      const name = node.name.text;
      if (name === "clipboard" && /(^|\.)navigator$/.test(node.expression.getText())) found.push("navigator.clipboard");
      if (global(node.expression) && (BROWSER.includes(name) || name === "fetch")) found.push(name);
    } else if (ts.isIdentifier(node) && BROWSER.includes(node.text)) {
      const parent = node.parent;
      const named = (parent as { name?: ts.Node; propertyName?: ts.Node }).name === node;
      if (!(named && !ts.isShorthandPropertyAssignment(parent))) found.push(node.text);
    } else if (ts.isCallExpression(node) && ts.isIdentifier(node.expression) && node.expression.text === "fetch")
      found.push("fetch");
    ts.forEachChild(node, visit);
  };
  visit(ts.createSourceFile(file, source, ts.ScriptTarget.Latest, true));
  return found;
}

/** La technique hors prise : le cœur, Tauri et le navigateur ne se touchent que dans un `core.ts` ou dans `lib`. */
function outsideAdapters(files: { file: string; source: string }[]) {
  const found = new Set<string>();
  for (const { file, source } of files) {
    if (CORE.test(file) || PAGE.test(file) || file.startsWith("src/lib/")) continue;
    for (const { spec, values } of imports(file, source)) {
      if (spec.startsWith("@tauri-apps") && values.length > 0) found.add(`${file} → ${spec}`);
      if (resolve(file, spec) !== "src/lib/native.ts") continue;
      for (const name of values) if (!COMMON.includes(name)) found.add(`${file} → lib/native : ${name}`);
    }
    for (const name of browser(file, source)) found.add(`${file} → ${name}`);
  }
  return [...found].sort();
}

function offences(files: { file: string; source: string }[]) {
  const found = new Set<string>();
  const links = new Map<string, Set<string>>();
  for (const { file, source } of files) {
    const from = unit(file);
    for (const { spec } of imports(file, source)) {
      const target = resolve(file, spec);
      if (!target) continue;
      const to = unit(target);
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

/** Les fichiers qui se citent en rond, un groupe par boucle : types, ré-exports et `import()` compris. */
function fileLoops(files: { file: string; source: string }[]) {
  const links = new Map(
    files.map(({ file, source }) => [
      file,
      new Set(imports(file, source).flatMap(({ spec }) => resolve(file, spec) ?? [])),
    ]),
  );
  const reach = new Map<string, Set<string>>();
  for (const start of links.keys()) {
    const seen = new Set<string>();
    const todo = [start];
    for (let next = todo.pop(); next; next = todo.pop())
      for (const other of links.get(next) ?? [])
        if (!seen.has(other)) {
          seen.add(other);
          todo.push(other);
        }
    reach.set(start, seen);
  }
  const loops = new Set<string>();
  for (const [file, seen] of reach)
    if (seen.has(file))
      loops.add(
        [...seen]
          .filter((other) => reach.get(other)?.has(file))
          .sort()
          .join(" ↔ "),
      );
  return [...loops].sort();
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

  it("le cœur, Tauri et le navigateur ne se touchent que dans un adaptateur", () => {
    expect(outsideAdapters(files), "Une fonction dans le `core.ts` du domaine, ou dans `lib`.").toEqual([]);
  });

  it("aucun fichier de plus de 1 000 lignes", () => {
    const long = files.filter(({ source }) => source.split("\n").length > 1001).map(({ file }) => file);
    expect(long, "Un fichier par sujet.").toEqual([]);
  });

  it("aucun fichier ne se cite en rond", () => {
    expect(fileLoops(files), "Le mot partagé descend dans son fichier, ou le haut agit (AGENTS.md).").toEqual([]);
  });

  it("voit une boucle entre fichiers (contre-épreuve)", () => {
    for (const back of [
      'import { a } from "./a";',
      'import type { A } from "./a";',
      'export { a } from "./a";',
      'const a = () => import("./a");',
      'type A = import("./a").A;',
    ]) {
      const circle = [
        { file: "src/shell/store.ts", source: 'import { a } from "./coreLag";' },
        { file: "src/shell/coreLag.ts", source: back.replace("./a", "./store") },
      ];
      expect(fileLoops(circle), back).toEqual(["src/shell/coreLag.ts ↔ src/shell/store.ts"]);
    }
  });

  it("refuse chaque écart (contre-épreuve)", () => {
    for (const [file, line] of [
      ["src/shell/store.ts", 'import { a } from "../features/agent/api";'],
      ["src/lib/native.ts", 'import { a } from "../shell/store";'],
      ["src/features/roster/store.ts", 'import { a } from "../agent/store";'],
      ["src/features/roster/store.ts", 'const a = () => import("../agent/AgentPage");'],
      ["src/features/roster/store.ts", 'import { a } from "../../app/AppShell";'],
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

  it("refuse la technique hors d’un adaptateur (contre-épreuve)", () => {
    for (const [file, line] of [
      ["src/features/roster/store.ts", 'import { invoke } from "../../lib/native";'],
      ["src/shell/store.ts", 'import { onNativeEvent } from "../lib/native";'],
      ["src/app/AppShell.tsx", 'import { openPageWindow } from "../lib/native";'],
      ["src/shell/store.ts", 'import * as native from "../lib/native";'],
      ["src/shell/store.ts", 'const a = () => import("../lib/native");'],
      ["src/shell/store.ts", 'export { invoke } from "../lib/native";'],
      ["src/app/AppShell.tsx", 'import { getCurrentWindow } from "@tauri-apps/api/window";'],
      ["src/shell/store.ts", 'const a = localStorage.getItem("a");'],
      ["src/shell/store.ts", "const a = window.sessionStorage;"],
      ["src/shell/store.ts", 'const a = fetch("a");'],
      ["src/shell/store.ts", 'const a = navigator.clipboard.writeText("a");'],
      ["src/features/voice/play.ts", 'const a = new Audio("a");'],
      ["src/features/voice/play.ts", 'const a = new Worker("a");'],
    ] as const)
      expect(outsideAdapters([{ file, source: line }]), `${line} dans ${file}`).toHaveLength(1);
    for (const [file, line] of [
      ["src/shell/core/space.ts", 'import { invoke } from "../../lib/native";'],
      ["src/features/roster/store.ts", 'import { type AlfredError, inTauri } from "../../lib/native";'],
      ["src/features/roster/store.ts", 'import type { PageWindow } from "../../lib/native";'],
      ["src/lib/localStore.ts", "const a = localStorage;"],
      ["src/runtime/boot.ts", 'const a = fetch("a");'],
      ["src/features/roster/store.ts", "const a = { Audio: 1, fetch: (x: Worker) => x }; a.fetch(a.Audio);"],
    ] as const)
      expect(outsideAdapters([{ file, source: line }]), `${line} dans ${file}`).toEqual([]);
  });
});
