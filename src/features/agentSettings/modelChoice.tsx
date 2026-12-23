/**
 * Choix d’un modèle de harnais, partagé par Réglages › Modèles, la page d’un module et Création : le catalogue des
 * harnais installés, puis une ligne `selects` (modèle, raisonnement). Chaque harnais s’affiche dès qu’il a répondu ; un
 * catalogue illisible le dit dans sa section du menu et garde les modèles connus.
 */
import { useCallback, useEffect, useState } from "react";
import type { Setting, SettingMenuSection, SettingSelectPart } from "socle-ui";
import { type AlfredMessages, messages, useT } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { useShell } from "../../shell/store";
import { effortLabel } from "../agent/effort";
import {
  ALL_PROVIDERS,
  type HarnessModel,
  knownModels,
  listModels,
  PROVIDER_LABEL,
  type Provider,
  useInstalledProviders,
} from "../agent/harness";
import {
  type ModelChoice,
  modelOptionLabel,
  type ShownModels,
  shownModelsOf,
  usePreferences,
} from "../agent/panel/agentPreferences";

type Loadable<T> = { status: "loading" } | { status: "ready"; value: T } | { status: "error"; message: string };

/** Clé d’un modèle dans un menu : le harnais, puis le modèle (vide : son modèle par défaut). */
const keyOf = (provider: Provider, model?: string) => `${provider}|${model ?? ""}`;

function parseKey(key: string): { provider: Provider; model?: string } {
  const [provider, model] = key.split("|") as [Provider, string];
  return { provider, model: model || undefined };
}

/** « Comme les conversations » dans le menu du nommage et des pages. */
const SAME = "__comme";
/** « Effort par défaut » dans le menu de l’effort. */
const DEFAULT_EFFORT = "__defaut";

/** Un choix de modèle avec l’effort gardé s’il existe pour le nouveau modèle (D-450). */
function withEffort(next: { provider: Provider; model?: string }, effort: string | undefined, models: HarnessModel[]) {
  const levels = next.model ? (models.find((model) => model.id === next.model)?.efforts ?? []) : [];
  return {
    provider: next.provider,
    ...(next.model ? { model: next.model } : {}),
    ...(effort && levels.includes(effort) ? { effort } : {}),
  } satisfies ModelChoice;
}

/**
 * Partie « modèle » d’une ligne `selects` (D-452) : une section par harnais, « Modèle par défaut » puis ses modèles
 * affichés ; le harnais se déduit du modèle. Une liste en erreur le dit dans sa section. `inherit` ajoute en tête
 * « Comme les conversations ».
 */
export function modelPart({
  t,
  value,
  providers,
  catalog,
  errorOf,
  shownModels,
  inherit,
  onChange,
  footerAction,
  allow,
}: {
  t: AlfredMessages;
  value: ModelChoice | null;
  providers: readonly Provider[];
  catalog: (provider: Provider) => HarnessModel[];
  errorOf: (provider: Provider) => string | undefined;
  shownModels: ShownModels;
  inherit?: string;
  onChange: (next: ModelChoice | null) => unknown;
  footerAction?: SettingSelectPart["footerAction"];
  /** Module secret : un modèle qui n’est pas secret reste visible, inactif, avec sa raison. */
  allow?: (choice: ModelChoice) => boolean;
}): SettingSelectPart {
  const refused = (provider: Provider, model?: string) =>
    allow && !allow({ provider, ...(model ? { model } : {}) })
      ? { isDisabled: true, disabledReason: t.agentSettings.model.notSecret }
      : {};
  // Un harnais choisi puis désinstallé reste affiché : le réglage n’est pas perdu en silence.
  const listed = value && !providers.includes(value.provider) ? [...providers, value.provider] : providers;
  const sections: SettingMenuSection[] = listed.map((provider) => {
    const selected = value?.provider === provider ? value.model : undefined;
    const shown = shownModelsOf(catalog(provider), shownModels[provider], selected);
    const error = errorOf(provider);
    return {
      title: providers.includes(provider)
        ? PROVIDER_LABEL[provider]
        : t.agentSettings.model.notInstalled(PROVIDER_LABEL[provider]),
      options: [
        { id: keyOf(provider), label: t.agentSettings.model.default, ...refused(provider) },
        // Un modèle choisi absent de la liste (renommé, liste en erreur) reste coché.
        ...(selected && !shown.some((model) => model.id === selected)
          ? [{ id: keyOf(provider, selected), label: selected, ...refused(provider, selected) }]
          : []),
        ...shown.map((model) => ({
          id: keyOf(provider, model.id),
          label: modelOptionLabel(model),
          ...refused(provider, model.id),
        })),
        ...(error ? [{ id: `${provider}#erreur`, label: t.agentSettings.model.list, disabledReason: error }] : []),
      ],
    };
  });
  return {
    id: "model",
    label: t.agentSettings.model.label,
    value: value ? keyOf(value.provider, value.model) : SAME,
    options: inherit ? [{ options: [{ id: SAME, label: inherit }] }, ...sections] : sections,
    ...(footerAction ? { footerAction } : {}),
    onChange: (key) => {
      if (key === SAME) return onChange(null);
      const next = parseKey(key);
      return onChange(withEffort(next, value?.effort, catalog(next.provider)));
    },
  };
}

