/** Le faux cœur des onglets de Réglages › Voix : la configuration, l’état et les places des travaux, en mémoire. */
import { vi } from "vitest";
import { invoke } from "../../lib/native";
import type { AiProviders, FeatureStatus, LocalModels } from "../aiModels/api";
import type { LiveSettings } from "../pill/api";
import type { VoiceConfig, VoiceStatus } from "./api";

export const GO = 1000 ** 3;

export const feature = (capability: string, more: Partial<FeatureStatus> = {}): FeatureStatus => ({
  capability,
  label: capability,
  mode: "local",
  baseUrl: "",
  model: "",
  voice: "",
  defaultModel: "",
  hasKey: false,
  effective: "local",
  via: "capability",
  complete: true,
  effectiveHost: null,
  effectiveModel: null,
  service: null,
  local: { available: true, ready: true },
  ...more,
});

const model = (id: string, label: string, bytes: number, installed: boolean) => ({
  id,
  label,
  bytes,
  installed,
  recommended: false,
  summary: "",
});

const locals = (capability: string, more: Partial<LocalModels>): LocalModels => ({
  capability,
  available: true,
  options: [],
  current: null,
  wanted: null,
  downloading: null,
  error: null,
  damaged: null,
  serving: null,
  removable: false,
  ...more,
});

export function fakeVoice() {
  const core = {
    config: {
      whisperLevel: "medium",
      whisperModel: "",
      language: "fr",
      voice: "",
      rate: 165,
      ttsBackend: "qwen",
      kokoroPython: null,
      kokoroModel: null,
      kokoroVoices: null,
      kokoroVoice: "ff_siwis",
      qwenReference: null,
      qwenOwnReference: null,
      qwenReferenceText: "Bonsoir, Monsieur.",
      partialIntervalMs: 700,
      readReplies: true,
      readPillTyped: false,
      enabled: true,
      dictation: true,
      readNotifications: false,
      pauseSendMs: 1500,
    } as VoiceConfig,
    installed: true,
    speechOnline: false,
    /** Commandes en panne, avec leur message. */
    down: {} as Record<string, string>,
    live: { endSilenceMs: 900, idleSeconds: 0, bargeIn: true } as LiveSettings,
    providers: {
      providers: [feature("transcription"), feature("speech")],
      service: null,
      default: { mode: "local", effective: "local", baseUrl: "", host: null, hasKey: false },
    } as AiProviders,
    locals: [
      locals("transcription", {
        options: [
          model("small", "Whisper léger", 0.5 * GO, true),
          model("medium", "Whisper moyen", 1.5 * GO, true),
          model("large", "Whisper grand", 3 * GO, false),
        ],
        current: "medium",
      }),
      locals("speech", {
        options: [model("qwen", "Voix d’Alfred", 2.9 * GO, true), model("system", "Voix du système", 0, true)],
        current: "qwen",
      }),
    ],
    /** Les modèles que l’API donne, et la clé qu’elle accepte. */
    api: { models: ["whisper-1"], key: "bonne" },
    calls: [] as { command: string; args: Record<string, unknown> }[],
    sent: (command: string) => core.calls.filter((call) => call.command === command).map((call) => call.args),
  };
  const status = (): VoiceStatus => ({
    configured: true,
    listenError: null,
    speakError: core.installed ? null : "La voix d’Alfred n’est pas installée.",
    listening: false,
    readReplies: core.config.readReplies,
    readPillTyped: core.config.readPillTyped,
    enabled: core.config.enabled,
    dictation: core.config.dictation,
    readNotifications: core.config.readNotifications,
    pauseSendMs: core.config.pauseSendMs,
    service: { transcription: false, speech: core.speechOnline },
    qwenInstalled: core.installed,
    qwenDownload: null,
  });
  const change = (capability: string, more: Partial<FeatureStatus>) => {
    const next = { ...core.providers.providers.find((one) => one.capability === capability), ...more } as FeatureStatus;
    core.providers = {
      ...core.providers,
      providers: core.providers.providers.map((one) => (one.capability === capability ? next : one)),
    };
    return next;
  };
  const refused = (key: unknown) => key !== undefined && key !== core.api.key;
  const answers: Record<string, (args: Record<string, unknown>) => unknown> = {
    "voice.settings.get": () => core.config,
    "voice.settings.set": ({ config }) => {
      core.config = config as VoiceConfig;
      return status();
    },
    "voice.status": status,
    "voice.voices": () => [
      { id: "thomas", label: "Thomas", language: "fr-FR" },
      { id: "daniel", label: "Daniel", language: "en-GB" },
    ],
    "voice.enabled.set": ({ enabled }) => {
      core.config = { ...core.config, enabled: enabled as boolean };
      return status();
    },
    "voice.preferences.set": (patch) => {
      core.config = { ...core.config, ...patch };
      return status();
    },
    "voice.speak": () => ({ interrupted: false }),
    "voice.speak.stop": () => null,
    "pill.live.settings": () => core.live,
    "pill.live.setSettings": (patch) => {
      core.live = { ...core.live, ...patch };
      return core.live;
    },
    "ai.providers": () => core.providers,
    "ai.localModels": () => ({ models: core.locals }),
    "ai.useLocalModel": ({ capability, model: id }) => {
      const at = core.locals.findIndex((one) => one.capability === capability);
      const known = core.locals[at].options.find((one) => one.id === id)?.installed;
      core.locals[at] = {
        ...core.locals[at],
        ...(known ? { current: id, wanted: null } : { wanted: id }),
      } as LocalModels;
      return core.locals[at];
    },
    "ai.downloadLocalModel": ({ capability, model: id }) => {
      const at = core.locals.findIndex((one) => one.capability === capability);
      core.locals[at] = {
        ...core.locals[at],
        wanted: id as string,
        downloading: { model: id as string, received: 0.8 * GO, total: 1.5 * GO },
      };
      return core.locals[at];
    },
    "ai.listModels": ({ key }) =>
      refused(key)
        ? { ok: false, reason: "failed", models: [], message: "Clé refusée par le service (401)." }
        : { ok: true, models: core.api.models, filtered: true },
    "ai.testProvider": ({ key }) =>
      refused(key) ? { ok: false, message: "Clé refusée par le service (401)." } : { ok: true, message: "" },
    "ai.setProvider": ({ capability, mode, remote, key }) => {
      const to = remote as { baseUrl: string; model: string } | undefined;
      return change(capability as string, {
        mode: mode as FeatureStatus["mode"],
        effective: mode === "remote" ? "remote" : mode === "managed" ? "managed" : "local",
        ...(to ? { baseUrl: to.baseUrl, model: to.model, effectiveModel: to.model } : {}),
        ...(key ? { hasKey: true } : {}),
      });
    },
  };
  vi.mocked(invoke).mockImplementation(async (command, args = {}) => {
    core.calls.push({ command, args });
    if (core.down[command]) throw new Error(core.down[command]);
    const answer = answers[command];
    if (!answer) throw new Error(`Commande inattendue : ${command}`);
    return answer(args) as never;
  });
  return core;
}
