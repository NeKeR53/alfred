/**
 * Micro de réunion (AP-13, `src-tauri/src/voice/meeting_mic.rs`) : Alfred envoie le vrai micro dans un micro virtuel
 * (BlackHole sous macOS, VB-Cable sous Windows), choisi comme micro dans l’app de réunion ; il y ajoute sa voix quand
 * il répond en réunion. L’état se lit et se règle dans Réglages › Voix › En réunion (`MeetingTab.tsx`). La dernière
 * valeur connue s’affiche d’abord ; le cœur pousse chaque changement (`voice:meetingMic`).
 */

import { useEffect, useState } from "react";
import { messages } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { notifySystem } from "../../lib/native";
import { useLastKnown } from "../../shell/lastKnown";
import { notify } from "../../shell/notifications";
import { core, onCoreEvent } from "./core";

export type MeetingMicStatus =
  | { state: "off"; device: string | null }
  | { state: "missing" }
  | { state: "active"; device: string; input: string }
  | { state: "failed"; device: string | null; error: string };

export interface MeetingMic {
  /** Le micro de l’utilisateur part dans le micro virtuel. */
  enabled: boolean;
  status: MeetingMicStatus;
  /** La voix d’Alfred part dans le micro virtuel ; `device` : celui qui a été trouvé. */
  alfred: { enabled: boolean; device: string | null };
  platform: "macos" | "windows" | "other";
}

export const MEETING_MIC_EVENT = "voice:meetingMic";

export const readMeetingMic = () => core.voiceMeetingMicState<MeetingMic>();
export type MeetingMicPatch = { mic?: boolean; alfred?: boolean };
export const saveMeetingMic = (patch: MeetingMicPatch) => core.voiceMeetingMicSet<MeetingMic>(patch);

export interface MeetingMicChange {
  status: MeetingMicStatus;
  /** Le micro de réunion marchait juste avant : la réunion n’entend plus l’utilisateur. */
  wasActive: boolean;
}

export const onMeetingMic = (handler: (change: MeetingMicChange) => void) =>
  onCoreEvent(MEETING_MIC_EVENT, (payload) => handler(payload as MeetingMicChange));

/**
 * La coquille prévient d’une panne du micro de réunion : la réunion n’entend plus l’utilisateur. La notification reste
 * jusqu’à ce qu’on la ferme, et passe aussi par le système (Alfred est souvent caché pendant une réunion).
 */
export function watchMeetingMic(): () => void {
  let failing = false;
  return onMeetingMic(({ status, wasActive }) => {
    const text = messages().voice.meetingMic;
    if (status.state === "failed" && (wasActive || !failing)) {
      failing = true;
      notify({
        title: text.lostTitle,
        description: `${status.error} ${text.lostHelp}`,
        tone: "error",
        persistent: true,
        dedupeKey: MEETING_MIC_EVENT,
      });
      // La notification d’Alfred est déjà montrée : celle du système en plus peut manquer sans rien cacher.
      void notifySystem(text.lostTitle, text.lostHelp).catch((error: unknown) =>
        console.warn("Notification du système non montrée :", error),
      );
    } else if (status.state === "active" && failing) {
      failing = false;
      notify({ title: text.back, description: status.device, tone: "success", dedupeKey: MEETING_MIC_EVENT });
    } else if (status.state !== "failed") {
      failing = false;
    }
  });
}

/** L’état, lu à l’ouverture de l’onglet ; la dernière valeur connue reste affichée pendant la relecture. */
export function useMeetingMic() {
  const [mic, setMic] = useLastKnown<MeetingMic | undefined>("reglages/micro-reunion", undefined);
  const [error, setError] = useState<string>();

  const load = async () => {
    try {
      setMic(await readMeetingMic());
      setError(undefined);
    } catch (failure) {
      setError(errorMessage(failure));
    }
  };

  // biome-ignore lint/correctness/useExhaustiveDependencies: lu une fois à l’ouverture ; le cœur pousse la suite.
  useEffect(() => {
    void load();
    return onMeetingMic(({ status }) => setMic((current) => (current ? { ...current, status } : current)));
  }, []);

  /** Rejette si le cœur refuse : l’interrupteur revient à sa valeur. */
  const save = async (patch: MeetingMicPatch) => {
    setMic(await saveMeetingMic(patch));
  };

  return { mic, error, reload: load, save };
}
