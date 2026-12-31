/** Ce qu’une installation de skill dit à l’utilisateur. */
import { messages } from "../../i18n";
import { errorMessage } from "../../lib/errors";

export interface Outcome {
  tone: "success" | "danger" | "warning" | "info";
  title: string;
  text: string;
  skill?: string;
}

export function failedOutcome(error: unknown): Outcome {
  const detail = (error as { detail?: { scan?: boolean; cancelled?: boolean } } | undefined)?.detail;
  const t = messages().skills;
  if (detail?.cancelled) return { tone: "info", title: t.cancelled, text: errorMessage(error) };
  return detail?.scan
    ? { tone: "danger", title: t.scanRefused, text: t.scanRefusedText(errorMessage(error)) }
    : { tone: "danger", title: t.installFailed, text: errorMessage(error) };
}
