import { useCallback, useEffect, useMemo, useState } from "react";
import { Alert, type Setting, type SettingsSection, useOpenForm } from "socle-ui";
import { useLastKnown } from "../../shell/lastKnown";
import { notify } from "../../shell/notifications";
import { formatSize } from "../space/BackupsSection";
import { LoadingRows } from "../space/SpaceSettings";
import {
  getVoiceSettings,
  importArgosVoice,
  installAlfredVoice,
  listSystemVoices,
  type SystemVoice,
  saveVoiceSettings,
  type VoiceConfig,
  type VoiceStatus,
} from "./api";
import { pathSetting } from "./PathField";
import { useVoice } from "./store";
import { useWhisperLevelRows } from "./WhisperLevelRows";

const LANGUAGES = [
  { id: "fr", label: "Français" },
  { id: "en", label: "Anglais" },
  { id: "auto", label: "Détection automatique" },
];

const SAMPLE = "Bonjour. Je suis Alfred, à votre service.";

/** Durées proposées pour l’envoi après un silence ; 0 : la dictée se termine au clic. */
const PAUSES = [
  { id: "0", label: "Jamais" },
  { id: "1000", label: "1 seconde" },
  { id: "1500", label: "1,5 seconde" },
  { id: "2000", label: "2 secondes" },
  { id: "3000", label: "3 secondes" },
];

const BACKENDS = [
  { id: "qwen", label: "Alfred" },
  { id: "system", label: "Système" },
  { id: "kokoro", label: "Kokoro" },
];

/** Valeur de la liste pour la voix par défaut du système : un `Select` de Socle n’a pas d’option vide. */
const SYSTEM_DEFAULT = "__system";

