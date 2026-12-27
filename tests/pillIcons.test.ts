/** AP-164 : la fenêtre de la pastille montre les icônes d’agent sans charger tout Lucide ni le volet de la fiche. */
import { existsSync, readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { describe, expect, it } from "vitest";

/** Les modules importés d’office depuis `entry` : ni les `import()` à la demande, ni les imports de types. */
function reached(entry: string): Map<string, string> {
  const seen = new Map<string, string>();
  const visit = (file: string) => {
    if (seen.has(file)) return;
    const code = readFileSync(file, "utf8");
    seen.set(file, code);
    for (const [, imported] of code.matchAll(/^(?:import|export)\s(?!type\s)[^;]*?["'](\.[^"']+)["']/gm)) {
      const base = resolve(dirname(file), imported);
      const found = ["", ".ts", ".tsx", "/index.ts", "/index.tsx"]
        .map((end) => base + end)
        .find((path) => existsSync(path) && /\.(tsx?|json)$/.test(path));
      if (found) visit(found);
    }
  };
  visit(resolve(entry));
  return seen;
}

describe("icônes de la pastille", () => {
  const files = reached("src/features/pill/main.tsx");

  it("ne charge ni les mots de recherche ni les dessins de Lucide", () => {
    expect([...files.keys()].some((file) => file.endsWith("agentIcon.tsx"))).toBe(true);
    const heavy = /(iconWords\.json|iconLibrary\.ts|AgentIconPanel\.tsx|shell\/icons\.tsx)$/;
    expect([...files.keys()].filter((file) => heavy.test(file))).toEqual([]);
  });

  it("n’importe jamais la table de toutes les icônes", () => {
    const all = [...files].filter(([, code]) => /import\s*\{[^}]*\bicons\b[^}]*\}\s*from\s*"lucide-react"/.test(code));
    expect(all.map(([file]) => file)).toEqual([]);
  });
});
