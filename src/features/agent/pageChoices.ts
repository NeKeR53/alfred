/**
 * Choix du modèle gardé pour chaque page agent : celui que l’utilisateur a fait dans la saisie vaut pour les
 * conversations suivantes de cette page. Un réglage par page et par espace, sur ce poste.
 */
import { useEffect } from "react";
import { create } from "zustand";
import { messages } from "../../i18n";
import { invoke } from "../../lib/native";
import { notify } from "../../shell/notifications";
import { useShell } from "../../shell/store";
import { ALL_PROVIDERS } from "./harness/installed";
import type { ModelChoice } from "./panel/agentPreferences";

/** `undefined` : pas encore lu ; `null` : pas de choix. */
export const usePageChoices = create<{ values: Record<string, ModelChoice | null | undefined> }>(() => ({
  values: {},
}));

export function pageChoiceKey(reference: string, space = useShell.getState().snapshot?.path ?? ""): string {
  return `agents.pageChoice:${space}:${reference}`;
}

function validChoice(value: unknown): ModelChoice | null {
  if (!value || typeof value !== "object") return null;
  const { provider, model, effort } = value as Record<string, unknown>;
  const known = ALL_PROVIDERS.find((candidate) => candidate === provider);
  if (!known) return null;
  return {
    provider: known,
    ...(typeof model === "string" && model ? { model } : {}),
    ...(typeof effort === "string" && effort ? { effort } : {}),
  };
}

const set = (key: string, choice: ModelChoice | null) =>
  usePageChoices.setState((state) => ({ values: { ...state.values, [key]: choice } }));

/** Garde le choix tout de suite ; un échec d’enregistrement se dit, le choix reste pour cette session. */
export function rememberPageChoice(reference: string, choice: ModelChoice): void {
  const key = pageChoiceKey(reference);
  set(key, choice);
  void invoke("settings.set", { key, value: choice }).catch((error) =>
    notify({
      title: messages().agent.pageChoice.notSaved,
      description: error instanceof Error ? error.message : String(error),
      tone: "error",
    }),
  );
}

/** Lit le choix gardé de la page, une fois ; un choix fait entre-temps l’emporte. Illisible, il n’en impose aucun. */
export async function loadPageChoice(reference: string): Promise<ModelChoice | null> {
  const key = pageChoiceKey(reference);
  const known = usePageChoices.getState().values[key];
  if (known !== undefined) return known;
  try {
    const saved = validChoice(await invoke<unknown>("settings.get", { key }));
    if (usePageChoices.getState().values[key] === undefined) set(key, saved);
  } catch (error) {
    notify({
      title: messages().agent.pageChoice.notRead,
      description: error instanceof Error ? error.message : String(error),
      tone: "error",
    });
  }
  return usePageChoices.getState().values[key] ?? null;
}

/** Choix gardé de la page : `undefined` tant qu’il n’est pas lu. Un choix fait entre-temps l’emporte sur la lecture. */
export function usePageChoice(reference: string): ModelChoice | null | undefined {
  const space = useShell((state) => state.snapshot?.path);
  const key = pageChoiceKey(reference, space);
  const value = usePageChoices((state) => state.values[key]);
  useEffect(() => {
    if (usePageChoices.getState().values[key] !== undefined) return;
    let active = true;
    const settle = (choice: ModelChoice | null) => {
      if (active && usePageChoices.getState().values[key] === undefined) set(key, choice);
    };
    invoke<unknown>("settings.get", { key }).then(
      (saved) => settle(validChoice(saved)),
      (error) => {
        // Illisible, le choix n’est pas « absent » : la page le dit et prend celui du module, sans rien écraser.
        if (!active) return;
        settle(null);
        notify({
          title: messages().agent.pageChoice.notRead,
          description: error instanceof Error ? error.message : String(error),
          tone: "error",
        });
      },
    );
    return () => {
      active = false;
    };
  }, [key]);
  return value;
}
