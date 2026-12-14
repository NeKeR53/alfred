/**
 * Rubrique « Activité » de la fiche d’un module : tout ce qu’il lance de lui-même, comme la page Activité, et ce qui
 * s’y règle. Une section par planification (active ou en pause, son rythme, sa dernière exécution, la suivante, et
 * les actions de la page Activité), une par webhook (dernier appel, adresse, secret), ses valeurs relues (âge
 * maximal) et ses tâches de fond. Une première section ouvre la page Activité, filtrée sur le module, pour les
 * exécutions récentes.
 *
 * Chemin de chargement : les planifications et les webhooks que la coquille connaît déjà (`snapshot.modules`)
 * s’affichent tout de suite, avec leur rythme déclaré ; leur état vient des lectures partagées de la page Activité
 * (`automationsStore`, `runsStore`, `statesStore`, `jobsStore`), sans appel par ligne. Tant qu’elles n’ont pas
 * répondu, l’état dit « Lecture en cours… » et rien ne se règle ; une lecture en échec le dit à la place.
 *
 * Écrire : le rythme et la pause changent tout de suite, et reviennent si le cœur refuse. Le rythme choisi est gardé
 * dans la base d’Alfred (`schedules.setCadence`) : `module.json` ne change pas, un module importé se règle aussi.
 */
import { Activity } from "lucide-react";
import type { Setting, SettingsSection } from "socle-ui";
import { type AlfredMessages, useT } from "../../../i18n";
import type { ModuleSummary } from "../../../lib/types";
import { useRetain } from "../../../shell/domainStore";
import { automationActions, setAutomationEnabled } from "../../activity/actions";
import { openActivity } from "../../activity/open";
import { relativeTime } from "../../activity/track";
import { useNow } from "../../activity/useNow";
import type { Automation } from "../../automations/model";
import { automationsStore, useAutomations } from "../../automations/store";
import { useJobsSection } from "../../jobs/ModuleJobs";
import { type Cadence, cadence, type ScheduleItem, setScheduleCadence, spokenTime } from "../../schedules/api";
import { ageOptions } from "../../states/model";
import { chooseMaxAge, statesStore } from "../../states/store";

const icon = { size: 16, "aria-hidden": true } as const;

type Labels = AlfredMessages["modules"]["creation"]["activity"];

/** Rythmes proposés : quelques intervalles, puis une heure par demi-heure. */
const SECONDS = [5, 10, 15, 30];
const MINUTES = [1, 2, 5, 10, 15, 30, 60, 120, 180, 360, 720, 1440];
const HOURS = Array.from(
  { length: 48 },
  (_, index) => `${String(Math.floor(index / 2)).padStart(2, "0")}:${index % 2 ? "30" : "00"}`,
);

const MODULE = "module";

/** Identifiant d’un rythme dans le menu : « s:10 », « m:15 », « at:08:00 ». */
export function cadenceId(value: Cadence): string {
  if (value.at) return `at:${value.at}`;
  if (value.everySeconds) return `s:${value.everySeconds}`;
  return `m:${value.everyMinutes ?? 0}`;
}

function parseCadence(id: string): Cadence {
  if (id.startsWith("at:")) return { everyMinutes: null, everySeconds: null, at: id.slice(3) };
  if (id.startsWith("s:")) return { everyMinutes: null, everySeconds: Number(id.slice(2)), at: null };
  return { everyMinutes: Number(id.slice(2)), everySeconds: null, at: null };
}

const capitalized = (text: string) => text.replace(/^./, (first) => first.toUpperCase());

/**
 * Le menu des rythmes : les intervalles, puis les heures ; celui du module en tête de son groupe, à sa place (il n’y
 * figure pas deux fois). Le rythme en cours y est, même hors des valeurs proposées.
 */
function cadenceOptions(t: Labels, declared: Cadence, current: Cadence) {
  const intervals: Cadence[] = [
    ...SECONDS.map((seconds) => ({ everyMinutes: null, everySeconds: seconds, at: null })),
    ...MINUTES.map((minutes) => ({ everyMinutes: minutes, everySeconds: null, at: null })),
  ];
  const hours: Cadence[] = HOURS.map((at) => ({ everyMinutes: null, everySeconds: null, at }));
  const own = cadenceId(declared);
  const known = new Set([...intervals, ...hours].map(cadenceId));
  if (!known.has(cadenceId(current)) && cadenceId(current) !== own) (current.at ? hours : intervals).push(current);
  const options = (values: Cadence[], label: (value: Cadence) => string) =>
    values.filter((value) => cadenceId(value) !== own).map((value) => ({ id: cadenceId(value), label: label(value) }));
  const fromModule = { id: MODULE, label: t.moduleCadence(cadence(declared)) };
  const interval = options(intervals, (value) => capitalized(cadence(value)));
  const daily = options(hours, (value) => spokenTime(value.at ?? ""));
  return [
    { title: t.intervals, options: declared.at ? interval : [fromModule, ...interval] },
    { title: t.daily, options: declared.at ? [fromModule, ...daily] : daily },
  ];
}

