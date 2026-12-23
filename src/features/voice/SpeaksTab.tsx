/**
 * Réglages › Voix › Alfred parle : l’écouter, choisir sa voix, sa vitesse, et quand il parle. La liste des voix de
 * l’ordinateur se lit seulement quand cette voix est choisie : illisible, elle seule le dit.
 */
import { Bell, FileAudio, Keyboard, Mic, Monitor } from "lucide-react";
import { type ReactNode, useEffect, useState } from "react";
import {
  Alert,
  ChoiceDrawing,
  ProgressBar,
  type Setting,
  type SettingsSection,
  useOpenForm,
  VoicePreview,
} from "socle-ui";
import { useT } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { AlfredIcon } from "../../shell/AlfredIcon";
import { useLastKnown } from "../../shell/lastKnown";
import { notify } from "../../shell/notifications";
import type { RubricView } from "../../shell/types";
import { setProvider } from "../aiModels/api";
import { useWorks } from "../aiModels/works";
import { openSettings } from "../settings/open";
import { formatSize } from "../space/BackupsSection";
import { listSystemVoices, type SystemVoice, type VoiceConfig } from "./api";
import { pathSetting } from "./PathField";
import { useVoiceRubric } from "./rubric";
import { useVoice } from "./store";

/** Valeur de la liste pour la voix par défaut du système : un `Select` de Socle n’a pas d’option vide. */
const SYSTEM_DEFAULT = "__system";
/** Vitesses de la voix de l’ordinateur, en mots par minute. 0, la vitesse propre à la voix, se montre vers le milieu. */
const RATE = { min: 120, max: 220, step: 5, own: 165 };
/** Durée de la phrase d’essai à la vitesse 160 : l’onde se remplit pendant ce temps. */
const SAMPLE_MS = 3100;

type Voice = "alfred" | "computer" | "own" | "kokoro";

function voiceOf(config: VoiceConfig): Voice {
  if (config.ttsBackend === "system") return "computer";
  if (config.ttsBackend === "kokoro") return "kokoro";
  return config.qwenReference ? "own" : "alfred";
}

/** Les voix de l’ordinateur, lues quand elles servent. */
function useSystemVoices(needed: boolean) {
  const [voices, setVoices] = useLastKnown<SystemVoice[]>("reglages/voix-systeme", []);
  const [error, setError] = useState<string>();
  // biome-ignore lint/correctness/useExhaustiveDependencies: `setVoices` écrit la dernière valeur connue, sans dépendre du rendu.
  useEffect(() => {
    if (!needed) return;
    listSystemVoices()
      .then((read) => {
        setVoices(read);
        setError(undefined);
      })
      .catch((failure: unknown) => setError(errorMessage(failure)));
  }, [needed]);
  return { voices, error };
}

