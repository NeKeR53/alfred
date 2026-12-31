/** Le message que la page et son panneau se passent après une écriture (`announceChange`, `useAsync`). */

export const CHANGED = { alfred: "changed" } as const;

export function isChangeMessage(message: unknown) {
  return typeof message === "object" && message !== null && (message as { alfred?: unknown }).alfred === "changed";
}
