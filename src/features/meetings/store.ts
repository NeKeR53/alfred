/**
 * Données de la page Réunions (`docs/lectures-partagees.md`) : la liste, la fiche de chaque réunion, les modèles et
 * les voix, relus au calme après les événements du cœur. Les passages transcrits en direct, le niveau sonore et
 * l’avancement de la séparation des voix arrivent par leurs propres événements, sans relecture.
 */
import type { ReactNode } from "react";
import { create } from "zustand";
import { onNativeEvent } from "../../lib/native";
import { createDomainStore, storeFamily } from "../../shell/domainStore";
import { api, type Level, type Segment } from "./api";

export const CHANGED = "meetings:changed";
export const SEGMENT = "meetings:segment";
export const LEVEL = "meetings:level";

interface Changed {
  id?: string;
  progress?: number;
  models?: boolean;
  voices?: boolean;
}

const changed = (payload: unknown) => (payload ?? {}) as Changed;
/** Un changement d’une réunion (pas un simple avancement, qui arrive par `useMeetingsLive`). */
const aboutMeeting = (payload: unknown) => {
  const event = changed(payload);
  return event.progress === undefined && !event.models && !event.voices;
};

export const meetingsStore = createDomainStore({
  name: "réunions",
  read: api.list,
  events: [CHANGED],
  accept: (_event, payload) => aboutMeeting(payload),
});

export const meetingStore = storeFamily((id: string) =>
  createDomainStore({
    name: `réunion ${id}`,
    read: () => api.get(id),
    events: [CHANGED],
    accept: (_event, payload) => aboutMeeting(payload) && changed(payload).id === id,
  }),
);

export const modelsStore = createDomainStore({
  name: "modèles des réunions",
  read: api.models,
  events: [CHANGED, "ai:providers"],
  accept: (event, payload) => event !== CHANGED || Boolean(changed(payload).models),
});

export const voicesStore = createDomainStore({
  name: "voix connues",
  read: api.voices,
  events: [CHANGED],
  accept: (_event, payload) => Boolean(changed(payload).voices),
});

/** Ce qui bouge pendant un traitement : niveau sonore et durée, avancement de la séparation des voix. */
export const useMeetingsLive = create<{ levels: Record<string, Level>; progress: Record<string, number> }>(() => ({
  levels: {},
  progress: {},
}));

/** Choix et panneau de détail de la page, gardés le temps du lancement. */
export const useMeetingsPage = create<{ selected: string | null; open: boolean; query: string }>(() => ({
  selected: null,
  open: false,
  query: "",
}));

/** La fiche de la réunion choisie, donnée au panneau de détail de la coquille. */
export const useMeetingsDetail = create<{ detail: ReactNode }>(() => ({ detail: null }));

// Une réunion choisie (clic, flèches, recherche) ouvre sa fiche ; fermer le panneau garde le choix.
useMeetingsPage.subscribe((state, previous) => {
  if (state.selected && state.selected !== previous.selected) useMeetingsPage.setState({ open: true });
});

export function openMeeting(id: string) {
  useMeetingsPage.setState({ selected: id, open: true });
}

/**
 * Écoute les événements en direct tant que la page est ouverte. Un passage transcrit s’ajoute à la fiche déjà lue,
 * sans la relire : la transcription grandit sous les yeux, et l’écran ne bouge pas.
 */
export function listenLive(): () => void {
  const stops = [
    onNativeEvent(LEVEL, (payload) => {
      const level = payload as Level;
      if (!level?.id) return;
      useMeetingsLive.setState((state) => ({ levels: { ...state.levels, [level.id]: level } }));
    }),
    onNativeEvent(CHANGED, (payload) => {
      const event = changed(payload);
      if (!event.id || event.progress === undefined) return;
      const { id, progress } = event;
      useMeetingsLive.setState((state) => ({ progress: { ...state.progress, [id]: progress } }));
    }),
    onNativeEvent(SEGMENT, (payload) => {
      const { id, segment } = (payload ?? {}) as { id?: string; segment?: Segment };
      if (!id || !segment) return;
      meetingStore(id).patch((meeting) =>
        meeting.segments.some((known) => known.idx === segment.idx)
          ? meeting
          : { ...meeting, segments: [...meeting.segments, segment] },
      );
    }),
  ];
  return () => {
    for (const stop of stops) stop();
  };
}
