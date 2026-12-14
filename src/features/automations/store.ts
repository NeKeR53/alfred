/**
 * Store des automatisations : celles de l’espace, les planifications et les webhooks des modules, lus ensemble et
 * rendus dans un seul modèle (`model.ts`). Seul ce store lit ces commandes et écoute leurs événements ; le cœur
 * émet `automations:changed` ou `schedules:changed` au début et à la fin de chaque passage, `webhooks:changed` à
 * chaque appel reçu. Les actions (`model.ts`) ne relisent pas : elles attendent ces événements.
 */
import { useMemo } from "react";
import { type AlfredMessages, messages, useT } from "../../i18n";
import { invoke } from "../../lib/native";
import { createDomainStore, useRetain } from "../../shell/domainStore";
import { type RecentRuns, runsStore } from "../journal/store";
import type { ScheduleItem } from "../schedules/api";
import type { WebhookItem } from "../webhooks/api";
import type { AutomationsList } from "./api";
import { type Automation, fromSchedule, fromSpace, fromWebhook } from "./model";

export interface AutomationsData extends AutomationsList {
  schedules: ScheduleItem[];
  webhooks: WebhookItem[];
}

export const automationsStore = createDomainStore<AutomationsData>({
  name: "automatisations",
  read: async () => {
    const [space, schedules, webhooks] = await Promise.all([
      invoke<AutomationsList>("automations.list"),
      invoke<ScheduleItem[]>("schedules.list"),
      invoke<WebhookItem[]>("webhooks.list"),
    ]);
    // Une réponse partielle (cœur plus ancien, test) ne casse pas la page : ce qui manque est vide.
    return {
      ...space,
      automations: space?.automations ?? [],
      functions: space?.functions ?? [],
      baseUrl: space?.baseUrl ?? null,
      schedules: schedules ?? [],
      webhooks: webhooks ?? [],
    };
  },
  events: ["automations:changed", "schedules:changed", "webhooks:changed", "space:changed"],
});

/** Toutes les automatisations, dans un seul modèle : celles de l’espace, puis celles des modules. */
/** `t` : les libellés de la langue en cours ; un composant passe ceux de `useT()` pour suivre un changement de langue. */
export function unify(
  data: AutomationsData,
  runs: RecentRuns | undefined,
  t: AlfredMessages["automations"] = messages().automations,
): Automation[] {
  return [
    ...data.automations.map((item) => fromSpace(item)),
    ...data.schedules.map((item) => fromSchedule(item, t)),
    ...data.webhooks.map((hook) => {
      const last = runs?.[`webhook:${hook.module}/${hook.id}`]?.at(-1);
      return fromWebhook(hook, last, t);
    }),
  ];
}

/** Les automatisations (d’un module, si donné) ; `undefined` avant la première lecture. */
export function useAutomations(module?: string): {
  automations: Automation[] | undefined;
  data: AutomationsData | undefined;
  error: string | undefined;
} {
  useRetain(automationsStore, runsStore);
  const data = automationsStore.useStore((state) => state.data);
  const error = automationsStore.useStore((state) => state.error);
  const runs = runsStore.useStore((state) => state.data);
  // Les libellés en clair (déclencheur, action, problème) suivent la langue : un changement de langue les recalcule.
  const labels = useT().automations;
  const automations = useMemo(() => {
    if (!data) return undefined;
    const all = unify(data, runs, labels);
    return module ? all.filter((automation) => automation.module === module) : all;
  }, [data, runs, module, labels]);
  return { automations, data, error };
}
