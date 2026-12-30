// Les capacités d’Alfred servent aussi aux agents (AP-14, docs/agents-et-pastille.md). Le catalogue des
// fonctionnalités (src/features/modules/page/creation/features.json) dit, pour chacune, les outils d’agent ou les
// commandes `alfred …` qui la portent (`agent`), ou pourquoi elle ne sert pas aux agents (`agentExcluded`). Une
// capacité sans l’un ni l’autre, un outil cité qui n’existe pas, ou un outil de capacité absent du catalogue fait
// échouer ce test.
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";

const root = process.cwd();
const read = (path: string) => readFileSync(join(root, path), "utf8");

interface CatalogFeature {
  id: string;
  agent?: { tools: string[] };
  agentExcluded?: string;
}

const catalog: { features: CatalogFeature[] } = JSON.parse(read("src/features/modules/page/creation/features.json"));
const fix =
  "Donne-lui `agent` (outils ou commandes `alfred …`) ou `agentExcluded` (sa raison) dans features.json (AGENTS.md, « Fonctionnalités des modules »).";

function rustFiles(dir: string): string[] {
  return readdirSync(join(root, dir), { withFileTypes: true }).flatMap((entry) => {
    const path = `${dir}/${entry.name}`;
    if (entry.isDirectory()) return rustFiles(path);
    return entry.name.endsWith(".rs") ? [path] : [];
  });
}

/** Outils d’agent définis dans le cœur (`tool("nom", …)`, `"name": …`), et commandes de Code Mode (`code_mode::COMMANDS`). */
function agentCommands(): Set<string> {
  const names = new Set<string>();
  for (const file of rustFiles("src-tauri/src")) {
    const text = read(file);
    for (const match of text.matchAll(/\btool\(\s*"([a-z_]+)"/g)) names.add(match[1]);
    // Outil écrit d’un bloc : `json!({ "name": "say", "description": … })`.
    for (const match of text.matchAll(/"name":\s*"([a-z_]+)",\s*(?:"group":\s*"[a-z]+",\s*)?"description"/g))
      names.add(match[1]);
  }
  const codeMode = read("src-tauri/src/skills/code_mode.rs");
  const commands = codeMode.slice(
    codeMode.indexOf("pub const COMMANDS"),
    codeMode.indexOf("\n];", codeMode.indexOf("pub const COMMANDS")),
  );
  for (const match of commands.matchAll(/\(\s*"([a-z]+)",/g)) names.add(match[1]);
  return names;
}

/** Outils écrits pour les capacités (`agent_capabilities::TOOL_NAMES`). */
function capabilityTools(): string[] {
  const text = read("src-tauri/src/agents/agent_capabilities.rs");
  const list = text.slice(
    text.indexOf("pub const TOOL_NAMES"),
    text.indexOf("];", text.indexOf("pub const TOOL_NAMES")),
  );
  return [...list.matchAll(/"([a-z_]+)"/g)].map((match) => match[1]);
}

describe("capacités d’Alfred pour les agents", () => {
  it("dit pour chaque capacité son outil d’agent, ou pourquoi elle ne sert pas aux agents", () => {
    const missing = catalog.features.filter((feature) => !feature.agent && !feature.agentExcluded?.trim());
    expect(
      missing.map((feature) => feature.id),
      `Capacités sans sort pour les agents. ${fix}`,
    ).toEqual([]);
    const both = catalog.features.filter((feature) => feature.agent && feature.agentExcluded);
    expect(
      both.map((feature) => feature.id),
      "Offerte et écartée à la fois : garde un seul des deux.",
    ).toEqual([]);
    for (const feature of catalog.features) {
      if (feature.agent) expect(feature.agent.tools.length, feature.id).toBeGreaterThan(0);
    }
  });

  it("ne cite que des outils et des commandes qui existent", () => {
    const known = agentCommands();
    expect(known.has("meeting_start") && known.has("run") && known.has("place_page")).toBe(true);
    const unknown = catalog.features.flatMap((feature) =>
      (feature.agent?.tools ?? []).filter((tool) => !known.has(tool)).map((tool) => `${feature.id} → ${tool}`),
    );
    expect(unknown, "Outils cités par le catalogue, introuvables dans le cœur.").toEqual([]);
  });

  it("relie chaque outil de capacité à une capacité du catalogue", () => {
    const tools = capabilityTools();
    expect(tools).toContain("meeting_start");
    const cited = new Set(catalog.features.flatMap((feature) => feature.agent?.tools ?? []));
    expect(
      tools.filter((tool) => !cited.has(tool)),
      "Outils d’agent sans capacité : ajoute-les à `agent.tools` de leur capacité.",
    ).toEqual([]);
  });

  it("offre les réunions, la vision, les documents, la recherche, les notifications et les tâches de fond", () => {
    const offered = catalog.features.filter((feature) => feature.agent).map((feature) => feature.id);
    expect(offered).toEqual(
      expect.arrayContaining(["meetings", "vision", "documents", "search", "semantic", "notifications", "jobs"]),
    );
    // AP-159 : parler ne demande aucun outil, l’agent marque sa phrase dans sa réponse.
    expect(catalog.features.find((feature) => feature.id === "voice")?.agentExcluded).toContain("<say aloud>");
  });
});
