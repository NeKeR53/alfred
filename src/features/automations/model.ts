/**
 * Un seul modèle d’automatisation (docs/refonte-reglages.md, 1.4 et 2.3). Trois sources dans le cœur :
 * - les automatisations de l’espace (`automations.*`) : créées par l’utilisateur ou l’agent ;
 * - les planifications d’un module (`schedules.*`) ;
 * - les webhooks d’un module (`webhooks.*`).
 * Elles deviennent ici une même forme : un état, les mêmes actions (exécuter, mettre en pause, valider, supprimer),
 * une seule gestion du secret webhook. Ce que le cœur ne permet pas pour une source (mettre en pause un webhook de
 * module, supprimer une planification déclarée par son module) est dit par `can`, jamais par une autre interface.
 */
import { type AlfredMessages, messages } from "../../i18n";
import { invoke } from "../../lib/native";
import { cadence, type ScheduleItem, scheduleKey } from "../schedules/api";
import { hookKey, type WebhookItem } from "../webhooks/api";
import { type AutomationItem, actionLabel, pageTitleOf, type RunResult, stepLabel, triggerLabel } from "./api";

type AutomationOrigin = "space" | "schedule" | "webhook";

/** État d’une automatisation : active, en pause, à valider (créée par l’agent, modifiée), à corriger. */
type AutomationStatus = "active" | "paused" | "toValidate" | "invalid";

export interface Automation {
  /** Clé unique : « automation:id », « schedule:module/id », « webhook:module/id ». */
  key: string;
  origin: AutomationOrigin;
  /** Identifiant passé au cœur : l’id d’une automatisation de l’espace, « module/id » sinon. */
  id: string;
  /** Module qui la déclare ; `null` pour une automatisation de l’espace. */
  module: string | null;
  name: string;
  /** Le déclencheur, en clair : « Planning 0 8 * * 1-5 », « Toutes les 15 minutes ». */
  trigger: string;
  /** Ce qu’elle lance, en clair. */
  action: string;
  status: AutomationStatus;
  /** Pourquoi elle est à corriger, ou pourquoi un passage échouerait. */
  problem: string | null;
  running: boolean;
  lastRunAt: string | null;
  lastStatus: "running" | "ok" | "error" | "stopped" | null;
  lastError: string | null;
  nextRunAt: string | null;
  /** Adresse locale d’un webhook ; `null` sinon ou serveur arrêté. */
  url: string | null;
  /** Conversation du dernier passage d’un agent. */
  lastConversation: string | null;
  /** Où ses passages s’écrivent au journal. */
  journal: { kind: "automation" | "schedule" | "webhook"; subject: string };
  can: { run: boolean; toggle: boolean; validate: boolean; edit: boolean; remove: boolean; secret: boolean };
  /** L’automatisation de l’espace d’origine, pour le formulaire. */
  source?: AutomationItem;
  /** Agent responsable (A-27), pour une automatisation de l’espace. */
  owner: string | null;
}

type Labels = AlfredMessages["automations"];

const capitalized = (text: string) => text.replace(/^./, (first) => first.toUpperCase());

export function fromSpace(item: AutomationItem): Automation {
  const problem = item.problem ?? item.target?.problem ?? null;
  return {
    key: `automation:${item.id}`,
    origin: "space",
    id: item.id,
    module: null,
    name: item.name,
    trigger: triggerLabel(item.trigger),
    action: actionLabel(item.action),
    status: item.status,
    problem: problem ? capitalized(problem) : null,
    running: item.running || item.lastStatus === "running",
    lastRunAt: item.lastRunAt,
    lastStatus: item.lastStatus,
    lastError: item.lastError,
    nextRunAt: item.nextRunAt,
    url: item.url,
    lastConversation: item.lastConversation,
    journal: { kind: "automation", subject: item.id },
    can: {
      run: item.status !== "toValidate",
      toggle: item.status === "active" || item.status === "paused",
      validate: item.status === "toValidate",
      edit: true,
      remove: true,
      secret: item.trigger.kind === "webhook",
    },
    source: item,
    owner: item.owner ?? null,
  };
}

export function fromSchedule(item: ScheduleItem, t: Labels = messages().automations): Automation {
  const id = scheduleKey(item);
  const invalid = Boolean(item.problem) || !item.functionExists;
  return {
    key: `schedule:${id}`,
    origin: "schedule",
    id,
    module: item.module,
    name: item.description || item.id,
    trigger: capitalized(cadence(item)),
    action: t.actionFunction(`${item.module}/${item.function.replace(`${item.module}/`, "")}`),
    status: invalid ? "invalid" : item.enabled ? "active" : "paused",
    problem: item.problem ?? (item.functionExists ? null : t.functionMissingRuns),
    running: item.running === true || item.lastStatus === "running",
    lastRunAt: item.lastRunAt,
    lastStatus: item.lastStatus,
    lastError: item.lastError,
    nextRunAt: item.nextRunAt,
    url: null,
    lastConversation: null,
    journal: { kind: "schedule", subject: id },
    can: { run: !invalid, toggle: !invalid, validate: false, edit: false, remove: false, secret: false },
    owner: null,
  };
}

/** Dernier passage d’un webhook, lu au journal (le cœur ne garde que l’heure du dernier appel). */
export interface LastRun {
  at: string;
  ok: boolean;
  durationMs: number | null;
}

