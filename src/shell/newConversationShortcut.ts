/** Nouvelle conversation au clavier, comme le « + » de la section Conversations et la palette. */
import { useShortcut } from "./shortcuts";

/**
 * Branche le raccourci tant que `onNew` est fourni (aucun agent installé : pas de raccourci). Un hook appelé par `App`,
 * pas un composant : un composant de plus serait monté sur chaque page (budgets de rendu).
 */
export function useNewConversationShortcut(onNew?: () => void) {
  useShortcut("newConversation", onNew);
}
