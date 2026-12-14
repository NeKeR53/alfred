/**
 * Faux cœur des tests de la page Activité et de la fiche d’un module : il tient les automatisations de l’espace,
 * les planifications, les webhooks, les états, les tâches, les scripts gardés, le partage et le journal, répond aux
 * commandes comme le cœur et note chaque appel. Les événements ne partent que si le test les émet (`emit`).
 */
import { vi } from "vitest";
import { invoke, onNativeEvent } from "../../lib/native";
import type { AutomationItem } from "../automations/api";
import type { JobItem } from "../jobs/ModuleJobs";
import type { JournalEntry } from "../journal/lines";
import type { RecentRuns } from "../journal/store";
import type { ScheduleItem } from "../schedules/api";
import type { KeptScript } from "../scripts/api";
import type { Freshness, Refresher } from "../states/model";
import type { SyncStatus } from "../teamSync/store";
import type { WebhookItem } from "../webhooks/api";

export interface FakeCore {
  automations: AutomationItem[];
  schedules: ScheduleItem[];
  webhooks: WebhookItem[];
  refreshers: Refresher[];
  freshness: Freshness[];
  jobs: JobItem[];
  kept: KeptScript[];
  syncs: SyncStatus[];
  journal: JournalEntry[];
  runs: RecentRuns;
  secrets: Record<string, string>;
  /** Commandes qui échouent, avec leur message. */
  failing: Record<string, string>;
  calls: Array<{ command: string; args: Record<string, unknown> }>;
}

export const core: FakeCore = {} as FakeCore;
const listeners = new Map<string, Set<(payload: unknown) => void>>();

export function emit(name: string, payload: unknown = null) {
  for (const handler of listeners.get(name) ?? []) handler(payload);
}

/** Nombre d’appels d’une commande depuis le début du test. */
export const callsOf = (command: string) => core.calls.filter((call) => call.command === command);

export function automation(extra: Partial<AutomationItem> = {}): AutomationItem {
  return {
    id: "releve",
    name: "Relevé du matin",
    action: { kind: "steps", steps: [{ function: "banque/relever", input: {} }] },
    summary: "banque/relever",
    trigger: { kind: "cron", cron: "0 8 * * 1-5" },
    enabled: true,
    status: "active",
    problem: null,
    createdBy: "user",
    running: false,
    lastRunAt: null,
    lastStatus: null,
    lastError: null,
    lastTrigger: null,
    nextRunAt: null,
    lastConversation: null,
    scriptFile: null,
    url: null,
    ...extra,
  };
}

export function schedule(extra: Partial<ScheduleItem> = {}): ScheduleItem {
  return {
    module: "factures",
    id: "relance",
    description: "Relance des impayés",
    function: "relancer",
    everyMinutes: 15,
    at: null,
    enabled: true,
    lastRunAt: null,
    lastStatus: null,
    lastError: null,
    nextRunAt: null,
    functionExists: true,
    ...extra,
  };
}

export function refresher(extra: Partial<Refresher> = {}): Refresher {
  return {
    key: "jira/tickets|acme",
    state: "jira/tickets",
    description: "Tickets ouverts",
    params: {},
    instance: "",
    examples: false,
    subscribers: ["page jira/tableau"],
    every: 60,
    incremental: false,
    mode: "subscribed",
    function: "rafraichir",
    running: false,
    runs: 3,
    lastRunAt: Date.now() - 60_000,
    lastError: null,
    failures: 0,
    maxAge: 900,
    ...extra,
  };
}

export function job(extra: Partial<JobItem> = {}): JobItem {
  return {
    id: "j1",
    module: "documentation",
    function: "importer",
    title: "Import des archives",
    step: 3,
    status: "running",
    progress: 0.4,
    message: null,
    error: null,
    attempts: 0,
    cancelRequested: false,
    createdAt: new Date(Date.now() - 6 * 60_000).toISOString(),
    updatedAt: new Date().toISOString(),
    finishedAt: null,
    ...extra,
  };
}

