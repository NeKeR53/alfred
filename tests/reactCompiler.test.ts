/** React Compiler compile tout `src/` (hors runtime des pages et tests), sous macOS comme sous Windows. */
import { expect, it } from "vitest";
import { compiledUnder } from "../reactCompilerPaths";

it("compile le code d’Alfred et laisse le runtime des pages et les tests", () => {
  const src = "/Users/lea/alfred/src/";
  expect(compiledUnder(src, "/Users/lea/alfred/src/shell/Shell.tsx", false)).toBe(true);
  expect(compiledUnder(src, "/Users/lea/alfred/src/runtime/frame.ts", false)).toBe(false);
  expect(compiledUnder(src, "/Users/lea/alfred/src/kit/Row.tsx", false)).toBe(false);
  expect(compiledUnder(src, "/Users/lea/alfred/src/shell/Shell.test.tsx", false)).toBe(false);
  expect(compiledUnder(src, "/Users/lea/alfred/node_modules/socle-ui/dist/index.js", false)).toBe(false);
});

it("compile aussi sous Windows, quelle que soit la forme du chemin", () => {
  const src = "D:\\a\\alfred\\alfred\\src\\";
  for (const file of ["D:/a/alfred/alfred/src/shell/Shell.tsx", "d:\\a\\alfred\\alfred\\src\\shell\\Shell.tsx"])
    expect(compiledUnder(src, file, true), file).toBe(true);
  expect(compiledUnder(src, "D:/a/alfred/alfred/src/sdk/index.ts", true)).toBe(false);
  expect(compiledUnder(src, "D:/a/alfred/alfred/node_modules/x.js", true)).toBe(false);
});
