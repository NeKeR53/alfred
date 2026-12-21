/**
 * Un message de la pastille : il va à la ligne à côté de l’avatar d’Alfred ; très long ou en plusieurs paragraphes, il
 * passe en carte (`FloatingCard` de socle-ui). La largeur est la même dans les deux cas : socle-ui la tient.
 */
import { lazy, type ReactNode, Suspense } from "react";
import { type FloatingAction, FloatingCard, FloatingPill, type FloatingPillState, Text } from "socle-ui";
import { useT } from "../../i18n";
import { AgentIcon } from "../roster/agentIcon";
import { ALFRED_AGENT } from "../roster/ids";

const LongText = lazy(() => import("./LongText"));

/** Caractères d’un message qui reste dans la pastille : une phrase dite par Alfred y tient toujours (`MAX_SPOKEN`). */
const SHORT = 200;
/** Avatar d’Alfred : sa clochette, comme dans le menu. */
export const ALFRED_FACE = { icon: <AgentIcon id={ALFRED_AGENT} size={15} /> } as const;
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

/** Le message d’un état et ses boutons ; `null` : l’état reste une pastille (écoute, saisie, délai d’annulation). */
function messageOf(state: FloatingPillState): { text: string; actions: readonly FloatingAction[] } | null {
  if (state.kind === "ask") return { text: state.message, actions: state.actions };
  if (state.kind === "speaking" && state.message) return { text: state.message, actions: state.actions ?? [] };
  if (state.kind === "done" && !state.undo) return { text: state.message, actions: [] };
  return null;
}

/** Vrai quand cet état se montre en carte. */
export function needsCard(state: FloatingPillState): boolean {
  const message = messageOf(state);
  return message !== null && !fitsPill(message.text);
}

export function MessageSurface({
  state,
  title,
  label,
  pending = 0,
  onAction,
  onDismiss,
}: {
  state: FloatingPillState;
  /** Titre de la carte quand le message ne tient pas dans la pastille : la demande, ou ce qui se passe. */
  title: string;
  /** Nom de la surface, distinct de la barre d’Alfred, pour un lecteur d’écran. */
  label: string;
  pending?: number;
  onAction: (id: string) => void;
  onDismiss: () => void;
}) {
  const p = useT().pill;
  const message = needsCard(state) ? messageOf(state) : null;
  // La carte porte déjà son bouton « Fermer », dans son en-tête comme les autres boutons à icône.
  const actions = message?.actions.filter((action) => action.label !== p.close) ?? [];
  if (!message)
    return (
      <FloatingPill
        name={label}
        state={{ ...ALFRED_FACE, ...state }}
        pending={pending}
        onAction={onAction}
        onDismiss={onDismiss}
      />
    );
  return (
    <FloatingCard
      name={p.name}
      {...ALFRED_FACE}
      question={title}
      {...cardText(message.text)}
      {...(actions.length > 0 ? { actions, onAction } : {})}
      pending={pending}
      onClose={onDismiss}
    />
  );
}
