/**
 * Agent d’un module lancé depuis Alfred : harnais, modèle, effort et autorisation. Ce que le module impose
 * (`agent` de `module.json`) passe devant le réglage de l’utilisateur pour ce module (`agents.module.<module>`), qui
 * passe devant les choix par défaut des agents. Une autorisation imposée plus large que celle de l’utilisateur
 * n’est prise qu’avec son accord, gardé par le cœur (`moduleAgent.consent`) ; le cœur applique la même règle à
 * l’ouverture de chaque session (`module_agent.rs`).
 */
import { create } from "zustand";
import { invoke } from "../../lib/native";
import type { ModuleSummary } from "../../lib/types";
import { useShell } from "../../shell/store";
import type { Autonomy, Provider } from "./harness/types";
import { useModuleModels } from "./moduleModel";
import { agentModel } from "./pageModel";
import type { ModelChoice } from "./panel/agentPreferences";
import { useAgents } from "./store";

export type ImposedAgent = NonNullable<ModuleSummary["agent"]>;

/** Largeur d’une autorisation : plus le rang est haut, plus l’agent agit sans demander. */
const RANK: Record<Autonomy, number> = { strict: 0, workspace: 1, ask: 2, auto: 3 };

export const widens = (imposed: Autonomy, base: Autonomy) => RANK[imposed] > RANK[base];

interface ConsentsState {
  /** Autorisation acceptée par module ; `null` : aucune ; absent : pas encore lu. */
  consented: Record<string, Autonomy | null>;
  load: (module: string) => Promise<Autonomy | null>;
  consent: (module: string) => Promise<void>;
  revoke: (module: string) => Promise<void>;
}

export const useModuleAgentConsents = create<ConsentsState>((set, get) => ({
  consented: {},
  async load(module) {
    if (module in get().consented) return get().consented[module] ?? null;
    const read = await invoke<{ consented: Autonomy | null }>("moduleAgent.status", { module });
    set({ consented: { ...get().consented, [module]: read.consented ?? null } });
    return read.consented ?? null;
  },
  async consent(module) {
    const read = await invoke<{ consented: Autonomy }>("moduleAgent.consent", { module });
    set({ consented: { ...get().consented, [module]: read.consented } });
  },
  async revoke(module) {
    await invoke("moduleAgent.revoke", { module });
    set({ consented: { ...get().consented, [module]: null } });
  },
}));

/** Le créateur impose (ou retire, avec `{}`) l’agent de son module ; son choix vaut accord. */
export async function setImposedAgent(module: string, agent: ImposedAgent): Promise<void> {
  // Effet immédiat dans la coquille ; retour à l’ancienne valeur si le cœur refuse.
  const patch = (next: ImposedAgent | undefined) =>
    useShell.setState((state) =>
      state.snapshot
        ? {
            snapshot: {
              ...state.snapshot,
              modules: state.snapshot.modules.map((candidate) =>
                candidate.id === module ? { ...candidate, agent: next } : candidate,
              ),
            },
          }
        : {},
    );
  const before = useShell.getState().snapshot?.modules.find((candidate) => candidate.id === module)?.agent;
  const cleaned = Object.fromEntries(Object.entries(agent).filter(([, value]) => value)) as ImposedAgent;
  patch(Object.keys(cleaned).length ? cleaned : undefined);
  try {
    const read = await invoke<{ consented: Autonomy | null }>("moduleAgent.set", { module, agent: cleaned });
    useModuleAgentConsents.setState((state) => ({
      consented: { ...state.consented, [module]: read.consented ?? null },
    }));
  } catch (error) {
    patch(before);
    throw error;
  }
}

export interface ModuleAgentDefaults extends ModelChoice {
  autonomy: Autonomy;
  /** Ce qui vient du module, et non de l’utilisateur. */
  imposed: { model: boolean; autonomy: boolean };
  /** Autorisation imposée plus large, en attente de l’accord de l’utilisateur. */
  awaiting?: Autonomy;
}

/** Calcul pur : imposé, puis réglage du module, puis choix par défaut. */
export function resolveModuleAgent(options: {
  imposed: ImposedAgent | undefined;
  choice: ModelChoice | null;
  autonomy: Autonomy | null;
  base: ModelChoice;
  defaultAutonomy: Autonomy;
  consented: Autonomy | null;
}): ModuleAgentDefaults {
  const { imposed, choice, base, consented } = options;
  const userAutonomy = options.autonomy ?? options.defaultAutonomy;
  const model: ModelChoice = imposed?.provider
    ? {
        provider: imposed.provider as Provider,
        ...(imposed.model ? { model: imposed.model } : {}),
        ...(imposed.effort ? { effort: imposed.effort } : {}),
      }
    : (choice ?? base);
  const wanted = imposed?.autonomy;
  const allowed = wanted && (!widens(wanted, userAutonomy) || consented === wanted);
  return {
    ...model,
    autonomy: allowed ? wanted : userAutonomy,
    imposed: { model: Boolean(imposed?.provider), autonomy: Boolean(allowed) },
    ...(wanted && !allowed ? { awaiting: wanted } : {}),
  };
}

/**
 * Harnais, modèle, effort et autorisation de l’agent d’un module, pour une conversation neuve (Ctrl+N). Les lectures
 * sont locales (réglages, base d’Alfred) ; une lecture en échec garde la dernière valeur connue.
 */
export async function moduleAgentDefaults(module: string): Promise<ModuleAgentDefaults> {
  const imposed = useShell.getState().snapshot?.modules.find((candidate) => candidate.id === module)?.agent;
  const defaults = useAgents.getState().defaults;
  const [choice, consented] = await Promise.all([
    useModuleModels
      .getState()
      .load(module)
      .catch(() => useModuleModels.getState().values[module] ?? null),
    imposed?.autonomy
      ? useModuleAgentConsents
          .getState()
          .load(module)
          .catch(() => useModuleAgentConsents.getState().consented[module] ?? null)
      : Promise.resolve(null),
  ]);
  return resolveModuleAgent({
    imposed,
    choice,
    autonomy: useModuleModels.getState().autonomies[module] ?? null,
    base: agentModel(defaults),
    defaultAutonomy: defaults.autonomy,
    consented,
  });
}

/**
 * Choisir un module (puce « Module » de la saisie) donne à la conversation le harnais, le modèle, l’effort et
 * l’autorisation de son agent (`moduleAgentDefaults`). Un module changé entre-temps l’emporte.
 */
export async function applyModuleAgent(id: string, module: string): Promise<void> {
  const agent = await moduleAgentDefaults(module);
  const { loaded, update } = useAgents.getState();
  const current = loaded[id];
  if (current?.module !== module) return;
  update(id, {
    provider: agent.provider,
    model: agent.model,
    effort: agent.effort,
    autonomy: agent.autonomy,
    ...(agent.provider !== current.provider ? { sessionId: undefined } : {}),
  });
}
