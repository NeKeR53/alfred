/**
 * Politique de mise à jour des modules et des skills APM (`update_policy.rs`) : « Bloquée », « Manuelle » ou
 * « Automatique ». Chaque marketplace a la sienne, valeur par défaut de ses éléments ; un module ou un skill peut
 * avoir la sienne. Tout est réglé par espace. Sans réglage : Manuelle. Même en Automatique, une fonction ajoutée ou changée attend l’accord, et
 * un élément modifié sur place n’est jamais écrasé.
 *
 * Chemin de chargement : une lecture locale (`updatePolicy.get`), une fois quel que soit le nombre d’écrans, puis à
 * l’événement `updatePolicy:changed` ou à l’ouverture d’un autre espace ; la dernière valeur reste affichée. Un changement s’affiche tout de suite et
 * revient en arrière, avec un message, si le cœur refuse.
 */
import { create } from "zustand";
import { invoke, onNativeEvent } from "../../lib/native";
import { notify } from "../../shell/notifications";
import { errorMessage } from "../modules/api";

export type UpdatePolicy = "blocked" | "manual" | "auto";

export const POLICY_LABELS: Record<UpdatePolicy, string> = {
  blocked: "Bloquée",
  manual: "Manuelle",
  auto: "Automatique",
};

export const POLICY_HINTS: Record<UpdatePolicy, string> = {
  blocked: "Reste à sa version ; une version plus récente est seulement signalée.",
  manual: "Une mise à jour est signalée et s’applique à la main.",
  auto: "Appliquée dès qu’elle est trouvée, sauf si une fonction change : l’accord est alors demandé.",
};

export const POLICIES: UpdatePolicy[] = ["blocked", "manual", "auto"];

export interface UpdatePolicies {
  /** `modules:<id>` ou `skills:<nom>` → politique du marketplace. */
  marketplaces: Record<string, UpdatePolicy>;
  /** Politiques propres (un module figé vaut « blocked »). */
  modules: Record<string, UpdatePolicy>;
  skills: Record<string, UpdatePolicy>;
}

export type PolicyScope =
  | { scope: "marketplace"; kind: "modules" | "skills"; id: string }
  | { scope: "module"; id: string }
  | { scope: "skill"; id: string };

interface PolicyState {
  policies: UpdatePolicies | undefined;
  failure: string | undefined;
  load: () => Promise<void>;
  /** Change une politique ; `false` si le cœur refuse (déjà notifié, valeur d’avant remise). */
  set: (target: PolicyScope, policy: UpdatePolicy | null) => Promise<boolean>;
}

let request = 0;

export const usePolicies = create<PolicyState>((set, get) => ({
  policies: undefined,
  failure: undefined,
  load: async () => {
    const mine = ++request;
    try {
      const policies = await invoke<UpdatePolicies>("updatePolicy.get");
      if (mine === request) set({ policies, failure: undefined });
    } catch (error) {
      if (mine === request) set({ failure: errorMessage(error) });
    }
  },
  set: async (target, policy) => {
    const before = get().policies;
    if (before) set({ policies: withPolicy(before, target, policy) });
    const mine = ++request;
    try {
      const policies = await invoke<UpdatePolicies>("updatePolicy.set", { ...target, policy });
      if (mine === request) set({ policies, failure: undefined });
      return true;
    } catch (error) {
      if (mine === request && before) set({ policies: before });
      notify({ title: "Politique de mise à jour inchangée", description: errorMessage(error), tone: "error" });
      return false;
    }
  },
}));

function withPolicy(policies: UpdatePolicies, target: PolicyScope, policy: UpdatePolicy | null): UpdatePolicies {
  const change = (map: Record<string, UpdatePolicy>, key: string) => {
    const next = { ...map };
    if (policy) next[key] = policy;
    else delete next[key];
    return next;
  };
  if (target.scope === "marketplace")
    return { ...policies, marketplaces: change(policies.marketplaces, `${target.kind}:${target.id}`) };
  if (target.scope === "module") return { ...policies, modules: change(policies.modules, target.id) };
  return { ...policies, skills: change(policies.skills, target.id) };
}

/** Politique d’un marketplace : Manuelle sans réglage. */
export function marketplacePolicy(
  policies: UpdatePolicies | undefined,
  kind: "modules" | "skills",
  id: string | null | undefined,
): UpdatePolicy {
  return (id && policies?.marketplaces[`${kind}:${id}`]) || "manual";
}

/** Politique d’un élément : la sienne (`own`), sinon celle de son marketplace (`inherited`). */
export function elementPolicy(
  policies: UpdatePolicies | undefined,
  kind: "modules" | "skills",
  id: string,
  marketplace: string | null | undefined,
): { own: UpdatePolicy | undefined; inherited: UpdatePolicy; effective: UpdatePolicy } {
  const own = policies?.[kind][id];
  const inherited = marketplacePolicy(policies, kind, marketplace);
  return { own, inherited, effective: own ?? inherited };
}

/** Texte de la politique d’un élément, pour sa fiche. */
export function elementPolicyText(policy: ReturnType<typeof elementPolicy>): string {
  return policy.own
    ? POLICY_LABELS[policy.own]
    : `Comme le marketplace (${POLICY_LABELS[policy.inherited].toLowerCase()})`;
}

let users = 0;
let stop: (() => void) | undefined;

/** Lit les politiques (une fois, quel que soit le nombre d’écrans) et les relit à chaque changement. */
export function startPolicies(): () => void {
  users += 1;
  if (users === 1) {
    const reload = () => void usePolicies.getState().load();
    const unlisten = [onNativeEvent("updatePolicy:changed", reload), onNativeEvent("space:switched", reload)];
    reload();
    stop = () => {
      for (const off of unlisten) off();
    };
  }
  return () => {
    users -= 1;
    if (users === 0) {
      stop?.();
      stop = undefined;
    }
  };
}
