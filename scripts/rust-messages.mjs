// Textes du cœur Rust montrés à l’utilisateur : relève les messages d’erreur (`AppError::new(…)`,
// `AppError::with_detail(…)`), les textes passés à `i18n::tr(…)` et ceux marqués par `i18n::fr(…)` (valeurs insérées
// dans un message, journaux traduits à la lecture) dans `src-tauri/src`, et écrit la liste de référence en français,
// `src-tauri/locales/fr.json`. Chaque autre langue (`en.json`, `es.json`…) traduit exactement
// ces textes : `cargo test i18n` le vérifie.
//
//   node scripts/rust-messages.mjs           écrit fr.json
//   node scripts/rust-messages.mjs --check   échoue si fr.json n’est plus à jour (pnpm check)
//   node scripts/rust-messages.mjs --missing en   affiche les textes que en.json n’a pas encore
//
// Un texte avec des valeurs est un gabarit : `format!("Le module « {id} » est introuvable.")` donne
// « Le module « {id} » est introuvable. » ; un `{}` sans nom devient `{0}`, `{1}`… dans l’ordre. Une accolade du
// texte s’écrit `{{` ou `}}`, comme dans `format!`. Les journaux (`log`, `eprintln!`) et les tests ne sont pas relevés.
import { readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("..", import.meta.url));
const sources = join(root, "src-tauri/src");
const reference = join(root, "src-tauri/locales/fr.json");

function rustFiles(dir) {
  return readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) return rustFiles(path);
    return entry.name.endsWith(".rs") ? [path] : [];
  });
}

