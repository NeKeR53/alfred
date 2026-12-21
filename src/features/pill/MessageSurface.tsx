/**
 * Un message d’Alfred, au-dessus de sa barre : court, il prend juste sa place (`FloatingAnswer` de socle-ui) ; très long
 * ou en plusieurs paragraphes, il passe en carte (`FloatingCard`).
 */
import { lazy, type ReactNode, Suspense } from "react";
import { Badge, type FloatingAction, FloatingAnswer, FloatingCard, type FloatingUndo, Stack, Text } from "socle-ui";
import { useT } from "../../i18n";
import { AgentIcon } from "../roster/agentIcon";
import { ALFRED_AGENT } from "../roster/ids";

const LongText = lazy(() => import("./LongText"));

/** Caractères d’un message qui reste dans la pastille : une phrase dite par Alfred y tient toujours (`MAX_SPOKEN`). */
const SHORT = 200;
/** Avatar d’Alfred : sa clochette, comme dans le menu. */
export const ALFRED_FACE = { icon: <AgentIcon id={ALFRED_AGENT} size={13} /> } as const;
/** Texte simple d’une carte au plus (D-695 de socle-ui) ; au-delà, il défile (D-711). */
const MAX_BODY = 300;

const length = (text: string) => [...text].length;

export function fitsPill(text: string): boolean {
  return !text.includes("\n") && length(text) <= SHORT;
}

/**
 * Le texte d’une carte, toujours entier (AP-54) : quelques phrases en texte simple ; une liste, plusieurs paragraphes
 * ou un long texte, mis en forme, défilent dans la carte. Le texte brut paraît le temps de charger la mise en forme.
 */
export function cardText(text: string): { body: string } | { content: ReactNode } {
  const whole = text.trim();
  if (length(whole) <= MAX_BODY && !whole.includes("\n")) return { body: whole };
  return { content: <FormattedText text={whole} /> };
}

/** Texte mis en forme (liste, titre, tableau) ; brut le temps de charger la mise en forme. */
export function FormattedText({ text }: { text: string }) {
  return (
    <Suspense fallback={<Text>{text}</Text>}>
      <LongText text={text} />
    </Suspense>
  );
}

/** Un travail en échec : l’état d’abord, puis la cause (AP-63). */
export function FailureText({ cause, label }: { cause: string; label: string }) {
  return (
    <Stack gap={4}>
      <Badge tone="danger">{label}</Badge>
      {cause ? <FormattedText text={cause} /> : null}
    </Stack>
  );
}

/** Ce qu’Alfred dit au-dessus de sa barre, et ses boutons. */
export interface Message {
  message: string;
  isDone?: boolean;
  undo?: FloatingUndo;
  actions?: readonly FloatingAction[];
}

export function MessageSurface({
  message,
  title,
  label,
  pending = 0,
  onAction,
  onClose,
  onDismiss,
}: {
  message: Message;
  /** Titre de la carte quand le message est trop long pour une réponse courte : la demande, ou ce qui se passe. */
  title: string;
  /** Nom de la surface, distinct de la barre d’Alfred, pour un lecteur d’écran. */
  label: string;
  pending?: number;
  onAction: (id: string) => void;
  /** « Fermer » de la carte : le message seul s’en va (AP-61). */
  onClose: () => void;
  /** Échap dans une réponse courte : la pastille se ferme. */
  onDismiss: () => void;
}) {
  const p = useT().pill;
  if (fitsPill(message.message))
    return <FloatingAnswer name={label} {...message} pending={pending} onAction={onAction} onDismiss={onDismiss} />;
  // La carte porte déjà son bouton « Fermer », dans son en-tête comme les autres boutons à icône.
  const actions = message.actions?.filter((action) => action.label !== p.close) ?? [];
  return (
    <FloatingCard
      name={p.name}
      hasFace={false}
      question={title}
      {...cardText(message.message)}
      {...(actions.length > 0 ? { actions, onAction } : {})}
      pending={pending}
      onClose={onClose}
    />
  );
}
