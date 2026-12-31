/**
 * Ce que la page Agent demande à des fonctionnalités d’au-dessus d’elle, sans les citer : `src/app/register.ts` le
 * remplit avant tout rendu (docs/domaines.md, « L’interface »).
 */
import type { ComponentType } from "react";
import type { ConversationHeader } from "./model";

/** Un passage d’automatisation en cours, sans conversation à montrer. */
export interface RunningPassage {
  id: string;
  name: string;
  /** « planning », « exécution manuelle » : ce qui l’a lancé. */
  trigger?: string;
  startedAt: number;
}

/** Ce que la carte d’une réunion montrée reçoit. */
export interface MeetingCardProps {
  id: string;
  title: string;
  status?: string;
  onExpand: () => void;
  onSummary?: () => void;
}

const NO_PASSAGES: RunningPassage[] = [];
const missing = (): Promise<never> =>
  Promise.reject(new Error("Prise de la page Agent non remplie (app/register.ts)."));

export const slots: {
  /** « Suivi » et fiche de l’agent, dans le panneau de droite : chargés à leur première ouverture. */
  loadActivity: () => Promise<ComponentType>;
  loadProfile: () => Promise<ComponentType>;
  /** Passages en cours des automatisations de cet agent ; aucun hors du fil d’un agent. C’est un crochet. */
  useRunningPassages: (
    agent: string | undefined,
    work: readonly ConversationHeader[],
    busy?: string,
  ) => RunningPassage[];
  /** Arrête le travail d’une conversation ; `stopped` faux dit pourquoi dans `message`. */
  stopTask: (conversation: string) => Promise<{ stopped: boolean; message?: string | null }>;
  /** Montre en grand un contenu annoncé ; `preview` absent : il n’est plus gardé. */
  openContent: (content: string) => Promise<{ preview?: unknown }>;
  loadMeetingCard: () => Promise<ComponentType<MeetingCardProps>>;
  enlargeMeeting: (meeting: string) => Promise<unknown>;
} = {
  loadActivity: missing,
  loadProfile: missing,
  useRunningPassages: () => NO_PASSAGES,
  stopTask: missing,
  openContent: missing,
  loadMeetingCard: missing,
  enlargeMeeting: missing,
};
