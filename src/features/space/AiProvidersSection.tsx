import { useCallback, useEffect, useState } from "react";
import { Alert, type FormField, type Setting, type SettingsSection, useOpenForm } from "socle-ui";
import { invoke, onNativeEvent } from "../../lib/native";
import { onCoreCatchUp } from "../../shell/coreLag";
import { useLastKnown } from "../../shell/lastKnown";
import { notify } from "../../shell/notifications";

/** Où l’utilisateur envoie une capacité : `auto` (le service IA d’Alfred, sinon cet ordinateur), `local`, `remote`. */
export type AiMode = "auto" | "local" | "remote";

/** État d’une capacité d’IA (commande `ai.providers`, `src-tauri/src/ai_providers.rs`). Jamais la clé. */
export interface AiProvider {
  capability: string;
  label: string;
  mode: AiMode;
  /** Le service de l’utilisateur, gardé même quand il n’est pas choisi. */
  baseUrl: string;
  model: string;
  voice: string;
  hasKey: boolean;
  /** Ce qui sert vraiment : le service d’Alfred, le service de l’utilisateur, ou cet ordinateur. */
  effective: "managed" | "remote" | "local";
  /** Le service IA d’Alfred propose cette capacité. */
  service: { name: string; model: string; ready: boolean } | null;
  local: { available: boolean; ready: boolean; status: string | null; sizeMb: number | null; model: string | null };
}

export interface AiProviders {
  providers: AiProvider[];
  /** Le service IA fourni avec Alfred, s’il y en a un. */
  service: { name: string; host: string } | null;
}

interface TestResult {
  ok: boolean;
  message: string;
}