export function useSpeaksTab(): RubricView {
  const { config, status, enabled, save, saveOrReport, view } = useVoiceRubric();
  const speaking = useVoice((state) => state.speaking);
  const [isPending, setPending] = useState(false);
  /** « Une voix à vous » choisie avant d’avoir donné son enregistrement : rien ne change encore. */
  const [isRecordingAwaited, setRecordingAwaited] = useState(false);
  const works = useWorks();
  const openForm = useOpenForm();
  const t = useT();
  const v = t.voice;

  const isOnline = status?.service?.speech ?? false;
  const current = config ? voiceOf(config) : undefined;
  const shown: Voice | null = isRecordingAwaited ? "own" : isOnline ? null : (current ?? null);
  const systemVoices = useSystemVoices(shown === "computer");

  if (!config)
    return view([
      { id: "listen", isLoading: true },
      { id: "voice", isLoading: true },
      { id: "aloud", title: v.aloud, isLoading: true },
    ]);

  const play = (on: boolean) => {
    const voice = useVoice.getState();
    if (!on) return void voice.stopReading();
    setPending(true);
    void voice.read(v.sample).finally(() => setPending(false));
  };

  const chooseVoice = async (id: string) => {
    if (speaking) void useVoice.getState().stopReading();
    if (id === "own" && !config.qwenReference && !config.qwenOwnReference) return setRecordingAwaited(true);
    setRecordingAwaited(false);
    // Choisir une voix d’ici reprend ce travail sur cet ordinateur.
    if (isOnline) await setProvider({ capability: "speech", mode: "local" });
    // L’enregistrement de l’utilisateur reste connu : il se reprend en un clic.
    const own = config.qwenReference ?? config.qwenOwnReference ?? null;
    if (id === "computer") return save({ ttsBackend: "system" });
    if (id === "kokoro") return save({ ttsBackend: "kokoro" });
    return save({ ttsBackend: "qwen", qwenReference: id === "own" ? own : null, qwenOwnReference: own });
  };

  /** Un premier enregistrement attend son texte : celui de la voix d’Alfred ne le décrit pas. */
  const chooseRecording = async (path: string) => {
    const reference = path || null;
    const known = config.qwenReference ?? config.qwenOwnReference;
    if (reference && isOnline) await setProvider({ capability: "speech", mode: "local" });
    await saveOrReport({
      ttsBackend: "qwen",
      qwenReference: reference,
      qwenOwnReference: reference,
      ...(known ? {} : { qwenReferenceText: "" }),
    });
    setRecordingAwaited(false);
  };

  // Les voix de la langue de la dictée d’abord ; la voix choisie reste proposée même absente de la liste.
  const language = config.language !== "auto" ? config.language : "fr";
  const voices = [...systemVoices.voices].sort(
    (a, b) =>
      Number(!a.language.startsWith(language)) - Number(!b.language.startsWith(language)) ||
      a.label.localeCompare(b.label),
  );
  if (config.voice && !voices.some((voice) => voice.id === config.voice))
    voices.unshift({ id: config.voice, label: config.voice, language: "" });
  const spokenBy = voices.find((voice) => voice.id === config.voice)?.label;
  const speed = config.rate || RATE.own;

  const details: Setting[] =
    shown === "computer"
      ? [
          {
            id: "voice",
            type: "select",
            label: v.systemVoice,
            description: systemVoices.error ? `${v.systemVoicesFailed} : ${systemVoices.error}` : undefined,
            value: config.voice || SYSTEM_DEFAULT,
            width: "lg",
            options: [
              { id: SYSTEM_DEFAULT, label: v.systemDefault },
              ...voices.map((voice) => ({
                id: voice.id,
                label: voice.language ? `${voice.label} · ${voice.language}` : voice.label,
              })),
            ],
            onChange: (voice) => save({ voice: voice === SYSTEM_DEFAULT ? "" : voice }),
          },
          {
            id: "rate",
            type: "slider",
            label: v.speed,
            hideLabel: true,
            hideValue: true,
            start: v.slow,
            end: v.fast,
            value: Math.min(RATE.max, Math.max(RATE.min, speed)),
            minValue: RATE.min,
            maxValue: RATE.max,
            step: RATE.step,
            formatValue: v.wordsPerMinute,
            onChange: (rate) => save({ rate }),
          },
        ]
      : shown === "own"
        ? [
            pathSetting({
              id: "reference",
              label: v.cloneVoice,
              description: v.cloneVoiceDescription,
              value: config.qwenReference ?? config.qwenOwnReference ?? "",
              openForm,
              onCommit: chooseRecording,
            }),
            ...(config.qwenReference
              ? [
                  {
                    id: "reference-text",
                    type: "text" as const,
                    label: v.referenceText,
                    placeholder: v.referenceTextDescription,
                    value: config.qwenReferenceText,
                    width: "lg" as const,
                    isRequired: true,
                    onChange: (text: string) => save({ qwenReferenceText: text.trim() }),
                  },
                ]
              : []),
          ]
        : [];

  // La voix d’Alfred, et une voix à soi, demandent son modèle.
  const speech = works.local("speech");
  const download = speech?.downloading;
  const model = speech?.options.find((option) => option.id === "qwen");
  const isMissing = (shown === "alfred" || shown === "own") && status !== undefined && !status.qwenInstalled;
  const notice =
    download && !isOnline ? (
      <ProgressBar
        label={v.voiceDownload}
        value={download.total ? (100 * download.received) / download.total : undefined}
        showValue
        valueText={
          download.total
            ? t.aiModels.place.progress(formatSize(download.received), formatSize(download.total))
            : undefined
        }
      />
    ) : isOnline && !isRecordingAwaited ? (
      <Alert tone="info" action={{ label: v.openModels, onPress: () => openSettings("modeles:autres") }}>
        {v.online}
      </Alert>
    ) : isMissing ? (
      <Alert
        tone="warning"
        action={{
          label: model ? t.aiModels.place.download(formatSize(model.bytes)) : v.download,
          onPress: () =>
            void works.download("speech", "qwen").catch((error) =>
              notify({
                title: t.aiModels.downloadNotStarted,
                description: errorMessage(error),
                tone: "error",
              }),
            ),
        }}
      >
        {speech?.error ? t.aiModels.downloadFailed(speech.error.message) : v.qwenMissing}
      </Alert>
    ) : status?.speakError && !isRecordingAwaited ? (
      <Alert tone="warning">{status.speakError}</Alert>
    ) : undefined;

  const tile = (id: Voice, icon: ReactNode, description?: string) => ({
    id,
    label: v.voices[id].label,
    description: description ?? v.voices[id].description,
    visual: <ChoiceDrawing type="icon" icon={icon} />,
  });

  const sections: SettingsSection[] = [
    {
      id: "listen",
      content: (
        <VoicePreview
          text={v.quoted(v.sample)}
          voice={shown ?? "online"}
          durationMs={shown === "computer" ? (SAMPLE_MS * 160) / speed : SAMPLE_MS}
          isPlaying={speaking}
          isPending={isPending && !speaking}
          isDisabled={!enabled}
          onPlayingChange={play}
        />
      ),
    },
    {
      id: "voice",
      settings: [
        {
          id: "speaker",
          type: "choice",
          label: v.name,
          hideLabel: true,
          display: "tiles",
          value: shown,
          options: [
            tile("alfred", <AlfredIcon />),
            tile("computer", <Monitor />, spokenBy),
            tile("own", <Mic />),
            // Kokoro s’installe à la main : sa tuile vient avec lui.
            ...(current === "kokoro" || config.kokoroModel ? [tile("kokoro", <FileAudio />)] : []),
          ],
          onChange: chooseVoice,
        },
        ...details,
      ],
      content: notice,
    },
    {
      id: "aloud",
      title: v.aloud,
      settings: [
        {
          id: "read-replies",
          type: "switch",
          label: v.spoken,
          icon: <Mic aria-hidden="true" />,
          value: status?.readReplies ?? config.readReplies,
          onChange: (readReplies) => save({ readReplies }),
        },
        {
          id: "read-pill-typed",
          type: "switch",
          label: v.typed,
          icon: <Keyboard aria-hidden="true" />,
          value: status?.readPillTyped ?? config.readPillTyped ?? false,
          onChange: (readPillTyped) => useVoice.getState().setPreferences({ readPillTyped }),
        },
        {
          id: "read-notifications",
          type: "switch",
          label: v.news,
          icon: <Bell aria-hidden="true" />,
          value: status?.readNotifications ?? config.readNotifications ?? false,
          onChange: (readNotifications) => useVoice.getState().setPreferences({ readNotifications }),
        },
      ],
    },
  ];
  return view(sections);
}
