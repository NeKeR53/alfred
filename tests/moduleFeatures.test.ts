// Le catalogue des fonctionnalités (src/features/modules/page/creation/features.json) suit Alfred. Chaque fonction
// publique du SDK des modules, chaque champ de module.json et chaque capacité d’IA est relié à une fonctionnalité ou
// écarté avec sa raison. Chaque fonctionnalité a son libellé, son aide « ? » et sa demande du « + » dans les cinq
// langues, son icône, et un réglage connu s’il en a un. Une fonctionnalité ajoutée sans entrée fait échouer ce test.
import { readFileSync } from "node:fs";
import ts from "typescript";
import { describe, expect, it } from "vitest";
import { FEATURE_ICONS } from "../src/features/modules/page/creation/featureIcons";
import { FEATURE_GROUPS, FEATURE_SETTINGS } from "../src/features/modules/page/creation/features";
import { creation as de } from "../src/i18n/locales/de/creation";
import { creation as en } from "../src/i18n/locales/en/creation";
import { creation as es } from "../src/i18n/locales/es/creation";
import { creation as fr } from "../src/i18n/locales/fr/creation";
import { creation as it_ } from "../src/i18n/locales/it/creation";

const read = (path: string) => readFileSync(`${process.cwd()}/${path}`, "utf8");

interface CatalogFeature {
  id: string;
  group: string;
  setting?: string;
  calls?: string[];
  manifest?: string[];
  always?: boolean;
}
interface Catalog {
  features: CatalogFeature[];
  excluded: { sdk: Record<string, string>; manifest: Record<string, string>; ai: Record<string, string> };
}

const catalog: Catalog = JSON.parse(read("src/features/modules/page/creation/features.json"));
const calls = catalog.features.flatMap((feature) => feature.calls ?? []);
const paths = catalog.features.flatMap((feature) => feature.manifest ?? []);
const fix =
  "Ajoute son entrée à src/features/modules/page/creation/features.json, ou écarte-la dans « excluded » avec sa raison (AGENTS.md, « Fonctionnalités des modules »).";

/**
 * Ce que le SDK des modules offre à l’exécution : chaque fonction exportée, chaque membre d’un objet exporté, et chaque
 * valeur reprise d’un autre fichier (`agents`, `loadPdf`), par son nom.
 */
function sdkSurface(): { name: string; namespace?: string }[] {
  const surface: { name: string; namespace?: string }[] = [];
  const parse = (file: string) => ts.createSourceFile(file, read(`src/sdk/${file}.ts`), ts.ScriptTarget.Latest, true);
  const exported = (node: ts.Node) =>
    ts.canHaveModifiers(node) && (ts.getModifiers(node) ?? []).some((m) => m.kind === ts.SyntaxKind.ExportKeyword);
  /** Déclarations de `file` ; `wanted` limite aux noms que l’index en reprend. */
  const collect = (file: string, wanted?: ReadonlySet<string>) => {
    const source = parse(file);
    const kept = (name: string) => !wanted || wanted.has(name);
    for (const statement of source.statements) {
      if ((ts.isFunctionDeclaration(statement) || ts.isClassDeclaration(statement)) && exported(statement)) {
        if (statement.name && kept(statement.name.text)) surface.push({ name: statement.name.text });
      } else if (ts.isVariableStatement(statement) && exported(statement)) {
        for (const declaration of statement.declarationList.declarations) {
          let value = declaration.initializer;
          while (value && (ts.isAsExpression(value) || ts.isSatisfiesExpression(value))) value = value.expression;
          const namespace = declaration.name.getText(source);
          if (!kept(namespace)) continue;
          if (value && ts.isObjectLiteralExpression(value)) {
            for (const property of value.properties) {
              if (property.name) surface.push({ name: property.name.getText(source), namespace });
            }
          } else surface.push({ name: namespace });
        }
      } else if (ts.isExportDeclaration(statement) && !statement.isTypeOnly && statement.exportClause) {
        if (!ts.isNamedExports(statement.exportClause)) continue;
        const names = statement.exportClause.elements.filter((element) => !element.isTypeOnly);
        const from = (statement.moduleSpecifier as ts.StringLiteral | undefined)?.text.replace("./", "");
        // Les sujets du SDK se lisent dans leur fichier ; les moteurs et les conversations comptent par leur nom.
        if (file === "index" && from && from !== "engines" && from !== "agentSlots")
          collect(from, new Set(names.map((element) => element.name.text)));
        else for (const element of names) if (kept(element.name.text)) surface.push({ name: element.name.text });
      }
    }
  };
  collect("index");
  return [...new Map(surface.map((entry) => [`${entry.namespace ?? ""}.${entry.name}`, entry])).values()];
}

