/**
 * État de la palette de commandes, à part de son contenu : la recherche du menu l’ouvre (AP-107) sans dépendre de ce
 * que la palette charge.
 */
import { create } from "zustand";
import type { ResolvedFunction } from "../../lib/types";

interface PaletteState {
  open: boolean;
  setOpen: (open: boolean) => void;
  toggle: () => void;
  /** Moniteur de performance ouvert (chargé à la demande, monté seulement ouvert). */
  monitor: boolean;
  setMonitor: (monitor: boolean) => void;
  /** Fonction choisie dans la palette, dont la modale demande l’entrée. */
  inputFor?: ResolvedFunction;
  setInputFor: (fn: ResolvedFunction | undefined) => void;
}

export const usePalette = create<PaletteState>((set) => ({
  open: false,
  setOpen: (open) => set({ open }),
  toggle: () => set((state) => ({ open: !state.open })),
  monitor: false,
  setMonitor: (monitor) => set({ monitor }),
  inputFor: undefined,
  setInputFor: (inputFor) => set({ inputFor }),
}));
