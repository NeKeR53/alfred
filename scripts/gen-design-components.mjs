// Génère le catalogue des composants de DESIGN.md (section 8) depuis la doc livrée avec socle-ui
// (node_modules/socle-ui/ai/AI.md) : noms actuels, rôle, spec à lire, anciens noms. La part écrite à la main
// (quand utiliser quoi) reste hors des marqueurs.
//
//   node scripts/gen-design-components.mjs          réécrit le catalogue
//   node scripts/gen-design-components.mjs --check  échoue si DESIGN.md n’est pas à jour
import { readFileSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

export const START = "<!-- socle-ui:catalogue:début";
export const END = "<!-- socle-ui:catalogue:fin -->";

/** Ce que la coquille d’Alfred ou l’hôte du cadre rendent : une page ne le rend jamais. */
const SHELL = new Set([
  "SocleProvider",
  "AppShell",
  "Sidebar",
  "Tabs",
  "NotificationCenter",
  "SettingsPage",
  "LoginPage",
  "CommandPalette",
  "WindowFrame",
  // Fenêtres du système, hors de l’app : la pastille, l’assistant près de l’heure, l’aperçu en plein écran.
  "FloatingPill",
  "Companion",
  "PreviewOverlay",
]);

/** Lancé depuis la racine du dépôt (`pnpm run check`, Vitest). */
const ROOT = `${process.cwd()}/`;

/** Refusés par Alfred (docs/espace/coquille.json, « interdits » : jamais de cartes) : hors du catalogue. */
const FORBIDDEN = new Set(
  JSON.parse(readFileSync(`${ROOT}docs/espace/coquille.json`, "utf8")).interdits.composants.map((item) => item.nom),
);

/** Le rôle tel que l’agent le lit : sans renvoi vers un composant refusé (« dans `Card variant="metric"` »). */
const withoutForbidden = (role) =>
  role.replace(/\s*\([^)`]*`(\w+)[^)]*\)/g, (match, name) => (FORBIDDEN.has(name) ? "" : match));

/** Première phrase du rôle, sans renvoi de décision (« (D-173) ») : la fiche et la spec disent le reste. */
const short = (role) =>
  role
    .replace(/\s*\((?:D|AP)-\d+[^)]*\)/g, "")
    .split(/(?<=[.!?]) (?=[A-ZÀÉ`])/)[0]
    .trim();

function section(text, title) {
  const start = text.indexOf(`\n## ${title}`);
  if (start < 0) throw new Error(`AI.md : section « ${title} » introuvable`);
  const end = text.indexOf("\n## ", start + 4);
  return text.slice(start, end < 0 ? undefined : end);
}

/** Lignes du tableau « Exports » : noms, type, rôle, spec. */
export function readExports(ai) {
  return section(ai, "Exports")
    .split("\n")
    .filter((line) => line.startsWith("| `"))
    .map((line) => {
      const cells = line
        .slice(1, -1)
        .split(/(?<!\\)\|/)
        .map((cell) => cell.trim());
      const [names, kind, role, spec] = cells;
      const specFile = /\(specs\/([^)]+)\)/.exec(spec ?? "")?.[1];
      return {
        names: [...names.matchAll(/`([^`]+)`/g)].map((match) => match[1]),
        kind,
        role,
        spec: specFile ? `docs/alfred/socle/specs/${specFile}` : null,
      };
    });
}

/** Anciens noms : [ancien, nouveau]. */
export function readDeprecated(ai) {
  return [...section(ai, "Anciens noms").matchAll(/^- `(\w+)` → `(\w+)`/gm)].map((match) => [match[1], match[2]]);
}

export function readVersion(ai) {
  return /^# socle-ui (\S+)/.exec(ai)?.[1] ?? "?";
}

/** Composant réservé à la coquille ou refusé par Alfred : une page ne le rend pas. */
export const isOutOfPages = (name) => SHELL.has(name) || FORBIDDEN.has(name);

/** Ce qu’une page peut rendre, avec son rôle tel que l’agent le lit. */
export const usableRows = (ai) =>
  readExports(ai)
    .filter((row) => !row.names.some(isOutOfPages))
    .map((row) => ({ ...row, role: withoutForbidden(row.role) }));

export function catalogue(ai) {
  const rows = readExports(ai);
  const version = readVersion(ai);
  const usable = usableRows(ai);
  const forbidden = rows.filter((row) => row.names.some((name) => FORBIDDEN.has(name)));
  const shell = rows.filter((row) => row.names.some((name) => SHELL.has(name)));
  const lines = [
    `${START} : généré par scripts/gen-design-components.mjs depuis node_modules/socle-ui/ai/AI.md ; ne pas modifier à la main -->`,
    "",
    `### Catalogue de socle-ui ${version}`,
    "",
    "Tous les composants, motifs et gabarits de la version installée, avec leur rôle. `alfred guide <Composant>` donne sa fiche : options, types, exemple. Ce qu’il exclut et son contenu : `docs/alfred/socle/specs/<Composant>.md`.",
    "",
    ...usable.map((row) => `- ${row.names.map((name) => `\`${name}\``).join(", ")} : ${short(row.role)}`),
    "",
    `Réservés à la coquille d’Alfred ou à l’hôte du cadre, jamais rendus par une page : ${shell
      .flatMap((row) => row.names)
      .map((name) => `\`${name}\``)
      .join(", ")}.`,
    "",
    `Refusés par Alfred, jamais de cartes (section « Jamais de cartes ») : ${forbidden
      .flatMap((row) => row.names)
      .map((name) => `\`${name}\``)
      .join(", ")}.`,
    "",
    "Anciens noms : ils marchent encore, mais `check` avertit et ils disparaîtront en socle-ui 2.0.0 (D-336). Écrire le nom actuel.",
    "",
    "| Ancien nom | Nom actuel |",
    "|---|---|",
    ...readDeprecated(ai).map(([old, current]) => `| \`${old}\` | \`${current}\` |`),
    "",
    END,
  ];
  return lines.join("\n");
}

export function render(design, ai) {
  const start = design.indexOf(START);
  const end = design.indexOf(END);
  if (start < 0 || end < start) throw new Error("DESIGN.md : marqueurs du catalogue introuvables");
  return design.slice(0, start) + catalogue(ai) + design.slice(end + END.length);
}

if (import.meta.url.startsWith("file:") && process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) {
  const root = fileURLToPath(new URL("..", import.meta.url));
  const designPath = `${root}DESIGN.md`;
  const aiPath = `${root}node_modules/socle-ui/ai/AI.md`;
  const design = readFileSync(designPath, "utf8");
  const next = render(design, readFileSync(aiPath, "utf8"));
  if (process.argv.includes("--check")) {
    if (next !== design) {
      console.error(
        "DESIGN.md n’est pas à jour avec socle-ui installé : lancer `node scripts/gen-design-components.mjs`.",
      );
      process.exit(1);
    }
  } else if (next !== design) {
    writeFileSync(designPath, next);
    console.log("DESIGN.md : catalogue de socle-ui régénéré.");
  }
}
