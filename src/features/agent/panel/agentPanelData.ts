/**
 * Données du panneau de droite d’un agent (AP-17, docs/agents-et-pastille.md).
 *
 * Chemin de chargement :
 * - Premier affichage, sans attendre le cœur : identité, accès (skills, capacités, règle d’action) et historique
 *   viennent de stores déjà lus (fiches `rosterStore`, conversations) ; la session, du fil chargé.
 * - Une seule commande groupée pour ce que le cœur seul connaît (`roster.panel`) : missions et échanges, carnet,
 *   activité sur 7 jours. Chaque partie revient avec sa valeur ou sa panne : une panne se dit dans sa section.
 * - États partagés existants, jamais doublés : questions en attente (`pillWaitingStore`), activités en cours
 *   (`useActivities`, AP-10), déclencheurs (`automationsStore`).
 * - Lecture qui peut traîner, isolée : les dossiers accordés (`roster.folders.list`), un partage lent ne retient que
 *   leur ligne.
 * - La dernière valeur lue de chaque agent reste en mémoire : le panneau rouvert s’affiche aussitôt, puis se relit.
 */
import { invoke } from "../../../lib/native";
import { createDomainStore, storeFamily } from "../../../shell/domainStore";
import { ALFRED_AGENT, BUILDER_AGENT, type RosterAgent } from "../../roster/store";
import type { Autonomy, Provider } from "../harness";
import { type Conversation, replayedHistory, utf8Length } from "../model";
import { MAX_SESSION_BYTES, MAX_SESSION_TURNS, sessionTurns } from "../thread";

/** Une partie de `roster.panel` : sa valeur, ou sa panne. */
export type PanelPart<T> = T | { error: string };

export type ExchangeKind =
  | "missionReceived"
  | "missionConfided"
  | "missionRequested"
  | "missionRequestedFor"
  | "missionRequestReceived"
  | "question"
  | "information"
  | "answer";

export interface ExchangeLine {
  id: string;
  kind: ExchangeKind;
  direction: "in" | "out";
  peer: string;
  peerName: string;
  text: string;
  /** Mission : statut de la tâche ou de la demande. */
  status?: string | null;
  at: number;
}

export interface NotebookSummary {
  notes: number;
  last?: { path: string; at: number; excerpt?: string | null };
}

export interface ActivitySummary {
  days: number;
  turns: number;
  errors: number;
  workMs: number;
  /** Seulement si chaque tour de la période porte les jetons de son harnais ; sinon `null`. */
  tokens: number | null;
}

export interface AgentPanelData {
  agent: string;
  exchanges: PanelPart<{ items: ExchangeLine[] }>;
  notebook: PanelPart<NotebookSummary>;
  activity: PanelPart<ActivitySummary>;
  /** Activités en cours (AP-10) au moment de la lecture ; ensuite suivies par `pill:activities`. */
  activities?: unknown;
}

export function failed<T extends object>(part: PanelPart<T> | undefined): string | undefined {
  return part && "error" in part ? part.error : undefined;
}

export function value<T extends object>(part: PanelPart<T> | undefined): T | undefined {
  return part && !("error" in part) ? part : undefined;
}

/**
 * Lecture groupée d’un agent : relue quand un échange, une mission, une fiche ou l’espace change. Le panneau la relit
 * aussi à la fin d’un tour de l’agent (activité, carnet).
 */
export const agentPanelStore = storeFamily((agent: string) =>
  createDomainStore<AgentPanelData>({
    name: `roster.panel:${agent}`,
    read: async () => {
      const data = await invoke<AgentPanelData | null>("roster.panel", { agent });
      if (!data) throw new Error("Réponse vide du cœur.");
      return data;
    },
    events: ["roster:trace", "roster:changed", "agent:tasks", "space:changed"],
  }),
);

/** Bac à sable de l’agent, d’après son harnais, son autonomie et le système (AP-6, AP-16, `agent_skill_fence`). */
export type Sandbox =
  /** Alfred et Builder : aucune clôture, ils ont tout. */
  | { state: "open" }
  | { state: "active" }
  /** Clôture partielle : la raison dit ce qui borne alors l’agent. */
  | { state: "limited"; reason: "claudeOutsideWorkspace" | "codexWindowsAsk" | "codexFullAuto" };

export function sandboxOf(
  agent: string,
  provider: Provider | undefined,
  autonomy: Autonomy,
  platform: string,
): Sandbox {
  if (agent === ALFRED_AGENT || agent === BUILDER_AGENT) return { state: "open" };
  switch (provider ?? "claude") {
    // Claude Code : bac à sable seulement en mode « Écrire dans son dossier de travail » ; sinon `--disallowedTools`
    // et les demandes d’accord.
    case "claude":
      return autonomy === "workspace" ? { state: "active" } : { state: "limited", reason: "claudeOutsideWorkspace" };
    // Codex : profil de permissions, sauf en autonomie totale, et sous Windows en mode demandé.
    case "codex":
      if (autonomy === "auto") return { state: "limited", reason: "codexFullAuto" };
      if (autonomy === "ask" && platform === "windows") return { state: "limited", reason: "codexWindowsAsk" };
      return { state: "active" };
    // OpenCode : clôture du système (Seatbelt, bubblewrap) ; sous Windows, le jeton restreint ne sert que dans les modes
    // qui bornent l’écriture (AP-68).
    default:
      if (platform === "windows" && (autonomy === "ask" || autonomy === "auto"))
        return { state: "limited", reason: "codexWindowsAsk" };
      return { state: "active" };
  }
}

/** Ce que l’agent fait chez un service sans demander : tout (`exterieur`), des brouillons (`brouillon`), ou rien. */
export function outsideLevel(agent: Pick<RosterAgent, "withoutAsking">): "free" | "drafts" | "asks" {
  if (agent.withoutAsking.includes("exterieur")) return "free";
  return agent.withoutAsking.includes("brouillon") ? "drafts" : "asks";
}

export interface SessionFill {
  startedAt?: number;
  turns: number;
  bytes: number;
  /** Plus grand remplissage des deux seuils, de 0 à 1. */
  ratio: number;
}

/**
 * Calculs gardés par conversation et par état de sa session : le poids des messages ne se recalcule pas à chaque
 * fragment reçu pendant un tour, seulement quand un tour finit ou qu’une session s’ouvre.
 */
const fills = new Map<string, { key: string; fill: SessionFill }>();

/** Session en cours du fil : depuis quand, tours, poids, remplissage avant la prochaine session (AP-15). */
export function sessionFill(thread: Conversation): SessionFill {
  const done = thread.turns.filter((turn) => turn.status !== "running");
  const key = `${thread.session?.turn ?? ""}:${done.length}:${done.at(-1)?.id ?? ""}:${thread.turns.length}`;
  const known = fills.get(thread.id);
  if (known?.key === key) return known.fill;
  const turns = sessionTurns(thread);
  const bytes = utf8Length(replayedHistory(turns.filter((turn) => turn.status !== "running")).text);
  const fill: SessionFill = {
    startedAt: thread.session?.startedAt ?? turns[0]?.startedAt,
    turns: turns.length,
    bytes,
    ratio: Math.min(1, Math.max(turns.length / MAX_SESSION_TURNS, bytes / MAX_SESSION_BYTES)),
  };
  fills.set(thread.id, { key, fill });
  return fill;
}
