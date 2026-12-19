/**
 * Fermeture de la fenêtre principale, reprise de OneApp : la croix enregistre d’abord les conversations, puis arrête
 * les CLI d’agents et ferme. Un enregistrement qui échoue ou ne répond pas ne retient pas la fenêtre en silence :
 * l’utilisateur choisit de fermer quand même ou de rester. Rien en mode navigateur.
 *
 * En arrière-plan (AP-1, réglage allumé par défaut) : le cœur cache la fenêtre au lieu de la fermer. La croix enregistre
 * alors les conversations, sans question, et ne ferme rien : les agents, les suivis et la délégation continuent.
 */
import { messages } from "../i18n";
import { errorMessage } from "../lib/errors";
import { inTauri } from "../lib/native";
import { notify } from "./notifications";

/** Fenêtre principale réduite à ce dont la fermeture a besoin. */
export interface ClosableWindow {
  onCloseRequested: (handler: (event: { preventDefault: () => void }) => void | Promise<void>) => Promise<() => void>;
  destroy: () => Promise<void>;
}

export interface MainWindowCloseSteps {
  /** Le cœur cache la fenêtre au lieu de la fermer (`alfred_close_hides`). */
  hidesInstead: () => Promise<boolean>;
  /** Enregistrements à terminer avant de fermer : les conversations des agents. */
  save: () => Promise<void>;
  /** Arrête les CLI d’agents ; borné, il ne retient jamais la fermeture. */
  stopSessions: () => Promise<unknown>;
  /** Demande s’il faut fermer malgré un enregistrement impossible. */
  confirmUnsaved: (reason: string) => Promise<boolean>;
  /** Dit qu’un enregistrement a échoué alors que la fenêtre est déjà cachée (arrière-plan). */
  reportUnsaved: (reason: string) => void;
}

const SAVE_TIMEOUT_MS = 8_000;
const STOP_TIMEOUT_MS = 4_000;

function within<T>(work: Promise<T>, ms: number, message: string): Promise<T> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  return Promise.race([
    work,
    new Promise<never>((_, reject) => {
      timer = setTimeout(() => reject(new Error(message)), ms);
    }),
  ]).finally(() => clearTimeout(timer));
}

/** Le cœur cache-t-il la fenêtre ? Sans réponse en 4 s, la croix ferme comme avant : elle ne reste jamais sans effet. */
async function hidesInstead(steps: MainWindowCloseSteps): Promise<boolean> {
  try {
    return await within(steps.hidesInstead(), STOP_TIMEOUT_MS, "pas de réponse du cœur");
  } catch (cause) {
    console.warn("Arrière-plan : réponse du cœur absente, la croix ferme Alfred.", errorMessage(cause));
    return false;
  }
}

/** Branche les étapes de fermeture sur une fenêtre ; renvoie de quoi les débrancher. */
export function registerMainWindowClose(window: ClosableWindow, steps: MainWindowCloseSteps) {
  let closing = false;
  return window.onCloseRequested(async (event) => {
    event.preventDefault();
    if (closing) return;
    closing = true;
    try {
      if (await hidesInstead(steps)) {
        try {
          await within(steps.save(), SAVE_TIMEOUT_MS, messages().shell.window.saveNoAnswer);
        } catch (cause) {
          // La fenêtre est déjà cachée : pas de question, mais l’échec reste dans les notifications d’Alfred.
          steps.reportUnsaved(errorMessage(cause));
        }
        return;
      }
      try {
        await within(steps.save(), SAVE_TIMEOUT_MS, messages().shell.window.saveNoAnswer);
      } catch (cause) {
        const reason = errorMessage(cause);
        let close = true;
        try {
          close = await steps.confirmUnsaved(reason);
        } catch {
          // Sans boîte de dialogue, la fenêtre se ferme : la croix ne doit jamais rester sans effet.
        }
        if (!close) return;
      }
      await within(steps.stopSessions(), STOP_TIMEOUT_MS, "arrêt des agents").catch(() => undefined);
      await window.destroy();
    } finally {
      closing = false;
    }
  });
}

/** Question posée quand les conversations n’ont pas pu être enregistrées. */
async function confirmCloseUnsaved(reason: string): Promise<boolean> {
  const { ask } = await import("@tauri-apps/plugin-dialog");
  const text = messages().shell.window;
  return ask(text.unsaved(reason), {
    title: text.closeTitle,
    kind: "warning",
    okLabel: text.closeAnyway,
    cancelLabel: text.stay,
  });
}

let bound = false;

/**
 * Branche la fermeture sur la fenêtre principale de l’application, une seule fois. Les fenêtres de page se ferment
 * sans étape : elles n’ont pas de conversation à enregistrer.
 */
export async function bindMainWindowClose(
  steps: Omit<MainWindowCloseSteps, "confirmUnsaved" | "hidesInstead" | "reportUnsaved">,
): Promise<void> {
  if (bound || !inTauri) return;
  bound = true;
  const { getCurrentWindow } = await import("@tauri-apps/api/window");
  const window = getCurrentWindow();
  if (window.label !== "main") return;
  const { invoke } = await import("@tauri-apps/api/core");
  await registerMainWindowClose(window, {
    ...steps,
    hidesInstead: () => invoke<boolean>("alfred_close_hides"),
    confirmUnsaved: confirmCloseUnsaved,
    reportUnsaved: (reason) => notify({ title: messages().shell.window.notSaved, description: reason, tone: "error" }),
  });
}
