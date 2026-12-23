// Aucun CSS maison dans Alfred (CLAUDE.md, « Design system » ; AGENTS.md, « Pas de CSS maison ») : tout ce qui se voit
// vient d’un composant, d’une option ou d’un token de socle-ui. Ce test relit tout le code d’Alfred (src/, hors tests)
// et index.html (avec pill.html), et échoue dès qu’un style écrit à la main réapparaît : feuille de style, import de CSS, `style` ou
// `className`, style posé sur le DOM, balise HTML brute en JSX, librairie de style, couleur en dur. Un besoin que
// socle-ui ne couvre pas ne s’écrit pas ici : il se demande au socle (« Hors design », puis /design propose).
import { readdirSync, readFileSync, statSync } from "node:fs";
import { join, relative } from "node:path";
import { describe, expect, it } from "vitest";

const ROOT = process.cwd();

/**
 * Seules exceptions, chacune avec sa raison. Aucune ne dessine quoi que ce soit dans l’interface d’Alfred.
 * Une règle ajoutée ici doit dire pourquoi socle-ui ne peut pas la porter.
 */
const ALLOWED: Record<string, { rules: Rule[]; why: string }> = {
  "src/runtime/screenshotPage.ts": {
    rules: ["dom-style", "color"],
    why: "moteur de capture : recopie en ligne les styles calculés par le navigateur pour dessiner l’image, sans en ajouter",
  },
  "src/runtime/reviewPage.ts": {
    rules: ["dom-style"],
    why: "sonde invisible qui lit la couleur calculée de --primary pour mesurer un contraste ; sections hors écran dessinées le temps d’une mesure (D-573), puis rendues telles quelles",
  },
  "src/runtime/accent.ts": {
    rules: ["color"],
    why: "SocleProvider attend l’accent en hexadécimal (D-012) ; à retirer quand il acceptera le nom d’une teinte --hue-*",
  },
};

/** Feuilles que socle-ui demande lui-même à l’app de charger. */
const ALLOWED_CSS_IMPORTS = new Set([
  "socle-ui/base.css",
  "socle-ui/styles.css",
  // Moteur de `Terminal` de socle-ui (spec Terminal) : la feuille de xterm.js, chargée avec lui.
  "@xterm/xterm/css/xterm.css",
]);

/** Balises sans rendu propre : `form` ne porte que l’envoi au clavier (Entrée), sa mise en page reste au socle. */
const ALLOWED_TAGS = new Set(["form"]);

const HTML_TAGS =
  "a|abbr|article|aside|audio|b|blockquote|br|button|canvas|caption|code|dd|details|dialog|div|dl|dt|em|fieldset|" +
  "figure|footer|form|h1|h2|h3|h4|h5|h6|header|hr|i|iframe|img|input|kbd|label|legend|li|main|mark|nav|ol|option|p|" +
  "path|pre|section|select|small|span|strong|sub|summary|sup|svg|table|tbody|td|textarea|th|thead|tr|u|ul|video";

type Rule = "stylesheet" | "css-import" | "jsx-style" | "dom-style" | "style-library" | "html-tag" | "color";

