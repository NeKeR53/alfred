// React Compiler ne refuse aucune fonction d’Alfred (AGENTS.md, « React Compiler »). Ce test passe chaque fichier
// compilé (`reactCompilerPaths.ts`) par le plugin de build lui-même, babel-plugin-react-compiler, avec les options de
// `reactCompiler.ts`, et note chaque refus : syntaxe qu’il ne sait pas compiler (try/finally, `import()`…), lecture
// de `ref.current` pendant le rendu, mutation… Un refus est silencieux au build : la fonction part sans mémoïsation.
// La règle ESLint (`eslint.config.js`) tourne sur une autre version du compilateur et ne voit pas tous ses refus.
import { readdirSync, readFileSync, statSync } from "node:fs";
import { join, relative } from "node:path";
import { transformSync } from "@babel/core";
import { expect, it } from "vitest";
import { compiledUnder, reactCompilerOptions } from "../reactCompilerPaths";

const ROOT = process.cwd();
const SRC = join(ROOT, "src");

/**
 * Seules exceptions, par `fichier:fonction`, chacune avec sa raison : la corriger changerait le comportement.
 * Toute entrée ajoutée ici doit dire pourquoi le code ne peut pas s’écrire autrement.
 */
const ALLOWED: Record<string, string> = {};

function sources(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    if (statSync(path).isDirectory()) return sources(path);
    return /\.tsx?$/.test(name) && !name.endsWith(".d.ts") && compiledUnder(SRC, path) ? [path] : [];
  });
}

type CompilerEvent = { kind: string; fnLoc?: { start?: { line?: number } } | null; detail?: unknown; reason?: string };

function reasonOf(event: CompilerEvent): string {
  const detail = event.detail as { reason?: string; options?: { reason?: string } } | undefined;
  return detail?.options?.reason ?? detail?.reason ?? event.reason ?? event.kind;
}

/** Refus du compilateur pour un fichier : `fonction (ligne) — raison`. */
function bailouts(path: string): { key: string; message: string }[] {
  const found: { key: string; message: string }[] = [];
  const code = readFileSync(path, "utf8");
  const lines = code.split("\n");
  const logger = {
    logEvent(_file: string | null, event: CompilerEvent) {
      if (event.kind !== "CompileError" && event.kind !== "CompileSkip" && event.kind !== "PipelineError") return;
      const file = relative(ROOT, path).replaceAll("\\", "/");
      const line = event.fnLoc?.start?.line ?? 0;
      // Nom de la fonction refusée, lu sur sa première ligne : la clé d’exception ne dépend pas des numéros de ligne.
      const name = /(?:function\s+|const\s+|let\s+)([\w$]+)/.exec(lines[line - 1] ?? "")?.[1] ?? `ligne ${line}`;
      found.push({ key: `${file}:${name}`, message: `${file}:${line} ${name} — ${reasonOf(event)}` });
    },
  };
  transformSync(code, {
    filename: path,
    babelrc: false,
    configFile: false,
    parserOpts: { plugins: path.endsWith(".tsx") ? ["typescript", "jsx"] : ["typescript"] },
    plugins: [
      ["babel-plugin-react-compiler", { ...reactCompilerOptions, sources: undefined, logger, panicThreshold: "none" }],
    ],
  });
  return found;
}

it("React Compiler compile chaque fonction d’Alfred, sans refus silencieux", () => {
  const files = sources(SRC);
  expect(files.length).toBeGreaterThan(100);
  const found = files.flatMap(bailouts);
  const refused = found.filter(({ key }) => !(key in ALLOWED)).map(({ message }) => message);
  expect(refused, "fonctions refusées par babel-plugin-react-compiler").toEqual([]);
  const stale = Object.keys(ALLOWED).filter((key) => !found.some((bailout) => bailout.key === key));
  expect(stale, "exceptions devenues inutiles : les retirer de ALLOWED").toEqual([]);
}, 120_000);
