/** Missions et échanges d’un agent (`roster.panel`), en mots : ceux en cours vont au suivi, les passés sur la fiche. */
import { messages } from "../../../i18n";
import type { ExchangeLine } from "./agentPanelData";

type Status = keyof ReturnType<typeof messages>["agentPanel"]["exchanges"]["statuses"];

const EXCHANGE_STATUS: Record<string, Status> = {
  waiting: "waiting",
  ready: "waiting",
  needs_information: "waiting",
  running: "running",
  interrupted: "running",
  success: "done",
  partial: "done",
  accepted: "accepted",
  failed: "failed",
  cancelled: "failed",
  declined: "declined",
  pending: "pending",
  asked: "pending",
};

export const exchangeStatus = (line: ExchangeLine): Status | undefined =>
  line.status ? EXCHANGE_STATUS[line.status] : undefined;

/** « En attente » ; vide pour une question, une information ou une réponse. */
export function exchangeStatusLabel(line: ExchangeLine): string | undefined {
  const status = exchangeStatus(line);
  return status && messages().agentPanel.exchanges.statuses[status];
}

/** « Mission de Veille », « Question à Veille ». */
export function exchangeKindLabel(line: ExchangeLine): string {
  const kinds = messages().agentPanel.exchanges.kinds;
  return line.kind === "question" || line.kind === "information" || line.kind === "answer"
    ? kinds[line.kind](line.peerName, line.direction === "out")
    : kinds[line.kind](line.peerName);
}

/**
 * Une mission encore ouverte compte parmi les travaux en cours. Rendue avec une question (`needs_information`), elle est
 * finie : Alfred a la question et la pose.
 */
export const isOpenMission = (line: ExchangeLine) =>
  line.status !== "needs_information" && ["waiting", "running", "pending"].includes(exchangeStatus(line) ?? "");
