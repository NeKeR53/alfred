import { useEffect, useState } from "react";
import { Alert, type Setting, type SettingsSection, useOpenForm } from "socle-ui";
import { type AlfredMessages, messages, useT } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { useLastKnown } from "../../shell/lastKnown";
import { notify } from "../../shell/notifications";
import { openSettings } from "../settings/open";
import { LoadingRows } from "../space/SpaceSettings";
import {
  getVoiceSettings,
  listSystemVoices,
  onAlfredVoice,
  type SystemVoice,
  saveVoiceSettings,
  type VoiceConfig,
  type VoicePreferences,
} from "./api";
import { useMeetingMicSection } from "./meetingMic";
import { pathSetting } from "./PathField";
import { useVoice } from "./store";

function languages(t: AlfredMessages) {
  return [
    { id: "fr", label: t.voice.languages.fr },
    { id: "en", label: t.voice.languages.en },
    { id: "auto", label: t.voice.languages.auto },
  ];
}

/** Durées proposées pour l’envoi après un silence ; 0 : la dictée se termine au clic. */
const PAUSES = ["0", "1000", "1500", "2000", "3000"] as const;

/** Valeur de la liste pour la voix par défaut du système : un `Select` de Socle n’a pas d’option vide. */
const SYSTEM_DEFAULT = "__system";

/** Sections de la rubrique, dans l’ordre : leurs titres s’affichent avant les réglages. */
function voiceSections(t: AlfredMessages) {
  return [
    { id: "voice", title: t.voice.sections.voice },
    { id: "dictation", title: t.voice.sections.dictation },
    { id: "reading", title: t.voice.sections.reading },
    { id: "notifications", title: t.voice.sections.notifications },
    { id: "agent", title: t.voice.sections.agent },
  ];
}

/**
 * Rubrique « Voix » des Réglages : les préférences de la dictée et de la lecture à voix haute. Les modèles (dictée,
 * voix d’Alfred) se choisissent dans « Modèles d’IA », comme tous les modèles.
 */