const RULES: { rule: Rule; test: RegExp; message: string; tsxOnly?: boolean }[] = [
  {
    rule: "jsx-style",
    test: /\s(style|className)=[{"']|createElement\(.*\b(style|className):/,
    message: "`style` ou `className` : une option du composant socle-ui, ou Stack/Text",
  },
  {
    rule: "dom-style",
    test: /\.style\b\s*(\.|=|\[)|\bcssText\b|setAttribute\(\s*["']style["']|createElement(NS)?\([^)]*["']style["']|\binsertRule\(|\badoptedStyleSheets\b|<style\b/,
    message: "style posé sur le DOM",
  },
  {
    rule: "style-library",
    test: /from\s+["'](styled-components|@emotion\/[^"']+|tailwindcss[^"']*|clsx|classnames|@vanilla-extract\/[^"']+|@stitches\/[^"']+)["']/,
    message: "librairie de style",
  },
  {
    rule: "html-tag",
    test: new RegExp(`<(${HTML_TAGS})(?=[\\s>/])`),
    message: "balise HTML brute : un composant de socle-ui (Stack, Text, VisuallyHidden…)",
    tsxOnly: true,
  },
  {
    rule: "color",
    test: /(["'`])(?:(?!\1).)*?(#[0-9a-fA-F]{3,8}\b|\b(?:rgb|rgba|hsl|hsla|oklch|oklab)\s*\()/,
    message: "couleur en dur : un token de socle-ui",
  },
];

const STYLESHEET = /\.(css|scss|sass|less|styl|pcss)$/;
const SKIP = /\.test\.(ts|tsx)$|\.test-helper\.(ts|tsx)$|settingsHarness\.tsx$|^src\/runtime\/generated\//;

function files(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    // Sous Windows, `relative` rend des « \ » : les exemptions et SKIP s’écrivent avec « / ».
    const path = join(dir, name);
    return statSync(path).isDirectory() ? files(path) : [relative(ROOT, path).replaceAll("\\", "/")];
  });
}

/** Retire les commentaires, en gardant les lignes : une règle citée dans un commentaire n’est pas du code. */
function code(text: string): string[] {
  const noBlocks = text.replace(/\/\*[\s\S]*?\*\//g, (block) => block.replace(/[^\n]/g, " "));
  return noBlocks.split("\n").map((line) => line.replace(/(^|\s)\/\/.*$/, "$1"));
}

function findHouseCss(): string[] {
  const found: string[] = [];
  const all = files(join(ROOT, "src")).filter((path) => !SKIP.test(path));
  for (const path of all) {
    if (STYLESHEET.test(path)) found.push(`${path} : feuille de style d’Alfred`);
  }
  for (const path of all.filter((file) => /\.(ts|tsx)$/.test(file))) {
    const allowed = ALLOWED[path]?.rules ?? [];
    code(readFileSync(join(ROOT, path), "utf8")).forEach((line, index) => {
      for (const css of line.matchAll(
        /(?:from\s+|import\s*\(\s*|^import\s+)["']([^"']+\.(?:css|scss|sass|less))["']/g,
      )) {
        if (!ALLOWED_CSS_IMPORTS.has(css[1])) found.push(`${path}:${index + 1} : import de « ${css[1]} »`);
      }
      for (const { rule, test, message, tsxOnly } of RULES) {
        if (allowed.includes(rule) || (tsxOnly && !path.endsWith(".tsx"))) continue;
        const match = line.match(test);
        if (!match) continue;
        if (rule === "html-tag" && ALLOWED_TAGS.has(match[1])) continue;
        found.push(`${path}:${index + 1} : ${message} (« ${match[0].trim()} »)`);
      }
    });
  }
  for (const page of ["index.html", "pill.html"]) {
    const html = readFileSync(join(ROOT, page), "utf8");
    if (/<style\b|\sstyle=/.test(html)) found.push(`${page} : style écrit dans la page`);
  }
  return found;
}

describe("aucun CSS maison", () => {
  it("le code d’Alfred n’écrit aucun style : tout vient de socle-ui", () => {
    expect(findHouseCss()).toEqual([]);
  });

  it("chaque exception dit pourquoi socle-ui ne peut pas la porter, et existe encore", () => {
    for (const [path, { why }] of Object.entries(ALLOWED)) {
      expect(why.length, path).toBeGreaterThan(20);
      expect(statSync(join(ROOT, path)).isFile(), path).toBe(true);
    }
  });

  it("reconnaît chaque forme de CSS maison", () => {
    const samples: Record<Rule, string> = {
      stylesheet: "",
      "css-import": "",
      "jsx-style": "<Stack style={{ borderRadius: 12 }}>",
      "dom-style": 'node.style.borderRadius = "12px";',
      "style-library": 'import styled from "styled-components";',
      "html-tag": '<div role="alert">',
      // Assemblée en deux morceaux : le littéral entier déclencherait la règle biome « couleur en dur ».
      color: `const pastille = "#${"e8e8e8"}";`,
    };
    for (const { rule, test } of RULES) expect(test.test(samples[rule]), rule).toBe(true);
    expect(RULES[0].test.test('new Intl.NumberFormat("fr", { style: "percent" })')).toBe(false);
  });
});