function errorMessage(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

/** Hôte d’une adresse, pour les phrases. */
export function hostOf(address: string): string {
  try {
    return new URL(address).host;
  } catch {
    return address;
  }
}

/** La dictée et la voix ont leurs modèles locaux dans l’onglet Voix. */
const voiceCapability = (capability: string) => capability === "transcription" || capability === "speech";

/** Ce qui fait tourner la capacité, en une phrase. */
export function describeProvider(provider: AiProvider): string {
  if (provider.effective === "managed" && provider.service)
    return `${provider.service.name}, modèle ${provider.service.model}.`;
  if (provider.effective === "remote") return `Mon service : ${hostOf(provider.baseUrl)}, modèle ${provider.model}.`;
  if (!provider.local.available)
    return provider.service
      ? `${provider.service.name} n’est pas prêt : clé d’application absente.`
      : "Aucun modèle sur cet ordinateur : choisissez un service.";
  if (voiceCapability(provider.capability)) return "Sur cet ordinateur (modèles de l’onglet Voix).";
  return provider.local.ready
    ? "Sur cet ordinateur."
    : "Sur cet ordinateur, une fois son modèle téléchargé (Général → Modèles locaux).";
}

/** La capacité tourne-t-elle ? */
export const providerReady = (provider: AiProvider) =>
  provider.effective !== "local" || (provider.local.available && provider.local.ready);

/** Les champs d’un choix de fournisseur : mode, puis le service de l’utilisateur. */
export function providerFields(options: {
  serviceName: string | null;
  localAvailable: boolean;
  hasKey: boolean;
  speech: boolean;
  /** Choix propres à un module : le service de son éditeur. */
  publisher?: string | null;
}): FormField[] {
  const modes = [
    {
      value: "auto",
      label: "Automatique",
      description: options.serviceName
        ? `${options.serviceName}, sans clé à saisir ; sinon cet ordinateur.`
        : "Le service IA fourni avec Alfred s’il y en a un ; sinon cet ordinateur.",
    },
    ...(options.localAvailable
      ? [{ value: "local", label: "Sur cet ordinateur", description: "Le modèle local : rien ne quitte l’ordinateur." }]
      : []),
    ...(options.publisher
      ? [{ value: "publisher", label: "Service de l’éditeur du module", description: options.publisher }]
      : []),
    {
      value: "remote",
      label: "Mon propre service",
      description: "Un service compatible OpenAI : son adresse, son modèle et votre clé.",
    },
  ];
  const remote = (values: Record<string, unknown>) => values.mode === "remote";
  return [
    { name: "mode", type: "radio", label: "Où faire tourner ce modèle", isRequired: true, options: modes },
    {
      name: "baseUrl",
      type: "url",
      label: "Adresse du service",
      placeholder: "https://api.example.com/v1",
      autoComplete: "off",
      description: "Avec ou sans /v1. Seulement pour « Mon propre service ».",
      validate: (value, values) =>
        remote(values) && !/^https?:\/\/\S+$/i.test(String(value ?? "").trim())
          ? "Saisissez l’adresse du service, par exemple https://api.example.com/v1."
          : null,
    },
    {
      name: "model",
      label: "Modèle",
      autoComplete: "off",
      validate: (value, values) =>
        remote(values) && !String(value ?? "").trim() ? "Saisissez le nom du modèle, par exemple whisper-1." : null,
    },
    {
      name: "key",
      type: "password",
      label: "Clé API",
      autoComplete: "new-password",
      description: options.hasKey
        ? "Clé enregistrée. Laisser vide pour la garder."
        : "Rangée dans le trousseau de ce poste ; Alfred ne l’affiche jamais.",
    },
    ...(options.speech
      ? [{ name: "voice", label: "Voix", autoComplete: "off", description: "Nom de la voix du service (alloy…)." }]
      : []),
  ] as FormField[];
}

/** Les arguments d’un choix envoyé au cœur : la clé n’est envoyée que si elle a été saisie. */
export function choiceArgs(values: Record<string, unknown>) {
  const key = String(values.key ?? "");
  return {
    mode: values.mode,
    remote:
      values.mode === "remote"
        ? {
            baseUrl: String(values.baseUrl ?? "").trim(),
            model: String(values.model ?? "").trim(),
            voice: String(values.voice ?? "").trim(),
          }
        : undefined,
    ...(key ? { key } : {}),
  };
}

/**
 * « Modèles d’IA » : pour chaque capacité (recherche par le sens, transcription, voix, OCR…), où elle tourne. Au
 * choix : « Automatique » (le service IA fourni avec Alfred, sinon cet ordinateur), « Sur cet ordinateur », ou « Mon
 * propre service » (adresse, modèle, clé). L’état s’affiche d’abord tel qu’il était, puis se met à jour ; un service
 * qui ne répond pas ne bloque rien : seul « Tester » l’appelle.
 */
export function useAiProvidersSection(): SettingsSection {
  const [state, setState] = useLastKnown<AiProviders | undefined>("ia/fournisseurs", undefined);
  const [error, setError] = useState<string>();
  const openForm = useOpenForm();

  const load = useCallback(async () => {
    try {
      setState(await invoke<AiProviders>("ai.providers"));
      setError(undefined);
    } catch (failure) {
      setError(errorMessage(failure));
    }
  }, [setState]);

  useEffect(() => {
    void load();
    const stops = [
      onNativeEvent("ai:providers", () => void load()),
      onNativeEvent("semantic:changed", () => void load()),
      onNativeEvent("ocr:changed", () => void load()),
      onNativeEvent("decisions:changed", () => void load()),
      onCoreCatchUp(load),
    ];
    return () => {
      for (const stop of stops) stop?.();
    };
  }, [load]);

  const test = async (provider: AiProvider) => {
    try {
      const result = await invoke<TestResult>("ai.testProvider", { capability: provider.capability });
      notify({
        title: result.ok ? "Service joint" : "Le service ne répond pas comme attendu",
        description: result.message,
        tone: result.ok ? "success" : "error",
      });
    } catch (failure) {
      notify({ title: "Essai impossible", description: errorMessage(failure), tone: "error" });
    }
  };

  const edit = async (provider: AiProvider) => {
    await openForm({
      title: provider.label,
      description: "Le choix s’applique à toute l’application ; un module peut avoir le sien.",
      submitLabel: "Enregistrer",
      initialValues: {
        mode: provider.mode,
        baseUrl: provider.baseUrl,
        model: provider.model,
        key: "",
        voice: provider.voice,
      },
      fields: providerFields({
        serviceName: provider.service?.name ?? null,
        localAvailable: provider.local.available,
        hasKey: provider.hasKey,
        speech: provider.capability === "speech",
      }),
      onSubmit: async (values) => {
        const args = { capability: provider.capability, ...choiceArgs(values) };
        // Un service de l’utilisateur est essayé avant d’être enregistré : la modale reste ouverte s’il échoue.
        if (values.mode === "remote") {
          const result = await invoke<TestResult>("ai.testProvider", {
            capability: provider.capability,
            mode: "remote",
            baseUrl: args.remote?.baseUrl,
            model: args.remote?.model,
            key: args.key,
          });
          if (!result.ok) throw new Error(result.message);
        }
        const saved = await invoke<AiProvider>("ai.setProvider", args);
        setState((current) =>
          current
            ? {
                ...current,
                providers: current.providers.map((item) => (item.capability === saved.capability ? saved : item)),
              }
            : current,
        );
        notify({ title: `${provider.label} : choix enregistré`, tone: "success" });
      },
    });
  };

  const rows: Setting[] = (state?.providers ?? []).map((provider) => ({
    id: `ia-${provider.capability}`,
    type: "item",
    label: provider.label,
    description: describeProvider(provider),
    tags: [providerReady(provider) ? { label: "Prêt", tone: "success" } : { label: "À configurer", tone: "warning" }],
    actions: [
      { id: "edit", label: "Modifier…", onPress: () => void edit(provider) },
      ...(provider.effective !== "local" ? [{ id: "test", label: "Tester", onPress: () => void test(provider) }] : []),
    ],
  }));

  return {
    id: "ai",
    title: "Modèles d’IA",
    description: state?.service
      ? `Par défaut, ${state.service.name} (${state.service.host}) fait tourner les modèles qu’il propose, sans clé à saisir ; les autres tournent sur cet ordinateur. Chaque capacité peut aussi passer par votre propre service.`
      : "Chaque capacité tourne sur cet ordinateur, ou sur votre propre service compatible OpenAI (adresse, modèle, clé).",
    statusColumn: true,
    isLoading: !state && !error,
    settings: rows,
    content: error ? (
      <Alert announce tone="danger" title="Les modèles d’IA n’ont pas pu être lus">
        {error}
      </Alert>
    ) : undefined,
  };
}
