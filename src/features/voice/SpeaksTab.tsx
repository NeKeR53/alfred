/**
 * Réglages › Voix › Alfred parle : la bibliothèque de voix (AP-169), la vitesse de la voix de l’ordinateur, et quand il
 * parle. La liste montre sa dernière valeur connue ; renommer, supprimer et changer la principale se voient tout de
 * suite, puis le cœur confirme. Les voix de l’ordinateur se lisent seulement quand cette voix est la principale.
 */
import { AudioLines, FileAudio, Keyboard, Mic, Monitor, Play, Plus } from "lucide-react";
import { lazy, type ReactNode, Suspense, useEffect, useState } from "react";
import { Alert, ProgressBar, type Setting, type SettingsSection, useOpenForm, VoicePreview } from "socle-ui";
import { useT } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { formatSize } from "../../lib/formatSize";
import { AlfredIcon } from "../../shell/AlfredIcon";
import { useLastKnown } from "../../shell/lastKnown";
import { notify } from "../../shell/notifications";
import type { RubricView } from "../../shell/types";
import { setProvider } from "../aiModels/api";
import { useWorks } from "../aiModels/works";
import { openSettings } from "../settings/open";
import { listSystemVoices, type SystemVoice } from "./api";
import {
  chooseMainVoice,
  type LibraryVoice,
  listVoices,
  previewVoice,
  removeVoice,
  renameVoice,
  type VoiceList,
} from "./library";
import { useVoiceRubric } from "./rubric";
import { useVoice } from "./store";

const AddVoice = lazy(() => import("./AddVoice"));

/** Valeur de la liste pour la voix par défaut du système : un `Select` de Socle n’a pas d’option vide. */
const SYSTEM_DEFAULT = "__system";
/** Vitesses de la voix de l’ordinateur, en mots par minute. 0, la vitesse propre à la voix, se montre vers le milieu. */
const RATE = { min: 120, max: 220, step: 5, own: 165 };
/** Durée de la phrase d’essai à la vitesse 160 : l’onde se remplit pendant ce temps. */
const SAMPLE_MS = 3100;
/** Les voix qui ne sont pas dans la bibliothèque. */
const BUILT_IN = ["alfred", "computer", "kokoro"];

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

/** La bibliothèque : la dernière valeur connue, puis la réponse du cœur. */
function useLibrary() {
  const [list, setList] = useLastKnown<VoiceList | undefined>("reglages/voix-bibliotheque", undefined);
  const [error, setError] = useState<string>();
  const read = () =>
    listVoices()
      .then((next) => {
        setList(next);
        setError(undefined);
      })
      .catch((failure: unknown) => setError(errorMessage(failure)));
  // biome-ignore lint/correctness/useExhaustiveDependencies: lue à l’ouverture ; chaque commande rend la suite.
  useEffect(() => {
    void read();
  }, []);
  /** `next` se voit tout de suite ; un refus remet la liste d’avant et le dit. */
  const change = async (next: VoiceList, send: () => Promise<VoiceList>, failed: string) => {
    const before = list;
    setList(next);
    try {
      setList(await send());
    } catch (failure) {
      setList(before);
      notify({ title: failed, description: errorMessage(failure), tone: "error", dedupeKey: "voix:bibliotheque" });
    }
  };
  return { list, setList, error, read, change };
}