export function useVoiceSections(): SettingsSection[] {
  const [config, setConfig] = useLastKnown<VoiceConfig | undefined>("reglages/voix", undefined);
  // L’état de la voix n’a qu’une source : `status` du store, que ses actions tiennent à jour (refonte, 2.6).
  const status = useVoice((state) => state.status);
  // État de la voix non relu : les valeurs déjà lues restent, la panne se dit en tête de la rubrique.
  const statusError = useVoice((state) => state.statusError);
  const [voices, setVoices] = useLastKnown<SystemVoice[]>("reglages/voix-systeme", []);
  const [loadError, setLoadError] = useState<string>();
  const read = useVoice((state) => state.read);
  const stopReading = useVoice((state) => state.stopReading);
  const speaking = useVoice((state) => state.speaking);
  const openForm = useOpenForm();
  const t = useT();
  const v = t.voice;
  // Micro de réunion (AP-13) : lu à part, il s’affiche même si le reste de la voix attend ou tombe en panne.
  const meetingMic = useMeetingMicSection();

  useEffect(() => {
    getVoiceSettings()
      .then((read) => {
        setConfig(read);
        setLoadError(undefined);
      })
      .catch((error) => setLoadError(errorMessage(error)));
    void useVoice.getState().refresh();
    listSystemVoices()
      .then(setVoices)
      // La voix choisie reste proposée ; la liste connue aussi.
      .catch((error: unknown) =>
        notify({
          title: messages().voice.systemVoicesFailed,
          description: errorMessage(error),
          tone: "error",
          dedupeKey: "voix:systeme",
        }),
      );
  }, [setVoices, setConfig]);

  // Alfred annonce la fin du téléchargement de sa voix, et un modèle changé dans « Modèles d’IA ».
  useEffect(() => onAlfredVoice(() => void useVoice.getState().refresh()), []);

  /** Un échec rejette : la ligne reprend l’ancienne valeur et le signale (D-204). */
  const save = async (wanted: VoiceConfig) => {
    const previous = config;
    // Les réglages d’état viennent de `status` : on n’écrit jamais une copie périmée de `config` par-dessus.
    const live = useVoice.getState().status;
    const next: VoiceConfig = live
      ? {
          ...wanted,
          enabled: live.enabled ?? wanted.enabled,
          dictation: live.dictation ?? wanted.dictation,
          readNotifications: live.readNotifications ?? wanted.readNotifications,
          pauseSendMs: live.pauseSendMs ?? wanted.pauseSendMs,
          readPillTyped: live.readPillTyped ?? wanted.readPillTyped,
          readReplies:
            wanted.readReplies !== previous?.readReplies
              ? wanted.readReplies
              : (live.readReplies ?? wanted.readReplies),
        }
      : wanted;
    setConfig(next);
    try {
      useVoice.setState({ status: await saveVoiceSettings(next) });
    } catch (error) {
      setConfig(previous);
      throw error;
    }
  };

  /** Pour une action : l’échec est signalé ici. */
  const saveOrReport = (next: VoiceConfig) =>
    save(next).catch((error) =>
      notify({
        title: v.notSaved,
        description: errorMessage(error),
        tone: "error",
      }),
    );

  // Les voix de la langue de la dictée d’abord ; la voix choisie reste proposée même absente de la liste.
  const language = config?.language && config.language !== "auto" ? config.language : "fr";
  const voiceOptions = [...voices].sort(
    (a, b) =>
      Number(!a.language.startsWith(language)) - Number(!b.language.startsWith(language)) ||
      a.label.localeCompare(b.label),
  );
  if (config?.voice && !voiceOptions.some((voice) => voice.id === config.voice))
    voiceOptions.unshift({ id: config.voice, label: config.voice, language: "" });

  // Une relecture en échec garde les réglages déjà lus : seule la première, sans valeur, montre l’échec à leur place.
  if (loadError && !config) {
    return [
      {
        id: "error",
        content: (
          <Alert announce tone="danger" title={v.unavailable}>
            {loadError}
          </Alert>
        ),
      },
      meetingMic,
    ];
  }
  // L’interface d’abord : les titres des sections tout de suite, chacune attend ses réglages.
  if (!config)
    return [
      ...voiceSections(t).map((section) => ({
        ...section,
        content: <LoadingRows label={v.loading(section.title)} rows={2} />,
      })),
      meetingMic,
    ];

  /** Bloquer la dictée, lire les notifications : appliqué sans recharger la voix ; le store tient l’état. */
  const setPreference = (preferences: VoicePreferences) => useVoice.getState().setPreferences(preferences);

  // Les réglages d’état se lisent dans `status` ; `config` ne sert qu’avant sa première lecture.
  const dictation = status?.dictation ?? config.dictation;
  const path = (
    id: string,
    label: string,
    description: string,
    value: string,
    onCommit: (v: string) => unknown,
    placeholder?: string,
  ) => pathSetting({ id, label, description, value, placeholder, openForm, onCommit });

  const backendRows: Setting[] =
    config.ttsBackend === "qwen"
      ? [
          path(
            "reference",
            v.cloneVoice,
            v.cloneVoiceDescription,
            config.qwenReference ?? "",
            (value) => saveOrReport({ ...config, qwenReference: value || null }),
            v.cloneVoicePlaceholder,
          ),
          ...(config.qwenReference
            ? [
                {
                  id: "reference-text",
                  type: "text" as const,
                  label: v.referenceText,
                  description: v.referenceTextDescription,
                  value: config.qwenReferenceText,
                  width: "lg" as const,
                  isRequired: true,
                  onChange: (qwenReferenceText: string) =>
                    save({ ...config, qwenReferenceText: qwenReferenceText.trim() }),
                },
              ]
            : []),
        ]
      : config.ttsBackend === "system"
        ? [
            {
              id: "voice",
              type: "select",
              label: v.systemVoice,
              description: v.systemVoiceDescription,
              value: config.voice || SYSTEM_DEFAULT,
              width: "lg",
              options: [
                { id: SYSTEM_DEFAULT, label: v.systemDefault },
                ...voiceOptions.map((voice) => ({
                  id: voice.id,
                  label: voice.language ? `${voice.label} · ${voice.language}` : voice.label,
                })),
              ],
              onChange: (voice) => save({ ...config, voice: voice === SYSTEM_DEFAULT ? "" : voice }),
            },
            {
              id: "rate",
              type: "select",
              label: v.rate,
              description: v.rateDescription,
              value: String(config.rate),
              options: [
                { id: "0", label: v.rateDefault },
                ...[140, 150, 165, 180, 200, 220].map((rate) => ({
                  id: String(rate),
                  label: v.wordsPerMinute(rate),
                })),
              ],
              onChange: (rate) => save({ ...config, rate: Number(rate) }),
            },
          ]
        : [];

  const models: Setting = {
    id: "models",
    type: "item",
    label: v.models,
    description: v.modelsDescription,
    actions: [{ id: "open", label: v.chooseModels, onPress: () => openSettings("ai-models") }],
  };

  return [
    // En tête de la rubrique, au-dessus des réglages qu’il concerne.
    ...(statusError
      ? [
          {
            id: "status-error",
            content: (
              <Alert
                tone="danger"
                title={v.statusNotRead}
                action={{ label: t.common.retry, onPress: () => void useVoice.getState().refresh() }}
              >
                {statusError}
              </Alert>
            ),
          },
        ]
      : []),
    {
      id: "voice",
      title: v.sections.voice,
      description: v.voiceDescription,
      settings: [
        {
          id: "enabled",
          type: "switch",
          label: v.enable,
          description: v.enableDescription,
          value: status?.enabled ?? config.enabled,
          onChange: (enabled) => useVoice.getState().setEnabled(enabled),
        },
        models,
      ],
    },
    {
      id: "dictation",
      title: v.sections.dictation,
      description: v.dictationDescription,
      settings: [
        {
          id: "allow",
          type: "switch",
          label: v.allowDictation,
          description: v.allowDictationDescription,
          value: dictation,
          onChange: (value) => setPreference({ dictation: value }),
        },
        {
          id: "language",
          type: "select",
          label: v.language,
          description: v.languageDescription,
          value: config.language,
          options: languages(t),
          onChange: (language) => save({ ...config, language }),
        },
      ],
      content:
        dictation === false ? (
          <Alert tone="info">{v.dictationBlocked}</Alert>
        ) : status?.listenError ? (
          <Alert tone="warning">{status.listenError}</Alert>
        ) : status && !statusError ? (
          <Alert tone="info">{v.dictationReady}</Alert>
        ) : undefined,
    },
    {
      id: "reading",
      title: v.sections.reading,
      description: v.readingDescription,
      settings: [
        ...backendRows,
        {
          id: "try",
          type: "action",
          label: v.trial,
          description: v.quoted(v.sample),
          action: speaking
            ? { id: "stop", label: v.stop, onPress: () => stopReading() }
            : { id: "try", label: v.listen, onPress: () => read(v.sample) },
        },
      ],
      content: status?.speakError ? (
        <Alert tone="warning">
          {config.ttsBackend === "qwen" && !status.qwenInstalled ? v.qwenMissing : status.speakError}
        </Alert>
      ) : undefined,
    },
    meetingMic,
    {
      id: "notifications",
      title: v.sections.notifications,
      description: v.notificationsDescription,
      settings: [
        {
          id: "read-notifications",
          type: "switch",
          label: v.readNotifications,
          description: v.readNotificationsDescription,
          value: status?.readNotifications ?? config.readNotifications,
          onChange: (value) => setPreference({ readNotifications: value }),
        },
      ],
    },
    {
      id: "agent",
      title: v.sections.agent,
      description: v.agentDescription,
      settings: [
        {
          id: "read-replies",
          type: "switch",
          label: v.readReplies,
          description: v.readRepliesDescription,
          value: status?.readReplies ?? config.readReplies,
          onChange: (readReplies) => save({ ...config, readReplies }),
        },
        {
          id: "read-pill-typed",
          type: "switch",
          label: v.readPillTyped,
          description: v.readPillTypedDescription,
          value: status?.readPillTyped ?? config.readPillTyped ?? false,
          onChange: (value) => setPreference({ readPillTyped: value }),
        },
        {
          id: "pause",
          type: "select",
          label: v.pauseSend,
          description: v.pauseSendDescription,
          value: String(status?.pauseSendMs ?? config.pauseSendMs),
          options: PAUSES.map((id) => ({ id, label: v.pauses[id] })),
          onChange: (value) => setPreference({ pauseSendMs: Number(value) }),
        },
      ],
    },
  ];
}