/** Champs de `ModuleManifest` (src-tauri/src/space/api/manifest/module.rs) tels qu’écrits dans module.json, sans ceux jamais lus. */
function manifestFields(): string[] {
  const text = read("src-tauri/src/space/api/manifest/module.rs");
  const body = text.slice(text.indexOf("pub struct ModuleManifest {"));
  const struct = body.slice(0, body.indexOf("\n}\n"));
  const fields: string[] = [];
  let skipped = false;
  for (const line of struct.split("\n").slice(1)) {
    if (/#\[serde\(skip\)\]/.test(line)) skipped = true;
    const field = /^\s*pub (\w+):/.exec(line);
    if (!field) continue;
    if (!skipped) fields.push(field[1].replace(/_(\w)/g, (_, letter: string) => letter.toUpperCase()));
    skipped = false;
  }
  return fields;
}

/** Capacités d’IA qu’un module peut demander (`Capability::id`, src-tauri/src/ai/ai_providers/capability.rs). */
function aiCapabilities(): string[] {
  const text = read("src-tauri/src/ai/ai_providers/capability.rs");
  const body = text.slice(text.indexOf("pub fn id(self) -> &'static str {"));
  return [...body.slice(0, body.indexOf("\n    }\n")).matchAll(/=> "(\w+)"/g)].map((match) => match[1]);
}

describe("catalogue des fonctionnalités des modules", () => {
  it("relie chaque fonction publique du SDK à une fonctionnalité, ou l’écarte avec sa raison", () => {
    const surface = sdkSurface();
    expect(surface.length).toBeGreaterThan(100);
    const covered = ({ name, namespace }: { name: string; namespace?: string }) =>
      namespace
        ? calls.some((call) => call === `${namespace}.` || call === `${namespace}.${name}(`)
        : calls.some((call) => call === `${name}(` || call === `${name}.` || call === name);
    const excluded = ({ name, namespace }: { name: string; namespace?: string }) =>
      namespace
        ? catalog.excluded.sdk[namespace] !== undefined || catalog.excluded.sdk[`${namespace}.${name}`] !== undefined
        : catalog.excluded.sdk[name] !== undefined;
    const missing = surface
      .filter((entry) => !covered(entry) && !excluded(entry))
      .map((entry) => (entry.namespace ? `${entry.namespace}.${entry.name}` : entry.name));
    expect(missing, `Le SDK offre ${missing.join(", ")} sans fonctionnalité. ${fix}`).toEqual([]);
    const both = surface
      .filter((entry) => covered(entry) && excluded(entry))
      .map((entry) => (entry.namespace ? `${entry.namespace}.${entry.name}` : entry.name));
    expect(both, "Relié et écarté à la fois : garde un seul des deux.").toEqual([]);
  });

  it("ne garde ni appel ni écart qui ne nomme plus rien du SDK", () => {
    const surface = sdkSurface();
    const names = new Set(surface.map((entry) => (entry.namespace ? `${entry.namespace}.${entry.name}` : entry.name)));
    const namespaces = new Set(surface.flatMap((entry) => (entry.namespace ? [entry.namespace] : [])));
    const exists = (call: string) => {
      if (call.endsWith(".")) return namespaces.has(call.slice(0, -1)) || names.has(call.slice(0, -1));
      return names.has(call.endsWith("(") ? call.slice(0, -1) : call);
    };
    expect(calls.filter((call) => !exists(call))).toEqual([]);
    const stale = Object.keys(catalog.excluded.sdk).filter((name) => !names.has(name) && !namespaces.has(name));
    expect(stale, "Écarts du SDK qui ne nomment plus rien : retire-les.").toEqual([]);
  });

  it("relie chaque champ de module.json à une fonctionnalité, ou l’écarte avec sa raison", () => {
    const fields = manifestFields();
    expect(fields).toContain("schedules");
    const used = new Set(paths.map((path) => path.split(/[.[]/)[0]));
    const missing = fields.filter((field) => !used.has(field) && catalog.excluded.manifest[field] === undefined);
    expect(missing, `module.json a ${missing.join(", ")} sans fonctionnalité. ${fix}`).toEqual([]);
    const unknown = [...used, ...Object.keys(catalog.excluded.manifest)].filter((field) => !fields.includes(field));
    expect(unknown, "Champs de module.json inconnus de ModuleManifest : retire-les.").toEqual([]);
    expect([...used].filter((field) => catalog.excluded.manifest[field] !== undefined)).toEqual([]);
  });

  it("relie chaque capacité d’IA à une fonctionnalité, ou l’écarte avec sa raison", () => {
    const capabilities = aiCapabilities();
    expect(capabilities).toContain("llm");
    const linked = paths.flatMap((path) => /^ai\[capability=(\w+)\]$/.exec(path)?.[1] ?? []);
    const missing = capabilities.filter((id) => !linked.includes(id) && catalog.excluded.ai[id] === undefined);
    expect(missing, `Capacités d’IA ${missing.join(", ")} sans fonctionnalité. ${fix}`).toEqual([]);
    expect(linked.filter((id) => !capabilities.includes(id))).toEqual([]);
  });

  it("donne à chaque fonctionnalité sa détection, son groupe, son réglage connu et son icône", () => {
    const ids = catalog.features.map((feature) => feature.id);
    expect(new Set(ids).size).toBe(ids.length);
    for (const feature of catalog.features) {
      expect(feature.always || (feature.calls ?? []).length + (feature.manifest ?? []).length > 0, feature.id).toBe(
        true,
      );
      expect(FEATURE_GROUPS, feature.id).toContain(feature.group);
      if (feature.setting !== undefined) expect(FEATURE_SETTINGS, feature.id).toContain(feature.setting);
      expect(FEATURE_ICONS[feature.id], `Icône de ${feature.id} dans featureIcons.ts`).toBeDefined();
    }
    expect(Object.keys(FEATURE_ICONS).filter((id) => !ids.includes(id))).toEqual([]);
  });

  it.each([
    ["fr", fr],
    ["en", en],
    ["de", de],
    ["es", es],
    ["it", it_],
  ])("donne à chaque fonctionnalité son libellé, son aide et sa demande du « + » en %s", (lang, messages) => {
    const items = messages.features.items as Record<string, { label?: string; help?: string; what?: string }>;
    const ids = catalog.features.map((feature) => feature.id);
    for (const id of ids) {
      const item = items[id];
      expect(item?.label?.trim(), `${lang} : libellé de ${id}`).toBeTruthy();
      expect(item?.help?.trim(), `${lang} : aide « ? » de ${id}`).toBeTruthy();
      expect(item?.what?.trim(), `${lang} : demande du « + » de ${id}`).toBeTruthy();
      expect(messages.features.ask(item.label ?? "", item.what ?? "", "Réunions", "reunions")).toContain(item.what);
    }
    expect(
      Object.keys(items).filter((id) => !ids.includes(id)),
      `${lang} : textes sans fonctionnalité`,
    ).toEqual([]);
  });
});
