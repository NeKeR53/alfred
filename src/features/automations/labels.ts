import { messages } from "../../i18n";
import { intlLocale, localDateTime } from "../../i18n/format";
import type { AutomationAction, AutomationStep, AutomationTrigger, CalendarTrigger } from "../../lib/automationTypes";
import { cronDays, cronTime } from "../../lib/cronTime";
import { useShell } from "../../shell/store";

/** « Chaque jour à 8:00 », « lun. – ven. à 8:00 » ; l’expression cron seulement pour un rythme plus riche. */
function cronLabel(cron: string): string {
  const t = messages().automations;
  const time = cronTime(cron)?.replace(/^0/, "");
  const days = cronDays(cron);
  if (time === undefined || days === undefined) return t.triggerCron(cron);
  return days ? t.triggerDays(days, time) : t.triggerDaily(time);
}

const longDate = localDateTime({ weekday: "long", day: "numeric", month: "long", hour: "numeric", minute: "2-digit" });

/** « 10 min », « 2 h », « 1 j » dans la langue de l’interface. */
function offsetLabel(minutes: number): string {
  const [value, unit] =
    minutes % 1440 === 0 ? [minutes / 1440, "day"] : minutes % 60 === 0 ? [minutes / 60, "hour"] : [minutes, "minute"];
  return new Intl.NumberFormat(intlLocale(), { style: "unit", unit, unitDisplay: "short" }).format(value);
}

/** « 10 min avant chaque réunion », « Quand un rendez-vous change ». */
function calendarRule(trigger: CalendarTrigger): string {
  const t = messages().automations.timed;
  if (trigger.on === "change") return t.onChange;
  const minutes = trigger.minutes ?? 0;
  const rule = t.rule(
    minutes,
    offsetLabel(Math.abs(minutes)),
    trigger.anchor === "end",
    trigger.withGuests === true,
    Boolean(trigger.event),
  );
  return trigger.title ? `${rule} · « ${trigger.title} »` : rule;
}

/** Le déclencheur, en clair. */
export function triggerLabel(trigger: AutomationTrigger): string {
  const t = messages().automations;
  switch (trigger.kind) {
    case "cron":
      return cronLabel(trigger.cron);
    case "webhook":
      return t.triggerWebhook;
    case "script":
      return t.triggerScript;
    case "continuous":
      return t.triggerContinuous;
    case "state": {
      const params = Object.entries(trigger.params ?? {})
        .map(([name, value]) => `${name} = ${typeof value === "string" ? value : JSON.stringify(value)}`)
        .join(", ");
      return t.triggerState(trigger.state, params);
    }
    case "once":
      return t.timed.once(longDate.format(new Date(trigger.at)));
    case "calendar":
      return calendarRule(trigger);
  }
}

/** Ce que lance une étape, en clair : la fonction, la capacité, la question ou l’agent. */
export function stepLabel(step: AutomationStep): string {
  const t = messages().automations;
  if (step.ask) return t.stepAskLabel;
  if (step.capability) return t.stepCapabilityLabel(step.capability);
  if (step.agent) {
    if (step.agent.page) return t.stepPageAgentLabel(pageTitleOf(step.agent.page.reference));
    return t.stepAgentLabel(step.agent.id ?? "Alfred");
  }
  return step.function ?? "";
}

/** L’action, en clair. */
export function actionLabel(action: AutomationAction): string {
  const t = messages().automations;
  switch (action.kind) {
    case "steps": {
      const only = action.steps[0];
      if (action.steps.length === 1 && only) return only.function ? t.actionFunction(only.function) : stepLabel(only);
      return t.actionSteps(action.steps.length, action.steps.map(stepLabel).join(" → "));
    }
    case "script":
      return t.actionScript(action.function);
    case "agent":
      return action.page
        ? t.actionPageAgent(pageTitleOf(action.page.reference), Boolean(action.conversation), action.maxMinutes)
        : t.actionAgent(Boolean(action.conversation), action.maxMinutes);
  }
}

/** Titre d’une page de l’espace ouvert (« module/page ») ; inconnue : sa référence. */
export function pageTitleOf(reference: string): string {
  const snapshot = useShell.getState().snapshot;
  const pages = snapshot?.sections.flatMap((section) => section.pages) ?? [];
  return pages.find((page) => page.reference === reference)?.title ?? reference;
}
