/**
 * Micro de réunion (AP-13, `src-tauri/src/voice/meeting_mic.rs`) : Alfred envoie le vrai micro dans un micro virtuel
 * (BlackHole sous macOS, VB-Cable sous Windows), choisi comme micro dans l’app de réunion ; il y ajoute sa voix quand
 * il répond en réunion. Section de Réglages › Voix : état détecté, interrupteur, encart d’installation ou de panne.
 * La dernière valeur connue s’affiche d’abord ; le cœur pousse chaque changement (`voice:meetingMic`).
 */
import { useEffect, useState } from "react";
import { Alert, type SettingsSection } from "socle-ui";
import { messages, useT } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { invoke, notifySystem, onNativeEvent } from "../../lib/native";
import { useLastKnown } from "../../shell/lastKnown";
import { notify } from "../../shell/notifications";

export type MeetingMicStatus =
  | { state: "off"; device: string | null }
  | { state: "missing" }
  | { state: "active"; device: string; input: string }
  | { state: "failed"; device: string | null; error: string };

export interface MeetingMic {
  enabled: boolean;
  status: MeetingMicStatus;
  platform: "macos" | "windows" | "other";
}

export const MEETING_MIC_EVENT = "voice:meetingMic";

export const readMeetingMic = () => invoke<MeetingMic>("voice.meetingMic.state");
export const saveMeetingMic = (enabled: boolean) => invoke<MeetingMic>("voice.meetingMic.set", { enabled });

export interface MeetingMicChange {
  status: MeetingMicStatus;
  /** Le micro de réunion marchait juste avant : la réunion n’entend plus l’utilisateur. */
  wasActive: boolean;
}

export const onMeetingMic = (handler: (change: MeetingMicChange) => void) =>
  onNativeEvent(MEETING_MIC_EVENT, (payload) => handler(payload as MeetingMicChange));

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

/** Section « Micro de réunion » ; elle ne dépend pas du reste de la voix et s’affiche seule. */
export function useMeetingMicSection(): SettingsSection {
  const t = useT();
  const m = t.voice.meetingMic;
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

  const status = mic?.status;
  const install =
    mic?.platform === "windows" ? m.installWindows : mic?.platform === "macos" ? m.installMac : m.installOther;
  const content = error ? (
    <Alert tone="danger" title={m.notRead} action={{ label: t.common.retry, onPress: () => void load() }}>
      {error}
    </Alert>
  ) : status?.state === "missing" ? (
    <Alert tone="info" title={m.missingTitle}>
      {install}
    </Alert>
  ) : status?.state === "failed" ? (
    <Alert tone="danger" title={m.lostTitle}>
      {`${status.error} ${m.lostHelp}`}
    </Alert>
  ) : status?.state === "active" ? (
    <Alert tone="success" title={m.activeTitle}>
      {m.active(status.input, status.device)}
    </Alert>
  ) : status?.state === "off" && status.device ? (
    <Alert tone="info">{m.found(status.device)}</Alert>
  ) : undefined;

  return {
    id: "meetingMic",
    title: m.title,
    description: m.description,
    settings: [
      {
        id: "meeting-mic-device",
        type: "item",
        label: m.device,
        description: status === undefined ? m.unknown : status.state === "missing" ? m.none : (status.device ?? m.none),
      },
      {
        id: "meeting-mic-enabled",
        type: "switch",
        label: m.enable,
        description: m.enableDescription,
        value: mic?.enabled ?? false,
        // Sans micro virtuel, rien à allumer : l’encart dit comment l’installer.
        isDisabled: !mic || (status?.state === "missing" && !mic.enabled),
        onChange: async (enabled: boolean) => {
          setMic(await saveMeetingMic(enabled));
        },
      },
    ],
    ...(content ? { content } : {}),
  };
}
