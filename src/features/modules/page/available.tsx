/**
 * Modules disponibles dans les marketplaces de modules : leur fiche (en lecture seule) et leur installation, par le
 * parcours d’import existant. Plugins → Modules les liste à côté des modules installés.
 */
import { Download, SquareArrowOutUpRight } from "lucide-react";
import type { DetailSection, StatusMap } from "socle-ui";
import { type AlfredMessages, messages, useT } from "../../../i18n";
import { notify } from "../../../shell/notifications";
import { InstallDialog } from "../dialogs";
import { type CatalogEntry, moduleActions } from "../store";
import { shortList } from "./InstalledTab";
import { openModules, useModulesPage } from "./open";

const icon = { size: 16, "aria-hidden": true } as const;

/** Identifiant de ligne d’un module disponible dans la liste des modules. */
export const availableRowId = (entry: CatalogEntry) => `dispo:${entry.key}`;

/** États d’un module du catalogue, par libellé (la valeur de `inSpace`), dans la langue de `t`. */
export function inSpaceStatuses(t: AlfredMessages): StatusMap {
  const states = t.modules.catalog.states;
  return {
    [states.installed]: { label: states.installed, tone: "success" },
    [states.update]: { label: states.update, tone: "info" },
    [states.own]: { label: states.own, tone: "neutral" },
    [states.available]: { label: states.available, tone: "neutral" },
    [states.conflict]: { label: states.conflict, tone: "warning" },
    [states.unreadable]: { label: states.unreadable, tone: "danger" },
  };
}

/** Où en est ce module du catalogue dans l’espace de travail : un libellé de `t.modules.catalog.states`. */
export function inSpace(entry: CatalogEntry, t: AlfredMessages = messages()): string | null {
  const { module } = entry;
  const states = t.modules.catalog.states;
  if (module.error) return states.unreadable;
  if (module.own) return states.own;
  if (module.installed) return module.version && module.installed !== module.version ? states.update : states.installed;
  if (module.conflict) return states.conflict;
  return null;
}

/** Cadence d’une planification déclarée, en mots. */
function cadence(t: AlfredMessages, schedule: { everyMinutes?: number; everySeconds?: number; at?: string }): string {
  if (schedule.everyMinutes) return t.modules.access.everyMinutes(schedule.everyMinutes);
  if (schedule.everySeconds) return t.modules.access.everySeconds(schedule.everySeconds);
  if (schedule.at) return t.modules.access.dailyAt(schedule.at);
  return t.modules.catalog.onDemand;
}

