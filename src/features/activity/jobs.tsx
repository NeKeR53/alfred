/**
 * Ce qui tourne seul, pour la liste des Réglages (`JobList` de socle-ui) : les automatisations de l’espace et des
 * modules, les tâches de fond, les partages, et ce qui attend un geste. Tout vient du Suivi (`track.ts`), sans rien
 * relire. En cours d’abord, puis en échec, puis par heure.
 */

import { MessageSquare, Wrench } from "lucide-react";
import type { ReactNode } from "react";
import type { Hue, Job } from "socle-ui";
import type { AlfredMessages } from "../../i18n";
import { cronHours } from "../../lib/cronTime";
import { invoke } from "../../lib/native";
import type { ResolvedSection } from "../../lib/types";
import { openThread } from "../agent/threadActions";
import { openConversation } from "../automations/agentRuns";
import { type Automation, stopRun } from "../automations/model";
import { resumeWithAgent } from "../automations/supervision";
import { finishedLine } from "../automations/timed";
import { actOnJob } from "../jobs/store";
import { moduleTile } from "../modules/moduleTile";
import { AgentLogoIcon } from "../roster/agentLogo";
import { ALFRED_AGENT, type RosterAgent } from "../roster/store";
import { openModuleSettings } from "../settings/open";
import { attempt, runAutomation, setAutomationEnabled } from "./actions";
import type { Tracked } from "./track";

/** Au-delà, un rythme ne se dessine plus sur la journée : il se dit (« toutes les 15 minutes »). */
const MAX_POINTS = 6;

export interface JobContext {
  t: AlfredMessages;
  agents: readonly RosterAgent[];
  sections: readonly ResolvedSection[] | undefined;
  /** Demande confirmation avant d’enlever une tâche ; vrai si l’utilisateur accepte. */
  confirmRemoval: (title: string) => Promise<boolean>;
}

/** « 8:00 », comme le dit le déclencheur. */
const clock = (hour: number) => {
  const minutes = Math.round(hour * 60);
  return `${Math.floor(minutes / 60)}:${String(minutes % 60).padStart(2, "0")}`;
};

/** Les heures du jour où elle part seule ; vide si elle ne part pas aujourd’hui, ou trop souvent. */
export function hoursOf(automation: Automation, today: Date): number[] {
  const trigger = automation.source?.trigger;
  const hours =
    trigger?.kind === "cron"
      ? cronHours(trigger.cron, today)
      : automation.dailyAt
        ? [automation.dailyAt].map((at) => {
            const [hour, minute] = at.split(":").map(Number);
            return (hour ?? 0) + (minute ?? 0) / 60;
          })
        : [];
  return hours.length > MAX_POINTS || hours.some(Number.isNaN) ? [] : hours;
}

/** Chaque jour aux mêmes heures : les heures seules ; sinon le déclencheur en clair. */
function rhythmOf(automation: Automation, hours: number[], t: AlfredMessages): string {
  const cron = automation.source?.trigger.kind === "cron" ? automation.source.trigger.cron : undefined;
  const isDaily = automation.dailyAt || cron?.trim().endsWith("* * *");
  return isDaily && hours.length ? t.settings.activity.hours(hours.map(clock)) : automation.trigger;
}

function tileOf(item: Tracked, { agents, sections }: JobContext): { icon: ReactNode; hue?: Hue; isAgent?: boolean } {
  if (item.module) return moduleTile(item.module, sections);
  const id = item.automation?.owner ?? ALFRED_AGENT;
  const agent = agents.find((known) => known.id === id);
  return {
    icon: <AgentLogoIcon id={id} icon={agent?.icon} iconUrl={agent?.iconUrl} glyph={agent?.glyph} size={16} />,
    ...(agent?.hue ? { hue: agent.hue } : {}),
    isAgent: true,
  };
}

/** Ce qui répare un échec : la page du module, ou l’agent responsable avec le compte rendu du passage. */
function repair(item: Tracked, t: AlfredMessages) {
  const { automation, module } = item;
  const open = () => {
    if (module) openModuleSettings(module);
    else if (automation?.lastRunAt) void resumeWithAgent(automation.id);
    else void openThread(automation?.owner ?? ALFRED_AGENT);
  };
  return { label: t.settings.activity.repair, icon: <Wrench size={14} aria-hidden="true" />, onPress: open };
}

