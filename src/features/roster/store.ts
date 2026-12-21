/**
 * Agents d’Alfred (AP-6 à AP-9, docs/agents-et-pastille.md) : Alfred et Builder fournis d’office, puis les fiches de
 * l’espace (`agents/<id>/agent.json`). Le cœur les lit et dit lesquels peuvent travailler (`roster.list`,
 * `src-tauri/src/agent_roster.rs`) ; seul ce store appelle cette lecture et écoute `roster:changed`.
 *
 * Chemin de chargement : Alfred et Builder sont connus d’avance, la liste s’affiche avant la réponse du cœur (UI
 * d’abord) ; la réponse ajoute les fiches de l’espace. Une panne garde la dernière liste lue et se dit dans les
 * Réglages, jamais comme une liste vide.
 */
import { messages } from "../../i18n";
import { invoke } from "../../lib/native";
import { createDomainStore } from "../../shell/domainStore";
import type { Provider } from "../agent/harness";
import { ALFRED_AGENT, BUILDER_AGENT } from "./ids";

export { ALFRED_AGENT, BUILDER_AGENT };

export type FreeAction = "espace" | "brouillon" | "exterieur" | "ecoute";

export interface RosterAgent {
  id: string;
  name: string;
  mission: string;
  /** Icône de son métier (`agentIcon.tsx`), toujours donnée par le cœur (AP-52). */
  icon?: string | null;
  instructions: string;
  skills: string[];
  /** Ce que ses skills savent faire (AP-85), dit par le cœur : Alfred choisit un agent par capacité réelle. */
  covers?: string[];
  provider?: Provider | null;
  model?: string | null;
  effort?: string | null;
  /**
   * Ce qu’il fait sans demander : écrire dans son dossier (`espace`), créer un brouillon chez un service sans
   * l’envoyer (`brouillon`, AP-31), agir chez un service, brouillons compris (`exterieur`), lancer l’écoute d’une
   * réunion (`ecoute`).
   */
  withoutAsking: FreeAction[];
  /** Capacités d’Alfred permises (AP-14, ids du catalogue) ; `null` pour Alfred et Builder, qui ont tout. */
  capabilities?: string[] | null;
  /** Automatisations agentiques qui le lancent. */
  triggers: string[];
  builtIn: boolean;
  /** `pending` : créée ou modifiée par un agent (ou à la main), elle attend l’accord de l’utilisateur. */
  status: "valid" | "pending";
  createdBy: "user" | "agent" | "alfred";
  /** Peut travailler ici : validée, lisible, et Builder seulement pour le profil créateur. */
  available: boolean;
  /** Source de la mémoire qui signe ses notes (`agent`, `agent:<id>`). */
  memorySource: string;
  error?: string | null;
  /**
   * Modification proposée par un agent pour une fiche validée (AP-20), ligne par ligne : la version validée reste en
   * vigueur jusqu’à « Valider la modification ».
   */
  change?: string[] | null;
  /** Passages en échec, pas encore vus, des automatisations dont il est responsable (A-32). */
  alerts?: number;
}

export interface RosterList {
  agents: RosterAgent[];
  creator: boolean;
}

/** Alfred et Builder, connus avant la réponse du cœur. */
export function builtInAgents(): RosterAgent[] {
  const t = messages().roster;
  const base = {
    instructions: "",
    skills: [],
    withoutAsking: [],
    triggers: [],
    builtIn: true,
    status: "valid" as const,
    createdBy: "alfred" as const,
  };
  return [
    { ...base, id: ALFRED_AGENT, name: "Alfred", mission: t.alfredMission, available: true, memorySource: "agent" },
    {
      ...base,
      id: BUILDER_AGENT,
      name: "Builder",
      mission: t.builderMission,
      available: false,
      memorySource: "agent:builder",
    },
  ];
}

export const rosterStore = createDomainStore<RosterList>({
  name: "agents",
  read: async () => {
    const list = await invoke<RosterList | null>("roster.list");
    return { agents: list?.agents ?? builtInAgents(), creator: Boolean(list?.creator) };
  },
  events: ["roster:changed", "space:changed"],
});

/** Agents de la liste lue, sinon ceux connus d’avance. */
export function knownAgents(list: RosterList | undefined): RosterAgent[] {
  return list?.agents ?? builtInAgents();
}

/**
 * Agents qui reçoivent des conversations ici : validés et lisibles ; Builder seulement pour le profil créateur. Le
 * profil vient de la coquille (`isCreator`), qui le connaît avant le cœur.
 */
export function workingAgents(agents: readonly RosterAgent[], creator: boolean): RosterAgent[] {
  return agents.filter(
    (agent) =>
      agent.id === ALFRED_AGENT ||
      (agent.status === "valid" && !agent.error && (agent.id !== BUILDER_AGENT || creator)),
  );
}

/** Agent d’une conversation : le sien s’il travaille ici, Alfred sinon (sans agent, ou agent retiré). */
export function agentOfConversation(
  conversation: { agent?: string },
  working: readonly Pick<RosterAgent, "id">[],
): string {
  const agent = conversation.agent;
  return agent && working.some((known) => known.id === agent) ? agent : ALFRED_AGENT;
}
