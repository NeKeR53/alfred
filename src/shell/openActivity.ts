/**
 * Ce que montre la page Activité : son onglet fixe (Suivi, Historique), le filtre d’état du Suivi, et les filtres
 * venus d’ailleurs (la page Création d’un module ouvre Activité sur ses éléments ; un bloc ouvre l’Historique sur ses
 * exécutions). Gardé le temps du lancement.
 */
import { create } from "zustand";
import type { AlfredMessages } from "../i18n";
import { useShell } from "./store";

/** Filtre de l’Historique. */
export interface JournalFilter {
  /** Source : `automation`, `schedule`, `job`, `sync`… ; absente, toutes. */
  kind?: string;
  /** Un élément précis : l’id d’une automatisation, « module/id » d’une planification. */
  subject?: string;
  /** Les sujets d’un module (« module/… »). */
  module?: string;
}

/** États d’un élément du Suivi, et son filtre. */
export type TrackStatus = "ok" | "fail" | "run" | "review" | "paused" | "waiting" | "idle";
export type TrackFilter = "all" | TrackStatus;

export type ActivityTab = "track" | "history";

/** Onglets de la page Activité, dans la langue de l’interface. */
export function activityViews(t: AlfredMessages): Array<{ id: ActivityTab; label: string; closable: false }> {
  return [
    { id: "track", label: t.shell.activityTrack, closable: false },
    { id: "history", label: t.shell.activityHistory, closable: false },
  ];
}

interface ActivityView {
  tab: ActivityTab;
  filter: TrackFilter;
  /** Seulement les éléments de ce module (Suivi) ; ses exécutions (Historique). */
  module: string | undefined;
  /** Filtre de l’Historique : source, élément. */
  history: JournalFilter;
  /** Une automatisation à ouvrir dans son formulaire, ou `"new"`. */
  editing: string | undefined;
  set: (patch: Partial<Omit<ActivityView, "set">>) => void;
}

export const useActivityView = create<ActivityView>((set) => ({
  tab: "track",
  filter: "all",
  module: undefined,
  history: {},
  editing: undefined,
  set: (patch) => set(patch),
}));

export interface OpenActivity {
  tab?: ActivityTab;
  /** Les éléments d’un module. */
  module?: string;
  /** L’Historique d’un élément ou d’une source. */
  history?: JournalFilter;
  /** Ouvre le formulaire d’une nouvelle automatisation. */
  create?: boolean;
}

/** Ouvre la page Activité ; ferme les Réglages s’ils sont ouverts. */
export function openActivity(options: OpenActivity = {}) {
  const tab = options.tab ?? (options.history ? "history" : "track");
  useActivityView.getState().set({
    tab,
    module: options.module,
    ...(tab === "track" ? { filter: "all" } : {}),
    history: options.history ?? (options.module ? { module: options.module } : {}),
    ...(options.create ? { editing: "new" } : {}),
  });
  useShell.getState().setView({ kind: "activity" });
}
