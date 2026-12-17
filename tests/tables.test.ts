// Tous les tableaux d’Alfred suivent deux règles :
// 1. dans une page, ils touchent les bords de leur zone : `joined` sur la section qui les porte (`PageSection`,
//    `DetailPage.Section`, D-666), ou `bodyPadding` sur la modale (D-638). Une `ListPage` touche les bords sous la barre
//    du haut (D-608). Dans les Réglages, rien ne touche les bords (D-671) : le tableau d’une section de `SettingsPage`
//    ne prend pas `joined`, et la `ListPage` d’une rubrique pleine garde la marge des autres rubriques ;
// 2. toutes leurs colonnes se règlent, la première comprise. En largeur `fill`, socle-ui ne met la poignée de la
//    première colonne que si une autre colonne est `grow` (Table, D-477, D-530) : sans elle, la première prend la
//    place restante et ne se règle pas. `width="content"` règle aussi toutes les colonnes. `ListPage` met lui-même
//    `grow` sur sa première colonne de texte après la première : il en faut donc une.
// Ce test relit src/ (hors tests) et échoue au premier tableau qui s’en écarte. Une zone où socle-ui ne permet pas de
// coller le tableau aux bords va dans HORS_DESIGN, avec sa raison : elle se corrige dans socle-ui (/design propose).
import { readdirSync, readFileSync, statSync } from "node:fs";
import { join, relative } from "node:path";
import ts from "typescript";
import { describe, expect, it } from "vitest";

const ROOT = process.cwd();

/** Tableaux que socle-ui ne sait pas encore coller aux bords, par fichier, avec la raison. */
const HORS_DESIGN: Record<string, string> = {
  "src/features/modules/page/InstalledTab.tsx":
    "ListPage sans appelant aujourd’hui (`useModulesTab`) : sa zone n’est pas connue",
};

/** ListPage qui touchent les bords : sous le TopBarActionsProvider d’AppShell (D-608). */
const LIST_PAGES_AT_EDGE: Record<string, string> = {
  "src/features/modules/page/DashboardTab.tsx": "page Création, dessinée par AppShell sous TopBarActionsProvider",
};

/** ListPage d’une rubrique pleine des Réglages : socle-ui leur donne la marge des autres rubriques (D-671). */
const LIST_PAGES_IN_SETTINGS: Record<string, string> = {
  "src/features/modules/page/ModulesTab.tsx":
    "rubrique pleine Réglages > Modules (PluginsRubric, `content` de la rubrique)",
  "src/features/modules/page/SkillsTab.tsx":
    "rubrique pleine Réglages > Skills (PluginsRubric, `content` de la rubrique)",
  "src/features/modules/page/AccountsTab.tsx":
    "rubrique pleine Réglages > Comptes (PluginsRubric, `content` de la rubrique)",
};

function sources(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    if (statSync(path).isDirectory()) return sources(path);
    return /\.tsx$/.test(name) && !/\.test\.tsx$/.test(name) ? [path] : [];
  });
}

const tagName = (node: ts.JsxOpeningLikeElement) => node.tagName.getText();

function attribute(node: ts.JsxOpeningLikeElement, name: string): ts.JsxAttribute | undefined {
  return node.attributes.properties.find(
    (property): property is ts.JsxAttribute => ts.isJsxAttribute(property) && property.name.getText() === name,
  );
}

function unwrap(expression: ts.Expression): ts.Expression {
  let current = expression;
  while (ts.isParenthesizedExpression(current) || ts.isAsExpression(current) || ts.isSatisfiesExpression(current))
    current = current.expression;
  return current;
}

/** Le tableau littéral rendu par une fonction (`return [...]`, ou corps d’une flèche). */
function returnedArray(fn: ts.SignatureDeclaration): ts.ArrayLiteralExpression | undefined {
  const body = (fn as ts.FunctionLikeDeclaration).body;
  if (!body) return undefined;
  if (!ts.isBlock(body)) {
    const value = unwrap(body);
    return ts.isArrayLiteralExpression(value) ? value : undefined;
  }
  let found: ts.ArrayLiteralExpression | undefined;
  const visit = (node: ts.Node) => {
    if (found || (node !== body && ts.isFunctionLike(node))) return;
    if (ts.isReturnStatement(node) && node.expression) {
      const value = unwrap(node.expression);
      if (ts.isArrayLiteralExpression(value)) found = value;
    }
    ts.forEachChild(node, visit);
  };
  visit(body);
  return found;
}

