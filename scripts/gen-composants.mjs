// Génère docs/espace/composants.json : une fiche courte par composant de socle-ui (options, types, exemple), lue dans
// les types de la version installée, donc toujours exacte. `alfred guide <Composant>` la montre ; `check` y lit les
// options qui existent. La spec complète (anatomie, décisions de design) reste dans docs/alfred/socle/specs/.
//
//   node scripts/gen-composants.mjs          réécrit les fiches
//   node scripts/gen-composants.mjs --check  échoue si elles ne sont pas à jour
import { existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import ts from "typescript";
import { isOutOfPages, readDeprecated, readVersion, usableRows } from "./gen-design-components.mjs";
import { ENTRIES, KIT, openTypes, ROOT, SOCLE } from "./lib/types-pages.mjs";

const OUT = `${ROOT}docs/espace/composants.json`;
/** Un type plus long que cela se lit dans sa déclaration, pas dans la ligne de l’option. */
const TYPE_MAX = 220;
/** Types cités par une option : leur contenu suit, sur deux niveaux. */
const DEPTH = 2;
/** Options que la fiche ne montre pas : le cadre d’une page ne voit pas le dépôt, un bloc encadré est une carte. */
const HIDDEN = new Set(["onDropFiles", "PageSection.framed"]);

/** Pages d’exemple : la fiche dit lesquelles montrent le composant. */
const PAGES = readdirSync(`${ROOT}docs/espace/exemples`)
  .filter((file) => file.endsWith(".tsx"))
  .sort()
  .map((file) => [file.replace(".tsx", ""), readFileSync(`${ROOT}docs/espace/exemples/${file}`, "utf8")]);

const { program, checker, ours } = openTypes();
const FORMAT = ts.TypeFormatFlags.NoTruncation | ts.TypeFormatFlags.UseAliasDefinedOutsideCurrentScope;

/** Première phrase d’un commentaire, sans renvoi de décision (« (D-173) »), courte. */
function help(symbol) {
  const text = ts
    .displayPartsToString(symbol.getDocumentationComment(checker))
    .replace(/\s+/g, " ")
    .replace(/\s*\((?:D|AP)-\d+[^)]*\)/g, "")
    .trim();
  // « un « ? » : un signe entre guillemets ne finit pas la phrase.
  const sentence = /^.*?[.!?](?=\s(?!»)|$)/.exec(text)?.[0] ?? text;
  return sentence.length > 150 ? `${sentence.slice(0, 147).trimEnd()}…` : sentence;
}

