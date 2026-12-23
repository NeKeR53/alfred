/**
 * « Son agent », sur la page d’un module : le modèle qui répond, ce qu’il fait sans demander, combien il réfléchit, et
 * ses données secrètes ou non. Ce que le module impose porte un cadenas ; une liberté plus grande que celle de
 * l’utilisateur attend son accord.
 *
 * Chargement : les dernières valeurs connues, puis `settings.getMany`, `ai.secret` et `moduleAgent.status` en parallèle,
 * sans réseau ; la liste des modèles de chaque harnais arrive ensuite. Un échec se dit, il n’est pas pris pour « Comme
 * partout ».
 */
import { Cpu, EyeOff, Lock } from "lucide-react";
import { useEffect } from "react";
import { Alert, type Setting, type SettingSelectPart, type SettingsSection, Stack } from "socle-ui";
import { useT } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { listIcon } from "../../shell/icons";
import { notify } from "../../shell/notifications";
import { useShell } from "../../shell/store";
import { effortLabel } from "../agent/effort";
import type { Autonomy, Provider } from "../agent/harness/types";
import { useModuleAgentConsents, widens } from "../agent/moduleAgent";
import { useModuleModels } from "../agent/moduleModel";
import { modelSummary, moduleModelOf } from "../agent/pageModel";
import { type ModelChoice, usePreferences } from "../agent/panel/agentPreferences";
import { useAgentDefaults } from "../agentSettings/defaults";
import { modelPart, useHarnessCatalog } from "../agentSettings/modelChoice";
import { openSettings } from "../settings/open";
import { harnessSecret, setModuleSecret, useSecrets } from "./secret";
import { useSecretListing } from "./secretSettings";

const INHERIT = "inherit";

/** Une valeur choisie par le module : elle se lit, avec un cadenas. */
const locked = (id: string, label: string, value: string, reason: string): SettingSelectPart => ({
  id,
  label,
  value: "imposed",
  options: [{ id: "imposed", label: value }],
  onChange: () => undefined,
  lockedReason: reason,
});

