/**
 * Un message de la pastille : une ligne quand il y tient, sinon une carte (`FloatingCard` de socle-ui). Une réponse, une
 * erreur ou un avis long ne font jamais une grosse pastille. Rien ne décide de la largeur ici : socle-ui la tient.
 */
import { type FloatingAction, type FloatingAgent, FloatingCard, FloatingPill, type FloatingPillState } from "socle-ui";
import { useT } from "../../i18n";

/**
 * Caractères qui tiennent sur une ligne de la pastille avec des boutons à droite. La même limite sans bouton : « Arrêter
 * la voix » apparaît quand la voix commence, la réponse ne doit pas changer de forme à ce moment.
 */
const LINE = 80;
/** Texte d’une carte au plus (D-695 de socle-ui). */
const MAX_BODY = 300;

const length = (text: string) => [...text].length;

export function fitsLine(text: string): boolean {
  return !text.includes("\n") && length(text) <= LINE;
}

/** Le texte d’une carte : entier s’il tient, sinon ses premières phrases entières ; sans phrase courte, des mots entiers. */
export function cardBody(text: string): string {
  const whole = text.trim();
  if (length(whole) <= MAX_BODY) return whole;
  const start = [...whole].slice(0, MAX_BODY).join("");
  const sentences = /^[\s\S]*[.!?…](?=\s)/.exec(start)?.[0];
  if (sentences) return sentences;
  const words = [...start].slice(0, MAX_BODY - 1).join("");
  return `${words.replace(/\s+\S*$/, "")}…`;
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
  return message !== null && !fitsLine(message.text);
}

export function MessageSurface({
  state,
  title,
  agents,
  pending = 0,
  onAction,
  onDismiss,
}: {
  state: FloatingPillState;
  /** Titre de la carte quand le message ne tient pas sur une ligne : la demande, ou ce qui se passe. */
  title: string;
  /** Autres agents au travail, dans la ligne de la pastille. */
  agents?: FloatingAgent[];
  pending?: number;
  onAction: (id: string) => void;
  onDismiss: () => void;
}) {
  const p = useT().pill;
  const message = needsCard(state) ? messageOf(state) : null;
  // La carte porte déjà son bouton « Fermer ».
  const actions = message?.actions.filter((action) => action.label !== p.close) ?? [];
  if (!message)
    return (
      <FloatingPill
        name={p.name}
        state={state}
        {...(agents ? { agents } : {})}
        pending={pending}
        onAction={onAction}
        onDismiss={onDismiss}
      />
    );
  return (
    <FloatingCard
      name={p.name}
      question={title}
      body={cardBody(message.text)}
      {...(actions.length > 0 ? { actions, onAction } : {})}
      voiceHint={false}
      pending={pending}
      onClose={onDismiss}
    />
  );
}