function errorMessage(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

/** Sections de la rubrique, dans l’ordre : leurs titres s’affichent avant les réglages. */
const VOICE_SECTIONS = [
  { id: "voice", title: "Voix" },
  { id: "dictation", title: "Dictée" },
  { id: "reading", title: "Lecture à voix haute" },
  { id: "notifications", title: "Notifications" },
  { id: "agent", title: "Agent" },
];

/** L’état du modèle de la voix d’Alfred, en une phrase. */
function voiceModelState(status: VoiceStatus | undefined): string {
  const download = status?.qwenDownload;
  if (download && "total" in download)
    return `Téléchargement : ${formatSize(download.received)} sur ${formatSize(download.total)}.`;
  if (download && "error" in download) return `Le téléchargement a échoué : ${download.error}`;
  return status?.qwenInstalled
    ? "Téléchargée. Le modèle reste en mémoire (≈ 3 Go) pour répondre sans attendre."
    : "Le modèle Qwen3-TTS (1,3 Go) se télécharge depuis Hugging Face.";
}

/** Rubrique « Voix » des Réglages : la dictée (modèle local) et la lecture à voix haute. */
export function useVoiceSections(): SettingsSection[] {
  const [config, setConfig] = useLastKnown<VoiceConfig | undefined>("reglages/voix", undefined);
  // L’état de la voix n’a qu’une source : `status` du store, que ses actions tiennent à jour (refonte, 2.6).
  const status = useVoice((state) => state.status);
  const [voices, setVoices] = useLastKnown<SystemVoice[]>("reglages/voix-systeme", []);
  const [loadError, setLoadError] = useState<string>();
  const read = useVoice((state) => state.read);
  const stopReading = useVoice((state) => state.stopReading);
  const speaking = useVoice((state) => state.speaking);
  const openForm = useOpenForm();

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
          title: "Les voix du système n’ont pas pu être lues",
          description: errorMessage(error),
          tone: "error",
          dedupeKey: "voix:systeme",
        }),
      );
  }, [setVoices, setConfig]);

  // Pendant le téléchargement de la voix d’Alfred, son avancement se relit chaque seconde.
  const download = status?.qwenDownload;
  const downloading = Boolean(download && "total" in download);
  const downloadFailed = Boolean(download && "error" in download);
  useEffect(() => {
    if (!downloading) return;
    const timer = setInterval(() => void useVoice.getState().refresh(), 1000);
    return () => clearInterval(timer);
  }, [downloading]);

  // Le modèle de dictée a changé côté Alfred (choisi, ou téléchargé puis choisi) : réglages et état relus.
  const reloadAfterWhisper = useCallback(() => {
    getVoiceSettings()
      .then(setConfig)
      .catch((error) => setLoadError(errorMessage(error)));
    void useVoice.getState().refresh();
  }, [setConfig]);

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
        title: "Le réglage de la voix n’a pas été enregistré",
        description: errorMessage(error),
        tone: "error",
      }),
    );

  const whisperRows = useWhisperLevelRows({
    onChanged: reloadAfterWhisper,
    onCustom: async (whisperModel) => {
      if (config) await saveOrReport({ ...config, whisperLevel: null, whisperModel });
    },
    openForm,
  });

  // Les voix de la langue de la dictée d’abord ; la voix choisie reste proposée même absente de la liste.
  const voiceOptions = useMemo(() => {
    const language = config?.language && config.language !== "auto" ? config.language : "fr";
    const sorted = [...voices].sort(
      (a, b) =>
        Number(!a.language.startsWith(language)) - Number(!b.language.startsWith(language)) ||
        a.label.localeCompare(b.label),
    );
    if (config?.voice && !sorted.some((voice) => voice.id === config.voice))
      sorted.unshift({ id: config.voice, label: config.voice, language: "" });
    return sorted;
  }, [voices, config?.voice, config?.language]);

  // Une relecture en échec garde les réglages déjà lus : seule la première, sans valeur, montre l’échec à leur place.
  if (loadError && !config) {
    return [
      {
        id: "error",
        content: (
          <Alert announce tone="danger" title="Réglages de la voix indisponibles">
            {loadError}
          </Alert>
        ),
      },
    ];
  }
  // L’interface d’abord : les titres des sections tout de suite, chacune attend ses réglages.
  if (!config)
    return VOICE_SECTIONS.map((section) => ({
      ...section,
      content: <LoadingRows label={`Chargement : ${section.title}`} rows={2} />,
    }));

  const takeOverArgos = async () => {
    try {
      const argos = await importArgosVoice();
      // La voix reste celle d’Alfred : seuls la dictée et les fichiers de Kokoro sont repris.
      await save({
        ...argos,
        ttsBackend: config.ttsBackend,
        voice: config.voice,
        rate: config.rate,
        qwenReference: config.qwenReference,
        qwenReferenceText: config.qwenReferenceText,
        readReplies: config.readReplies,
        dictation: config.dictation,
        readNotifications: config.readNotifications,
      });
      notify({ title: "Réglages d’Argos repris", description: "Dictée et fichiers de Kokoro.", tone: "success" });
    } catch (error) {
      notify({ title: "Réglages d’Argos non repris", description: errorMessage(error), tone: "error" });
    }
  };

  const install = async () => {
    try {
      useVoice.setState({ status: await installAlfredVoice() });
    } catch (error) {
      notify({
        title: "Le téléchargement de la voix n’a pas commencé",
        description: errorMessage(error),
        tone: "error",
      });
    }
  };

  /** Bloquer la dictée, lire les notifications : appliqué sans recharger la voix ; le store tient l’état. */
  const setPreference = (preferences: { dictation?: boolean; readNotifications?: boolean; pauseSendMs?: number }) =>
    useVoice.getState().setPreferences(preferences);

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
          {
            id: "install",
            type: "action",
            label: "Installation",
            description: voiceModelState(status),
            action: {
              id: "install",
              label: status?.qwenInstalled ? "Télécharger à nouveau" : downloadFailed ? "Réessayer" : "Télécharger",
              onPress: install,
            },
          },
          path(
            "reference",
            "Voix à cloner",
            "Un enregistrement WAV de quelques secondes.",
            config.qwenReference ?? "",
            (value) => saveOrReport({ ...config, qwenReference: value || null }),
            "la voix du majordome",
          ),
          ...(config.qwenReference
            ? [
                {
                  id: "reference-text",
                  type: "text" as const,
                  label: "Texte de l’enregistrement",
                  description: "Ce qui est dit, mot pour mot.",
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
              label: "Voix du système",
              description: "Par défaut, une voix d’homme grave et âgée.",
              value: config.voice || SYSTEM_DEFAULT,
              width: "lg",
              options: [
                { id: SYSTEM_DEFAULT, label: "Voix par défaut du système" },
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
              label: "Débit de la voix",
              description: "En mots par minute ; une diction posée vers 160.",
              value: String(config.rate),
              options: [
                { id: "0", label: "Celui de la voix" },
                ...[140, 150, 165, 180, 200, 220].map((rate) => ({
                  id: String(rate),
                  label: `${rate} mots par minute`,
                })),
              ],
              onChange: (rate) => save({ ...config, rate: Number(rate) }),
            },
          ]
        : [
            path(
              "kokoro-python",
              "Python de Kokoro",
              "L’interpréteur où kokoro-onnx est installé.",
              config.kokoroPython ?? "",
              (value) => saveOrReport({ ...config, kokoroPython: value || null }),
            ),
            path("kokoro-model", "Modèle Kokoro", "Fichier kokoro-v1.0.onnx.", config.kokoroModel ?? "", (value) =>
              saveOrReport({ ...config, kokoroModel: value || null }),
            ),
            path("kokoro-voices", "Voix Kokoro", "Fichier voices-v1.0.bin.", config.kokoroVoices ?? "", (value) =>
              saveOrReport({ ...config, kokoroVoices: value || null }),
            ),
          ];

  return [
    {
      id: "voice",
      title: "Voix",
      description: "Dictée dans la page Agent, lecture des réponses, et voix offerte aux pages de l’espace de travail.",
      settings: [
        {
          id: "enabled",
          type: "switch",
          label: "Activer la voix",
          description:
            "Activée, la voix d’Alfred se charge au démarrage (≈ 3 Go de mémoire) pour répondre sans attendre. Coupée, rien ne tourne.",
          value: status?.enabled ?? config.enabled,
          onChange: (enabled) => useVoice.getState().setEnabled(enabled),
        },
      ],
    },
    {
      id: "dictation",
      title: "Dictée",
      description:
        "Sur cet ordinateur, avec un modèle téléchargé depuis Hugging Face : votre voix ne part pas sur le réseau.",
      actions: [{ id: "argos", label: "Reprendre les réglages d’Argos", onPress: takeOverArgos }],
      settings: [
        {
          id: "allow",
          type: "switch",
          label: "Autoriser la dictée",
          description: "Bloquée, le micro ne s’ouvre plus nulle part. La lecture à voix haute continue.",
          value: dictation,
          onChange: (value) => setPreference({ dictation: value }),
        },
        ...whisperRows,
        {
          id: "language",
          type: "select",
          label: "Langue de la dictée",
          description: "La langue dans laquelle vous dictez.",
          value: config.language,
          options: LANGUAGES,
          onChange: (language) => save({ ...config, language }),
        },
      ],
      content:
        dictation === false ? (
          <Alert tone="info">La dictée est bloquée : aucun micro ne s’ouvre.</Alert>
        ) : status?.listenError ? (
          <Alert tone="warning">{status.listenError}</Alert>
        ) : status ? (
          <Alert tone="info">La dictée est prête : bouton micro dans la page Agent.</Alert>
        ) : undefined,
    },
    {
      id: "reading",
      title: "Lecture à voix haute",
      description: "La voix d’Alfred est un majordome âgé à la voix grave, générée sur cet ordinateur par Qwen3-TTS.",
      settings: [
        {
          id: "backend",
          type: "select",
          label: "Synthèse",
          description: "Alfred : sa voix, calculée sur la carte graphique. Kokoro n’a qu’une voix française, féminine.",
          value: config.ttsBackend,
          options: BACKENDS,
          onChange: (ttsBackend) => save({ ...config, ttsBackend: ttsBackend as VoiceConfig["ttsBackend"] }),
        },
        ...backendRows,
        {
          id: "try",
          type: "action",
          label: "Essai",
          description: `« ${SAMPLE} »`,
          action: speaking
            ? { id: "stop", label: "Arrêter", onPress: () => stopReading() }
            : { id: "try", label: "Écouter un essai", onPress: () => read(SAMPLE) },
        },
      ],
      content: status?.speakError ? (
        <Alert tone="warning">
          {config.ttsBackend === "qwen" && !status.qwenInstalled
            ? "La voix d’Alfred n’est pas installée : en attendant, la voix du système parle."
            : status.speakError}
        </Alert>
      ) : undefined,
    },
    {
      id: "notifications",
      title: "Notifications",
      description: "Les notifications envoyées par les pages et les fonctions de l’espace de travail.",
      settings: [
        {
          id: "read-notifications",
          type: "switch",
          label: "Lire les notifications à voix haute",
          description:
            "Le titre et le texte de chaque notification sont lus, sauf pendant une dictée ou une autre lecture.",
          value: status?.readNotifications ?? config.readNotifications,
          onChange: (value) => setPreference({ readNotifications: value }),
        },
      ],
    },
    {
      id: "agent",
      title: "Agent",
      description: "La voix dans la page Agent.",
      settings: [
        {
          id: "read-replies",
          type: "switch",
          label: "Lire les réponses aux demandes dictées",
          description:
            "Alfred commence à parler dès sa première phrase, pendant qu’il écrit la suite. Une demande tapée n’est jamais lue. Rouvrir le micro coupe la lecture.",
          value: status?.readReplies ?? config.readReplies,
          onChange: (readReplies) => save({ ...config, readReplies }),
        },
        {
          id: "pause",
          type: "select",
          label: "Envoyer après un silence",
          description:
            "Pendant une dictée, une pause de cette durée après avoir parlé envoie le message, sans cliquer.",
          value: String(status?.pauseSendMs ?? config.pauseSendMs),
          options: PAUSES,
          onChange: (value) => setPreference({ pauseSendMs: Number(value) }),
        },
      ],
    },
  ];
}