const simple = (text) =>
  text
    .replace(/\/\*\*?[\s\S]*?\*\//g, "")
    .replace(/import\("[^"]+"\)\./g, "")
    .replace(/ReactElement<unknown, string \| JSXElementConstructor<any>>/g, "ReactElement")
    .replace(/readonly (\w+(?:<[^<>]*>)?)\[\]/g, "$1[]")
    .replace(/Readonly(Array|Map|Set)</g, "$1<")
    .replace(/\s+/g, " ");

/** Le type cite un paramètre d’un autre type (`V` de la base d’un champ) : seul le type calculé dit sa valeur. */
function borrowed(node, at) {
  if (ts.isTypeReferenceNode(node)) {
    const owner = checker.getSymbolAtLocation(node.typeName)?.declarations?.[0];
    if (owner && ts.isTypeParameterDeclaration(owner) && ts.isInterfaceDeclaration(owner.parent) && owner.parent !== at)
      return true;
  }
  return ts.forEachChild(node, (child) => borrowed(child, at)) ?? false;
}

/** Texte d’un type tel qu’il est écrit dans la déclaration (alias gardés), sinon tel que TypeScript le calcule. */
function typeText(symbol, at) {
  const declaration = symbol.valueDeclaration ?? symbol.declarations?.[0];
  if (declaration?.type && ours(declaration) && !borrowed(declaration.type, at))
    return simple(declaration.type.getText());
  const type = checker.getTypeOfSymbolAtLocation(symbol, at);
  return simple(checker.typeToString(checker.getNonNullableType(type), at, FORMAT));
}

/** Options d’un type : celles de chaque branche d’une union, sans celles interdites (`never`). */
function options(type, at) {
  const branches = type.isUnion() ? type.types : [type];
  const found = new Map();
  for (const branch of branches) {
    for (const symbol of checker.getPropertiesOfType(branch)) {
      const declaration = symbol.valueDeclaration ?? symbol.declarations?.[0];
      // Les attributs hérités de React et du DOM ne disent rien du composant : la fiche ne les montre pas.
      if (declaration && !ours(declaration)) continue;
      const text = typeText(symbol, at);
      if (text === "never" || text === "undefined") continue;
      const optional = Boolean(symbol.flags & ts.SymbolFlags.Optional);
      const known = found.get(symbol.name);
      found.set(symbol.name, {
        name: symbol.name,
        text: known && !known.text.includes(text) ? `${known.text} | ${text}` : (known?.text ?? text),
        help: known?.help || help(symbol),
        required: !optional && (known?.required ?? true),
        branches: (known?.branches ?? 0) + 1,
      });
    }
  }
  return [...found.values()].map((option) => ({
    ...option,
    required: option.required && option.branches === branches.length,
  }));
}

/** Rôle : deux phrases, sans renvoi de décision. */
const role = (text) =>
  text
    .replace(/\s*\((?:D|AP)-\d+[^)]*\)/g, "")
    .split(/(?<=[.!?]) (?=[A-ZÀÉ`])/)
    .slice(0, 2)
    .join(" ");

const line = ({ name, text, help, required }) =>
  `- \`${name}${required ? "" : "?"}: ${text.length > TYPE_MAX ? `${text.slice(0, TYPE_MAX)}…` : text}\`${help ? ` : ${help}` : ""}`;

/** Types de socle-ui cités dans un texte. */
const cited = (text, exported) => [...new Set(text.match(/\b[A-Z]\w+/g) ?? [])].filter((name) => exported.has(name));

function declarationOf(name, exported) {
  const symbol = exported.get(name);
  const target = symbol.flags & ts.SymbolFlags.Alias ? checker.getAliasedSymbol(symbol) : symbol;
  return {
    target,
    node: target.declarations?.find((node) => ts.isInterfaceDeclaration(node) || ts.isTypeAliasDeclaration(node)),
  };
}

/** Un type cité, sur une ligne par champ quand c’est un objet. */
function describeType(name, exported) {
  const { target, node } = declarationOf(name, exported);
  if (!node || !ours(node)) return undefined;
  if (ts.isTypeAliasDeclaration(node) && !ts.isTypeLiteralNode(node.type)) {
    const text = simple(node.type.getText());
    return { text: `- \`${name}\` = \`${text.length > 420 ? `${text.slice(0, 420)}…` : text}\``, raw: text };
  }
  const fields = options(checker.getDeclaredTypeOfSymbol(target), node);
  if (!fields.length) return undefined;
  const parts = fields.map(({ name, text, required }) => `${name}${required ? "" : "?"}: ${text}`);
  return { name, fields: parts, raw: parts.join("; ") };
}

/** Un objet et ses champs, coupé s’il est trop long pour une lecture courte. */
const object = (parts) => {
  const text = parts.join("; ");
  return `\`{ ${text.length > 900 ? `${text.slice(0, 900)}…` : text} }\``;
};

/** Les types cités, un par ligne ; ce que six types ou plus répètent (les champs d’un formulaire) est dit une fois. */
function typeLines(types) {
  const uses = new Map();
  for (const type of types) for (const field of type.fields ?? []) uses.set(field, (uses.get(field) ?? 0) + 1);
  const shared = [...uses].filter(([, count]) => count >= 6).map(([field]) => field);
  const holders = types.filter((type) => shared.length > 2 && shared.every((field) => type.fields?.includes(field)));
  const lines = types.map((type) => {
    if (type.text) return type.text;
    if (!holders.includes(type)) return `- \`${type.name}\` = ${object(type.fields)}`;
    return `- \`${type.name}\` = ${object(type.fields.filter((field) => !shared.includes(field)))} et les champs communs`;
  });
  if (holders.length) lines.push(`- Champs communs : ${object(shared)}`);
  return lines;
}

/** Premier exemple complet de la spec. */
function example(spec) {
  const file = spec && `${SOCLE}ai/specs/${spec.split("/").pop()}`;
  if (!file || !existsSync(file)) return undefined;
  const blocks = [...readFileSync(file, "utf8").matchAll(/^```tsx?\n([\s\S]*?)^```/gm)].map((match) => match[1].trim());
  return blocks.find((block) => block.includes("<") && block.length < 1800);
}

function card(name, entry, exported, row) {
  const symbol = exported.get(name);
  const target = symbol.flags & ts.SymbolFlags.Alias ? checker.getAliasedSymbol(symbol) : symbol;
  const at = target.valueDeclaration ?? target.declarations?.[0];
  if (!at) return undefined;
  const type = checker.getTypeOfSymbolAtLocation(target, at);
  const signature = type.getCallSignatures()[0];
  if (!signature) return undefined;
  const lines = [`# ${name}`, "", role(row.role), "", `\`import { ${name} } from "${entry}";\``];
  const component = /^[A-Z]/.test(name);
  let props = [];
  let text = "";
  if (component) {
    const parameter = signature.getParameters()[0];
    props = parameter ? options(checker.getTypeOfSymbolAtLocation(parameter, at), at) : [];
    const parts = checker
      .getPropertiesOfType(type)
      .filter((part) => /^[A-Z]/.test(part.name))
      .map((part) => {
        const signature = checker.getTypeOfSymbolAtLocation(part, at).getCallSignatures()[0];
        const own = signature?.getParameters()[0];
        return {
          name: `${name}.${part.name}`,
          options: own ? options(checker.getTypeOfSymbolAtLocation(own, at), at) : [],
        };
      });
    props.sort((a, b) => Number(b.required) - Number(a.required));
    lines.push(
      "",
      "Options (sans `?` : obligatoire) :",
      "",
      ...props.filter((option) => !HIDDEN.has(option.name) && !HIDDEN.has(`${name}.${option.name}`)).map(line),
    );
    // `Page.Section` est `PageSection`, qui a sa fiche.
    for (const part of parts) {
      const same = exported.has(part.name.replace(".", "")) ? part.name.replace(".", "") : undefined;
      if (same || part.name === "DetailPage.Section")
        lines.push("", `\`${part.name}\` : mêmes options que \`${same ?? "PageSection"}\`.`);
      else lines.push("", `\`${part.name}\` :`, "", ...part.options.map(line));
    }
    text = [...props, ...parts.flatMap((part) => part.options)].map((option) => option.text).join(" ");
  } else {
    text = simple(checker.signatureToString(signature, at, FORMAT));
    lines.push("", `Signature : \`${name}${text}\``);
  }
  const seen = new Set([name, `${name}Props`]);
  const types = [];
  let next = cited(text, exported);
  for (let depth = 0; depth < (component ? DEPTH : DEPTH + 3); depth += 1) {
    const level = [...new Set(next)].filter((wanted) => !seen.has(wanted));
    next = [];
    for (const wanted of level) {
      seen.add(wanted);
      const described = describeType(wanted, exported);
      if (!described) continue;
      types.push(described);
      next.push(...cited(described.raw, exported));
    }
  }
  // Au-delà des niveaux montrés, une liste de valeurs (`"info" | "success" | …`) reste donnée : sans elle, on la devine.
  for (const wanted of new Set(next)) {
    const described = seen.has(wanted) ? undefined : describeType(wanted, exported);
    if (described?.text && /^"[^"]*"(\s*\|\s*"[^"]*")+$/.test(described.raw)) types.push(described);
  }
  if (types.length) lines.push("", "Types :", "", ...typeLines(types));
  const code = example(row.spec);
  if (code) lines.push("", "Exemple :", "", "```tsx", code, "```");
  const pages = PAGES.filter(([, page]) => new RegExp(`\\b${name}\\b`).test(page)).map(([page]) => page);
  if (pages.length)
    lines.push("", `Dans une page entière : ${pages.map((page) => `\`alfred guide exemple ${page}\``).join(", ")}.`);
  return lines.join("\n");
}

export function build() {
  const ai = readFileSync(`${SOCLE}ai/AI.md`, "utf8");
  const rows = usableRows(ai);
  const cards = {};
  const everything = new Map();
  const perEntry = Object.entries(ENTRIES).map(([entry, file]) => {
    const module = checker.getSymbolAtLocation(program.getSourceFile(SOCLE + file));
    const names = new Map(checker.getExportsOfModule(module).map((symbol) => [symbol.name, symbol]));
    for (const [name, symbol] of names) if (!everything.has(name)) everything.set(name, symbol);
    return [entry, names];
  });
  // Le catalogue d’AI.md donne le rôle et la spec ; ce qu’il ne nomme pas (`PageSection`, `useOpenForm`) les prend de sa
  // déclaration et du composant de son fichier.
  const known = new Map(rows.flatMap((row) => row.names.map((name) => [name, row])));
  const old = new Set(readDeprecated(ai).map(([name]) => name));
  for (const [entry, names] of perEntry) {
    for (const [name, symbol] of names) {
      if (cards[name] || isOutOfPages(name) || old.has(name) || !/^([A-Z]|use[A-Z])/.test(name)) continue;
      const target = symbol.flags & ts.SymbolFlags.Alias ? checker.getAliasedSymbol(symbol) : symbol;
      if (!(target.flags & ts.SymbolFlags.Value)) continue;
      const file = target.declarations?.[0]?.getSourceFile().fileName ?? "";
      const home = known.get(file.split("/").at(-2));
      const comment = ts.displayPartsToString(target.getDocumentationComment(checker)).replace(/\s+/g, " ");
      const made = card(name, entry, everything, known.get(name) ?? { role: comment, spec: home?.spec });
      if (made) cards[name] = made;
    }
  }
  // `Stack`, `Row` et `Text` de `@alfred/kit` : mêmes noms que ceux de socle-ui, options différentes.
  const kit = checker.getSymbolAtLocation(program.getSourceFile(`${ROOT}src/kit/index.tsx`));
  const kitNames = new Map(checker.getExportsOfModule(kit).map((symbol) => [symbol.name, symbol]));
  const kits = {};
  for (const [name, symbol] of kitNames) {
    const comment = ts.displayPartsToString(symbol.getDocumentationComment(checker)).replace(/\s+/g, " ");
    if (!(symbol.flags & ts.SymbolFlags.Value) || symbol.getJsDocTags(checker).some((tag) => tag.name === "deprecated"))
      continue;
    kits[name] = card(name, KIT, kitNames, { role: comment });
  }
  return `${JSON.stringify({ version: readVersion(ai), kit: kits, composants: cards }, null, 1)}\n`;
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const text = build();
  if (process.argv.includes("--check")) {
    if (readFileSync(OUT, "utf8") !== text) {
      console.error(
        "docs/espace/composants.json ne suit pas la version installée de socle-ui : node scripts/gen-composants.mjs",
      );
      process.exit(1);
    }
  } else writeFileSync(OUT, text);
}
