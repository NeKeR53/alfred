import { expect, it } from "vitest";
import { measure, offences, type RatchetRule, readBaseline, readSources } from "./support/contractRatchet";

/**
 * Cliquet du chargement (CLAUDE.md, « UI d’abord, asynchrone par défaut ») : aucun appel réseau hors de
 * `src/lib/native.ts`, aucune erreur changée en valeur vide, aucune minuterie locale de plus. Les écarts existants
 * sont comptés par fichier dans `loadingContracts.baseline.json` ; elle ne se relève pas à la main.
 */
const matches = (pattern: RegExp) => (source: string) => [...source.matchAll(pattern)].length;

const EMPTY = String.raw`(?:\[\]|null|undefined|\(\{\}\)|\{\s*\}|""|false|new (?:Map|Set)\b|void 0|set\w+\((?:\[\]|null|undefined|\{\})\))`;
const ARROW = String.raw`(?:async\s*)?\(\s*\w*(?:\s*:\s*\w+)?\s*\)\s*=>\s*`;

const rules: RatchetRule[] = [
  {
    id: "reseau-hors-native",
    message: "Le cœur fait les requêtes : passer par `invoke` (src/lib/native.ts), un état partagé ou un connecteur.",
    count: matches(
      /(?<![.\w])fetch\((?!reference)|\b(?:window|globalThis|self)\.fetch\(|\bnew (?:XMLHttpRequest|EventSource|WebSocket)\(|sendBeacon\(|@tauri-apps\/plugin-http/g,
    ),
    applies: (file) => file !== "src/lib/native.ts",
  },
  {
    id: "erreur-changee-en-absence",
    message:
      "Une erreur n’est pas une absence : la porter dans l’état affiché, la notifier ou garder la valeur connue.",
    count: (source) =>
      // `.catch(() => [])`, `.catch(function…)` vide, second argument de `.then(…, () => undefined)`.
      matches(new RegExp(String.raw`\.catch\(\s*${ARROW}${EMPTY}`, "g"))(source) +
      matches(new RegExp(String.raw`,\s*${ARROW}${EMPTY}\s*,?\s*\)`, "g"))(source) +
      matches(/\bcatch\s*(?:\([^)]*\)\s*)?\{\s*(?:return\s*(?:\[\]|null|undefined|\{\}|""|false)?;?\s*)?\}/g)(source),
  },
  {
    id: "minuterie-locale",
    message: "Utiliser un store de domaine, la politique `refresh` d’un état ou un événement du cœur.",
    count: matches(/\bset(?:Interval|Timeout)\(/g),
  },
];

it("aucun nouveau réseau hors du cœur, aucune erreur changée en absence, aucune minuterie locale (cliquet)", () => {
  const files = readSources();
  expect(files.length).toBeGreaterThan(150);
  const current = measure(rules, files);
  const found = offences(rules, current, readBaseline("tests/loadingContracts.baseline.json", current));
  expect(found, found.join("\n")).toEqual([]);

  // Contre-épreuve : chaque écart, ajouté à un fichier neuf ou à un fichier déjà compté, est refusé.
  for (const [line, rule] of [
    ['fetch("https://exemple.fr/api");', "reseau-hors-native"],
    ['new WebSocket("wss://exemple.fr");', "reseau-hors-native"],
    ['invoke("a").catch(() => [] as string[]);', "erreur-changee-en-absence"],
    ['invoke("a").catch((error: unknown) => undefined);', "erreur-changee-en-absence"],
    ['invoke("a").catch(() => setRows([]));', "erreur-changee-en-absence"],
    ['invoke("a").then(show, () => undefined);', "erreur-changee-en-absence"],
    ["try { lire(); } catch (error) { return []; }", "erreur-changee-en-absence"],
    ["setInterval(relire, 1000);", "minuterie-locale"],
    ["setTimeout(relire, 1000);", "minuterie-locale"],
  ] as const)
    for (const file of ["src/features/neuf/Page.tsx", "src/shell/AppShell.tsx", "src/features/agent/store.ts"]) {
      const known = files.find((candidate) => candidate.file === file)?.source ?? "";
      const changed = measure(rules, [{ file, source: `${known}\n${line}\n` }]);
      expect(offences(rules, changed, current).join(), `${line} dans ${file}`).toContain(rule);
    }
});
