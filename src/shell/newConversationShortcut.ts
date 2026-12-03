/** Nouvelle conversation au clavier, comme le « + » de la section Conversations et la palette. */
import { useShortcut } from "./shortcuts";

/** Branche le raccourci tant que `onNew` est fourni (aucun agent installé : pas de raccourci). */
export function NewConversationShortcut({ onNew }: { onNew?: () => void }): null {
  useShortcut("newConversation", onNew);
  return null;
}
