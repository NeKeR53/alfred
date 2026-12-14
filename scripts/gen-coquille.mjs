// Génère les tableaux de placement des guides depuis la coquille d’Alfred (docs/espace/coquille.json) : zones,
// catalogue des éléments par besoin, usages du panneau de droite. Une règle de placement ne s’écrit plus à la main
// dans un guide : elle vient de la coquille, que tests/coquille.test.ts confronte au socle installé (D-648).
//
//   node scripts/gen-coquille.mjs          réécrit les blocs entre les marqueurs
//   node scripts/gen-coquille.mjs --check  échoue si un guide n’est pas à jour
import { readFileSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

export const COQUILLE = "docs/espace/coquille.json";

export const start = (name) =>
  `<!-- coquille:${name}:début (généré par scripts/gen-coquille.mjs depuis docs/espace/coquille.json : ne pas modifier à la main) -->`;
export const end = (name) => `<!-- coquille:${name}:fin -->`;

const cell = (text) => String(text).replace(/\|/g, "\\|").replace(/\n/g, " ");
const decisions = (list) => (list?.length ? list.join(", ") : "—");

/** Les blocs générés, par nom. */
export function blocks(coquille) {
  const byId = Object.fromEntries(coquille.elements.map((element) => [element.id, element]));
  const zoneName = Object.fromEntries(coquille.zones.map((zone) => [zone.id, zone.nom]));
  const short = (id) => byId[id]?.besoin.split(" (")[0] ?? id;

  const zones = [
    "| Zone | Sa responsabilité | On y met (catalogue) | Jamais | Socle |",
    "|---|---|---|---|---|",
    ...coquille.zones.map(
      (zone) =>
        `| **${cell(zone.nom)}** | ${cell(zone.responsabilite)}. ${cell(zone.pourquoi)} | ${zone.permis.map((id) => `\`${id}\``).join(", ")} | ${cell(zone.jamais)} | ${cell(zone.socle)} ; ${decisions(zone.decisions)} |`,
    ),
  ].join("\n");

  const catalogue = coquille.zones
    .map((zone) => {
      const rows = coquille.elements.filter((element) => element.zone === zone.id);
      if (!rows.length) return "";
      return [
        `**${zone.nom}**`,
        "",
        "| Élément (`id`) | Le besoin | Ce qu’on pose | Avec | Socle |",
        "|---|---|---|---|---|",
        ...rows.map(
          (element) =>
            `| \`${element.id}\` | ${cell(element.besoin)} | ${cell(element.element)} | ${cell(element.outil)} | ${decisions(element.decisions)} |`,
        ),
      ].join("\n");
    })
    .filter(Boolean)
    .join("\n\n");

  const repartir = [
    "| La demande contient… | Sa zone | Ce qu’on pose |",
    "|---|---|---|",
    ...coquille.elements.map(
      (element) => `| ${cell(element.besoin)} | ${cell(zoneName[element.zone])} | ${cell(element.element)} |`,
    ),
  ].join("\n");

  const panneau = [
    "| Usage (`role`) | Quand le prendre | Ce que rend le `Drawer` | S’affiche |",
    "|---|---|---|---|",
    ...coquille.panneau.map(
      (use) => `| \`${use.role}\` | ${cell(use.quand)} | ${cell(use.rend)} | ${cell(use.affiche)} |`,
    ),
  ].join("\n");

  const court = coquille.zones
    .map(
      (zone) =>
        `- ${zone.nom} : ${zone.permis.map((id) => `${short(id)} (\`${id}\`)`).join(" ; ")}. Jamais : ${zone.jamais.charAt(0).toLowerCase()}${zone.jamais.slice(1)}.`,
    )
    .join("\n");

  const { interdits: no } = coquille;
  const interdits = [
    `**Jamais de cartes.** ${no.pourquoi} \`check\` refuse :`,
    ...no.composants.map((item) => `- \`${item.nom}\` : ${cell(item.raison)}. À la place : ${item.aLaPlace}.`),
    ...no.options.map(
      (item) =>
        `- \`${item.composant}\` avec \`${item.option}\` : ${cell(item.raison)}. À la place : ${item.aLaPlace}.`,
    ),
    ...no.recettes.map((item) => `- la recette \`${item.nom}\` : ${cell(item.raison)}. À la place : ${item.aLaPlace}.`),
  ].join("\n");

  return { zones, catalogue, repartir, panneau, court, interdits };
}

/** Les guides et les blocs qu’ils portent. */
export const TARGETS = {
  "docs/espace/PLACEMENT.md": ["zones", "catalogue", "interdits"],
  "DESIGN.md": ["repartir", "interdits"],
  "docs/espace/guides/page.md": ["panneau", "interdits"],
  "docs/espace/guides/regles-page.md": ["court", "interdits"],
};

/** Le texte du guide, ses blocs remplacés par ceux de la coquille. */
export function render(text, generated, names, file = "guide") {
  let out = text;
  for (const name of names) {
    const open = start(name);
    const close = end(name);
    const from = out.indexOf(open);
    const to = out.indexOf(close);
    if (from < 0 || to < from) throw new Error(`${file} : marqueurs « coquille:${name} » introuvables`);
    out = `${out.slice(0, from + open.length)}\n${generated[name]}\n${out.slice(to)}`;
  }
  return out;
}

if (import.meta.url.startsWith("file:") && process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) {
  const root = fileURLToPath(new URL("..", import.meta.url));
  const coquille = JSON.parse(readFileSync(`${root}${COQUILLE}`, "utf8"));
  const generated = blocks(coquille);
  const check = process.argv.includes("--check");
  const stale = [];
  for (const [file, names] of Object.entries(TARGETS)) {
    const text = readFileSync(`${root}${file}`, "utf8");
    const next = render(text, generated, names, file);
    if (next === text) continue;
    if (check) stale.push(file);
    else writeFileSync(`${root}${file}`, next);
  }
  if (stale.length) {
    console.error(`Guides en retard sur ${COQUILLE} : ${stale.join(", ")}. Lance \`node scripts/gen-coquille.mjs\`.`);
    process.exit(1);
  }
}
