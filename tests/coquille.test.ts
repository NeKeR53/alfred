// La coquille d’Alfred (docs/espace/coquille.json) contre le socle installé : chaque zone, option et usage de la
// coquille du socle (`node_modules/socle-ui/ai/shell.json`, D-648) est classé par Alfred ; les guides sont générés
// depuis la coquille ; les usages du panneau et les sortes de place sont les mêmes partout ; chaque décision citée
// existe ; les règles retirées ne reviennent pas. Un changement du socle qu’Alfred n’a pas rangé fait échouer ce test,
// au lieu de laisser dériver les règles de l’agent.
import { readdirSync, readFileSync } from "node:fs";
import * as socle from "socle-ui";
import * as socleMarkdown from "socle-ui/markdown";
import * as socleEditor from "socle-ui/markdown-editor";
import { describe, expect, it } from "vitest";
// @ts-expect-error : script Node sans déclarations de types.
import { blocks, render, TARGETS } from "../scripts/gen-coquille.mjs";

const read = (path: string) => readFileSync(`${process.cwd()}/${path}`, "utf8");

interface Coquille {
  zones: { id: string; permis: string[]; decisions: string[] }[];
  elements: { id: string; zone: string; decisions: string[] }[];
  panneau: { role: string }[];
  placements: string[];
  socle: Record<string, Record<string, string>>;
  retirees: { phrase: string; depuis: string; maintenant: string }[];
}
interface SocleShell {
  version: string;
  appShell: { zones: string[]; options: string[]; pageBarOptions: string[] };
  workspace: { placements: string[] };
  panelUses: string[];
  decisions: Record<string, string>;
}

const coquilleText = read("docs/espace/coquille.json");
const coquille: Coquille = JSON.parse(coquilleText);
const shell: SocleShell = JSON.parse(read("node_modules/socle-ui/ai/shell.json"));
const zoneIds = new Set(coquille.zones.map((zone) => zone.id));

/** Les guides que lit l’agent, et les sources Rust qui lui parlent (descriptions des outils, messages de `check`). */
const guideFiles = [
  "DESIGN.md",
  "docs/espace/PLACEMENT.md",
  "docs/espace/AGENTS.md",
  "docs/espace/SDK.md",
  ...readdirSync(`${process.cwd()}/docs/espace/guides`).map((name) => `docs/espace/guides/${name}`),
  ...readdirSync(`${process.cwd()}/docs/espace/marches`).map((name) => `docs/espace/marches/${name}`),
];
const rustFiles = [
  "src-tauri/src/agent_tools.rs",
  "src-tauri/src/page_recipes.rs",
  "src-tauri/src/design_lint.rs",
  ...readdirSync(`${process.cwd()}/src-tauri/src/design_lint`).map((name) => `src-tauri/src/design_lint/${name}`),
];

