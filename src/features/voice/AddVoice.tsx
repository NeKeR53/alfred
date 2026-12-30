/**
 * Ajouter ou refaire une voix, en trois temps : son nom, son enregistrement (au micro ou un fichier), puis l’écoute.
 * Fermer le panneau coupe le micro et retire le brouillon. La transcription vient en arrière-plan.
 */
import { AudioLines, Mic, Play, Square } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { Alert, BulletList, Button, Modal, SoundWave, Stack, Text, TextArea, TextInput } from "socle-ui";
import { useT } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { pickFiles } from "../../lib/native";
import { notify } from "../../shell/notifications";
import { onVoiceEvent, stopSpeaking } from "./core";
import {
  addVoice,
  cancelRecording,
  discardDraft,
  draftText,
  importVoice,
  playDraft,
  startRecording,
  stopRecording,
  type VoiceDraft,
  type VoiceList,
} from "./library";

/** Formats que le cœur sait lire. */
const EXTENSIONS = ["wav", "mp3", "m4a", "aac", "flac", "ogg", "aiff", "mp4"];
/** Barres de l’onde. */
const BARS = 64;

type Step = { at: "name" } | { at: "record" } | { at: "review"; draft: VoiceDraft; isRecorded: boolean };

export default function AddVoice({
  id,
  initialName,
  onDone,
  onClose,
}: {
  /** La voix refaite. */
  id?: string;
  initialName: string;
  onDone: (list: VoiceList) => void;
  onClose: () => void;
}) {
  const v = useT().voice.library;
  const common = useT().common;
  const [name, setName] = useState(initialName);
  const [step, setStep] = useState<Step>({ at: "name" });
  const [busy, setBusy] = useState<"file" | "start" | "stop" | "add">();
  const [recording, setRecording] = useState(false);
  const [seconds, setSeconds] = useState(0);
  const [levels, setLevels] = useState<number[]>([]);
  const [problem, setProblem] = useState<string>();
  const [text, setText] = useState("");
  const [heard, setHeard] = useState<"waiting" | "missing" | "read">("waiting");
  const [isPlaying, setPlaying] = useState(false);
  const alive = useRef(true);
  const mic = useRef(false);
  const typed = useRef(false);

  /** Fermer le micro, couper le son, retirer le brouillon : rien à attendre, mais un refus se dit. */
  const tidy = (work: Promise<unknown>) => {
    work.catch((error: unknown) => notify({ title: v.notClosed, description: errorMessage(error), tone: "error" }));
  };

  // biome-ignore lint/correctness/useExhaustiveDependencies: une fois, à la fermeture du panneau.
  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
      if (mic.current) tidy(cancelRecording());
      mic.current = false;
      tidy(stopSpeaking());
      tidy(discardDraft());
    };
  }, []);

  const review = (draft: VoiceDraft, isRecorded: boolean) => {
    const expected = isRecorded ? v.script : undefined;
    typed.current = false;
    setText(expected ?? "");
    setHeard("waiting");
    setStep({ at: "review", draft, isRecorded });
    draftText(draft.draft, expected)
      .then((read) => {
        if (!alive.current) return;
        if (!typed.current) setText(read.text);
        setHeard(read.missing ? "missing" : "read");
      })
      .catch((error: unknown) => {
        if (!alive.current) return;
        setProblem(errorMessage(error));
        setHeard("read");
      });
  };

  const stop = async () => {
    if (!mic.current) return;
    mic.current = false;
    setBusy("stop");
    try {
      const draft = await stopRecording();
      if (alive.current) review(draft, true);
    } catch (error) {
      if (alive.current) setProblem(errorMessage(error));
    }
    if (!alive.current) return;
    setRecording(false);
    setBusy(undefined);
  };

  // biome-ignore lint/correctness/useExhaustiveDependencies: abonné une fois ; `stop` lit le micro dans une référence.
  useEffect(
    () =>
      onVoiceEvent((event) => {
        if (!mic.current) return;
        if (event.type === "level") setLevels((known) => [...known, Math.min(1, event.rms * 8)].slice(-BARS));
        if (event.type === "recording") {
          setSeconds(Math.floor(event.seconds));
          // Arrêt seul à 30 s : le cœur a déjà le brouillon.
          if (event.done) void stop();
        }
      }),
    [],
  );

  const start = async () => {
    setProblem(undefined);
    setBusy("start");
    try {
      await startRecording();
      if (!alive.current) return tidy(cancelRecording());
      mic.current = true;
      setRecording(true);
      setSeconds(0);
      setLevels([]);
    } catch (error) {
      if (alive.current) setProblem(errorMessage(error));
    }
    if (alive.current) setBusy(undefined);
  };

  const chooseFile = async () => {
    setProblem(undefined);
    const [path] = (await pickFiles(v.chooseFile, { extensions: EXTENSIONS })) ?? [];
    if (!path || !alive.current) return;
    setBusy("file");
    try {
      const draft = await importVoice(path);
      if (!alive.current) return tidy(discardDraft());
      review(draft, false);
    } catch (error) {
      if (alive.current) setProblem(errorMessage(error));
    }
    if (alive.current) setBusy(undefined);
  };

  const add = async (draft: VoiceDraft) => {
    setProblem(undefined);
    setBusy("add");
    try {
      onDone(await addVoice({ draft: draft.draft, name: name.trim(), text: text.trim(), id }));
    } catch (error) {
      if (!alive.current) return;
      setProblem(errorMessage(error));
      setBusy(undefined);
    }
  };

  const play = async (draft: string) => {
    if (isPlaying) return tidy(stopSpeaking());
    setPlaying(true);
    await playDraft(draft).catch((error) => alive.current && setProblem(errorMessage(error)));
    if (alive.current) setPlaying(false);
  };

  const redo = () => {
    tidy(stopSpeaking());
    tidy(discardDraft());
    setProblem(undefined);
    setSeconds(0);
    setLevels([]);
    setStep({ at: step.at === "review" && step.isRecorded ? "record" : "name" });
  };

  const verdict = (draft: VoiceDraft, isRecorded: boolean) => {
    const { verdicts } = v;
    if (draft.quality === "tooShort") return { tone: "danger" as const, text: verdicts.tooShort };
    const warning = draft.warnings.find((one) => one === "noisy") ?? draft.warnings[0];
    if (warning) return { tone: "warning" as const, text: verdicts[warning] };
    if (heard === "missing") return { tone: "warning" as const, text: verdicts.missing };
    if (draft.quality === "short")
      return { tone: "warning" as const, text: isRecorded ? verdicts.short : verdicts.shortFile };
    return { tone: "success" as const, text: isRecorded ? verdicts.good : verdicts.goodFile };
  };

  const footer =
    step.at === "name" ? (
      <>
        <Button onPress={onClose}>{common.cancel}</Button>
        <Button isPending={busy === "file"} isDisabled={!name.trim()} onPress={() => void chooseFile()}>
          {v.chooseFile}
        </Button>
        <Button
          variant="primary"
          isDisabled={!name.trim() || busy !== undefined}
          onPress={() => setStep({ at: "record" })}
        >
          {v.record}
        </Button>
      </>
    ) : step.at === "record" ? (
      <>
        <Button onPress={onClose}>{common.cancel}</Button>
        {recording ? (
          <Button variant="primary" icon={<Square size={16} />} isPending={busy === "stop"} onPress={() => void stop()}>
            {v.stop}
          </Button>
        ) : (
          <Button variant="primary" icon={<Mic size={16} />} isPending={busy === "start"} onPress={() => void start()}>
            {v.start}
          </Button>
        )}
      </>
    ) : (
      <>
        <Button onPress={redo}>{v.redo}</Button>
        <Button
          variant="primary"
          isPending={busy === "add"}
          isDisabled={step.draft.quality === "tooShort" || !text.trim()}
          onPress={() => void add(step.draft)}
        >
          {v.add}
        </Button>
      </>
    );

  const judged = step.at === "review" ? verdict(step.draft, step.isRecorded) : undefined;

  return (
    <Modal isOpen onOpenChange={(open) => !open && onClose()} title={id ? v.redoTitle : v.addTitle} footer={footer}>
      <Stack gap={12}>
        {problem && (
          <Alert tone="danger" announce>
            {problem}
          </Alert>
        )}
        {step.at === "name" && (
          <>
            <TextInput label={v.name} value={name} onChange={setName} maxLength={40} isRequired autoFocus />
            <Text tone="muted">{v.consent}</Text>
          </>
        )}
        {step.at === "record" && (
          <>
            <BulletList items={v.tips.map((tip) => ({ key: tip, content: tip }))} />
            <Text size="large">{v.script}</Text>
            <SoundWave levels={levels} tone={recording ? "accent" : "muted"} />
            <Text tone="muted">{v.time(seconds)}</Text>
          </>
        )}
        {step.at === "review" && judged && (
          <>
            <Alert tone={judged.tone} announce>
              {judged.text}
            </Alert>
            <Stack direction="row" gap={8} align="center">
              <Button
                icon={isPlaying ? <Square size={16} /> : <Play size={16} />}
                onPress={() => void play(step.draft.draft)}
              >
                {isPlaying ? v.stop : v.listen}
              </Button>
              <Text tone="muted">{v.seconds(Math.round(step.draft.seconds))}</Text>
              {heard === "waiting" && (
                <Text tone="muted">
                  <AudioLines size={14} aria-hidden="true" /> {v.transcribing}
                </Text>
              )}
            </Stack>
            <TextArea
              label={v.heard}
              isRequired
              description={v.heardHelp}
              value={text}
              minRows={4}
              onChange={(value) => {
                typed.current = true;
                setText(value);
              }}
            />
          </>
        )}
      </Stack>
    </Modal>
  );
}
