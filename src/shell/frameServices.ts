/** Ce que d’autres parties de la coquille offrent aux cadres, et les cadres d’une même page entre eux. */

import type { ReactNode } from "react";
import type { FrameIdentity, Params } from "./frameIdentity";
import type { AgentSlot } from "./slotShapes";

/** Appels que d’autres parties de la coquille fournissent (exécution des fonctions, agents). */
/** Abonnement d’une page à un état partagé (`useAlfredState`) : voir `sharedStates.ts`. */
export interface StateWatch {
  unsubscribe: () => void;
  refresh: () => Promise<unknown>;
}

export const frameServices: {
  callFunction?: (identity: FrameIdentity, reference: string, input: unknown) => Promise<unknown>;
  watchState?: (
    identity: FrameIdentity,
    request: { name: string; key?: string; params?: Record<string, unknown>; instance?: string },
    listener: (state: unknown) => void,
  ) => StateWatch;
  /** La page revient à l’écran : ses états périmés (âge maximal dépassé) se relisent. */
  revisitStates?: (identity: FrameIdentity) => void;
  startAgent?: (identity: FrameIdentity, options: Params) => Promise<unknown>;
  sendToAgent?: (identity: FrameIdentity, options: Params) => Promise<unknown>;
  oneShot?: (identity: FrameIdentity, request: Params) => Promise<unknown>;
  createAgentConversation?: (identity: FrameIdentity, params: Params) => Promise<unknown>;
  /** Vue de conversation : message envoyé à l’agent au nom de l’utilisateur, sur son geste (`conversation.send`). */
  sendFromView?: (identity: FrameIdentity, text: string) => Promise<unknown>;
  listAgentConversations?: (identity: FrameIdentity, params: Params) => Promise<unknown>;
  openAgentConversation?: (identity: FrameIdentity, params: Params) => Promise<unknown>;
  watchAgentConversations?: (page: string, changed: () => void) => () => void;
  /** Vue d’un emplacement de conversation (`agentSlots.tsx`). */
  renderAgentSlot?: (
    identity: FrameIdentity,
    slot: AgentSlot,
    shown: boolean,
    onAction: (action: { open?: string; document?: string; create?: true }) => void,
  ) => ReactNode;
} = {};

type PeerFrame = { kind: FrameIdentity["kind"]; deliver: (message: unknown) => void };
export const peers = new Map<string, Set<PeerFrame>>();

/** Inscrit un cadre comme interlocuteur de sa page : la page et son panneau s’envoient des messages. */
export function registerPeer(identity: FrameIdentity, deliver: (message: unknown) => void): () => void {
  const key = identity.host ?? identity.reference;
  const frame: PeerFrame = { kind: identity.kind, deliver };
  const frames = peers.get(key) ?? new Set();
  frames.add(frame);
  peers.set(key, frames);
  return () => {
    frames.delete(frame);
  };
}