export function fromWebhook(item: WebhookItem, last?: LastRun, t: Labels = messages().automations): Automation {
  const id = hookKey(item);
  return {
    key: `webhook:${id}`,
    origin: "webhook",
    id,
    module: item.module,
    name: item.description || item.id,
    trigger: t.onEachCall,
    action: t.actionFunction(`${item.module}/${item.function.replace(`${item.module}/`, "")}`),
    status: item.functionExists ? "active" : "invalid",
    problem: item.functionExists ? null : t.functionMissingCalls,
    running: false,
    lastRunAt: last?.at ?? item.lastReceivedAt,
    lastStatus: last ? (last.ok ? "ok" : "error") : item.lastReceivedAt ? "ok" : null,
    lastError: last && !last.ok ? t.lastCallFailed : null,
    nextRunAt: null,
    url: item.url,
    lastConversation: null,
    journal: { kind: "webhook", subject: id },
    can: { run: false, toggle: false, validate: false, edit: false, remove: false, secret: true },
    owner: null,
  };
}

/** Le ton et le mot de l’état, pour un `Badge`. Un échec du dernier passage passe avant « Active ». */
export function badgeOf(automation: Automation): {
  label: string;
  tone: "success" | "warning" | "danger" | "neutral" | "info";
} {
  const t = messages().automations.badge;
  if (automation.status === "invalid") return { label: t.invalid, tone: "danger" };
  if (automation.status === "toValidate") return { label: t.toValidate, tone: "warning" };
  if (automation.running) return { label: t.running, tone: "info" };
  if (automation.lastStatus === "error") return { label: t.failed, tone: "danger" };
  if (automation.source?.proposal) return { label: t.proposal, tone: "info" };
  if (automation.status === "paused") return { label: t.paused, tone: "neutral" };
  return { label: t.active, tone: "success" };
}

/** Ce que l’utilisateur valide, redit avant son accord (automatisation de l’espace). */
export function validationMessage(item: AutomationItem): string {
  const t = messages().automations;
  const action = item.action;
  const what =
    action.kind === "agent"
      ? t.validationAgent(
          ((where: string) => (action.page ? t.validationInPage(pageTitleOf(action.page.reference), where) : where))(
            action.conversation
              ? t.validationMessageInConversation(item.target?.title ?? action.conversation)
              : t.validationNewConversation,
          ),
          action.maxMinutes,
          action.instruction.slice(0, 300),
        )
      : action.kind === "script"
        ? t.validationScript(action.function)
        : action.steps
            .map(
              (step, index) =>
                `${index + 1}. ${stepLabel(step)}${step.ask ? t.validationAsk(step.ask.question) : ` ${JSON.stringify(step.input)}`}${step.agent ? t.validationStepAgent(step.agent.maxMinutes, step.agent.instruction.slice(0, 300)) : ""}${step.when ? t.validationIf(step.when) : ""}`,
            )
            .join(" ; ");
  // A-27 : le responsable lancé sur exception ou pour la revue fait partie de ce que l’utilisateur valide.
  const supervised = item.supervision?.exceptions || (item.supervision?.review ?? "never") !== "never";
  return `${t.validationMessage(triggerLabel(item.trigger), what)}${supervised ? t.validationSupervised(item.owner ?? "alfred") : ""}`;
}

// --- Actions : les mêmes pour toutes les sources ------------------------------------------------------------------

/** Exécute maintenant. Le cœur émet l’événement de sa source au début et à la fin du passage. */
export function runNow(automation: Automation): Promise<RunResult> {
  return automation.origin === "space"
    ? invoke<RunResult>("automations.runNow", { id: automation.id })
    : invoke<RunResult>("schedules.runNow", { schedule: automation.id });
}

/** Arrête le passage en cours (AP-66) ; déjà fini, il n’y a rien à arrêter. */
export const stopRun = (automation: Automation) =>
  invoke<{ stopped: boolean }>("automations.stop", { id: automation.id });

export function setEnabled(automation: Automation, enabled: boolean): Promise<unknown> {
  return automation.origin === "space"
    ? invoke("automations.setEnabled", { id: automation.id, enabled })
    : invoke("schedules.setEnabled", { schedule: automation.id, enabled });
}

export const validate = (automation: Automation) => invoke("automations.validate", { id: automation.id });
export const remove = (automation: Automation) => invoke("automations.remove", { id: automation.id });

/** Secret d’un webhook (de l’espace ou d’un module) et son adresse. */
export async function secretOf(automation: Automation): Promise<{ secret: string; url: string | null }> {
  if (automation.origin === "space")
    return invoke<{ secret: string; url: string | null }>("automations.secret", { id: automation.id });
  const { secret } = await invoke<{ secret: string }>("webhooks.secret", { hook: automation.id });
  return { secret, url: automation.url };
}

/** Régénère le secret : l’ancien cesse aussitôt de valoir. */
export async function rotateSecret(automation: Automation): Promise<string> {
  const { secret } =
    automation.origin === "space"
      ? await invoke<{ secret: string }>("automations.rotate", { id: automation.id })
      : await invoke<{ secret: string }>("webhooks.rotate", { hook: automation.id });
  return secret;
}

/** Commande prête à copier pour qu’un autre processus appelle le webhook. */
export function curlCommand(url: string, secret: string): string {
  return `curl -X POST '${url}' -H 'X-Alfred-Secret: ${secret}' -H 'Content-Type: application/json' -d '{}'`;
}
