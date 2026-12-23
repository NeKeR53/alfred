/**
 * Les fonctionnalités d’IA d’un module (transcription, recherche par le sens…), sur sa page des Réglages : ce qui les fait
 * tourner, pourquoi, et de quoi le changer. `ai.moduleProviders` et `ai.localModels` se lisent ensemble ; la dernière
 * valeur connue s’affiche d’abord.
 */
import { useCallback, useEffect, useState } from "react";
import { Alert, type Setting, type SettingsSection, useOpenForm } from "socle-ui";
import { messages, useT } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { onNativeEvent } from "../../lib/native";
import { onCoreCatchUp } from "../../shell/coreLag";
import { useLastKnown } from "../../shell/lastKnown";
import { notify } from "../../shell/notifications";
import type { AiSetupStep } from "../setup/api";
import {
  AI_EVENTS,
  type LocalModels,
  type ModuleProviders,
  readLocalModels,
  readModuleProviders,
  testProvider,
} from "./api";
import { configureModule, describeRecommended } from "./configure";

/** Pourquoi un module utilise ce qu’il utilise. */
function describeStep(step: AiSetupStep): string {
  const t = messages().aiModels.step;
  const what =
    step.provider === "local"
      ? step.model
        ? t.localModel(step.model)
        : t.local
      : step.provider
        ? t.modelAt(String(step.model), String(step.host))
        : step.via === "secret"
          ? t.secretNone
          : t.nothing;
  const why: Record<AiSetupStep["via"], string> = t.why;
  const reason = why[step.via] ? ` · ${why[step.via]}` : "";
  const proposed = describeRecommended(step);
  const note = proposed && step.via !== "recommended" ? t.proposes(proposed) : "";
  const secret = step.secret && step.provider ? t.secretOnly : "";
  return `${what}${reason}.${note}${secret}`;
}

export function useModuleFeaturesSection(module: string): SettingsSection {
  const [locals, setLocals] = useLastKnown<LocalModels[] | undefined>("ia/modeles-locaux", undefined);
  const [modules, setModules] = useLastKnown<ModuleProviders["modules"] | undefined>("ia/modules", undefined);
  const [error, setError] = useState<string>();
  const [localsError, setLocalsError] = useState<string>();
  const openForm = useOpenForm();
  const m = useT().aiModels;

  const load = useCallback(async () => {
    // Les modèles d’ici ne servent qu’à la modale : leur panne se dit, sans cacher les lignes.
    void readLocalModels().then(
      (known) => {
        setLocals(known);
        setLocalsError(undefined);
      },
      (failure) => setLocalsError(errorMessage(failure)),
    );
    try {
      setModules(await readModuleProviders());
      setError(undefined);
    } catch (failure) {
      setError(errorMessage(failure));
    }
  }, [setLocals, setModules]);

  useEffect(() => {
    void load();
    const stops = [
      ...AI_EVENTS.map((event) => onNativeEvent(event, () => void load())),
      // L’avancement d’un téléchargement ne change rien ici ; sa fin, si.
      onNativeEvent("ai:local", (payload) => {
        if (!(payload as { downloading?: unknown } | null)?.downloading) void load();
      }),
      onCoreCatchUp(load),
    ];
    return () => {
      for (const stop of stops) stop?.();
    };
  }, [load]);

  /** Une action des modales : l’échec se dit en message, puis tout se relit. */
  const run = (work: () => Promise<unknown>, failure: string) => {
    void work()
      .catch((refusal) => notify({ title: failure, description: errorMessage(refusal), tone: "error" }))
      .finally(load);
  };

  const test = (step: AiSetupStep) =>
    run(async () => {
      const result = await testProvider({ capability: step.capability, module: step.module });
      notify({
        title: result.ok ? m.testOk : m.testUnexpected,
        description: result.message,
        tone: result.ok ? "success" : "error",
      });
    }, m.testFailed);

  const own = modules?.find((candidate) => candidate.module === module);
  return {
    id: "modules",
    title: m.moduleFeaturesTitle,
    statusColumn: true,
    isLoading: !modules && !error,
    settings: (own?.steps ?? []).map(
      (step): Setting => ({
        id: `module-${module}-${step.capability}`,
        type: "item",
        label: step.label,
        description: describeStep(step),
        tags: [
          step.state === "ready"
            ? { label: m.tags.ready, tone: "success" }
            : { label: step.optional ? m.tags.optional : m.tags.toConfigure, tone: "warning" },
        ],
        actions: [
          {
            id: "configure",
            label: m.configureAction,
            onPress: () =>
              run(
                () =>
                  configureModule(
                    openForm,
                    step,
                    own?.name ?? module,
                    locals?.find((local) => local.capability === step.capability),
                  ),
                m.moduleNotSaved,
              ),
          },
          ...(step.provider && step.provider !== "local"
            ? [{ id: "test", label: m.test, onPress: () => test(step) }]
            : []),
        ],
      }),
    ),
    emptyMessage: m.moduleFeaturesEmpty,
    content:
      error || localsError ? (
        <Alert tone="danger" title={error ? m.modulesReadFailed : m.localStateFailed}>
          {error ?? localsError}
        </Alert>
      ) : undefined,
  };
}
