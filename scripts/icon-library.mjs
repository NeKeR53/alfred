// La bibliothèque d’icônes des agents (AP-164), générée une fois et gardée dans le dépôt :
// - src/features/agentSettings/iconWords.json : nom Lucide → [mots du nom, mots des étiquettes], en français et en anglais,
//   sans accent ni majuscule ; la fiche d’un agent le charge à l’ouverture du panneau seulement ;
// - src-tauri/src/agents/agent_icon_library.json : nom Lucide → ses formes, pour `set_agent_icon`.
// Sources : les dessins de lucide-react ; les étiquettes de Lucide (`lucide-tags.json`, le `tags.json` de lucide-static
// de la même version) ; la traduction `icon-words.fr.txt`. Lucide est sous licence ISC (https://lucide.dev/license).
//
//   node scripts/icon-library.mjs           écrit les deux fichiers
//   node scripts/icon-library.mjs --check   échoue s’ils ne sont plus à jour
import { readFileSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { icons } from "lucide-react";

const at = (path) => fileURLToPath(new URL(`../${path}`, import.meta.url));
const read = (path) => readFileSync(at(path), "utf8");

const tags = JSON.parse(read("scripts/lucide-tags.json"));
// `shuttlecock` n’est pas dans la version installée : son dessin vient de Lucide 1.x (ISC).
const extra = JSON.parse(read("src/features/roster/extraIcons.json"));
const french = new Map();
for (const line of read("scripts/icon-words.fr.txt").split("\n")) {
  if (line.startsWith("#")) continue;
  for (const entry of line.split("|")) {
    const [word, translation] = entry.split("=");
    if (translation) french.set(word.trim(), translation.trim());
  }
}

const EMPTY = new Set("a and au aux de des du en et la le les of ou the to un une".split(" "));
const fold = (text) =>
  text
    .normalize("NFD")
    .replace(/\p{Diacritic}/gu, "")
    .toLowerCase();
const split = (text) =>
  fold(text)
    .split(/[^a-z0-9]+/)
    .filter((word) => word.length > 1 && !EMPTY.has(word));
const translated = (words) => words.flatMap((word) => [word, ...split(french.get(word) ?? "")]);

const words = {};
const drawings = {};
for (const name of [...Object.keys(tags), ...Object.keys(extra)].sort()) {
  const key = name
    .split("-")
    .map((part) => part.charAt(0).toUpperCase() + part.slice(1))
    .join("");
  const nodes =
    extra[name] ?? icons[key]?.render({}, null).props.iconNode.map(([tag, { key: _, ...attrs }]) => [tag, attrs]);
  if (!nodes) continue;
  const parts = name.split("-").filter((part) => !/^\d+$/.test(part));
  const primary = [...new Set([...parts.flatMap((part) => translated([part])), ...split(french.get(name) ?? "")])];
  const secondary = new Set((tags[name] ?? []).flatMap((tag) => translated(split(tag))));
  words[name] = [primary.join(" "), [...secondary].filter((word) => !primary.includes(word)).join(" ")];
  drawings[name] = nodes;
}

const files = {
  "src/features/agentSettings/iconWords.json": words,
  "src-tauri/src/agents/agent_icon_library.json": drawings,
};
const check = process.argv.includes("--check");
for (const [path, content] of Object.entries(files)) {
  // Une icône par ligne : un changement de Lucide se relit.
  const lines = Object.entries(content).map(([name, value]) => `${JSON.stringify(name)}:${JSON.stringify(value)}`);
  const text = `{\n${lines.join(",\n")}\n}\n`;
  if (!check) writeFileSync(at(path), text);
  else if (read(path) !== text) {
    console.error(`${path} n’est plus à jour : node scripts/icon-library.mjs`);
    process.exitCode = 1;
  }
}
if (!check) console.log(`${Object.keys(words).length} icônes`);
