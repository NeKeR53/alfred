/**
 * Onglet Suivi de la page Activité : un élément par chose qui tourne seule (automatisations de l’espace et des
 * modules, états rafraîchis, tâches de fond, partages en équipe, scripts à valider), calculé ici depuis les stores,
 * sans rien relire. L’ordre est stable (par nature, puis dans l’ordre du cœur) : un bloc ne change pas de place
 * quand son état change (recette « Tableau de suivi »).
 */
import type { StatusTone } from "socle-ui";
import { type AlfredMessages, messages } from "../../i18n";
import { intlLocale, localDateTime, localRelativeTime } from "../../i18n/format";
import type { ModuleSummary } from "../../lib/types";
import type { Automation } from "../automations/model";
import type { JobItem } from "../jobs/store";
import type { RecentRuns } from "../journal/store";
import type { KeptScript } from "../scripts/api";
import { duration, type Refresher } from "../states/model";
import type { SyncStatus } from "../teamSync/store";

type TrackKind = "automation" | "state" | "job" | "sync" | "script";
export type TrackStatus = "ok" | "fail" | "run" | "review" | "paused" | "waiting" | "idle";

const TONES: Record<TrackStatus, StatusTone> = {
  ok: "success",
  fail: "danger",
  run: "info",
  review: "warning",
  paused: "neutral",
  waiting: "pending",
  idle: "neutral",
};

/** Le mot et le ton d’un état, dans la langue de l’interface. */
export function statusOf(status: TrackStatus): { label: string; tone: StatusTone } {
  return { label: messages().activity.status[status], tone: TONES[status] };
}

type Labels = AlfredMessages["activity"];

export interface Tracked {
  key: string;
  kind: TrackKind;
  title: string;
  /** Ce que c’est : « Automatisation ». */
  nature: string;
  /** Où : le module, l’espace, ou l’adresse d’un partage. */
  where: string;
  /** Quand : « toutes les heures » ; pour une tâche, sa fonction. */
  rhythm: string;
  module: string | null;
  status: TrackStatus;
  /** Libellé de l’état, quand il diffère du défaut (« En attente » pour une tâche). */
  statusLabel?: string;
  /** Heure de la dernière exécution, ou du départ (ms). */
  at: number | null;
  /** Une erreur à lire en entier. */
  error?: string;
  /** Une phrase utile, sans erreur. */
  note?: string;
  /** Durées des dernières exécutions, en millisecondes. */
  durations?: number[];
  /** Avancement d’une exécution en cours, de 0 à 100 ; `null` : inconnu. */
  progress?: number | null;
  /** Où ses exécutions s’écrivent au journal. */
  journal?: { kind: string; subject: string };
  automation?: Automation;
  refresher?: Refresher;
  job?: JobItem;
  sync?: SyncStatus;
  script?: KeptScript;
}

export interface TrackSources {
  automations?: Automation[];
  refreshers?: Refresher[];
  jobs?: JobItem[];
  syncs?: SyncStatus[];
  kept?: KeptScript[];
  runs?: RecentRuns;
  modules?: ModuleSummary[];
}

const time = (iso: string | null | undefined) => (iso ? new Date(iso).getTime() : null);

function durationsOf(runs: RecentRuns | undefined, kind: string, subject: string) {
  const values = (runs?.[`${kind}:${subject}`] ?? [])
    .map((run) => run.durationMs)
    .filter((value): value is number => typeof value === "number");
  return values.length > 0 ? values : undefined;
}

