/**
 * Modèle des pages et des fonctions de l’espace (`ai.oneShot`, `ai.startAgent`) : celui réglé dans Réglages → Agent,
 * section « Dans les pages » (préférence `agents.pageModel`), sinon celui de l’agent. Un harnais réglé pour les pages
 * qui n’est plus installé cède la place à celui de l’agent, et le choix est expliqué (`fallback`).
 */
import { AlfredError } from "../../lib/native";
import { ALL_PROVIDERS, installedOf, usableProvider, useHarnesses } from "./harness/installed";
import { PROVIDER_LABEL, type Provider } from "./harness/types";
import { type ModelChoice, useAgentPreferences } from "./panel/agentPreferences";
import { type AgentDefaults, useAgents } from "./store";

export interface PageModel extends ModelChoice {
  /** Pourquoi ce n’est pas le modèle réglé pour les pages qui sert ; absent quand c’est lui (ou « Comme l’agent »). */
  fallback?: string;
}

/** Harnais, modèle et effort de l’agent : ceux d’une nouvelle conversation. */
export function agentModel(defaults: AgentDefaults): ModelChoice {
  const provider = usableProvider(defaults.provider);
  return { provider, ...(defaults.models[provider] ?? {}) };
}

/**
 * Modèle des pages : le réglage s’il est installé, sinon celui de l’agent. Un harnais choisi sans modèle prend le
 * modèle et l’effort réglés pour lui dans « Modèle et raisonnement ».
 */
export function pageModelOf(defaults: AgentDefaults, setting: ModelChoice | null | undefined): PageModel {
  const agent = agentModel(defaults);
  if (!setting?.provider) return agent;
  const installed = installedOf(useHarnesses.getState().probes);
  if (installed && !installed.includes(setting.provider))
    return {
      ...agent,
      fallback: `${PROVIDER_LABEL[setting.provider]}, réglé pour les pages, n’est plus installé : ${PROVIDER_LABEL[agent.provider]}, celui de l’agent, le remplace`,
    };
  if (!setting.model) return { provider: setting.provider, ...(defaults.models[setting.provider] ?? {}) };
  return { provider: setting.provider, model: setting.model, ...(setting.effort ? { effort: setting.effort } : {}) };
}

/** Harnais, modèle et effort écrits par un module (page agent, `ai.startAgent`) ; une valeur fausse est refusée. */
export function declaredModel(options: { provider?: unknown; model?: unknown; effort?: unknown }): ModelChoice | null {
  const { provider, model, effort } = options;
  if (provider === undefined || provider === null) {
    if (model !== undefined || effort !== undefined)
      throw new AlfredError({
        message: "`model` et `effort` demandent `provider` : un modèle appartient à un harnais.",
      });
    return null;
  }
  if (!ALL_PROVIDERS.includes(provider as Provider))
    throw new AlfredError({
      message: `Harnais inconnu : « ${String(provider)} ». Harnais : ${ALL_PROVIDERS.join(", ")}.`,
    });
  for (const [name, value] of Object.entries({ model, effort }))
    if (value !== undefined && (typeof value !== "string" || !/^[A-Za-z0-9\-_.:/[\]]{1,200}$/.test(value)))
      throw new AlfredError({ message: `\`${name}\` invalide : « ${String(value)} ».` });
  return {
    provider: provider as Provider,
    ...(model ? { model: model as string } : {}),
    ...(effort ? { effort: effort as string } : {}),
  };
}

/**
 * Modèle d’une page agent : le choix de l’utilisateur pour cette page, sinon celui du module, sinon « Dans les
 * pages ». Un harnais absent cède la place au suivant, avec l’explication. Tant que les harnais ne sont pas connus,
 * le choix est pris tel quel : rien n’attend leur réponse.
 */
export function pageAgentModelOf(
  defaults: AgentDefaults,
  setting: ModelChoice | null | undefined,
  saved: ModelChoice | null | undefined,
  declared: ModelChoice | null | undefined,
): PageModel {
  const installed = installedOf(useHarnesses.getState().probes);
  let absent: string | undefined;
  for (const [choice, reason] of [
    [saved, "choisi pour cette page"],
    [declared, "prévu par la page"],
  ] as const) {
    if (!choice) continue;
    if (!installed || installed.includes(choice.provider)) {
      // Le module qui ne nomme qu’un harnais prend le modèle réglé pour lui ; « Par défaut » choisi reste le défaut.
      const model =
        choice === declared && !choice.model ? { ...(defaults.models[choice.provider] ?? {}), ...choice } : choice;
      return {
        ...model,
        ...(absent ? { fallback: `${absent} : ${PROVIDER_LABEL[choice.provider]} le remplace` } : {}),
      };
    }
    absent ??= `${PROVIDER_LABEL[choice.provider]}, ${reason}, n’est pas installé`;
  }
  const page = pageModelOf(defaults, setting);
  if (!absent) return page;
  return {
    ...page,
    fallback: installed?.length
      ? `${absent} : ${PROVIDER_LABEL[page.provider]} le remplace`
      : `${absent}, et aucun autre harnais non plus`,
  };
}

/** Lit les réglages au besoin, puis rend le modèle des pages et celui de l’agent (le repli). */
export async function resolvePageModel(): Promise<{ page: PageModel; agent: ModelChoice }> {
  if (!useAgents.getState().ready) await useAgents.getState().load();
  const preferences = useAgentPreferences.getState();
  if (preferences.status !== "ready") await preferences.load();
  const { defaults } = useAgents.getState();
  return {
    page: pageModelOf(defaults, useAgentPreferences.getState().values.pageModel),
    agent: agentModel(defaults),
  };
}

export function sameModel(left: ModelChoice, right: ModelChoice): boolean {
  return left.provider === right.provider && left.model === right.model && left.effort === right.effort;
}

/** « Claude Code · sonnet », ou « Claude Code · modèle par défaut ». */
export function modelSummary(choice: ModelChoice): string {
  return `${PROVIDER_LABEL[choice.provider]} · ${choice.model ?? "modèle par défaut"}`;
}