export const catalogSections = (t: AlfredMessages, { module }: CatalogEntry): DetailSection[] => [
  {
    id: "configuration",
    title: t.modules.catalog.configuration,
    fields: [
      { id: "description", label: t.modules.catalog.description, value: module.description },
      ...(module.skill
        ? [{ id: "skill", label: t.modules.catalog.skill, value: t.modules.catalog.withSkill(module.skill) }]
        : []),
      {
        id: "setup",
        label: t.modules.catalog.setup,
        value: module.clients?.length
          ? t.modules.catalog.accountsAsked(module.clients.length)
          : t.modules.catalog.nothingToSet,
      },
      ...(module.blocked ? [{ id: "blocked", label: t.modules.catalog.import, value: module.blocked }] : []),
      ...(module.error ? [{ id: "error", label: t.modules.catalog.manifest, value: module.error }] : []),
    ],
  },
  {
    id: "pages",
    title: t.modules.contents.pages,
    summary: module.pages?.length ? String(module.pages.length) : undefined,
    empty: t.modules.catalog.noPage,
    content: shortList(
      t.modules.contents.pages,
      (module.pages ?? []).map((page) => ({
        id: page.id,
        title: page.title,
        subtitle: page.description || undefined,
      })),
    ),
  },
  {
    id: "accounts",
    title: t.modules.contents.accounts,
    empty: t.modules.catalog.noAccount,
    content: shortList(
      t.modules.contents.accounts,
      (module.clients ?? []).map((client) => ({
        id: client.id,
        title: client.label || client.id,
        subtitle: client.optional ? t.modules.catalog.optionalAccount : t.modules.catalog.requiredAccount,
      })),
    ),
  },
  {
    id: "functions",
    title: t.modules.contents.functions,
    summary: module.functions?.length ? String(module.functions.length) : undefined,
    empty: t.modules.catalog.noFunction,
    defaultCollapsed: true,
    content: shortList(
      t.modules.contents.functions,
      (module.functions ?? []).map((fn) => ({ id: fn.id, title: fn.id, subtitle: fn.description || undefined })),
    ),
  },
  {
    id: "automations",
    title: t.modules.catalog.automations,
    empty: t.modules.catalog.noAutomation,
    content: shortList(t.modules.catalog.automations, [
      ...(module.schedules ?? []).map((schedule) => ({
        id: `schedule:${schedule.id}`,
        title: schedule.description || schedule.id,
        subtitle: cadence(t, schedule),
      })),
      ...(module.webhooks ?? []).map((webhook) => ({
        id: `webhook:${webhook.id}`,
        title: webhook.description || webhook.id,
        subtitle: t.modules.access.kinds.webhook,
      })),
    ]),
  },
  { id: "share", title: t.modules.catalog.share, empty: t.modules.catalog.shareLater },
  {
    id: "dependencies",
    title: t.modules.catalog.dependencies,
    fields: [
      {
        id: "requires",
        label: t.modules.catalog.requires,
        value: [
          ...(module.requires ?? []).map(
            (requirement) => `${requirement.module}${requirement.minVersion ? ` v${requirement.minVersion}+` : ""}`,
          ),
          ...(module.extends ? [t.modules.catalog.dataOf(module.extends)] : []),
        ].join(", "),
      },
      {
        id: "installs",
        label: t.modules.catalog.alsoImports,
        value: (module.dependencies ?? []).map((step) => `${step.name} v${step.version}`).join(", "),
        hideEmpty: true,
      },
    ],
  },
  { id: "data", title: t.modules.catalog.data, empty: t.modules.catalog.dataLater },
];

export const catalogHeader = (t: AlfredMessages, entry: CatalogEntry, onInstall: (entry: CatalogEntry) => void) => {
  const state = inSpace(entry, t);
  const installed = Boolean(entry.module.installed);
  const reason = entry.module.error
    ? t.modules.catalog.unreadableReason
    : entry.module.own
      ? t.modules.catalog.ownReason
      : installed
        ? t.modules.catalog.installedReason
        : entry.module.conflict
          ? t.modules.catalog.conflictReason
          : (entry.module.blocked ?? undefined);
  return {
    title: entry.module.name || entry.module.id,
    subtitle: t.modules.catalog.subtitle(entry.marketplace.name, entry.module.version),
    status: (state ? inSpaceStatuses(t)[state] : undefined) ?? {
      label: t.modules.catalog.states.available,
      tone: "neutral" as const,
    },
    actions: [
      {
        id: "import",
        label: t.modules.catalog.installAction,
        icon: <Download {...icon} />,
        primary: true,
        disabledReason: reason,
        onPress: () => onInstall(entry),
      },
      ...(installed
        ? [
            {
              id: "open",
              label: t.modules.catalog.openInModules,
              icon: <SquareArrowOutUpRight {...icon} />,
              onPress: () => openModules({ module: entry.module.id }),
            },
          ]
        : []),
      {
        id: "copy",
        label: t.modules.catalog.copyAddress,
        kind: "copy" as const,
        copyValue: entry.marketplace.url,
      },
    ],
  };
};

/** Fenêtre « Importer » d’un module disponible ; à la fin, la fiche suit le module installé. */
export function InstallFlow({ entry, onClose }: { entry: CatalogEntry; onClose: () => void }) {
  const t = useT();
  return (
    <InstallDialog
      module={entry.module}
      marketplace={entry.marketplace}
      onClose={onClose}
      onConfirm={async () => {
        await moduleActions.install(entry.marketplace.id, entry.module.id, entry.module.version);
        onClose();
        useModulesPage.setState({ installed: entry.module.id });
        notify({
          title: t.modules.catalog.installed(entry.module.name),
          description: t.modules.catalog.installedHint,
          tone: "success",
          action: { label: t.modules.store.openCard, run: () => openModules({ module: entry.module.id }) },
        });
      }}
    />
  );
}
