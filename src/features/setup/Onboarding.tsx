/**
 * Onboarding d’un module : un panneau à part, au-dessus de l’app, hors des Réglages. Il s’ouvre de lui-même à la fin
 * de l’installation d’un module, ou quand l’utilisateur le lance (bouton « Lancer la configuration » d’un module, sa
 * fiche, la page d’attente d’une page, l’agent). Étapes, chacune seulement si le module en a besoin : skills requis,
 * comptes, autres réglages, pages, puis le récapitulatif avec « Ouvrir <module> ».
 *
 * Fermé ou annulé, le module reste installé : le relancer reprend à la première étape incomplète.
 */

import { useEffect } from "react";
import { useT } from "../../i18n";
import { useShell } from "../../shell/store";
import { useClients } from "../clients/api";
import { coreEvents } from "./core";
import { InstallPanel } from "./install";
import { closeOnboarding, type OnboardingStart, openOnboarding, useOnboarding } from "./onboardingStore";
import { SetupFlow } from "./SetupFlow";
import { useModuleSetup } from "./useModuleSetup";

/** Panneaux de l’installation et de l’onboarding, montés une fois dans l’app ; rien tant qu’ils sont fermés. */
export function OnboardingHost() {
  // L’agent ouvre l’onboarding d’un module quand il ne reste que ce que l’utilisateur seul peut faire.
  useEffect(
    () =>
      coreEvents.onboardingOpen((payload) => {
        const module = (payload as { module?: unknown } | null)?.module;
        if (typeof module === "string" && module) openOnboarding(module, "first");
      }),
    [],
  );
  const module = useOnboarding((state) => state.module);
  const start = useOnboarding((state) => state.start);
  const step = useOnboarding((state) => state.step);
  return (
    <>
      <InstallPanel />
      {module ? (
        <OnboardingPanel key={`${module}:${start}:${step ?? ""}`} module={module} start={start} step={step} />
      ) : null}
    </>
  );
}

function OnboardingPanel({ module, start, step }: { module: string; start: OnboardingStart; step?: string }) {
  const modules = useShell((state) => state.snapshot?.modules) ?? [];
  const snapshot = useShell((state) => state.snapshot);
  const services = useClients();
  const setups = useModuleSetup({ listen: false });
  const t = useT().setup;
  const reload = setups.load;
  // Relu avec les comptes et l’espace de travail : ce sont eux qui font avancer la configuration.
  useEffect(() => {
    if (services.overview || snapshot) void reload();
  }, [services.overview, snapshot, reload]);
  const name = modules.find((candidate) => candidate.id === module)?.name ?? module;

  return (
    <SetupFlow
      title={t.configure(name)}
      setup={setups.of(module)}
      modules={modules}
      services={services}
      start={start}
      step={step}
      onClose={closeOnboarding}
      onSetupChanged={() => void reload()}
      onOpenSection={(id) => {
        closeOnboarding();
        useShell.getState().setView({ kind: "section", id });
      }}
    />
  );
}
