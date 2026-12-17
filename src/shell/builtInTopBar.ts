/**
 * Actions qu’une page intégrée de la coquille (Création) remet à la barre du haut. La page pose ses gabarits sous un
 * `TopBarActionsProvider` de socle-ui : `ListPage` lui remet Actualiser, garde recherche, filtres et actions du contenu
 * dans son bandeau, et le tableau touche le bandeau et les bords (D-561, D-575, D-608). La coquille dessine ces actions
 * dans la barre du haut tant que la page est affichée.
 */
import type { Action } from "socle-ui";
import { create } from "zustand";

export const useBuiltInTopBar = create<{ actions: Action[] | null; subject?: string }>(() => ({ actions: null }));

export function setBuiltInTopBar(actions: Action[] | null, options: { subject?: string }) {
  useBuiltInTopBar.setState({ actions, ...(options.subject ? { subject: options.subject } : {}) });
}