function automationItem(
  automation: Automation,
  sources: TrackSources,
  moduleName: (id: string) => string,
  t: Labels,
): Tracked {
  const where = automation.module ? moduleName(automation.module) : t.space;
  const base = {
    key: automation.key,
    kind: "automation" as const,
    title: automation.name,
    nature: t.kinds.automation,
    where,
    rhythm: rhythmLabel(automation),
    module: automation.module,
    at: time(automation.lastRunAt),
    journal: automation.journal,
    automation,
    durations: durationsOf(sources.runs, automation.journal.kind, automation.journal.subject),
  };
  if (automation.status === "invalid")
    return { ...base, status: "fail", error: automation.problem ?? t.invalidDeclaration };
  if (automation.running) return { ...base, status: "run", progress: null };
  if (automation.status === "done")
    return {
      ...base,
      status: automation.source?.doneStatus === "error" ? "fail" : "idle",
      statusLabel: messages().automations.timed.done,
      at: time(automation.source?.doneAt),
      ...(automation.lastError ? { error: automation.lastError } : {}),
    };
  // À l’écoute, elle marche : l’échec d’avant est réglé.
  if (automation.listeningSince) return { ...base, status: "ok" };
  if (automation.lastStatus === "error")
    return { ...base, status: "fail", error: automation.lastError ?? t.lastRunFailed };
  if (automation.status === "paused") return { ...base, status: "paused", note: automation.problem ?? undefined };
  if (automation.lastStatus === "ok") return { ...base, status: "ok", note: automation.problem ?? undefined };
  if (automation.nextRunAt)
    return { ...base, status: "waiting", at: time(automation.nextRunAt), note: automation.problem ?? undefined };
  return { ...base, status: "idle", note: automation.problem ?? undefined };
}

function refresherItem(refresher: Refresher, moduleName: (id: string) => string, t: Labels): Tracked {
  const module = refresher.state.includes("/") ? (refresher.state.split("/")[0] ?? null) : null;
  const rhythm = refresher.every ? t.every(duration(refresher.every)) : t.onDemand;
  const subscribers = refresher.subscribers.length;
  const base = {
    key: `state:${refresher.key}`,
    kind: "state" as const,
    title: `${refresher.description || refresher.state}${refresher.instance ? ` · ${refresher.instance}` : ""}`,
    nature: t.kinds.state,
    where: module ? moduleName(module) : refresher.state,
    rhythm,
    module,
    at: refresher.lastRunAt ?? refresher.checkedAt ?? null,
    refresher,
  };
  if (refresher.running) return { ...base, status: "run", progress: null };
  if (refresher.lastError) return { ...base, status: "fail", error: refresher.lastError };
  const who = subscribers === 1 ? (refresher.subscribers[0] ?? t.oneSubscriber) : t.subscribers(subscribers);
  const note = `${t.followedBy(who)}${refresher.maxAge ? ` · ${t.rereadAfter(duration(refresher.maxAge))}` : ""}.`;
  return { ...base, status: base.at ? "ok" : "idle", note };
}

function jobItem(job: JobItem, moduleName: (id: string) => string, t: Labels): Tracked {
  const base = {
    key: `job:${job.id}`,
    kind: "job" as const,
    title: job.title,
    nature: t.kinds.job,
    where: moduleName(job.module),
    rhythm: t.jobFunction(job.function),
    module: job.module,
    at: time(job.createdAt),
    journal: { kind: "job", subject: `${job.module}/${job.function}` },
    job,
  };
  if (job.status === "failed") return { ...base, status: "fail", error: job.error ?? t.jobFailed };
  if (job.status === "running")
    return {
      ...base,
      status: "run",
      progress: job.progress === null ? null : Math.round(job.progress * 100),
      note: job.message ?? undefined,
    };
  return { ...base, status: "waiting", statusLabel: t.jobWaiting, note: job.message ?? undefined };
}

function syncItem(
  sync: SyncStatus,
  runs: RecentRuns | undefined,
  moduleName: (id: string) => string,
  t: Labels,
): Tracked | null {
  const link = sync.link;
  if (!link) return null;
  const base = {
    key: `sync:${sync.module}`,
    kind: "sync" as const,
    title: t.shareTitle(moduleName(sync.module)),
    nature: t.kinds.sync,
    where: link.url,
    rhythm: t.syncRhythm,
    module: sync.module,
    at: time(link.lastSync),
    journal: { kind: "sync", subject: sync.module },
    durations: durationsOf(runs, "sync", sync.module),
    sync,
  };
  if (link.lastError) return { ...base, status: "fail", error: link.lastError };
  if (!link.lastSync) return { ...base, status: "idle" };
  return {
    ...base,
    status: "ok",
    note: t.syncNote(link.received, link.sent, link.conflicts),
  };
}

function scriptItem(script: KeptScript, t: Labels): Tracked {
  return {
    key: `script:${script.reference}`,
    kind: "script",
    title: script.reference,
    nature: t.kinds.script,
    where: script.moduleName,
    rhythm: t.writtenByAgent,
    module: script.module,
    status: "review",
    at: time(script.createdAt),
    note: `${script.description || t.noDescription}${script.effect === "write" ? ` ${t.scriptWritesShort}` : ""}`,
    script,
  };
}