export function useModuleAgentSection(module: string): SettingsSection {
  const t = useT();
  const a = t.modules.moduleAgent;
  const s = t.aiModels.secret.module;
  const { listing, error } = useSecretListing();
  const { defaults } = useAgentDefaults();
  const preferences = usePreferences();
  const harness = useHarnessCatalog();
  const summary = useShell((state) => state.snapshot?.modules.find((candidate) => candidate.id === module));
  const choice = useModuleModels((state) => state.values[module]) ?? null;
  const own = useModuleModels((state) => state.autonomies[module]) ?? null;
  const isRead = useModuleModels((state) => module in state.values);
  const failure = useModuleModels((state) => state.errors[module]);
  const consented = useModuleAgentConsents((state) => state.consented[module]);
  const imposed = summary?.agent;
  const wanted = imposed?.autonomy;
  const name = summary?.name || module;
  const failed = (title: string) => (reason: unknown) =>
    notify({ title, description: errorMessage(reason), tone: "error" });
  useEffect(() => useModuleModels.getState().refresh(module), [module]);
  // biome-ignore lint/correctness/useExhaustiveDependencies: une lecture par module et par autorisation demandée.
  useEffect(() => {
    if (wanted) void useModuleAgentConsents.getState().load(module).catch(failed(a.notRead));
  }, [module, wanted]);

  const entry = listing?.modules.find((item) => item.module === module);
  const isSecret = entry?.secret ?? false;
  const allow =
    isSecret && listing ? (one: ModelChoice) => harnessSecret(listing.models, one.provider, one.model) : undefined;

  /** « Opus 5.6 », ou le nom du harnais quand il garde son modèle par défaut. */
  const modelName = (one: ModelChoice) =>
    harness.catalog(one.provider).find((model) => model.id === one.model)?.name ?? modelSummary(one);
  const saveModel = (next: ModelChoice | null) => useModuleModels.getState().save(module, next);

  const general = moduleModelOf(defaults, preferences.pageModel, {});
  const forced: ModelChoice | null = imposed?.provider
    ? {
        provider: imposed.provider as Provider,
        ...(imposed.model ? { model: imposed.model } : {}),
        ...(imposed.effort ? { effort: imposed.effort } : {}),
      }
    : null;
  const used = forced ?? choice ?? general;
  const byModule = a.chosenBy(name);

  const model = (): SettingSelectPart => {
    if (forced) return locked("model", t.agentSettings.model.label, modelName(forced), byModule);
    const part = modelPart({
      t,
      value: choice,
      providers: harness.providers,
      catalog: harness.catalog,
      errorOf: harness.errorOf,
      shownModels: preferences.shownModels,
      inherit: modelName(general),
      onChange: saveModel,
      ...(allow ? { allow } : {}),
    });
    return choice ? part : { ...part, meta: a.asEverywhere };
  };

  // L’autorisation du module sert si elle ne dépasse pas celle de l’utilisateur, ou s’il l’a acceptée.
  const levels = t.agentSettings.rights;
  const rightName = (level: Autonomy) => (level === "workspace" ? a.workspace : levels[level]);
  const base = own ?? defaults.autonomy;
  const isWider = Boolean(wanted && widens(wanted, base));
  const isTaken = Boolean(wanted && (!isWider || consented === wanted));
  const rights = (): SettingSelectPart =>
    isTaken
      ? locked("agent-autonomy", a.autonomy, rightName(wanted as Autonomy), byModule)
      : {
          id: "agent-autonomy",
          label: a.autonomy,
          value: own ?? INHERIT,
          options: [
            { options: [{ id: INHERIT, label: rightName(defaults.autonomy), meta: a.asEverywhere }] },
            { options: (["strict", "ask", "auto"] as const).map((level) => ({ id: level, label: rightName(level) })) },
          ],
          onChange: (id) => useModuleModels.getState().saveAutonomy(module, id === INHERIT ? null : (id as Autonomy)),
          ...(own ? {} : { meta: a.asEverywhere }),
        };

  const efforts = choice?.model
    ? (harness.catalog(choice.provider).find((one) => one.id === choice.model)?.efforts ?? [])
    : [];
  const isUnread = Boolean(allow && !allow(used));
  const settings: Setting[] = [
    harness.installed?.length === 0
      ? {
          id: "agent-model",
          type: "action",
          label: a.nobody,
          action: {
            id: "choose",
            label: a.chooseWho,
            icon: listIcon(Cpu),
            onPress: () => openSettings("modeles"),
          },
        }
      : {
          id: "agent-model",
          type: "selects",
          label: s.agents,
          hideLabel: true,
          ...(isUnread ? { description: s.notSecret(modelName(used)) } : {}),
          selects: [model(), rights()],
          // Une échelle se dessine de trois à sept niveaux.
          ...(choice && !forced && efforts.length >= 3 && efforts.length <= 7
            ? {
                scale: {
                  label: t.agentSettings.effort.label,
                  value: choice.effort ?? null,
                  levels: efforts.map((effort) => ({ value: effort, label: effortLabel(effort) })),
                  onChange: (effort: string) => saveModel({ ...choice, effort }),
                },
              }
            : {}),
        },
    {
      id: "secret",
      type: "switch",
      label: s.secretData,
      icon: listIcon(entry?.declared ? Lock : EyeOff),
      value: isSecret,
      isDisabled: !entry || entry.declared,
      onChange: async (value) => {
        useSecrets.getState().apply(await setModuleSecret(module, value));
      },
    },
  ];
  const problem = error ?? failure;
  const isAsking = isWider && consented !== undefined && consented !== wanted;
  return {
    id: "module-ai",
    title: a.title,
    isLoading: (!listing && !error) || (!isRead && !failure),
    settings,
    ...(isWider && consented === wanted
      ? {
          actions: [
            {
              id: "revoke",
              label: a.revoke,
              onPress: () => useModuleAgentConsents.getState().revoke(module).catch(failed(a.notSaved)),
            },
          ],
        }
      : {}),
    ...(problem || isAsking
      ? {
          content: (
            <Stack gap={12}>
              {isAsking ? (
                <Alert
                  tone="warning"
                  action={{
                    label: a.accept,
                    onPress: () => void useModuleAgentConsents.getState().consent(module).catch(failed(a.notSaved)),
                  }}
                >
                  {a.asks(name, rightName(wanted as Autonomy))}
                </Alert>
              ) : null}
              {problem ? (
                <Alert tone="danger" title={s.readFailed}>
                  {problem}
                </Alert>
              ) : null}
            </Stack>
          ),
        }
      : {}),
  };
}