describe("la coquille d’Alfred suit le socle installé", () => {
  it("chaque zone, option et usage de la coquille du socle est classé par Alfred", () => {
    const problems: string[] = [];
    const classify = (group: string, names: string[], what: string) => {
      const known = coquille.socle[group] ?? {};
      for (const name of names) {
        const value = known[name];
        if (value === undefined)
          problems.push(
            `socle-ui ${shell.version} a ${what} \`${name}\` : dis dans docs/espace/coquille.json (socle.${group}) dans quelle zone d’Alfred elle va, \`coquille\`, ou \`écarté : raison\`, puis mets les guides à jour (node scripts/gen-coquille.mjs).`,
          );
        else if (!zoneIds.has(value) && value !== "coquille" && !value.startsWith("écarté : "))
          problems.push(
            `socle.${group}.${name} : « ${value} » n’est ni une zone, ni \`coquille\`, ni \`écarté : raison\``,
          );
      }
      for (const name of Object.keys(known))
        if (!names.includes(name))
          problems.push(
            `socle.${group}.${name} : socle-ui ${shell.version} ne l’a plus ; retire-le de la coquille et des guides`,
          );
    };
    classify("zonesAppShell", shell.appShell.zones, "la zone d’AppShell");
    classify("zonesWorkspace", shell.workspace.placements, "la zone de Workspace");
    classify("optionsAppShell", shell.appShell.options, "l’option d’AppShell");
    classify("optionsPageBar", shell.appShell.pageBarOptions, "l’option de AppShell.PageBar");
    expect(problems).toEqual([]);
  });

  it("les usages du panneau de droite sont ceux du socle, partout dans Alfred", () => {
    const roles = coquille.panneau.map((use) => use.role);
    expect(roles).toEqual(shell.panelUses);
    // Le type de la coquille TypeScript.
    const declared = read("src/lib/types.ts").match(/export type PanelRole = ([^;]+);/)?.[1] ?? "";
    expect([...declared.matchAll(/"(\w+)"/g)].map((match) => match[1])).toEqual(roles);
    // Rust lit la coquille : aucune liste d’usages écrite à la main.
    for (const file of rustFiles) expect(read(file), file).not.toMatch(/\["detail", "assistant"/);
  });

  it("les sortes de place de `place_page` sont celles de la coquille", () => {
    const tools = read("src-tauri/src/agent_tools.rs");
    const placement = tools.slice(tools.indexOf('"oneOf": ['), tools.indexOf("let mut list = vec!["));
    const kinds = [...placement.matchAll(/"kind": \{ "const": "(\w+)" \}/g)].map((match) => match[1]);
    expect(kinds).toEqual(coquille.placements);
  });

  it("chaque élément a sa zone, et chaque zone ne permet que des éléments du catalogue", () => {
    const ids = new Set(coquille.elements.map((element) => element.id));
    for (const element of coquille.elements) {
      expect(zoneIds.has(element.zone), element.id).toBe(true);
      expect(coquille.zones.find((zone) => zone.id === element.zone)?.permis, element.id).toContain(element.id);
    }
    for (const zone of coquille.zones)
      for (const id of zone.permis) expect(ids.has(id), `${zone.id} : ${id}`).toBe(true);
  });

  it("les guides sont générés depuis la coquille", () => {
    const generated = blocks(coquille);
    for (const [file, names] of Object.entries(TARGETS as Record<string, string[]>)) {
      const text = read(file);
      expect(render(text, generated, names, file), `${file} : lance node scripts/gen-coquille.mjs`).toBe(text);
    }
  });

  it("chaque décision citée existe dans le journal du socle installé", () => {
    const cited = new Map<string, string>();
    for (const file of ["docs/espace/coquille.json", ...guideFiles, ...rustFiles])
      for (const match of read(file).matchAll(/\bD-(\d{3})\b/g)) cited.set(`D-${match[1]}`, file);
    const unknown = [...cited].filter(([id]) => !(id in shell.decisions)).map(([id, file]) => `${id} (${file})`);
    expect(unknown).toEqual([]);
  });

  it("une règle retirée ne revient ni dans un guide ni dans un message de check", () => {
    const found: string[] = [];
    for (const file of [...guideFiles, ...rustFiles]) {
      const text = read(file);
      for (const rule of coquille.retirees)
        if (text.includes(rule.phrase))
          found.push(`${file} : « ${rule.phrase} » (retiré par ${rule.depuis} : ${rule.maintenant})`);
    }
    expect(found).toEqual([]);
    for (const rule of coquille.retirees) expect(rule.depuis in shell.decisions, rule.depuis).toBe(true);
  });

  it("chaque composant nommé par la coquille existe", () => {
    const names = new Set([
      ...Object.keys(socle),
      ...Object.keys(socleMarkdown),
      ...Object.keys(socleEditor),
      ...[...read("src/sdk/agentSlots.ts").matchAll(/export function ([A-Z]\w*)/g)].map((match) => match[1]),
      // Types (`Action`) et composants lus dans les déclarations de socle-ui, puis ses recettes de pages (`Atelier`).
      ...[...read("node_modules/socle-ui/dist/index.d.ts").matchAll(/\b([A-Z]\w*)\b/g)].map((match) => match[1]),
      ...readdirSync(`${process.cwd()}/node_modules/socle-ui/ai/recipes`).map((name) =>
        name.replace(/(-clair|-sombre)?\.\w+$/, ""),
      ),
    ]);
    const cited = new Set([...coquilleText.matchAll(/`([A-Z][A-Za-z]+)(?:[.\s`])/g)].map((match) => match[1]));
    expect([...cited].filter((name) => !names.has(name))).toEqual([]);
  });
});
