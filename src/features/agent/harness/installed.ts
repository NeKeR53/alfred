/**
 * Harnais installés sur ce poste (Claude Code, Codex, OpenCode), vérifiés une fois au démarrage d’Alfred puis à la
 * demande (Réglages → Agent). Un harnais absent n’est proposé nulle part ; sans aucun harnais, l’entrée Agent du
 * menu disparaît.
 */
import { useMemo } from "react";
import { create } from "zustand";
import { errorMessage } from "../../../lib/errors";
import { type ProbeResult, probe } from "./native";
import type { Provider } from "./types";

export const ALL_PROVIDERS: readonly Provider[] = ["claude", "codex", "opencode"];

export type Probe =
  /** `known` : le résultat d’avant, gardé pendant une nouvelle vérification. */
  { status: "loading"; known?: Probe } | { status: "ready"; value: ProbeResult } | { status: "error"; message: string };

interface HarnessesState {
  probes: Partial<Record<Provider, Probe>>;
}

/**
 * Harnais trouvés au lancement précédent, sur ce poste : l’Agent et ses conversations s’affichent avec eux, sans
 * attendre que chaque CLI ait répondu ; la vérification du lancement les remplace.
 */
const REMEMBERED_KEY = "alfred.agents.installed";

function rememberedProviders(): Provider[] {
  try {
    const value: unknown = JSON.parse(localStorage.getItem(REMEMBERED_KEY) ?? "[]");
    return Array.isArray(value) ? ALL_PROVIDERS.filter((provider) => value.includes(provider)) : [];
  } catch {
    // Stockage indisponible : comme au premier lancement, la vérification décide.
    return [];
  }
}

function rememberProviders(probes: Partial<Record<Provider, Probe>>) {
  const before = rememberedProviders();
  const next = ALL_PROVIDERS.filter((provider) => {
    const state = probes[provider];
    return state?.status === "ready" ? state.value.installed : before.includes(provider);
  });
  try {
    localStorage.setItem(REMEMBERED_KEY, JSON.stringify(next));
  } catch {
    // Sans stockage, le prochain lancement vérifie d’abord.
  }
}

export const useHarnesses = create<HarnessesState>(() => ({ probes: {} }));

/** Vérifie chaque harnais ; l’état de chacun s’affiche dès qu’il est connu. */
export function checkHarnesses(): Promise<void> {
  return Promise.all(
    ALL_PROVIDERS.map(async (provider) => {
      const known = useHarnesses.getState().probes[provider];
      useHarnesses.setState((state) => ({ probes: { ...state.probes, [provider]: { status: "loading", known } } }));
      let result: Probe;
      try {
        result = { status: "ready", value: await probe(provider) };
      } catch (error) {
        result = { status: "error", message: errorMessage(error) };
      }
      useHarnesses.setState((state) => ({ probes: { ...state.probes, [provider]: result } }));
      rememberProviders(useHarnesses.getState().probes);
    }),
  ).then(() => undefined);
}

/**
 * Harnais à proposer : ceux qui sont installés. Un harnais dont l’état n’a pas pu être vérifié reste proposé (mieux
 * vaut un échec explicite au lancement qu’un harnais caché à tort). `null` tant qu’un harnais n’a jamais été vérifié.
 */
export function installedOf(probes: Partial<Record<Provider, Probe>>): Provider[] | null {
  const known = ALL_PROVIDERS.every((provider) => {
    const state = probes[provider];
    return state && state.status !== "loading";
  });
  if (!known) {
    // Pendant une vérification, on garde ce qu’on savait déjà : de cette session, sinon du lancement précédent.
    const remembered = rememberedProviders();
    const previous = ALL_PROVIDERS.filter((provider) => {
      const state = probes[provider];
      const known = state?.status === "loading" ? state.known : state;
      if (known?.status === "ready") return known.value.installed;
      return known?.status === "error" || remembered.includes(provider);
    });
    return previous.length > 0 ? previous : null;
  }
  return ALL_PROVIDERS.filter((provider) => {
    const state = probes[provider];
    return state?.status === "error" || (state?.status === "ready" && state.value.installed);
  });
}

/** Harnais installés, ou `null` tant que la première vérification n’est pas finie. */
export function useInstalledProviders(): Provider[] | null {
  const probes = useHarnesses((state) => state.probes);
  return useMemo(() => installedOf(probes), [probes]);
}

/** Harnais à utiliser pour une nouvelle conversation : celui demandé s’il est installé, sinon le premier installé. */
export function usableProvider(wanted: Provider): Provider {
  const installed = installedOf(useHarnesses.getState().probes);
  if (!installed || installed.length === 0 || installed.includes(wanted)) return wanted;
  return installed[0];
}