/** Change le rythme d’une planification : la fiche et Activité le montrent tout de suite ; retour si le cœur refuse. */
export async function chooseCadence(item: ScheduleItem, next: Cadence | null): Promise<void> {
  const declared: Cadence = item.declared ?? {
    everyMinutes: item.everyMinutes,
    everySeconds: item.everySeconds,
    at: item.at,
  };
  const applied = next ?? declared;
  const same = cadenceId(applied) === cadenceId(declared);
  const rollback = automationsStore.patch((data) => ({
    ...data,
    schedules: data.schedules.map((other) =>
      other.module === item.module && other.id === item.id
        ? {
            ...other,
            everyMinutes: applied.everyMinutes,
            everySeconds: applied.everySeconds ?? null,
            at: applied.at,
            declared: same ? null : declared,
          }
        : other,
    ),
  }));
  try {
    await setScheduleCadence(`${item.module}/${item.id}`, same ? null : applied);
  } catch (failure) {
    rollback();
    throw failure;
  }
}

/** Dernière exécution, en clair. */
function lastRun(t: Labels, automation: Automation, now: number): string {
  if (automation.running) return t.running;
  if (!automation.lastRunAt) return t.never;
  const when = relativeTime(new Date(automation.lastRunAt).getTime(), now);
  return automation.lastStatus === "error" ? t.failed(when, automation.lastError ?? "") : t.succeeded(when);
}

/** Section d’une planification : la pause, le rythme, la dernière exécution, et les actions de la page Activité. */
function scheduleSection(
  t: Labels,
  declaration: ModuleSummary["schedules"][number],
  automation: Automation | undefined,
  item: ScheduleItem | undefined,
  pending: string | null,
  now: number,
): SettingsSection {
  const declared: Cadence = {
    everyMinutes: declaration.everyMinutes ?? null,
    everySeconds: declaration.everySeconds ?? null,
    at: declaration.at ?? null,
  };
  const title = declaration.description || declaration.id;
  if (!automation || !item)
    return {
      id: `schedule:${declaration.id}`,
      title,
      settings: [
        { id: "cadence", type: "info", label: t.cadence, value: capitalized(cadence(declared)) },
        { id: "state", type: "info", label: t.lastRun, value: pending ?? t.loading },
      ],
    };
  const current: Cadence = { everyMinutes: item.everyMinutes, everySeconds: item.everySeconds, at: item.at };
  const moduleCadence = item.declared ?? current;
  const next = automation.nextRunAt ? relativeTime(new Date(automation.nextRunAt).getTime(), now) : null;
  const settings: Setting[] = [
    {
      id: "active",
      type: "switch",
      label: t.active,
      description: automation.status === "active" ? (next ? t.nextRun(next) : undefined) : t.paused,
      value: automation.status === "active",
      isDisabled: !automation.can.toggle,
      onChange: (enabled: boolean) => setAutomationEnabled(automation, enabled),
    },
    {
      id: "cadence",
      type: "select",
      label: t.cadence,
      value: item.declared ? cadenceId(current) : MODULE,
      options: cadenceOptions(t, moduleCadence, current),
      onChange: (id: string) => chooseCadence(item, id === MODULE ? null : parseCadence(id)),
    },
    // Un rythme choisi ici : celui du module reste dit, `module.json` n’a pas changé.
    ...(item.declared
      ? [{ id: "planned", type: "info" as const, label: t.planned, value: capitalized(cadence(item.declared)) }]
      : []),
    { id: "last", type: "info", label: t.lastRun, value: lastRun(t, automation, now) },
    ...(automation.problem
      ? [{ id: "problem", type: "info" as const, label: t.toFix, value: automation.problem }]
      : []),
  ];
  return {
    id: `schedule:${declaration.id}`,
    title,
    // La pause a son interrupteur : l’action « Mettre en pause » ne se répète pas.
    actions: automationActions(automation, {
      openJournal: () => openActivity({ history: automation.journal }),
    }).filter((action) => action.id !== "toggle" && action.id !== "module"),
    settings,
  };
}