/** Le code sans ses modules de test (`#[cfg(test)] mod … {`, jusqu’à la fin du fichier) ni ses fichiers de test. */
function withoutTests(code) {
  const at = code.search(/#\[cfg\(test\)\]\s*(pub\s+)?mod\s+\w+\s*\{/);
  return at === -1 ? code : code.slice(0, at);
}

/** Lit une chaîne Rust à partir de `start` (un `"` ou un `r#"`) : son texte et la position qui la suit. */
function readString(code, start) {
  if (code[start] === "r") {
    let hashes = 0;
    let at = start + 1;
    while (code[at] === "#") {
      hashes += 1;
      at += 1;
    }
    const close = `"${"#".repeat(hashes)}`;
    const end = code.indexOf(close, at + 1);
    return { text: code.slice(at + 1, end), end: end + close.length };
  }
  let text = "";
  let at = start + 1;
  while (at < code.length && code[at] !== '"') {
    const char = code[at];
    if (char !== "\\") {
      text += char;
      at += 1;
      continue;
    }
    const next = code[at + 1];
    if (next === "\n" || next === "\r") {
      at += 2;
      while (/\s/.test(code[at])) at += 1;
      continue;
    }
    if (next === "u") {
      const close = code.indexOf("}", at);
      text += String.fromCodePoint(Number.parseInt(code.slice(at + 3, close), 16));
      at = close + 1;
      continue;
    }
    text += { n: "\n", t: "\t", r: "\r", 0: "\0" }[next] ?? next;
    at += 2;
  }
  return { text, end: at + 1 };
}

/** Gabarit d’une chaîne de `format!` : `{}` numérotés, noms gardés, formats (`:?`, `:.1`) retirés. */
function formatTemplate(text) {
  let out = "";
  let position = 0;
  for (let at = 0; at < text.length; at += 1) {
    const char = text[at];
    if ((char === "{" || char === "}") && text[at + 1] === char) {
      out += char + char;
      at += 1;
    } else if (char === "{") {
      const close = text.indexOf("}", at);
      const name = text
        .slice(at + 1, close)
        .split(":")[0]
        .trim();
      out += `{${name === "" ? position++ : name}}`;
      at = close;
    } else out += char;
  }
  return out;
}

/** Un texte ordinaire : ses accolades sont doublées, pour ne pas les lire comme des valeurs. */
const literalTemplate = (text) => text.replaceAll("{", "{{").replaceAll("}", "}}");

/** Fin de l’appel ouvert en `open` (la parenthèse qui le ferme), chaînes et caractères sautés. */
function callEnd(code, open) {
  let depth = 0;
  for (let at = open; at < code.length; at += 1) {
    const char = code[at];
    if (char === '"' || (char === "r" && /^r#*"/.test(code.slice(at, at + 4)) && !/\w/.test(code[at - 1]))) {
      at = readString(code, at).end - 1;
    } else if (char === "'" && code[at + 2] === "'") at += 2;
    else if (char === "'" && code[at + 1] === "\\") at = code.indexOf("'", at + 2);
    else if (char === "(") depth += 1;
    else if (char === ")") {
      depth -= 1;
      if (depth === 0) return at;
    }
  }
  return code.length;
}

/** Textes d’un argument : les chaînes, gabarit de `format!` pour la première d’un `format!(`. */
function stringsIn(code, start, end, constants, found) {
  for (let at = start; at < end; at += 1) {
    const isRaw = code[at] === "r" && /^r#*"/.test(code.slice(at, at + 4)) && !/\w/.test(code[at - 1]);
    if (code[at] === '"' || isRaw) {
      const { text, end: after } = readString(code, at);
      const before = code.slice(Math.max(start, at - 60), at);
      found.push(/format!\(\s*$/.test(before) ? formatTemplate(text) : literalTemplate(text));
      at = after - 1;
    } else if (code[at] === "'" && code[at + 2] === "'") at += 2;
    else if (code[at] === "'" && code[at + 1] === "\\") at = code.indexOf("'", at + 2);
  }
  // Un texte en constante (`AppError::new(NO_GIT)`) : sa valeur.
  const bare = code
    .slice(start, end)
    .trim()
    .match(/^(?:[\w:]+::)?([A-Z][A-Z0-9_]+)$/);
  if (bare && constants.has(bare[1])) found.push(literalTemplate(constants.get(bare[1])));
}

const files = rustFiles(sources).map((path) => withoutTests(readFileSync(path, "utf8")));
const constants = new Map();
for (const code of files)
  for (const match of code.matchAll(/const ([A-Z][A-Z0-9_]+): &str = "/g)) {
    constants.set(match[1], readString(code, match.index + match[0].length - 1).text);
  }

const found = [];
const calls = /AppError::(?:new|with_detail)\(|\bi18n::tr\(|\btr\(|\bi18n::fr\(/g;
for (const code of files) {
  for (const match of code.matchAll(calls)) {
    const open = match.index + match[0].length - 1;
    const end = callEnd(code, open);
    // `with_detail(message, détail)` : le message seul, pas le détail technique.
    let argEnd = end;
    if (match[0].startsWith("AppError::with_detail")) {
      let depth = 0;
      for (let at = open + 1; at < end; at += 1) {
        const char = code[at];
        if (char === '"') at = readString(code, at).end - 1;
        else if (char === "/" && code[at + 1] === "/") at = code.indexOf("\n", at);
        else if ("([{".includes(char)) depth += 1;
        else if (")]}".includes(char)) depth -= 1;
        else if (char === "," && depth === 0) {
          argEnd = at;
          break;
        }
      }
    }
    stringsIn(code, open + 1, argEnd, constants, found);
  }
}

/** Un texte à traduire contient des mots, pas seulement des valeurs et de la ponctuation. */
const translatable = (template) => /\p{L}{2,}/u.test(template.replace(/\{\{|\}\}/g, "").replace(/\{[^}]*\}/g, ""));
const templates = [...new Set(found.filter(translatable))].sort((a, b) => a.localeCompare(b, "fr"));

const mode = process.argv[2];
if (mode === "--check") {
  const current = JSON.parse(readFileSync(reference, "utf8"));
  const missing = templates.filter((template) => !current.includes(template));
  const extra = current.filter((template) => !templates.includes(template));
  if (missing.length || extra.length) {
    console.error(
      `src-tauri/locales/fr.json n’est plus à jour (${missing.length} textes nouveaux, ${extra.length} disparus) : ` +
        "lancer `node scripts/rust-messages.mjs`, puis traduire les nouveaux textes dans chaque langue.",
    );
    process.exit(1);
  }
  console.log(`Textes du cœur : ${templates.length}, fr.json à jour.`);
} else if (mode === "--missing") {
  const language = process.argv[3];
  const translated = JSON.parse(readFileSync(join(root, `src-tauri/locales/${language}.json`), "utf8"));
  const missing = templates.filter((template) => !(template in translated));
  console.log(JSON.stringify(missing, null, 2));
} else {
  writeFileSync(reference, `${JSON.stringify(templates, null, 2)}\n`);
  console.log(`src-tauri/locales/fr.json : ${templates.length} textes.`);
}