/** Les colonnes passées à un tableau, quand elles s’écrivent dans le fichier : littéral, constante ou fonction. */
function columnsOf(file: ts.SourceFile, node: ts.JsxOpeningLikeElement): ts.ArrayLiteralExpression | undefined {
  const value = attribute(node, "columns")?.initializer;
  if (!value || !ts.isJsxExpression(value) || !value.expression) return undefined;
  const expression = unwrap(value.expression);
  if (ts.isArrayLiteralExpression(expression)) return expression;
  const name = ts.isCallExpression(expression)
    ? expression.expression.getText()
    : ts.isIdentifier(expression)
      ? expression.text
      : undefined;
  if (!name) return undefined;
  let found: ts.ArrayLiteralExpression | undefined;
  const visit = (candidate: ts.Node) => {
    if (found) return;
    if (ts.isFunctionDeclaration(candidate) && candidate.name?.text === name) found = returnedArray(candidate);
    if (ts.isVariableDeclaration(candidate) && candidate.name.getText() === name && candidate.initializer) {
      const initializer = unwrap(candidate.initializer);
      if (ts.isArrayLiteralExpression(initializer)) found = initializer;
      else if (ts.isArrowFunction(initializer) || ts.isFunctionExpression(initializer))
        found = returnedArray(initializer);
    }
    ts.forEachChild(candidate, visit);
  };
  visit(file);
  return found;
}

function property(column: ts.ObjectLiteralExpression, name: string): ts.Expression | undefined {
  for (const entry of column.properties)
    if (ts.isPropertyAssignment(entry) && entry.name.getText() === name) return unwrap(entry.initializer);
  return undefined;
}

const objects = (columns: ts.ArrayLiteralExpression) =>
  columns.elements.map((element) => (ts.isObjectLiteralExpression(element) ? element : undefined));

/** `Table` : une colonne `grow` après la première, ou `width="content"`. */
function tableResizes(file: ts.SourceFile, node: ts.JsxOpeningLikeElement): boolean | "unreadable" {
  const width = attribute(node, "width")?.initializer;
  if (width && ts.isStringLiteral(width) && width.text === "content") return true;
  const columns = columnsOf(file, node);
  if (!columns) return "unreadable";
  return objects(columns).some(
    (column, index) => index > 0 && column && property(column, "grow")?.kind === ts.SyntaxKind.TrueKeyword,
  );
}

/** `ListPage` : une colonne de texte après la première (ListPage la fait grandir). */
function listPageResizes(file: ts.SourceFile, node: ts.JsxOpeningLikeElement): boolean | "unreadable" {
  const columns = columnsOf(file, node);
  if (!columns) return "unreadable";
  return objects(columns).some((column, index) => {
    if (index === 0 || !column || property(column, "switch") || property(column, "action")) return false;
    const type = property(column, "type");
    return !type || (ts.isStringLiteral(type) && type.text === "text");
  });
}

/**
 * `joined`, `padded` : dans une page, accolé ou non. `settings` : dans les Réglages, avec la marge (attendu) ;
 * `settings-joined` : section de Réglages marquée `joined` (refusé, D-671).
 */
type Edge = "joined" | "padded" | "settings" | "settings-joined" | "none";

/** Les endroits du fichier qui emploient un nom (`<MarketTable …>`, `{table}`), hors sa déclaration. */
function usesOf(file: ts.SourceFile, name: ts.Identifier): ts.Identifier[] {
  const found: ts.Identifier[] = [];
  const visit = (node: ts.Node) => {
    if (ts.isIdentifier(node) && node !== name && node.text === name.text) found.push(node);
    ts.forEachChild(node, visit);
  };
  visit(file);
  return found;
}

/**
 * La zone qui porte le tableau : la section ou la modale JSX la plus proche, ou la section de SettingsPage dont il est
 * le `content`. Un tableau rangé dans une variable ou rendu par un composant du fichier suit ses emplois : il touche les
 * bords si chacun d’eux les touche, il est dans les Réglages si chacun d’eux y est.
 */
