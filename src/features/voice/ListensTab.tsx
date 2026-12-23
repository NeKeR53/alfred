/**
 * Réglages › Voix › Vous parlez : la dictée et sa langue, où votre voix devient du texte, le silence qui fait partir une
 * phrase, et la conversation à la voix. L’onde est un dessin : ouvrir cette page n’ouvre jamais le micro.
 */
import { AudioLines, Captions, Headphones, Hourglass, Mic, Send } from "lucide-react";
import { Alert, type Pause, PauseScale, SegmentedControl, SoundWave, Stack } from "socle-ui";
import { useT } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { notify } from "../../shell/notifications";
import type { RubricView } from "../../shell/types";
import { useWorks } from "../aiModels/works";
import { LIVE_DEFAULTS, useLiveSettings } from "../pill/liveSettings";
import { useVoiceRubric } from "./rubric";
import { useVoice } from "./store";

/** Silences proposés, en secondes (le cœur borne toute autre valeur) ; `null` : la dictée se termine au clic. */
const DICTATION_STOPS = [1, 1.5, 2, 3] as const;
const TALK_STOPS = [0.6, 0.8, 0.9, 1.2, 1.6] as const;
const IDLES = ["15", "30", "60", "120", "0"] as const;
const LANGUAGES = ["fr", "en", "auto"] as const;

/** Les crans d’une ligne. Une valeur hors de la liste (réglée ailleurs) y prend sa place : rien n’est changé en silence. */
const withValue = (stops: readonly number[], value: number | null) =>
  value === null || stops.includes(value) ? [...stops] : [...stops, value].sort((a, b) => a - b);

const pauseOf = (ms: number): Pause => (ms ? ms / 1000 : null);

export function useListensTab(): RubricView {
  const { config, status, saveOrReport, view } = useVoiceRubric();
  const live = useLiveSettings();
  const works = useWorks();
  const t = useT();
  const v = t.voice;
  const p = t.pill.settings;

  if (!config)
    return view([
      { id: "dictation", isLoading: true },
      { id: "pause", title: v.sends, isLoading: true },
      { id: "talk", title: p.live, isLoading: true },
    ]);

  const dictation = status?.dictation ?? config.dictation ?? true;
  const transcription = works.row("transcription", {
    id: "transcription",
    ...t.aiModels.works.transcription,
    icon: <Captions size={16} aria-hidden="true" />,
  });
  const talk = live.settings ?? LIVE_DEFAULTS;
  const dictationPause = pauseOf(status?.pauseSendMs ?? config.pauseSendMs ?? 0);
  const idle = String(talk.idleSeconds);
  const saveTalk = (seconds: Pause) =>
    void live
      .save({ endSilenceMs: Math.round((seconds ?? 0) * 1000) })
      .catch((error) => notify({ title: v.notSaved, description: errorMessage(error), tone: "error" }));

  // Un modèle qui manque se dit, et se télécharge, sur sa ligne.
  const listenError = dictation && !works.isMissing("transcription") ? status?.listenError : null;
  const languages: { value: string; label: string }[] = LANGUAGES.map((id) => ({ value: id, label: v.languages[id] }));
  if (!languages.some((one) => one.value === config.language))
    languages.push({ value: config.language, label: config.language });

  return view([
    {
      id: "dictation",
      settings: [
        {
          id: "allow",
          type: "switch",
          label: v.dictation,
          icon: <Mic aria-hidden="true" />,
          value: dictation,
          onChange: (value) => useVoice.getState().setPreferences({ dictation: value }),
          aside: (
            <Stack direction="row" gap={24} fill>
              <Stack fill justify="center">
                <SoundWave tone={dictation ? "accent" : "muted"} levels={dictation ? undefined : []} />
              </Stack>
              <SegmentedControl
                label={v.spokenLanguage}
                value={config.language}
                options={languages}
                onChange={(language) => void saveOrReport({ language })}
              />
            </Stack>
          ),
        },
      ],
      content: listenError ? <Alert tone="warning">{listenError}</Alert> : undefined,
    },
    {
      id: "works",
      isLoading: works.isLoading,
      settings: transcription ? [transcription] : [],
      content: works.error ? (
        <Alert
          tone="danger"
          title={t.aiModels.readFailed}
          action={{ label: t.common.retry, onPress: () => void works.reload() }}
        >
          {works.error}
        </Alert>
      ) : undefined,
    },
    {
      id: "pause",
      title: v.sends,
      content: (
        <PauseScale
          label={v.sends}
          manualLabel={v.click}
          endIcon={<Send aria-hidden="true" />}
          rows={[
            {
              id: "dictation",
              label: v.dictation,
              icon: <Mic aria-hidden="true" />,
              value: dictationPause,
              stops: [...withValue(DICTATION_STOPS, dictationPause), null],
              onChange: (seconds) =>
                void useVoice.getState().setPreferences({ pauseSendMs: Math.round((seconds ?? 0) * 1000) }),
            },
            {
              id: "talk",
              label: v.talk,
              icon: <AudioLines aria-hidden="true" />,
              value: talk.endSilenceMs / 1000,
              stops: withValue(TALK_STOPS, talk.endSilenceMs / 1000),
              isDisabled: !live.settings,
              onChange: saveTalk,
            },
          ]}
        />
      ),
    },
    {
      id: "talk",
      title: p.live,
      hint: p.liveDescription,
      settings: [
        {
          id: "liveBargeIn",
          type: "switch",
          label: p.liveBargeIn,
          icon: <Headphones aria-hidden="true" />,
          value: talk.bargeIn,
          isDisabled: !live.settings,
          onChange: (bargeIn) => live.save({ bargeIn }),
        },
        {
          id: "liveIdle",
          type: "choice",
          label: p.liveIdle,
          labelPlacement: "start",
          icon: <Hourglass aria-hidden="true" />,
          display: "segments",
          value: idle,
          isDisabled: !live.settings,
          options: [
            ...IDLES.map((id) => ({ id: id as string, label: p.liveIdles[id] })),
            ...(IDLES.some((id) => id === idle) ? [] : [{ id: idle, label: `${idle} s` }]),
          ],
          onChange: (seconds) => live.save({ idleSeconds: Number(seconds) }),
        },
      ],
      content: live.error ? (
        <Alert
          tone="danger"
          title={p.liveNotRead}
          action={{ label: t.common.retry, onPress: () => void live.reload() }}
        >
          {live.error}
        </Alert>
      ) : undefined,
    },
  ]);
}
