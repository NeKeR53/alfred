import { Mic, Square, Volume2, VolumeX } from "lucide-react";
import { useEffect, useEffectEvent } from "react";
import { IconButton } from "socle-ui";
import { useT } from "../../i18n";
import { useShortcut, useShortcutKeys } from "../../shell/shortcuts";
import { useVoice } from "./store";

/**
 * Voix dans le composer de l’agent : un interrupteur qui active ou coupe la voix (et arrête la lecture en cours),
 * puis le micro. Un clic sur le micro ouvre la dictée (et coupe la lecture), un second la termine et remet la
 * transcription à `onTranscript` ; son raccourci fait comme le clic. Le micro est absent tant que la dictée n’est pas réglée ou qu’elle est bloquée (Réglages › Voix).
 * L’état de la voix jamais lu (cœur en panne) : le micro reste, inactif, et son info-bulle dit la panne.
 */
export function DictationButton({ onTranscript }: { onTranscript: (text: string) => void }) {
  const status = useVoice((state) => state.status);
  const dictation = useVoice((state) => state.dictation);
  const level = useVoice((state) => state.level);
  const speaking = useVoice((state) => state.speaking);
  const start = useVoice((state) => state.startDictation);
  const finish = useVoice((state) => state.finishDictation);
  const stopReading = useVoice((state) => state.stopReading);
  const setEnabled = useVoice((state) => state.setEnabled);
  const statusError = useVoice((state) => state.statusError);
  const t = useT().voice.button;

  useEffect(() => {
    void useVoice.getState().refresh();
  }, []);

  // Après avoir parlé, une pause assez longue termine la dictée et envoie le message, comme un clic sur le bouton.
  const pause = status?.pauseSendMs ?? 0;
  // La pause remet le texte au dernier `onTranscript` reçu, sans relancer la minuterie.
  const deliver = useEffectEvent((text: string) => onTranscript(text));
  useEffect(() => {
    if (dictation !== "listening" || pause <= 0) return;
    const timer = setInterval(() => {
      const { heardAt, dictation: current } = useVoice.getState();
      if (current !== "listening" || heardAt === null || Date.now() - heardAt < pause) return;
      clearInterval(timer);
      void finish().then((text) => {
        if (text) deliver(text);
      });
    }, 150);
    return () => clearInterval(timer);
  }, [dictation, pause, finish]);

  // Dictée bloquée (Réglages › Voix), coupée ou pas réglée : ni micro ni raccourci pour l’ouvrir.
  const offered = Boolean(status?.enabled && status.dictation !== false && (status.configured || dictation !== "idle"));
  const canStart = offered && !status?.listenError;
  useShortcut(
    "dictation",
    offered
      ? () => {
          if (useVoice.getState().dictation !== "listening") {
            if (canStart) void start();
            return;
          }
          void finish().then((text) => {
            if (text) deliver(text);
          });
        }
      : undefined,
  );
  const keys = useShortcutKeys("dictation");
  const shortcut = keys ? { shortcut: keys } : {};

  // Jamais lu : une panne n’est pas une absence ; le micro dit pourquoi il ne s’ouvre pas.
  if (!status)
    return statusError ? (
      <IconButton
        icon={<Mic size={14} aria-hidden="true" />}
        label={t.dictate}
        disabledReason={t.statusNotRead(statusError)}
      />
    ) : null;

  // Pendant une lecture, l’interrupteur l’arrête ; sinon il active ou coupe la voix.
  const toggle = speaking ? (
    <IconButton
      icon={<Volume2 size={14} aria-hidden="true" />}
      label={t.stopReading}
      activity="playing"
      onPress={() => void stopReading()}
    />
  ) : (
    <IconButton
      icon={status.enabled ? <Volume2 size={14} aria-hidden="true" /> : <VolumeX size={14} aria-hidden="true" />}
      label={status.enabled ? t.turnOff : t.turnOn}
      isSelected={status.enabled}
      onChange={(enabled) => void setEnabled(enabled)}
    />
  );

  // La lecture reste possible sans micro.
  if (!offered) return toggle;

  if (dictation === "starting" || dictation === "transcribing")
    return (
      <IconButton
        icon={<Mic size={14} aria-hidden="true" />}
        label={dictation === "starting" ? t.opening : t.transcribing}
        isPending
      />
    );

  if (dictation === "listening")
    return (
      // L’anneau autour du bouton suit le niveau du micro (IconButton du socle, D-578).
      <IconButton
        icon={<Square size={11} aria-hidden="true" />}
        label={t.finish}
        activity="recording"
        level={level}
        {...shortcut}
        onPress={async () => {
          const text = await finish();
          if (text) onTranscript(text);
        }}
      />
    );

  return (
    <>
      {toggle}
      <IconButton
        icon={<Mic size={14} aria-hidden="true" />}
        label={t.dictate}
        {...shortcut}
        isDisabled={Boolean(status.listenError)}
        onPress={() => void start()}
      />
    </>
  );
}
