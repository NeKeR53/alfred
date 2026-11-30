import type { Turn, TurnItem } from "../model";

/**
 * Preuve de vérification d’un tour terminé, montrée près du compte rendu final : le résultat d’`alfred verify` (check,
 * capture et console de la page), à défaut celui d’`alfred check`, et « Non vérifié » quand le tour a modifié l’espace
 * sans rien vérifier.
 */
export interface TurnVerification {
  verified: boolean;
  /** Phrase lisible, sans « Vérifié : » ni « Non vérifié : » en tête : le titre de l’encart le dit. */
  text: string;
  /** Commande qui a donné la preuve ; absente quand rien n’a été vérifié. */
  source?: "verify" | "check";
}

type Activity = Extract<TurnItem, { kind: "activity" }>;

/** Appel à une commande `alfred <name>` (sous toute enveloppe de shell) ou à l’outil `alfred_<name>`. */
function isAlfredCommand(item: TurnItem, name: string): item is Activity {
  if (item.kind !== "activity" || (item.status !== "completed" && item.status !== "failed")) return false;
  const tool = new RegExp(`^(?:alfred_|mcp__alfred__)${name}$`);
  const command = new RegExp(`(?:^|[\\s'"&/\\\\])alfred(?:\\.exe|\\.cmd)?\\s+${name}\\b`);
  return tool.test(item.title.trim()) || command.test(item.detail ?? "") || command.test(item.title);
}

/** Texte JSON échappé d’un champ : `"report": "…"` lu même dans une sortie tronquée ou enveloppée. */
function stringField(content: string, key: string): string | undefined {
  const match = content.match(new RegExp(`"${key}"\\s*:\\s*("(?:[^"\\\\]|\\\\.)*")`));
  if (!match?.[1]) return undefined;
  try {
    return JSON.parse(match[1]) as string;
  } catch {
    return undefined;
  }
}

function booleanField(content: string, key: string): boolean | undefined {
  const match = content.match(new RegExp(`"${key}"\\s*:\\s*(true|false)`));
  return match ? match[1] === "true" : undefined;
}

/** Une phrase sans balises de code : l’encart montre du texte simple. */
const plain = (text: string) => text.replace(/`/g, "").trim();

/** Ce que `check` signale encore, d’après les champs de son rapport (sortie JSON entière seulement). */
const CHECK_FIELDS: Record<string, string> = {
  pages: "pages",
  runtimeErrors: "erreurs d’exécution",
  functions: "fonctions",
  tests: "tests",
  files: "fichiers",
  migrations: "migrations",
  structure: "structure",
  clients: "services",
  webhooks: "webhooks",
  schedules: "planifications",
  events: "événements",
};

function checkProblems(content: string): string[] {
  const start = content.indexOf("{");
  if (start < 0) return [];
  try {
    const report = JSON.parse(content.slice(start)) as Record<string, unknown>;
    return Object.keys(report).flatMap((key) => (CHECK_FIELDS[key] ? [CHECK_FIELDS[key]] : []));
  } catch {
    return [];
  }
}

const sentence = (text: string) => text.charAt(0).toUpperCase() + text.slice(1);

const withoutPrefix = (report: string) =>
  sentence(plain(report.replace(/^(?:Non vérifié|Vérifié)\s*:\s*/, "")).replace(/\.$/, ""));

/**
 * Preuve du tour : la dernière vérification faite. Rien pour un tour en cours, arrêté ou en erreur (l’encart d’arrêt
 * ou d’erreur le dit déjà), ni pour un tour qui n’a rien modifié et rien vérifié (une question, une explication).
 */
export function turnVerification(turn: Pick<Turn, "status" | "items" | "changedFiles">): TurnVerification | undefined {
  if (turn.status !== "done") return undefined;
  for (let index = turn.items.length - 1; index >= 0; index -= 1) {
    const item = turn.items[index];
    if (!item) continue;
    if (isAlfredCommand(item, "verify")) {
      const content = item.content ?? "";
      const verified = booleanField(content, "verified");
      const report = stringField(content, "report");
      if (verified === undefined && !report) continue;
      return {
        verified: verified === true,
        text: report ? `${withoutPrefix(report)}.` : verified ? "Page vérifiée." : "La vérification a échoué.",
        source: "verify",
      };
    }
  }
  for (let index = turn.items.length - 1; index >= 0; index -= 1) {
    const item = turn.items[index];
    if (!item || !isAlfredCommand(item, "check")) continue;
    const ok = booleanField(item.content ?? "", "ok");
    if (ok === undefined) continue;
    const problems = checkProblems(item.content ?? "");
    return {
      verified: false,
      text: ok
        ? "Check sans erreur, mais la page n’a pas été vue à l’écran (pas d’alfred verify)."
        : `Check signale encore des problèmes${problems.length ? ` : ${problems.join(", ")}` : ""}.`,
      source: "check",
    };
  }
  if (turn.changedFiles?.length)
    return { verified: false, text: "L’agent a modifié l’espace sans vérifier son travail." };
  return undefined;
}
