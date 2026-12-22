/**
 * Mode de permission appliqué dans une conversation (AP-100) : celui choisi sous la saisie, pour cette conversation ; sinon
 * « Autorisations » de la fiche de son agent ; sinon celui posé à sa création (Alfred, AP-68). Une page, un module, un
 * passage d’automatisation et un délégué gardent le leur. Même règle dans le cœur (`agent_roster::applied_autonomy`).
 */
import type { RosterAgent } from "../roster/store";
import type { Autonomy } from "./harness";
import type { ConversationHeader } from "./model";

type Moded = Pick<ConversationHeader, "agent" | "autonomy" | "autonomyOwn" | "origin" | "module" | "parent">;

/** « Autorisations » de la fiche ; `undefined` : celles d’Alfred. */
export function cardAutonomy(agent: string | null | undefined, agents: readonly RosterAgent[]): Autonomy | undefined {
  return agents.find((card) => card.id === agent && !card.builtIn)?.autonomy ?? undefined;
}

const keepsItsOwn = (conversation: Moded) =>
  Boolean(conversation.autonomyOwn || conversation.origin || conversation.module || conversation.parent);

export function appliedAutonomy(conversation: Moded, agents: readonly RosterAgent[]): Autonomy {
  return (keepsItsOwn(conversation) ? undefined : cardAutonomy(conversation.agent, agents)) ?? conversation.autonomy;
}

/** Choix fait sous la saisie. Reprendre le mode de la fiche, c’est la suivre de nouveau. */
export function chosenAutonomy(conversation: Moded, autonomy: Autonomy, agents: readonly RosterAgent[]) {
  return { autonomy, autonomyOwn: cardAutonomy(conversation.agent, agents) === autonomy ? undefined : true };
}
