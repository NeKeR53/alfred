/**
 * Modèle des pages et des fonctions de l’espace (`ai.oneShot`, `ai.startAgent`) : celui réglé dans Réglages → Agent,
 * section « Dans les pages » (préférence `agents.pageModel`), sinon celui de l’agent. Un harnais réglé pour les pages
 * qui n’est plus installé cède la place à celui de l’agent, et le choix est expliqué (`fallback`).
 */
import { messages } from "../../i18n";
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
function pageModelOf(defaults: AgentDefaults, setting: ModelChoice | null | undefined): PageModel {
  const agent = agentModel(defaults);
  if (!setting?.provider) return agent;
  const installed = installedOf(useHarnesses.getState().probes);
  if (installed && !installed.includes(setting.provider))
    return {
      ...agent,
      fallback: messages().agent.pageModel.pageHarnessGone(
        PROVIDER_LABEL[setting.provider],
        PROVIDER_LABEL[agent.provider],
      ),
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

/** Ce qu’un module impose au choix : le modèle réglé pour lui, et, s’il est secret, les seuls modèles permis. */
export interface ModuleRule {
  choice?: ModelChoice | null;
  /** Module secret : seul un modèle secret passe. Absent : tout passe. */
  allow?: (choice: ModelChoice) => boolean;
}

/**
 * Modèle d’une page agent : le choix de l’utilisateur pour cette page, sinon celui qu’il a réglé pour le module,
 * sinon celui que prévoit le module, sinon « Dans les pages ». Un harnais absent cède la place au suivant, avec
 * l’explication ; pour un module secret, un modèle public aussi. Tant que les harnais ne sont pas connus, le choix
 * est pris tel quel : rien n’attend leur réponse. `installed` : les harnais connus de l’écran qui affiche le choix,
 * pour qu’il change avec eux ; ailleurs, ceux du moment.
 */
export function pageAgentModelOf(
  defaults: AgentDefaults,
  setting: ModelChoice | null | undefined,
  saved: ModelChoice | null | undefined,
  declared: ModelChoice | null | undefined,
  rule: ModuleRule = {},
  installed: Provider[] | null = installedOf(useHarnesses.getState().probes),
): PageModel {
  const t = messages().agent.pageModel;
  let absent: string | undefined;
  for (const [choice, reason] of [
    [saved, t.chosenForPage],
    [rule.choice, t.setForModule],
    [declared, t.declaredByPage],
  ] as const) {
    if (!choice) continue;
    // Le module qui ne nomme qu’un harnais prend le modèle réglé pour lui ; « Par défaut » choisi reste le défaut.
    const model =
      choice === declared && !choice.model ? { ...(defaults.models[choice.provider] ?? {}), ...choice } : choice;
    if (rule.allow && !rule.allow(model)) {
      absent ??= t.notSecret(modelSummary(model), reason);
      continue;
    }
    if (!installed || installed.includes(choice.provider)) {
      return {
        ...model,
        ...(absent ? { fallback: t.replacedBy(absent, PROVIDER_LABEL[choice.provider]) } : {}),
      };
    }
    absent ??= t.notInstalled(PROVIDER_LABEL[choice.provider], reason);
  }
  const page = pageModelOf(defaults, setting);
  if (!absent) return page;
  return {
    ...page,
    fallback: installed?.length ? t.replacedBy(absent, PROVIDER_LABEL[page.provider]) : t.noOtherHarness(absent),
  };
}

/**
 * Modèle des appels d’un module (`ai.oneShot`, `ai.startAgent`) : celui réglé pour le module, sinon celui des pages.
 * Le module secret n’a que des modèles secrets : sinon, l’appel est refusé ici, avant le cœur qui le refuserait aussi.
 */
export function moduleModelOf(
  defaults: AgentDefaults,
  setting: ModelChoice | null | undefined,
  rule: ModuleRule,
): PageModel {
  return pageAgentModelOf(defaults, setting, undefined, undefined, rule);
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
  return `${PROVIDER_LABEL[choice.provider]} · ${choice.model ?? messages().agent.defaultModel}`;
}
