/**
 * Agents d’Alfred (AP-6 à AP-9, docs/agents-et-pastille.md) : Alfred et Builder fournis d’office, puis les fiches de
 * l’espace (`agents/<id>/agent.json`). Le cœur les lit et dit lesquels peuvent travailler (`roster.list`,
 * `src-tauri/src/agent_roster.rs`) ; seul ce store appelle cette lecture et écoute `roster:changed`.
 *
 * Chemin de chargement : Alfred et Builder sont connus d’avance, la liste s’affiche avant la réponse du cœur (UI
 * d’abord) ; la réponse ajoute les fiches de l’espace. Une panne garde la dernière liste lue et se dit dans les
 * Réglages, jamais comme une liste vide.
 */

import type { Hue } from "socle-ui";
import { messages } from "../../i18n";
import { invoke } from "../../lib/native";
import { createDomainStore } from "../../shell/domainStore";
import type { Autonomy, Provider } from "../agent/harness";
import { type AgentDrawing, withDrawing } from "./agentDrawing";
import { ALFRED_AGENT, BUILDER_AGENT } from "./ids";

export { ALFRED_AGENT, BUILDER_AGENT };

/** Outils qu’une fiche peut retirer, avec les trois harnais (`agent_native_tools::TOOLS`). */
export type HarnessTool = "web" | "subagents";

export interface RosterAgent {
  id: string;
  name: string;
  mission: string;
  /** Icône de son métier (`agentIcon.tsx`), toujours donnée par le cœur (AP-52). */
  icon?: string | null;
  /** Son logo ou son image (D-722), en adresse `data:` ; absente : l’icône `icon`. */
  iconUrl?: string | null;
  /** Le dessin de son image d’une seule couleur (AP-164), qui la remplace : le magasin retire alors `iconUrl`. */
  glyph?: AgentDrawing | null;
  /** Sa couleur (D-722), une teinte d’identité de socle-ui ; absente : celle de l’app. */
  hue?: Hue | null;
  instructions: string;
  skills: string[];
  /** Ce que ses skills savent faire (AP-85), dit par le cœur : Alfred choisit un agent par capacité réelle. */
  covers?: string[];
  provider?: Provider | null;
  model?: string | null;
  effort?: string | null;
  /** Modules avec lesquels il travaille (AP-100), par identifiant ; `null` pour Alfred et Builder. */
  modules?: string[] | null;
  /** « Autorisations » de la fiche (AP-100) ; absentes : celles d’Alfred. */
  autonomy?: Autonomy | null;
  /** « Accès au micro » ; `null` pour Alfred et Builder, qui l’ont. */
  microphone?: boolean | null;
  /** Outils que son harnais lui retire (AP-102) ; absents : il a tout. */
  removedTools?: HarnessTool[];
  /** Serveurs MCP que son harnais lui retire, par leur nom. */
  removedServers?: string[];
  /** Automatisations agentiques qui le lancent. */
  triggers: string[];
  builtIn: boolean;
  createdBy: "user" | "agent" | "alfred";
  /** Peut travailler ici : lisible, et Builder seulement pour le profil créateur. */
  available: boolean;
  /** Source de la mémoire qui signe ses notes (`agent`, `agent:<id>`). */
  memorySource: string;
  error?: string | null;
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
    triggers: [],
    builtIn: true,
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
    return { agents: list?.agents.map(withDrawing) ?? builtInAgents(), creator: Boolean(list?.creator) };
  },
  events: ["roster:changed", "space:changed"],
});

/** Agents de la liste lue, sinon ceux connus d’avance. */
export function knownAgents(list: RosterList | undefined): RosterAgent[] {
  return list?.agents ?? builtInAgents();
}

/**
 * Agents qui reçoivent des conversations ici : lisibles ; Builder seulement pour le profil créateur. Le
 * profil vient de la coquille (`isCreator`), qui le connaît avant le cœur.
 */
export function workingAgents(agents: readonly RosterAgent[], creator: boolean): RosterAgent[] {
  return agents.filter(
    (agent) => agent.id === ALFRED_AGENT || (!agent.error && (agent.id !== BUILDER_AGENT || creator)),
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
