// Outil des tests de contrats du chargement : jamais importé par l’application.
import { readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join, relative } from "node:path";

/**
 * Règle de cliquet : chaque correspondance est un écart. Les comptes, par règle et par fichier, sont figés dans un
 * fichier de référence ; un test échoue dès qu’un compte monte ou qu’un fichier s’ajoute. Un compte qui baisse passe.
 */
export interface RatchetRule {
  id: string;
  /** Ce qu’il faut faire à la place, cité dans l’échec. */
  message: string;
  /** Compte les écarts dans la source d’un fichier, sans ses commentaires. */
  count: (source: string) => number;
  applies?: (file: string) => boolean;
}

export type RatchetBaseline = Record<string, Record<string, number>>;

const root = join(import.meta.dirname, "../..");

export function sourceFiles(directory = join(root, "src")): string[] {
  return readdirSync(directory, { withFileTypes: true }).flatMap((entry) => {
    const path = join(directory, entry.name);
    if (entry.isDirectory()) return entry.name === "generated" ? [] : sourceFiles(path);
    return /\.tsx?$/.test(entry.name) && !/\.(test|test-helper)\.tsx?$|testCore\.ts$|\.d\.ts$/.test(entry.name)
      ? [relative(root, path).replaceAll("\\", "/")]
      : [];
  });
}

/** Retire les lignes de commentaire : un exemple dans une documentation n’est pas un écart. */
const code = (source: string) =>
  source
    .split("\n")
    .filter((line) => !/^\s*(\/\/|\/?\*)/.test(line))
    .join("\n");

export function measure(rules: readonly RatchetRule[], files: Array<{ file: string; source: string }>) {
  const result: RatchetBaseline = {};
  for (const rule of rules) {
    const counts: Record<string, number> = {};
    for (const { file, source } of files) {
      if (rule.applies && !rule.applies(file)) continue;
      const total = rule.count(code(source));
      if (total > 0) counts[file] = total;
    }
    result[rule.id] = counts;
  }
  return result;
}

/** Les écarts nouveaux par rapport à la référence, chacun avec la marche à suivre. */
export function offences(rules: readonly RatchetRule[], current: RatchetBaseline, baseline: RatchetBaseline) {
  return rules.flatMap((rule) =>
    Object.entries(current[rule.id] ?? {}).flatMap(([file, total]) => {
      const limit = baseline[rule.id]?.[file] ?? 0;
      return total > limit ? [`${file} — ${rule.id} : ${total} (au plus ${limit}). ${rule.message}`] : [];
    }),
  );
}

export const readSources = () =>
  sourceFiles().map((file) => ({ file, source: readFileSync(join(root, file), "utf8") }));

/** Référence figée ; `LOADING_BASELINE=write` la réécrit, seulement pour la resserrer. */
export function readBaseline(file: string, current: RatchetBaseline): RatchetBaseline {
  const path = join(root, file);
  if (process.env.LOADING_BASELINE === "write") {
    const sorted = Object.fromEntries(
      Object.entries(current).map(([id, files]) => [
        id,
        Object.fromEntries(Object.entries(files).sort(([a], [b]) => a.localeCompare(b, "en"))),
      ]),
    );
    writeFileSync(path, `${JSON.stringify(sorted, null, 2)}\n`);
  }
  return JSON.parse(readFileSync(path, "utf8")) as RatchetBaseline;
}
