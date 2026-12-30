/**
 * « L’IA qu’il utilise », sur la page d’un module : pour chaque travail (transcrire, chercher par le sens…), où il se
 * fait pour ce module. « Comme partout » suit Réglages › Modèles, « Conseillé » ce que propose le module.
 *
 * Chargement : la dernière valeur connue d’abord ; `ai.moduleProviders` et `ai.localModels` se lisent ensemble, sur ce
 * poste. Aucun appel en ligne avant un geste. La clé d’un service ne passe que dans la fenêtre qui la demande.
 */
import { Cloud, Laptop, Settings2, Sparkles } from "lucide-react";
import { useEffect, useState } from "react";
import { Alert, type PlaceSetting, type SettingPlaceDetail, type SettingsSection, useOpenForm } from "socle-ui";
import { useT } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { onNativeEvent } from "../../lib/native";
import { onCoreCatchUp } from "../../shell/coreLag";
import { listIcon } from "../../shell/icons";
import { useLastKnown } from "../../shell/lastKnown";
import { notify } from "../../shell/notifications";
import type { AiSetupStep } from "../setup/api";
import { configureModule } from "./configure";
import {
  AI_EVENTS,
  type LocalModels,
  type ModuleProviders,
  readLocalModels,
  readModuleProviders,
  setModuleProvider,
} from "./core";
import { workIcon } from "./workIcons";

/** La place choisie pour ce module : la sienne, sinon celle de partout (ou celle que conseille le module). */
const placeOf = ({ choice }: AiSetupStep) =>
  choice.mode === "local" ? "here" : choice.mode === "remote" || choice.mode === "publisher" ? "online" : "auto";

export function useModuleFeaturesSection(module: string): SettingsSection {
  const [locals, setLocals] = useLastKnown<LocalModels[] | undefined>("ia/modeles-locaux", undefined);
  const [modules, setModules] = useLastKnown<ModuleProviders["modules"] | undefined>("ia/modules", undefined);
  const [errors, setErrors] = useState<{ modules?: string; locals?: string }>({});
  /** La place demandée, tant que le geste n’est pas fini : y renoncer remontre la vraie. */
  const [moving, setMoving] = useState<{ capability: string; place: string }>();
  const openForm = useOpenForm();
  const t = useT();
  const m = t.aiModels;

  const load = async () => {
    const read = async <T,>(name: "modules" | "locals", ask: () => Promise<T>, keep: (value: T) => void) => {
      let message: string | undefined;
      try {
        keep(await ask());
      } catch (failure) {
        message = errorMessage(failure);
      }
      setErrors((current) => ({ ...current, [name]: message }));
    };
    await Promise.all([read("modules", readModuleProviders, setModules), read("locals", readLocalModels, setLocals)]);
  };
  // biome-ignore lint/correctness/useExhaustiveDependencies: lu une fois à l’ouverture ; le cœur annonce la suite.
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
  }, []);

  const own = modules?.find((candidate) => candidate.module === module);
  const run = (work: () => Promise<unknown>) =>
    work()
      .catch((failure) => notify({ title: m.moduleNotSaved, description: errorMessage(failure), tone: "error" }))
      .then(load);
  const configure = (step: AiSetupStep) =>
    configureModule(
      openForm,
      step,
      own?.name ?? module,
      locals?.find((local) => local.capability === step.capability),
    );
  const move = (step: AiSetupStep, place: string) => {
    const { baseUrl, model } = step.choice;
    if (place === "online" && !(baseUrl && model)) return configure(step);
    return setModuleProvider({
      module,
      capability: step.capability,
      ...(place === "auto"
        ? { mode: "auto" }
        : place === "here"
          ? { mode: "local" }
          : { mode: "remote", remote: { baseUrl, model } }),
    });
  };

  const detailOf = (step: AiSetupStep): SettingPlaceDetail => {
    const open = () => void run(() => configure(step));
    if (step.state !== "ready" || !step.model)
      return {
        type: "action",
        action: {
          id: "configure",
          label: step.state === "ready" ? m.moduleOther : m.moduleFinish,
          icon: listIcon(Settings2),
          onPress: open,
        },
      };
    return {
      type: "menu",
      menu: {
        id: "model",
        label: m.place.model,
        value: step.model,
        options: [{ id: step.model, label: step.model, ...(step.host ? { meta: step.host } : {}) }],
        onChange: () => undefined,
        footerAction: { label: m.moduleOther, onPress: open },
      },
    };
  };

  return {
    id: "modules",
    title: m.moduleFeaturesTitle,
    isLoading: !modules && !errors.modules,
    settings: (own?.steps ?? []).map(
      (step): PlaceSetting => ({
        id: `module-${module}-${step.capability}`,
        type: "place",
        label: step.label,
        icon: workIcon(step.capability),
        ...(step.state === "ready"
          ? {}
          : { description: step.via === "secret" ? m.step.secretNone : step.optional ? m.tags.optional : undefined }),
        value: moving?.capability === step.capability ? moving.place : placeOf(step),
        places: [
          {
            id: "auto",
            label: step.recommended && step.choice.mode !== "capability" ? m.moduleAdvised : m.moduleEverywhere,
            icon: listIcon(Sparkles),
          },
          ...(step.localReady || step.localInstallable || placeOf(step) === "here"
            ? [{ id: "here", label: m.place.here, icon: listIcon(Laptop) }]
            : []),
          { id: "online", label: m.place.online, icon: listIcon(Cloud) },
        ],
        onChange: (place) => {
          setMoving({ capability: step.capability, place });
          void run(() => move(step, place)).finally(() => setMoving(undefined));
        },
        detail: detailOf(step),
      }),
    ),
    ...(errors.modules || errors.locals
      ? {
          content: (
            <Alert tone="danger" title={errors.modules ? m.modulesReadFailed : m.localStateFailed}>
              {errors.modules ?? errors.locals}
            </Alert>
          ),
        }
      : {}),
  };
}