export function resetCore() {
  Object.assign(core, {
    automations: [],
    schedules: [],
    webhooks: [],
    refreshers: [],
    freshness: [],
    jobs: [],
    kept: [],
    syncs: [],
    journal: [],
    runs: {},
    secrets: {},
    failing: {},
    calls: [],
  } satisfies FakeCore);
  listeners.clear();
  vi.mocked(onNativeEvent).mockImplementation((name, handler) => {
    const set = listeners.get(name) ?? new Set();
    set.add(handler);
    listeners.set(name, set);
    return () => set.delete(handler);
  });
  vi.mocked(invoke).mockImplementation(async (command: string, args: Record<string, unknown> = {}) => {
    core.calls.push({ command, args });
    if (core.failing[command]) throw new Error(core.failing[command]);
    switch (command) {
      case "automations.list":
        return { automations: core.automations, functions: [], baseUrl: null, maxAgentMinutes: 120 };
      case "schedules.list":
        return core.schedules;
      case "webhooks.list":
        return core.webhooks;
      case "journal.recentRuns":
        return core.runs;
      case "journal.list":
        return core.journal.filter(
          (entry) =>
            (!args.kind || entry.kind === args.kind) &&
            (!args.subject || entry.subject === args.subject) &&
            (!args.module || entry.subject.startsWith(`${args.module as string}/`)),
        );
      case "states.overview":
        return { refreshers: core.refreshers };
      case "states.freshness":
        return { states: core.freshness };
      case "states.setMaxAge":
        core.freshness = core.freshness.map((row) =>
          row.state === args.name ? { ...row, maxAge: args.seconds as number | null } : row,
        );
        return { states: core.freshness };
      case "jobs.list":
        return core.jobs.filter((item) =>
          args.open ? ["queued", "running", "failed"].includes(item.status) : item.module === args.module,
        );
      case "jobs.cancel":
      case "jobs.resume":
      case "jobs.remove":
        return null;
      case "scripts.list":
        return { kept: core.kept, keepDays: 7, runs: [] };
      case "functions.acceptKept":
      case "scripts.remove":
        return null;
      case "teamSync.status":
        return core.syncs.find((sync) => sync.module === args.module);
      case "teamSync.statuses":
        return (args.modules as string[]).flatMap((module) => core.syncs.filter((sync) => sync.module === module));
      case "teamSync.run":
        return core.syncs.find((sync) => sync.module === args.module);
      case "automations.validate":
      case "automations.setEnabled":
      case "automations.remove":
      case "schedules.setEnabled":
        return null;
      case "schedules.setCadence":
        core.schedules = core.schedules.map((item) => {
          if (`${item.module}/${item.id}` !== args.schedule) return item;
          const declared = item.declared ?? {
            everyMinutes: item.everyMinutes,
            everySeconds: item.everySeconds,
            at: item.at,
          };
          const reset = args.everyMinutes == null && args.everySeconds == null && args.at == null;
          return reset
            ? { ...item, ...declared, declared: null }
            : {
                ...item,
                everyMinutes: args.everyMinutes as number | null,
                everySeconds: args.everySeconds as number | null,
                at: args.at as string | null,
                declared,
              };
        });
        return null;
      case "automations.runNow":
      case "schedules.runNow":
        return { ok: true, output: null };
      case "automations.secret":
        return { secret: core.secrets[args.id as string] ?? "", url: "http://127.0.0.1:14731/automations/x" };
      case "webhooks.secret":
        return { secret: core.secrets[args.hook as string] ?? "" };
      case "webhooks.rotate":
      case "automations.rotate": {
        const key = (args.hook ?? args.id) as string;
        core.secrets[key] = "b".repeat(64);
        return { secret: core.secrets[key] };
      }
      default:
        throw new Error(`Commande inattendue : ${command}`);
    }
  });
}