function edgeOf(file: ts.SourceFile, node: ts.Node, depth = 0): Edge {
  for (let current = node.parent; current; current = current.parent) {
    if (
      ts.isPropertyAssignment(current) &&
      current.name.getText() === "content" &&
      ts.isObjectLiteralExpression(current.parent)
    )
      return property(current.parent, "joined") ? "settings-joined" : "settings";
    if (
      depth < 3 &&
      (ts.isVariableDeclaration(current) || ts.isFunctionDeclaration(current)) &&
      current.name &&
      ts.isIdentifier(current.name)
    ) {
      const uses = usesOf(file, current.name).map((use) => edgeOf(file, use, depth + 1));
      if (uses.length > 0) {
        if (uses.includes("settings-joined")) return "settings-joined";
        for (const edge of ["joined", "settings"] as const) if (uses.every((use) => use === edge)) return edge;
        return uses.includes("padded") ? "padded" : "none";
      }
    }
    if (!ts.isJsxElement(current)) continue;
    const opening = current.openingElement;
    const name = tagName(opening);
    if (name === "PageSection" || name === "DetailPage.Section")
      return attribute(opening, "joined") ? "joined" : "padded";
    if (name === "Modal") {
      const padding = attribute(opening, "bodyPadding")?.initializer;
      if (!padding) return "padded";
      return ts.isStringLiteral(padding) && padding.text !== "none" ? "padded" : "joined";
    }
  }
  return "none";
}

interface Found {
  file: string;
  line: number;
  kind: "Table" | "ListPage";
  resizes: boolean | "unreadable";
  edge: Edge;
}

function tables(): Found[] {
  return sources(join(ROOT, "src")).flatMap((path) => {
    const file = ts.createSourceFile(path, readFileSync(path, "utf8"), ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX);
    const name = relative(ROOT, path).split("\\").join("/");
    const found: Found[] = [];
    const visit = (node: ts.Node) => {
      if (ts.isJsxOpeningElement(node) || ts.isJsxSelfClosingElement(node)) {
        const kind = tagName(node);
        if (kind === "Table" || kind === "ListPage") {
          found.push({
            file: name,
            line: file.getLineAndCharacterOfPosition(node.getStart()).line + 1,
            kind,
            resizes: kind === "Table" ? tableResizes(file, node) : listPageResizes(file, node),
            edge:
              kind === "Table"
                ? edgeOf(file, node)
                : name in LIST_PAGES_AT_EDGE
                  ? "joined"
                  : name in LIST_PAGES_IN_SETTINGS
                    ? "settings"
                    : "none",
          });
        }
      }
      ts.forEachChild(node, visit);
    };
    visit(file);
    return found;
  });
}

describe("tableaux d’Alfred", () => {
  const all = tables();
  const where = ({ file, line, kind }: Found) => `${file}:${line} (${kind})`;

  it("trouve les tableaux", () => {
    expect(all.length).toBeGreaterThan(10);
  });

  it("chaque tableau règle toutes ses colonnes, la première comprise", () => {
    const unreadable = all.filter((table) => table.resizes === "unreadable").map(where);
    expect(unreadable, "colonnes que le test ne sait pas relire : les écrire dans le fichier").toEqual([]);
    const fixed = all.filter((table) => table.resizes === false).map(where);
    expect(fixed, "ajouter `grow: true` à une colonne après la première (Table, D-530)").toEqual([]);
  });

  it("dans une page, chaque tableau touche les bords de sa zone", () => {
    const padded = all
      .filter(
        (table) => !["joined", "settings", "settings-joined"].includes(table.edge) && !(table.file in HORS_DESIGN),
      )
      .map(where);
    expect(padded, "`joined` sur la section, `bodyPadding` sur la modale, ou Hors design").toEqual([]);
  });

  it("dans les Réglages, chaque tableau garde la marge de la rubrique", () => {
    const joined = all.filter((table) => table.edge === "settings-joined").map(where);
    expect(joined, "retirer `joined` de la section : rien ne touche les bords des Réglages (D-671)").toEqual([]);
  });

  it("une exception Hors design sert encore", () => {
    const used = new Set(
      all.filter((table) => !["joined", "settings"].includes(table.edge)).map((table) => table.file),
    );
    expect(Object.keys(HORS_DESIGN).filter((file) => !used.has(file))).toEqual([]);
    const listPages = new Set(all.filter((table) => table.kind === "ListPage").map((table) => table.file));
    expect(
      [...Object.keys(LIST_PAGES_AT_EDGE), ...Object.keys(LIST_PAGES_IN_SETTINGS)].filter(
        (file) => !listPages.has(file),
      ),
    ).toEqual([]);
  });
});