/** Partie « effort » : « Effort par défaut », puis les seuls niveaux du modèle ; sans niveau, la pastille disparaît. */
export function effortPart(
  t: AlfredMessages,
  value: ModelChoice | null,
  catalog: (provider: Provider) => HarnessModel[],
  onChange: (next: ModelChoice) => unknown,
): SettingSelectPart {
  const efforts = value?.model
    ? (catalog(value.provider).find((model) => model.id === value.model)?.efforts ?? [])
    : [];
  return {
    id: "effort",
    label: t.agentSettings.effort.label,
    value: value?.effort ?? DEFAULT_EFFORT,
    options:
      value && efforts.length
        ? [
            { id: DEFAULT_EFFORT, label: t.agentSettings.effort.default },
            ...efforts.map((effort) => ({ id: effort, label: effortLabel(effort) })),
          ]
        : [],
    onChange: (effort) => {
      if (!value) return;
      const { effort: _previous, ...rest } = value;
      return onChange(effort === DEFAULT_EFFORT ? rest : { ...rest, effort });
    },
  };
}

/**
 * Modèles des harnais installés, lus pour un écran : une liste par harnais, relue à la demande. Les harnais sont
 * vérifiés au démarrage d’Alfred ; tant que la première vérification n’est pas finie, tous sont proposés.
 */
export function useHarnessCatalog() {
  const cwd = useShell((state) => state.snapshot?.path ?? state.info?.home ?? "");
  const installed = useInstalledProviders();
  const [models, setModels] = useState<Partial<Record<Provider, Loadable<HarnessModel[]>>>>({});
  const loadModels = useCallback(
    (provider: Provider) => {
      // Une relecture garde la liste affichée jusqu’à la nouvelle.
      setModels((current) =>
        current[provider]?.status === "ready" ? current : { ...current, [provider]: { status: "loading" } },
      );
      listModels(provider, cwd).then(
        (value) => setModels((current) => ({ ...current, [provider]: { status: "ready", value } })),
        (error) =>
          setModels((current) => ({ ...current, [provider]: { status: "error", message: errorMessage(error) } })),
      );
    },
    [cwd],
  );
  const installedKey = (installed ?? []).join(",");
  // biome-ignore lint/correctness/useExhaustiveDependencies: `installedKey` résume la liste des harnais installés.
  useEffect(() => {
    for (const provider of installed ?? []) loadModels(provider);
  }, [loadModels, installedKey]);
  const catalog = (provider: Provider) => {
    const loaded = models[provider];
    // Pendant la lecture et après un échec : les modèles déjà connus.
    return loaded?.status === "ready" ? loaded.value : installed?.includes(provider) ? knownModels(provider) : [];
  };
  const errorOf = (provider: Provider) => {
    const loaded = models[provider];
    return loaded?.status === "error" ? messages().agentSettings.model.listUnavailable(loaded.message) : undefined;
  };
  return { installed, providers: installed ?? ALL_PROVIDERS, loadModels, catalog, errorOf };
}

/** Ligne `selects` d’un choix de modèle : harnais et modèle, puis effort. */
export type ChoiceRow = (
  id: string,
  label: string,
  description: string | undefined,
  value: ModelChoice | null,
  onChange: (next: ModelChoice | null) => unknown,
  inherit?: string,
  allow?: (choice: ModelChoice) => boolean,
) => Setting;

export function choiceRowOf(
  t: AlfredMessages,
  harness: ReturnType<typeof useHarnessCatalog>,
  shownModels: ShownModels,
): ChoiceRow {
  return (id, label, description, value, onChange, inherit, allow) => ({
    id,
    type: "selects",
    label,
    description,
    selects: [
      modelPart({
        t,
        value,
        providers: harness.providers,
        catalog: harness.catalog,
        errorOf: harness.errorOf,
        shownModels,
        inherit,
        onChange,
        allow,
      }),
      effortPart(t, value, harness.catalog, onChange),
    ],
  });
}

/** Le choix de modèle des réglages des agents, pour un autre écran (les réglages d’un module). */
export function useAgentChoiceRow(): ChoiceRow {
  const harness = useHarnessCatalog();
  const preferences = usePreferences();
  const t = useT();
  return choiceRowOf(t, harness, preferences.shownModels);
}
