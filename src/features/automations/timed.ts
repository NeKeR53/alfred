/**
 * Une fois (A-37) et selon l’agenda (A-38), en clair : la prochaine, l’issue d’une « faite », et le tri de la liste d’un
 * agent. L’heure vient du cœur (`nextRunAt`) : aucune minuterie ici.
 */
import { messages } from "../../i18n";
import { localDateTime } from "../../i18n/format";
import type { AutomationItem } from "./core";

const clock = localDateTime({ hour: "numeric", minute: "2-digit" });
const dayClock = localDateTime({
  weekday: "short",
  day: "numeric",
  month: "short",
  hour: "numeric",
  minute: "2-digit",
});

/** « 9:50 » aujourd’hui, « mar. 5 janv., 9:50 » un autre jour. */
function shortTime(iso: string, now = new Date()): string {
  const date = new Date(iso);
  return (date.toDateString() === now.toDateString() ? clock : dayClock).format(date);
}

export const isTimed = (item: AutomationItem) => item.trigger.kind === "once" || item.trigger.kind === "calendar";

/** « Prochaine : 9:50, avant « Point projet » » ; sans rendez-vous en vue, rien. */
export function nextLine(item: AutomationItem, now = new Date()): string | undefined {
  const { trigger, nextRunAt, nextEvent } = item;
  if (trigger.kind !== "calendar" || !nextRunAt || !nextEvent || item.status !== "active") return undefined;
  const minutes = trigger.minutes ?? 0;
  const side = minutes < 0 ? "before" : minutes > 0 ? "after" : "at";
  return messages().automations.timed.next(shortTime(nextRunAt, now), side, nextEvent.title);
}

/** « Faite le mar. 5 janv., 9:50 ». */
export function finishedLine(item: AutomationItem, now = new Date()): string {
  const t = messages().automations.timed;
  return item.doneAt ? t.finished[item.doneStatus ?? "ok"](shortTime(item.doneAt, now)) : t.done;
}

const at = (iso: string | null | undefined, missing: number) => (iso ? Date.parse(iso) : missing);

/** La prochaine d’abord ; sans heure prévue, à la fin. */
export const byNext = (a: AutomationItem, b: AutomationItem) =>
  at(a.nextRunAt, Number.MAX_SAFE_INTEGER) - at(b.nextRunAt, Number.MAX_SAFE_INTEGER);

/** La dernière faite d’abord. */
export const byDone = (a: AutomationItem, b: AutomationItem) => at(b.doneAt, 0) - at(a.doneAt, 0);