/** La première ligne d’une erreur : la suite se lit là où elle se répare. */
const firstLine = (text: string) => text.trim().split("\n")[0] as string;

function automationJob(automation: Automation, base: Job, t: AlfredMessages): Job {
  const hours = hoursOf(automation, new Date());
  const { can, running } = automation;
  return {
    ...base,
    at: hours,
    when: automation.listeningSince
      ? base.when
      : automation.status === "done" && automation.source
        ? finishedLine(automation.source)
        : automation.lastStatus === "stopped"
          ? t.settings.activity.stopped
          : rhythmOf(automation, hours, t),
    isPaused: automation.status === "paused",
    ...(running ? { run: { startedAt: new Date(automation.lastRunAt ?? Date.now()) } } : {}),
    // À l’écoute, elle tourne déjà : la mettre en pause l’arrête.
    ...(can.run && !automation.listeningSince && automation.status !== "invalid"
      ? { onRun: () => runAutomation(automation) }
      : {}),
    ...(automation.origin === "webhook"
      ? {}
      : { onStop: () => attempt(() => stopRun(automation), t.activity.actions.runNotStopped) }),
    ...(can.toggle ? { onPauseChange: (paused: boolean) => void setAutomationEnabled(automation, !paused) } : {}),
  };
}

function backgroundJob(item: Tracked, base: Job, { t, confirmRemoval }: JobContext): Job {
  const job = item.job as NonNullable<Tracked["job"]>;
  const act = t.activity.actions;
  const withdraw = async () => {
    if (await confirmRemoval(act.withdrawTitle(job.title)))
      await attempt(() => actOnJob(job, "jobs.remove"), act.notWithdrawn);
  };
  const cancel = () => attempt(() => actOnJob(job, "jobs.cancel"), act.notStopped);
  return {
    ...base,
    isOnce: true,
    ...(job.status === "running"
      ? {
          run: {
            startedAt: new Date(job.createdAt),
            ...(typeof item.progress === "number" ? { progress: item.progress } : {}),
          },
          onStop: cancel,
        }
      : job.status === "failed"
        ? {
            onRun: () => attempt(() => actOnJob(job, "jobs.resume"), act.jobNotResumed),
            onRemove: () => void withdraw(),
          }
        : { when: t.activity.jobWaiting, onRemove: () => void cancel() }),
  };
}

function jobOf(item: Tracked, context: JobContext): Job {
  const { t } = context;
  const base: Job = {
    id: item.key,
    label: item.title,
    ...tileOf(item, context),
    ...(item.error ? { error: { text: firstLine(item.error), action: repair(item, t) } } : {}),
  };
  if (item.automation) return automationJob(item.automation, { ...base, when: item.rhythm }, t);
  if (item.job) return backgroundJob(item, base, context);
  if (item.sync) {
    const { module } = item.sync;
    return {
      ...base,
      when: item.rhythm,
      onRun: () => attempt(() => invoke("teamSync.run", { module }), t.activity.actions.syncFailed),
    };
  }
  const { script } = item;
  if (!script) return { ...base, when: item.rhythm };
  return {
    ...base,
    error: {
      text: t.settings.activity.awaits,
      action: {
        label: t.settings.activity.see,
        icon: <MessageSquare size={14} aria-hidden="true" />,
        onPress: () => void openConversation(script.conversation),
      },
    },
  };
}

const rank = (job: Job) => (job.run ? 0 : job.error ? 1 : 2);

/** Une donnée relue par un module se montre seulement en échec : elle ne se lance ni ne s’arrête d’ici. */
export function jobsOf(items: readonly Tracked[], context: JobContext): Job[] {
  return items
    .filter((item) => item.kind !== "state" || item.status === "fail")
    .map((item) => jobOf(item, context))
    .sort((a, b) => rank(a) - rank(b) || (a.at?.[0] ?? 25) - (b.at?.[0] ?? 25));
}
