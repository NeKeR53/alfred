/**
 * Lecture de la sortie d’un outil, pour la dessiner sous sa ligne : lignes trouvées, texte numéroté, essais, pages web.
 * Chaque harnais écrit la sienne ; une forme non reconnue reste du texte, telle quelle.
 */

/** Fichier (et sa ligne) ou page, puis ce qu’on y lit. */
export interface Finding {
  title: string;
  text?: string;
}

/** `src/a.ts:12:  const x` (grep, rg) : l’endroit, puis la ligne. Le chemin d’un disque Windows garde son « : ». */
const MATCH_LINE = /^((?:[A-Za-z]:[\\/])?[^:\n]+):(\d+)[:-]\s?(.*)$/;

/** Lignes trouvées par une recherche ; `undefined` si la sortie n’a pas la forme « fichier:ligne:texte ». */
export function searchFindings(output: string): Finding[] | undefined {
  const lines = output.split("\n").filter((line) => line.trim() && line !== "--");
  const found = lines.flatMap((line) => {
    const match = MATCH_LINE.exec(line);
    // Le nom du fichier seul : son dossier cacherait le numéro de ligne.
    return match ? [{ title: `${match[1].split(/[\\/]/).pop()}:${match[2]}`, text: match[3].trim() }] : [];
  });
  return found.length && found.length >= lines.length - 1 ? found : undefined;
}

/** Ligne numérotée d’un fichier lu : « 12→texte » ou « 12 ⇥ texte ». */
const NUMBERED_LINE = /^\s*(\d+)(?:→|\t)(.*)$/;

/** Texte lu, sans les numéros que le harnais met devant chaque ligne ; `from` : numéro de la première. */
export function numberedText(output: string): { text: string; from?: number } {
  const lines = output.replace(/\n+$/, "").split("\n");
  const rows = lines.map((line) => NUMBERED_LINE.exec(line));
  // Le harnais peut finir par une remarque : seules les lignes numérotées du début comptent, elles se suivent.
  const end = rows.findIndex((row) => !row);
  const read = end < 0 ? rows : rows.slice(0, end);
  const from = Number(read[0]?.[1]);
  if (!read.length || read.some((row, index) => Number(row?.[1]) !== from + index)) return { text: output };
  return { text: read.map((row) => row?.[2] ?? "").join("\n"), from };
}

const sum = (matches: Iterable<RegExpMatchArray>, group: number) => {
  let total = 0;
  for (const match of matches) total += Number(match[group] ?? 0);
  return total;
};

/** Couleurs et mouvements de curseur d’un terminal. */
// biome-ignore lint/suspicious/noControlCharactersInRegex: les séquences ANSI commencent par le caractère d’échappement.
const ANSI = /\u001b\[[0-9;?]*[A-Za-z]/g;

/** Essais réussis et en échec d’une commande de test : Vitest, Jest, Cargo, Pytest. Sinon rien. */
export function testChecks(output: string): { passed: number; failed: number } | undefined {
  const text = output.replace(ANSI, "");
  const cargo = [...text.matchAll(/^test result: \w+\. (\d+) passed; (\d+) failed/gm)];
  if (cargo.length) return found(sum(cargo, 1), sum(cargo, 2));
  const line =
    /^\s*Tests:?\s+(.*\d+ (?:passed|failed).*)$/m.exec(text)?.[1] ??
    /^=+ (.*\d+ (?:passed|failed).*) in [\d.]+s.*=+$/m.exec(text)?.[1];
  if (!line) return undefined;
  return found(Number(/(\d+) passed/.exec(line)?.[1] ?? 0), Number(/(\d+) failed/.exec(line)?.[1] ?? 0));
}

const found = (passed: number, failed: number) => (passed + failed ? { passed, failed } : undefined);

/** Une page dans la sortie d’une recherche : `{"title":"…","url":"…"}`. */
const PAGE = (() => {
  const text = String.raw`("(?:[^"\\\p{Cc}]|\\(?:["\\/bfnrt]|u[0-9a-fA-F]{4}))*")`;
  return new RegExp(String.raw`\{"title":\s*${text},\s*"url":\s*${text}`, "gu");
})();

/** Pages d’une recherche web (`Links: [{title, url}]` de Claude Code) : leur titre et leur site. */
export function webPages(output: string): Finding[] | undefined {
  const pages: Finding[] = [];
  // Page par page, pas la liste entière : une sortie coupée montre encore les pages reçues.
  for (const [, list] of output.matchAll(/^Links: \[(.*)$/gm))
    for (const [, title, url] of list.matchAll(PAGE))
      pages.push({ title: JSON.parse(title) as string, text: hostOf(JSON.parse(url) as string) });
  return pages.length ? pages : undefined;
}

function hostOf(url: string): string {
  try {
    return new URL(url).host.replace(/^www\./, "");
  } catch {
    return url;
  }
}