/** Section d’un webhook : son dernier appel, son adresse, et la gestion de son secret. */
function webhookSection(
  t: Labels,
  serverStopped: string,
  declaration: ModuleSummary["webhooks"][number],
  automation: Automation | undefined,
  pending: string | null,
  now: number,
): SettingsSection {
  const title = declaration.description || declaration.id;
  if (!automation)
    return {
      id: `webhook:${declaration.id}`,
      title,
      settings: [{ id: "last", type: "info", label: t.lastCall, value: pending ?? t.loading }],
    };
  return {
    id: `webhook:${declaration.id}`,
    title,
    actions: automationActions(automation, {
      openJournal: () => openActivity({ history: automation.journal }),
    }).filter((action) => action.id !== "module"),
    settings: [
      { id: "last", type: "info", label: t.lastCall, value: lastRun(t, automation, now) },
      { id: "url", type: "info", label: t.address, value: automation.url ?? serverStopped },
      ...(automation.problem
        ? [{ id: "problem", type: "info" as const, label: t.toFix, value: automation.problem }]
        : []),
    ],
  };
}

/** Valeurs que le module fait relire : l’âge maximal de chacune, et où en est sa relecture. */
function useStatesSection(module: string, t: Labels, now: number): SettingsSection | null {
  useRetain(statesStore);
  const data = statesStore.useStore((state) => state.data);
  const declared = (data?.freshness ?? []).filter((row) => row.module === module);
  if (declared.length === 0) return null;
  return {
    id: "states",
    title: t.states,
    description: t.statesHint,
    settings: declared.map((row) => {
      const refreshers = (data?.refreshers ?? []).filter((refresher) => refresher.state === row.state);
      const failed = refreshers.find((refresher) => refresher.lastError);
      const last = Math.max(0, ...refreshers.map((refresher) => refresher.lastRunAt ?? refresher.checkedAt ?? 0));
      const status = refreshers.some((refresher) => refresher.running)
        ? t.stateRunning
        : failed?.lastError
          ? failed.lastError
          : last
            ? t.stateRead(relativeTime(last, now))
            : t.stateIdle;
      return {
        id: `state:${row.state}`,
        type: "select" as const,
        label: row.description || row.state,
        description: status,
        value: row.maxAge ? String(row.maxAge) : "default",
        options: ageOptions(row),
        onChange: (id: string) => chooseMaxAge(row.state, !id || id === "default" ? null : Number(id)),
      };
    }),
  };
}

/** L’état d’une ligne en mots, jamais en étiquette grise : seules l’attente, l’échec ou le travail en cours en ont une. */
function withoutNeutralTags(section: SettingsSection): SettingsSection {
  return {
    ...section,
    settings: section.settings?.map((setting) => {
      if (setting.type !== "item" || !setting.tags?.some((tag) => !tag.tone || tag.tone === "neutral")) return setting;
      const neutral = setting.tags.filter((tag) => !tag.tone || tag.tone === "neutral").map((tag) => tag.label);
      return {
        ...setting,
        description: [...neutral, setting.description].filter(Boolean).join(" · "),
        tags: setting.tags.filter((tag) => tag.tone && tag.tone !== "neutral"),
      };
    }),
  };
}

/** Les sections de la rubrique Activité de la fiche du module. */
export function useModuleActivitySections(module: ModuleSummary): SettingsSection[] {
  const labels = useT();
  const t = labels.modules.creation.activity;
  const { automations, data, error } = useAutomations(module.id);
  const jobs = useJobsSection(module.id);
  const now = useNow();
  const states = useStatesSection(module.id, t, now);
  const pending = error ? labels.automations.notRead(error) : null;
  const find = (key: string) => automations?.find((automation) => automation.key === key);
  const sections: SettingsSection[] = [
    ...module.schedules.map((declaration) =>
      scheduleSection(
        t,
        declaration,
        find(`schedule:${module.id}/${declaration.id}`),
        data?.schedules.find((item) => item.module === module.id && item.id === declaration.id),
        pending,
        now,
      ),
    ),
    ...module.webhooks.map((declaration) =>
      webhookSection(
        t,
        labels.activity.actions.serverStopped,
        declaration,
        find(`webhook:${module.id}/${declaration.id}`),
        pending,
        now,
      ),
    ),
    ...(states ? [states] : []),
    ...(jobs ? [withoutNeutralTags(jobs)] : []),
  ];
  const overview: SettingsSection = {
    id: "activity",
    title: t.overview,
    ...(sections.length === 0 ? { emptyMessage: t.nothing } : {}),
    settings:
      sections.length === 0
        ? []
        : [
            {
              id: "open",
              type: "action",
              label: t.overview,
              description: t.overviewHint,
              action: {
                id: "open",
                label: t.openActivity,
                icon: <Activity {...icon} />,
                onPress: () => openActivity({ module: module.id }),
              },
            },
          ],
  };
  return [overview, ...sections];
}
