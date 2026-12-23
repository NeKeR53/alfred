/** Fichiers produits dans une conversation, pour ses vignettes : sous le message, et dans le suivi à droite. */
import { activityImageOutput, isLocalImageReference, referencedLocalImages } from "../lib/chatImages";
import { conversationFilePath, referencedLocalFiles } from "../lib/conversationFileKinds";
import type { Conversation, Turn } from "../model";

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

/** Fichiers produits dans la conversation, le plus récent d’abord. */
export function conversationFiles(conversation: Pick<Conversation, "turns"> | undefined): string[] {
  const files: string[] = [];
  for (const turn of [...(conversation?.turns ?? [])].reverse()) {
    if (files.length >= SHOWN_FILES) break;
    files.push(...[...filesOf(turn)].reverse());
  }
  return uniqueFiles(files).slice(0, SHOWN_FILES);
}
