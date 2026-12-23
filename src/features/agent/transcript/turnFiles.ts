/** Fichiers produits dans une conversation, pour ses vignettes : sous le message, et dans le suivi à droite. */
import { activityImageOutput, isLocalImageReference, referencedLocalImages } from "../lib/chatImages";
import { conversationFilePath, referencedLocalFiles } from "../lib/conversationFileKinds";
import { type Conversation, requestTurn, type Turn } from "../model";

/**
 * Images remises par l’agent ou générées, visibles sous le tour hors du détail : les images lues par les outils
 * (une photo jointe par l’utilisateur) ne sont pas des livrables à répéter sous la réponse.
 */
export function producedImages(turn: Pick<Turn, "items">): string[] {
  return turn.items.flatMap((item) =>
    item.kind === "activity" && (item.title === "Génération d’image" || item.title === "Image de l’agent")
      ? [...(item.images ?? []), ...activityImageOutput(item.content ?? "").images]
      : [],
  );
}

/** Fichiers remis par les outils d’un tour. */
export function producedFiles(turn: Pick<Turn, "items">): string[] {
  return turn.items.flatMap((item) => (item.kind === "activity" ? (item.files ?? []) : []));
}

/** Une seule fois chacun, par son chemin. */
export function uniqueFiles(files: readonly string[]): string[] {
  const seen = new Set<string>();
  return files.filter((file) => {
    const path = conversationFilePath(file);
    return !seen.has(path) && seen.add(path);
  });
}

/**
 * Fichiers d’un tour fini : ceux que ses outils ont remis, et ceux que l’agent cite. Gardés par tour : un tour fini ne
 * change plus, et le suivi relit la conversation à chaque fragment d’une réponse.
 */
const byTurn = new WeakMap<Turn, string[]>();
function filesOf(turn: Turn): string[] {
  if (turn.endedAt === undefined) return [];
  const known = byTurn.get(turn);
  if (known) return known;
  const cited = turn.items.flatMap((item) =>
    item.kind === "message" ? [...referencedLocalImages(item.content), ...referencedLocalFiles(item.content)] : [],
  );
  // Une image en ligne n’a pas de chemin : elle reste sous son message.
  const files = uniqueFiles([...producedFiles(turn), ...producedImages(turn).filter(isLocalImageReference), ...cited]);
  byTurn.set(turn, files);
  return files;
}

/** Vignettes du suivi : les plus récentes. */
export const SHOWN_FILES = 12;
/** Au-delà, un fichier ne se lit plus que dans le fil. */
export const FILES_KEPT_MS = 24 * 3_600_000;

/** Tours finis de la dernière demande, comptes rendus et workers compris, qui ont rendu un fichier depuis 24 h. */
function latestTurns(turns: readonly Turn[], now: number): Turn[] {
  const asked = requestTurn(turns);
  return turns
    .slice(asked ? turns.indexOf(asked) : 0)
    .filter((turn) => filesOf(turn).length > 0 && (turn.endedAt ?? 0) + FILES_KEPT_MS > now);
}

type Turns = Pick<Conversation, "turns"> | undefined;

/** Fichiers de la dernière demande (AP-115), le plus récent d’abord : la suivante, ou 24 h, les retire du suivi. */
export function latestFiles(conversation: Turns, now: number): string[] {
  const files = latestTurns(conversation?.turns ?? [], now)
    .flatMap(filesOf)
    .reverse();
  return uniqueFiles(files).slice(0, SHOWN_FILES);
}

/** Heure où le premier de ces fichiers quitte le suivi ; `undefined` : aucun. */
export function latestFilesUntil(conversation: Turns, now: number): number | undefined {
  const [first] = latestTurns(conversation?.turns ?? [], now);
  return first?.endedAt === undefined ? undefined : first.endedAt + FILES_KEPT_MS;
}
