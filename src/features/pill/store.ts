/**
 * État des fenêtres de la pastille et du calque : la vue du cœur, la place de l’icône, puis le flux de la voix pendant la
 * dictée (niveau du micro et transcription en direct, événements `voice:event`). La fenêtre se charge cachée et prend la
 * vue du cœur dès qu’elle arrive ; un événement plus récent la remplace.
 */
import type { CompanionSheet } from "socle-ui";
import { create } from "zustand";
import { errorMessage } from "../../lib/errors";
import { onVoiceEvent } from "../voice/api";
import {
  CLOSED_VIEW,
  dismissPill,
  type Hush,
  onMuted,
  onPillLag,
  onPillState,
  onPlace,
  onPointer,
  type PillPlace,
  type PillView,
  readMuted,
  readPill,
  readPlace,
} from "./api";

interface PillStore {
  view: PillView;
  /** Où est l’icône ; `null` tant que le cœur ne l’a pas dit. */
  place: PillPlace | null;
  /** La souris est hors des zones de la pastille : le nom d’un agent s’en va. */
  away: boolean;
  /** Une commande refusée, ou la vue illisible : dit dans la pastille, sans rien cacher. */
  error: string | null;
  /** Force de la voix, de 0 à 1 ; absente tant que le micro n’a rien donné. */
  level?: number;
  transcript: string;
  /** Alfred parle (`speech_started` … `speech_finished`) : « Arrêter la voix » s’affiche (AP-11). */
  speaking: boolean;
  /** Ce qui coupe la voix d’Alfred en ce moment (AP-89). */
  muted: Hush | null;
  /** L’objet de la dernière question montrée : le geste se joue sur lui, la question déjà partie (AP-104). */
  sheet: { question: string; sheet: CompanionSheet } | null;
  /** Ce qui vient d’être copié d’une carte (« carte », ou « carte\nfichier ») : sa coche. */
  copied: string | null;
  /** Abonne la fenêtre au cœur ; rend de quoi se désabonner. */
  bind: () => () => void;
}

/** Niveau du micro (RMS) ramené entre 0 et 1 : la voix parlée tourne autour de 0,05 à 0,2. */
export function levelOf(rms: number): number {
  if (!Number.isFinite(rms) || rms <= 0) return 0;
  return Math.min(1, Math.sqrt(rms * 5));
}

/** Le micro écoute : dictée, ou écoute de la conversation vocale continue (AP-12). */
function hearing(view: PillView): boolean {
  return view.phase.kind === "listening" || (view.phase.kind === "live" && view.phase.stage === "listening");
}

/** Une commande refusée se dit dans la pastille, jusqu’à « Fermer », Échap ou l’état suivant du cœur. */
export function sayError(failure: unknown): void {
  usePill.setState({ error: errorMessage(failure) });
}

/** Échap : tout ce qui est ouvert rentre dans l’icône. */
export function escapePill(): void {
  if (usePill.getState().error) usePill.setState({ error: null });
  else void dismissPill().catch(sayError);
}

export const usePill = create<PillStore>((set, get) => ({
  view: CLOSED_VIEW,
  place: null,
  away: false,
  error: null,
  transcript: "",
  speaking: false,
  muted: null,
  sheet: null,
  copied: null,
  bind: () => {
    let fresh = false;
    const apply = (view: PillView) => {
      fresh = true;
      // Une nouvelle dictée repart de zéro.
      const starts = hearing(view) && !hearing(get().view);
      const { question } = view;
      set({
        view,
        error: null,
        ...(starts ? { level: undefined, transcript: "" } : {}),
        ...(question?.sheet ? { sheet: { question: question.id, sheet: question.sheet } } : {}),
      });
    };
    const stopState = onPillState(apply);
    const stopVoice = onVoiceEvent((event) => {
      if (event.type === "speech_started" || event.type === "speech_finished") {
        set({ speaking: event.type === "speech_started" });
        return;
      }
      if (!hearing(get().view)) return;
      if (event.type === "level") set({ level: levelOf(event.rms) });
      else if (event.type === "partial" || event.type === "final") set({ transcript: event.text });
    });
    const read = () => {
      fresh = false;
      readPill().then(
        // Un événement arrivé pendant la lecture est plus récent : il garde la main.
        (view) => {
          if (!fresh) apply(view);
        },
        sayError,
      );
    };
    let placeFresh = false;
    const stopPlace = onPlace((place) => {
      placeFresh = true;
      set({ place });
    });
    const stopPointer = onPointer((away) => set({ away }));
    const readBar = () => {
      placeFresh = false;
      readPlace().then(
        (place) => {
          if (!placeFresh && place) set({ place });
        },
        // Le cœur la redit chaque fois que la pastille se montre.
        (error: unknown) => console.warn("Place de l’icône non lue :", error),
      );
    };
    let mutedFresh = false;
    const stopMuted = onMuted((muted) => {
      mutedFresh = true;
      set({ muted });
    });
    const readVoice = () => {
      mutedFresh = false;
      readMuted().then(
        (read) => {
          if (!mutedFresh) set({ muted: read?.reason ?? null });
        },
        // Le dernier état reste : le relevé suivant du cœur (3 s) le remet à jour.
        (error: unknown) => console.warn("Voix coupée non lue :", error),
      );
    };
    const readAll = () => {
      read();
      readBar();
      readVoice();
    };
    // Un état perdu laisserait la pastille sur « je vous écoute » (AP-64).
    const stopLag = onPillLag(readAll);
    readAll();
    return () => {
      stopPlace();
      stopPointer();
      stopMuted();
      stopLag();
      stopState();
      stopVoice();
    };
  },
}));