/** Tous les éléments suivis, dans un ordre stable. */
/** `t` : les libellés de la langue en cours ; un composant passe ceux de `useT()` pour suivre un changement de langue. */
export function tracked(sources: TrackSources, t: Labels = messages().activity): Tracked[] {
  const names = new Map((sources.modules ?? []).map((module) => [module.id, module.name]));
  const moduleName = (id: string) => names.get(id) ?? id;
  return [
    ...(sources.automations ?? []).map((automation) => automationItem(automation, sources, moduleName, t)),
    ...(sources.refreshers ?? []).map((refresher) => refresherItem(refresher, moduleName, t)),
    ...(sources.jobs ?? []).map((job) => jobItem(job, moduleName, t)),
    ...(sources.syncs ?? []).flatMap((sync) => syncItem(sync, sources.runs, moduleName, t) ?? []),
    ...(sources.kept ?? []).filter((script) => script.status === "toValidate").map((script) => scriptItem(script, t)),
  ];
}

export type TrackFilter = "all" | TrackStatus;

/** Les états, ce qui demande un geste d’abord : l’ordre de la barre d’états. */
export const TRACK_STATUSES: readonly TrackStatus[] = ["fail", "review", "run", "ok", "waiting", "paused", "idle"];

export function counts(items: Tracked[]): Record<TrackStatus, number> {
  const count = { ok: 0, fail: 0, run: 0, review: 0, paused: 0, waiting: 0, idle: 0 };
  for (const item of items) count[item.status] += 1;
  return count;
}

export function filtered(items: Tracked[], filter: TrackFilter, module?: string): Tracked[] {
  return items.filter((item) => (filter === "all" || item.status === filter) && (!module || item.module === module));
}

const relative = localRelativeTime({ numeric: "auto" });
const clock = localDateTime({ hour: "2-digit", minute: "2-digit" });
const dayClock = localDateTime({
  day: "numeric",
  month: "short",
  hour: "2-digit",
  minute: "2-digit",
});

/** « il y a 3 min », « dans 12 min », « aujourd’hui à 08:00 », « 26 nov., 08:00 ». */
export function relativeTime(at: number, now = Date.now()): string {
  const seconds = Math.round((at - now) / 1000);
  // L’heure de la page n’avance que toutes les 30 s : un événement tout juste passé peut sembler à venir.
  if (Math.abs(seconds) < 45) return messages().activity.justNow;
  const minutes = Math.round(seconds / 60);
  if (Math.abs(minutes) < 60) return relative.format(minutes, "minute");
  const date = new Date(at);
  if (date.toDateString() === new Date(now).toDateString()) return messages().activity.todayAt(clock.format(date));
  return dayClock.format(date);
}

/** Le déclencheur en clair ; à l’écoute, « À l’écoute depuis 14:02 », avec le jour si ce n’est pas aujourd’hui. */
export function rhythmLabel(automation: Pick<Automation, "trigger" | "listeningSince">, now = new Date()): string {
  if (!automation.listeningSince) return automation.trigger;
  const date = new Date(automation.listeningSince);
  const today = date.toDateString() === now.toDateString();
  return messages().automations.listeningSince((today ? clock : dayClock).format(date));
}

/** La date du pied d’un bloc, selon son état. */
export function whenLabel(item: Tracked, now = Date.now()): string {
  const t = messages().activity;
  if (item.at === null) return item.status === "review" ? t.awaitsApproval : t.never;
  const at = relativeTime(item.at, now);
  if (item.status === "waiting") return item.kind === "job" ? t.created(at) : t.nextRun(at);
  if (item.status === "run") return item.kind === "job" ? t.started(at) : t.rightNow;
  if (item.kind === "sync" && item.status === "fail") return t.lastSuccess(at);
  if (item.kind === "script") return t.kept(at);
  return at;
}

/** « 840 ms », « 1,2 s », « 4 min ». */
export function formatMs(ms: number): string {
  if (ms < 1000) return `${Math.round(ms)} ms`;
  if (ms < 60_000) return `${(ms / 1000).toLocaleString(intlLocale(), { maximumFractionDigits: 1 })} s`;
  return `${(ms / 60_000).toLocaleString(intlLocale(), { maximumFractionDigits: 1 })} min`;
}