export function useSpeaksTab(): RubricView {
  const { config, status, enabled, save, load, view } = useVoiceRubric();
  const speaking = useVoice((state) => state.speaking);
  const [isPending, setPending] = useState(false);
  /** Le panneau ouvert : la voix refaite, ou une nouvelle. */
  const [adding, setAdding] = useState<{ id?: string; name: string }>();
  const library = useLibrary();
  const works = useWorks();
  const openForm = useOpenForm();
  const t = useT();
  const v = t.voice;
  const l = v.library;

  const isOnline = status?.service?.speech ?? false;
  const list = library.list;
  const main = isOnline ? null : (list?.main ?? null);
  const isCloned = main !== null && !BUILT_IN.includes(main);
  const systemVoices = useSystemVoices(main === "computer");

  if (!config)
    return view([
      { id: "listen", isLoading: true },
      { id: "voice", isLoading: true },
      { id: "aloud", title: v.aloud, isLoading: true },
    ]);

  const sample = isCloned ? l.sample : v.sample;
  const play = (on: boolean) => {
    const voice = useVoice.getState();
    if (!on) return void voice.stopReading();
    setPending(true);
    void voice.read(sample).finally(() => setPending(false));
  };

  const listen = async (id: string) => {
    if (speaking) await useVoice.getState().stopReading();
    await previewVoice(id, BUILT_IN.includes(id) ? v.sample : l.sample).catch((error) =>
      notify({ title: v.errors.reading, description: errorMessage(error), tone: "error", dedupeKey: "voix:ecoute" }),
    );
  };

  const chooseMain = async (id: string) => {
    if (!list) return;
    if (speaking) void useVoice.getState().stopReading();
    await library.change(
      { ...list, main: id },
      async () => {
        // Choisir une voix d’ici reprend ce travail sur cet ordinateur.
        if (isOnline) await setProvider({ capability: "speech", mode: "local" });
        return chooseMainVoice(id);
      },
      v.notSaved,
    );
    // Le moteur et la configuration ont pu changer : on les relit avant tout autre enregistrement.
    await load();
  };

  const rename = async (voice: LibraryVoice) => {
    const values = await openForm({
      title: l.rename,
      submitLabel: v.path.save,
      initialValues: { name: voice.name },
      fields: [{ name: "name", label: l.name, autoComplete: "off" }],
    });
    const name = String(values?.name ?? "").trim();
    if (!values || !list || !name || name === voice.name) return;
    const voices = list.voices.map((one) => (one.id === voice.id ? { ...one, name } : one));
    await library.change({ ...list, voices }, () => renameVoice(voice.id, name), l.notChanged);
  };

  const remove = async (voice: LibraryVoice) => {
    if (!list) return;
    const next = {
      ...list,
      voices: list.voices.filter((one) => one.id !== voice.id),
      main: list.main === voice.id ? "alfred" : list.main,
    };
    await library.change(next, () => removeVoice(voice.id), l.notChanged);
    await load();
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
    main === "computer"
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
      : [];

  // La voix d’Alfred, et celles de la bibliothèque, demandent son modèle.
  const speech = works.local("speech");
  const download = speech?.downloading;
  const model = speech?.options.find((option) => option.id === "qwen");
  const isMissing = (main === "alfred" || isCloned) && status !== undefined && !status.qwenInstalled;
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
    ) : isOnline ? (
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
    ) : status?.speakError ? (
      <Alert tone="warning">{status.speakError}</Alert>
    ) : undefined;

  const row = (
    id: string,
    label: string,
    shown: { description: string; icon: ReactNode },
    voice?: LibraryVoice,
  ): Setting => ({
    id: `voice-${id}`,
    type: "item",
    label,
    status: id === main ? { text: l.main } : undefined,
    actions: [
      {
        id: "listen",
        label: l.listenTo(label),
        icon: <Play size={16} aria-hidden="true" />,
        isDisabled: !enabled,
        onPress: () => listen(id),
      },
      { id: "main", label: l.makeMain, isHidden: id === main, onPress: () => chooseMain(id) },
      ...(voice
        ? [
            { id: "rename", label: l.rename, onPress: () => rename(voice) },
            { id: "redo", label: l.redo, onPress: () => setAdding({ id: voice.id, name: voice.name }) },
            {
              id: "remove",
              label: l.remove,
              danger: true,
              confirm: { title: l.removeTitle(voice.name), message: l.removeMessage, confirmLabel: l.remove },
              onPress: () => remove(voice),
            },
          ]
        : []),
    ],
    ...shown,
  });
  const rows: Setting[] = list
    ? [
        row("alfred", v.voices.alfred.label, { description: v.voices.alfred.description, icon: <AlfredIcon /> }),
        ...list.voices.map((voice) =>
          row(
            voice.id,
            voice.name,
            { description: l.seconds(Math.round(voice.seconds)), icon: <AudioLines aria-hidden="true" /> },
            voice,
          ),
        ),
        row("computer", v.voices.computer.label, {
          description: spokenBy ?? v.voices.computer.description,
          icon: <Monitor aria-hidden="true" />,
        }),
        // Kokoro s’installe à la main : sa ligne vient avec lui.
        ...(list.kokoro || list.main === "kokoro"
          ? [
              row("kokoro", v.voices.kokoro.label, {
                description: v.voices.kokoro.description,
                icon: <FileAudio aria-hidden="true" />,
              }),
            ]
          : []),
      ]
    : [];

  const panel = adding && (
    <Suspense fallback={null}>
      <AddVoice
        id={adding.id}
        initialName={adding.name}
        onClose={() => setAdding(undefined)}
        onDone={(next) => {
          library.setList(next);
          setAdding(undefined);
          void load();
        }}
      />
    </Suspense>
  );
  const failure = library.error && (
    <Alert tone="danger" title={l.notRead} action={{ label: t.common.retry, onPress: () => void library.read() }}>
      {library.error}
    </Alert>
  );

  const sections: SettingsSection[] = [
    {
      id: "listen",
      content: (
        <VoicePreview
          text={v.quoted(sample)}
          voice={main ?? "online"}
          durationMs={main === "computer" ? (SAMPLE_MS * 160) / speed : SAMPLE_MS}
          isPlaying={speaking}
          isPending={isPending && !speaking}
          isDisabled={!enabled}
          onPlayingChange={play}
        />
      ),
    },
    {
      id: "voice",
      title: l.title,
      isLoading: !list && !library.error,
      actions: [
        {
          id: "add-voice",
          label: l.addVoice,
          icon: <Plus size={16} aria-hidden="true" />,
          primary: true,
          isDisabled: !list,
          onPress: () => setAdding({ name: list?.voices.some((voice) => voice.name === l.mine) ? "" : l.mine }),
        },
      ],
      settings: [...rows, ...details],
      content:
        notice || failure || panel ? (
          <>
            {failure}
            {notice}
            {panel}
          </>
        ) : undefined,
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
      ],
    },
  ];
  return view(sections);
}
