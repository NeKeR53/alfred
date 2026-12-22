/**
 * État des fenêtres de la pastille et du calque : la vue du cœur, puis le flux de la voix pendant la dictée (niveaux
 * du micro et transcription en direct, événements `voice:event`). La fenêtre s’affiche tout de suite, fermée, et prend
 * la vue du cœur dès qu’elle arrive ; un événement plus récent la remplace.
 */
import { create } from "zustand";
import { errorMessage } from "../../lib/errors";
import { onVoiceEvent } from "../voice/api";
import { useActivities } from "./activities";
import {
  CLOSED_VIEW,
  cancelMeetingReply,
  dismissPill,
  type Hush,
  onMuted,
  onPillLag,
  onPillState,
  type PillView,
  readMuted,
  readPill,
} from "./api";

/** Barres du flux de la voix (D-689 de socle-ui). */
const LEVELS = 9;

interface PillStore {
  view: PillView;
  /** La vue n’a pas pu être lue : dit dans la pastille, sans rien cacher. */
  error: string | null;
  levels: number[];
  transcript: string;
  /** Alfred parle (`speech_started` … `speech_finished`) : « Arrêter la voix » s’affiche (AP-11). */
  speaking: boolean;
  /** Élément choisi dans la carte (clic, touche), tenu ici : `onSelect` de FloatingCard. */
  selected: { question: string; item: string } | null;
  /** Ce qui coupe la voix d’Alfred en ce moment (AP-89) : la barre le montre. */
  muted: Hush | null;
  select: (question: string, item: string | null) => void;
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

/** Échap ferme tout ce qui est ouvert, jamais la barre (AP-69) : au repos, il ne fait rien. */
export function escapePill(): void {
  const { view, error } = usePill.getState();
  const { notice, setNotice, choose } = useActivities.getState();
  const refused = (failure: unknown) => usePill.setState({ error: errorMessage(failure) });
  choose(null);
  if (!error && notice) setNotice(null);
  else if (view.phase.kind === "meeting") void cancelMeetingReply().catch(refused);
  else if (view.phase.kind !== "closed" || view.question) void dismissPill().catch(refused);
  else if (error) usePill.setState({ error: null });
}

export const usePill = create<PillStore>((set, get) => ({
  view: CLOSED_VIEW,
  error: null,
  levels: [],
  transcript: "",
  speaking: false,
  selected: null,
  muted: null,
  select: (question, item) => set({ selected: item ? { question, item } : null }),
  bind: () => {
    let fresh = false;
    const apply = (view: PillView) => {
      fresh = true;
      const listening = hearing(view);
      const wasListening = hearing(get().view);
      const selected = get().selected;
      set({
        view,
        error: null,
        // Une nouvelle dictée repart de zéro ; la question changée oublie l’élément choisi.
        ...(listening && !wasListening ? { levels: [], transcript: "" } : {}),
        ...(selected && selected.question !== view.question?.id ? { selected: null } : {}),
      });
    };
    const stopState = onPillState(apply);
    const stopVoice = onVoiceEvent((event) => {
      if (event.type === "speech_started" || event.type === "speech_finished") {
        set({ speaking: event.type === "speech_started" });
        return;
      }
      if (!hearing(get().view)) return;
      if (event.type === "level") set({ levels: [...get().levels, levelOf(event.rms)].slice(-LEVELS) });
      else if (event.type === "partial" || event.type === "final") set({ transcript: event.text });
    });
    const read = () => {
      fresh = false;
      readPill().then(
        // Un événement arrivé pendant la lecture est plus récent : il garde la main.
        (view) => {
          if (!fresh) apply(view);
        },
        (error: unknown) => set({ error: errorMessage(error) }),
      );
    };
    // La voix coupée : l’événement plus récent garde la main sur la lecture.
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
        // L’icône garde son dernier état : le relevé suivant du cœur (3 s) la remet à jour.
        (error: unknown) => console.warn("Voix coupée non lue :", error),
      );
    };
    // Un état perdu laisserait la barre sur « réfléchit » pendant qu’elle écoute (AP-64).
    const stopLag = onPillLag(() => {
      read();
      readVoice();
    });
    read();
    readVoice();
    return () => {
      stopMuted();
      stopLag();
      stopState();
      stopVoice();
    };
  },
}));
