/**
 * Photos de l’espace au début et à la fin d’un tour, prises par le cœur : c’est ce qui rend le tour annulable et dit
 * les fichiers changés. Rien ici ne touche à l’écran.
 */
import { messages } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { invoke } from "../../lib/native";
import type { FileLines } from "../../lib/types";
import { recordMonitorEvent } from "../../shell/performance/performanceMonitor";
import { tables } from "./conversationTables";
import type { Turn } from "./model";

/**
 * Photo de départ d’un tour, prise par le cœur (`turn_photos.rs`, comme T3 Code) : la photo de fin du tour précédent
 * de la conversation, sinon une photo neuve. Elle a 5 s ; au-delà, le message part et le tour dit qu’il ne pourra pas
 * être annulé. Après un arrêt, elle attend que la photo de fin du tour arrêté soit demandée.
 */
export const startBaseline = async (
  id: string,
  turnId: string,
  previous: string | undefined,
): Promise<Pick<Turn, "snapshot" | "undoUnavailable">> => {
  const t = messages().agent.store;
  await tables.closings.get(id);
  try {
    const result = await invoke<{
      tree: string | null;
      reason?: string;
      slow?: "timeout" | "skipped";
      waitedMs?: number;
    }>("space.turnStart", { conversation: id, previous });
    if (typeof result?.waitedMs === "number") recordMonitorEvent("agentSend", result.waitedMs, "previousTurn");
    if (result?.tree) return { snapshot: { before: result.tree } };
    if (result?.slow) {
      tables.photoless.add(turnId);
      return { undoUnavailable: t.cannotUndoLater(result.slow === "skipped" ? t.photosSkipped : t.photoTooSlow) };
    }
    return { undoUnavailable: result?.reason };
  } catch (error) {
    return { undoUnavailable: t.cannotUndoLater(errorMessage(error)) };
  }
};

/**
 * Fin d’un tour : sa photo de fin (le cœur la garde pour le départ du tour suivant), puis les fichiers changés depuis
 * la photo de début, calculés après coup. Un message parti sans attendre cette photo (`late`) a pu y écrire : le tour
 * ne peut plus être annulé.
 */
export async function endSnapshot(
  conversation: string,
  turn: string,
  before: string | undefined,
  stopping: Promise<void> | undefined,
): Promise<Partial<Turn>> {
  const t = messages().agent.store;
  const cannot = (reason: string) => ({ snapshot: undefined, undoUnavailable: t.cannotUndo(reason) });
  let after: string;
  try {
    await stopping;
    const result = await invoke<{ tree: string | null; reason?: string; late?: boolean }>("space.turnEnd", {
      conversation,
      turn,
    });
    if (!before) return {};
    if (!result?.tree) return cannot(result?.reason ?? "");
    if (result.late) return cannot(t.photoTooSlow);
    after = result.tree;
  } catch (error) {
    return before ? cannot(errorMessage(error)) : {};
  }
  try {
    const result = await invoke<{ files: string[]; lines: (FileLines | null)[] }>("space.turnChanges", {
      before,
      after,
    });
    if (!result.files.length) return { snapshot: undefined };
    return {
      snapshot: { before, after },
      changedFiles: result.files,
      changedLines: Object.fromEntries(
        result.files.flatMap((file, index) => {
          const lines = result.lines[index];
          return lines ? [[file, lines]] : [];
        }),
      ),
    };
  } catch (error) {
    return cannot(errorMessage(error));
  }
}
