/**
 * Onglet Modules de la page Plugins (recette « Liste et fiche ») : les modules de l’espace en tableau, et la fiche
 * du module choisi dans le panneau de détail, en sections fixes, dans le même ordre pour tous.
 */
import { Activity, Download, FolderX, KeyRound, Link2, Plus, RefreshCw, SquareArrowOutUpRight } from "lucide-react";
import { type ReactNode, useEffect, useMemo, useState } from "react";
import {
  type Action,
  type DetailField,
  type DetailSection,
  Drawer,
  List,
  type ListItemData,
  ListPage,
  type ListPageColumn,
  type ListPageFilter,
  type StatusMap,
  type TableRowAction,
} from "socle-ui";
import { type AlfredMessages, useT } from "../../../i18n";
import type { ModuleSummary, Snapshot } from "../../../lib/types";
import { applyLayoutChange } from "../../../shell/navigationEditing";
import { setModuleHidden } from "../../../shell/navigationLayout";
import { notify } from "../../../shell/notifications";
import { useShell } from "../../../shell/store";
import { openActivity } from "../../activity/open";
import { STATUS as ACCOUNT_STATUS } from "../../clients/useClients";
import { openOnboarding } from "../../setup/Onboarding";
import { ModuleExportDialog } from "../../space/ModuleDataDialog";
import { elementPolicyText, type UpdatePolicy, usePolicies } from "../../updates/policy";
import { policyField } from "../../updates/policyField";
import { errorMessage } from "../api";
import { PublishDialog, PublishManyDialog, UninstallDialog, UpdateAllDialog, UpdateDialog } from "../dialogs";
import { MergeDialog, modulePages, SplitDialog } from "../reorganize";
import { type CatalogEntry, countPendingUpdates, type ModuleOverview, moduleActions, useModules } from "../store";
import { availableRowId, catalogHeader, catalogSections, InstallFlow, inSpace, inSpaceStatuses } from "./available";
import { AddMarketplaceDialog, ShareLinkDialog } from "./dialogs";
import { ModuleSettingsDialog } from "./ModuleSettings";
import { openModules, useModulesPage } from "./open";
import { installedSummary } from "./summary";

const icon = { size: 16, "aria-hidden": true } as const;
const NO_MODULES: ModuleSummary[] = [];

type Opened =
  | { kind: "update"; module: string }
  | { kind: "uninstall" | "publish" | "merge" | "split" | "export" | "share" | "settings"; module: ModuleSummary }
  | { kind: "updateAll" }
  | { kind: "publishMany" };

interface Row {
  id: string;
  name: string;
  origin: string;
  version: string;
  status: string;
  share: string | null;
  /** Module disponible dans un marketplace, pas installé. */
  available?: CatalogEntry;
  [key: string]: unknown;
}

/** D’où vient un module, en quelques mots. */
export function originLabel(t: AlfredMessages, module: ModuleOverview): string {
  if (module.origin.kind === "marketplace") return t.modules.installed.fromMarketplace(module.origin.name ?? "").trim();
  if (module.origin.kind === "detached") return t.modules.installed.detached;
  return t.modules.installed.local;
}

/** État du partage en équipe, en un mot ; `null` pour un module qui ne partage rien. */
export function shareLabel(t: AlfredMessages, module: ModuleOverview): string | null {
  const states = t.modules.installed.shareStates;
  if (!module.share) return null;
  if (!module.share.linked) return states.unlinked;
  return module.share.lastError ? states.failed : states.shared;
}

/** États du partage, par libellé (la valeur de `shareLabel`). */
function shareStatuses(t: AlfredMessages): StatusMap {
  const states = t.modules.installed.shareStates;
  return {
    [states.shared]: { label: states.shared, tone: "success" },
    [states.failed]: { label: states.failed, tone: "danger" },
    [states.unlinked]: { label: states.unlinked, tone: "neutral" },
  };
}

/** Cadence d’une planification, en mots. */
function cadence(t: AlfredMessages, schedule: ModuleSummary["schedules"][number]): string {
  if (schedule.everyMinutes) return t.modules.access.everyMinutes(schedule.everyMinutes);
  if (schedule.everySeconds) return t.modules.access.everySeconds(schedule.everySeconds);
  if (schedule.at) return t.modules.access.dailyAt(schedule.at);
  return t.modules.catalog.onDemand;
}

/**
 * Courte liste dans une section de la fiche : `List` sans traits (D-400). Le libellé d’une ligne de propriété tient
 * dans 96 px : un nom de page ou d’automatisation y passerait sur plusieurs lignes. `undefined` sans élément, pour
 * que la section dise son texte vide.
 */
export function shortList(
  label: string,
  items: ListItemData[],
  itemActions?: (item: ListItemData) => TableRowAction[],
): ReactNode {
  if (items.length === 0) return undefined;
  return (
    <List label={label} items={items} dividers={false} selectionMode="none" {...(itemActions ? { itemActions } : {})} />
  );
}

/** Ouvre la première section du menu d’un module. */
function openSectionOf(snapshot: Snapshot | null | undefined, module: string): (() => void) | undefined {
  const section = snapshot?.sections.find((candidate) => candidate.module === module && !candidate.hidden);
  if (!section) return undefined;
  return () => useShell.getState().setView({ kind: "section", id: section.id });
}

const NO_ENTRIES: CatalogEntry[] = [];

/** Change la politique d’un module : effet immédiat dans la liste des mises à jour, retour si le cœur refuse. */
async function setModulePolicy(module: string, next: UpdatePolicy | null) {
  const patch = (own: UpdatePolicy | null | undefined) =>
    useModules.setState((state) => ({
      updates: state.updates.map((update) =>
        update.module === module
          ? { ...update, ownPolicy: own, policy: own ?? update.inheritedPolicy, pinned: own === "blocked" }
          : update,
      ),
    }));
  const before = useModules.getState().updates.find((update) => update.module === module)?.ownPolicy;
  patch(next);
  if (!(await usePolicies.getState().set({ scope: "module", id: module }, next))) patch(before);
}

export function useInstalledTab(): { main: ReactNode; detail: ReactNode } {
  const t = useT();
  const m = t.modules.installed;
  const SHARE_STATUSES = shareStatuses(t);
  const overview = useModules((state) => state.overview);
  const updates = useModules((state) => state.updates);
  const marketplaces = useModules((state) => state.marketplaces);
  const accounts = useModules((state) => state.accounts);
  const python = useModules((state) => state.python);
  const folders = useModules((state) => state.folders);
  const loading = useModules((state) => state.loading);
  const error = useModules((state) => state.error);
  const updatedAt = useModules((state) => state.updatedAt);
  const checking = useModules((state) => state.checking);
  const snapshot = useShell((state) => state.snapshot);
  const modules = snapshot?.modules ?? NO_MODULES;
  const selected = useModulesPage((state) => state.installed);
  // Le catalogue ne compte ici que s’il propose un module à installer : sinon son arrivée ne redessine rien.
  const catalog = useModules((state) =>
    state.catalog?.some((entry) => !entry.module.installed && !entry.module.own) ? state.catalog : undefined,
  );
  const [opened, setOpened] = useState<Opened | null>(null);

  /**
   * Politique de mise à jour d’un module importé : la sienne (figé = Bloquée), ou celle de son marketplace. Lue dans
   * la réponse groupée des mises à jour ; un choix s’affiche tout de suite et revient si le cœur refuse.
   */
  const modulePolicyField = (module: ModuleOverview) => {
    const update = updates.find((candidate) => candidate.module === module.module);
    const inherited = update?.inheritedPolicy ?? "manual";
    const own = update?.ownPolicy ?? undefined;
    return policyField({
      t,
      label: module.name,
      value: elementPolicyText(t, { own, inherited, effective: own ?? inherited }),
      selected: own,
      inherited,
      onChange: (next) => void setModulePolicy(module.module, next),
    });
  };

  /** Ce que suit un module de marketplace : sa version exacte (Bloquée), ou sa version majeure. */
  const rangeField = (module: ModuleOverview) => {
    const update = updates.find((candidate) => candidate.module === module.module);
    if (!update) return [];
    const [major, minor] = update.current.split(".");
    const line = major === "0" ? `0.${minor}` : (major ?? "");
    return [
      {
        id: "range",
        label: t.modules.skillsTab.follows,
        value: update.policy === "blocked" ? m.exactVersion(update.current) : m.majorLine(line),
      },
    ];
  };

  /** Une version plus récente que la politique n’applique pas : bloquée, ou en attente d’accord. */
  const updateFields = (module: ModuleOverview) => {
    const update = updates.find((candidate) => candidate.module === module.module);
    if (!update?.available || update.blocked) return [];
    if (update.pinned) return [{ id: "held", label: t.modules.skillsTab.update, value: m.held(update.available) }];
    const others = update.approval?.filter((reason) => !reason.startsWith("nouvelle version majeure")) ?? [];
    if (update.major)
      return [
        {
          id: "approval",
          label: t.modules.skillsTab.update,
          value: m.majorApproval(update.available, others.join(", ")),
        },
      ];
    if (update.policy === "auto" && update.approval?.length)
      return [
        {
          id: "approval",
          label: t.modules.skillsTab.update,
          value: m.approval(update.available, update.approval.join(", ")),
        },
      ];
    return [];
  };
  const [installing, setInstalling] = useState<CatalogEntry | null>(null);
  const [adding, setAdding] = useState(false);

  // Les modules disponibles viennent du catalogue des marketplaces, lu à la première ouverture ; un marketplace
  // injoignable n’ajoute rien, et les modules installés restent affichés.
  useEffect(() => {
    if (useModules.getState().catalog === undefined) void useModules.getState().loadCatalog();
  }, []);

  const chosen = overview?.find((module) => module.module === selected);
  const summary = modules.find((module) => module.id === selected);
  useEffect(() => {
    if (selected) void useModules.getState().loadFolders(selected);
  }, [selected]);

  // Sans module disponible, la même liste vide : l’arrivée du catalogue ne redessine pas les lignes.
  const available = useMemo(() => {
    const found = (catalog ?? []).filter((entry) => !entry.module.installed && !entry.module.own);
    return found.length ? found : NO_ENTRIES;
  }, [catalog]);
  const rows: Row[] | undefined = useMemo(
    () =>
      overview && [
        ...overview.map((module) => ({
          id: module.module,
          name: module.name,
          origin: originLabel(t, module),
          version: module.version,
          status: module.status.label,
          share: shareLabel(t, module),
        })),
        ...available.map((entry) => ({
          id: availableRowId(entry),
          name: entry.module.name || entry.module.id,
          origin: t.modules.installed.fromMarketplace(entry.marketplace.name),
          version: entry.module.version ?? "",
          status: inSpace(entry, t) ?? t.modules.catalog.states.available,
          share: null,
          available: entry,
        })),
      ],
    [t, overview, available],
  );
  const statuses: StatusMap = useMemo(
    () => ({
      ...inSpaceStatuses(t),
      ...Object.fromEntries((overview ?? []).map((module) => [module.status.label, module.status])),
    }),
    [t, overview],
  );
  const distinct = (values: Array<string | null | undefined>) =>
    [...new Set(values.filter((value): value is string => Boolean(value)))].map((value) => ({
      id: value,
      label: value,
    }));
  const columns: ListPageColumn<Row>[] = [
    { id: "name", label: t.modules.marketplaces.name },
    { id: "origin", label: t.modules.skillsTab.origin },
    // Une version se lit comme un nombre : alignée à droite (le texte « 2.4.0 » s’affiche tel quel).
    { id: "version", label: t.modules.dialogs.version, type: "number", sortable: false },
    { id: "status", label: t.modules.accounts.status, type: "status", statuses },
    { id: "share", label: m.share, type: "status", statuses: SHARE_STATUSES },
  ];
  const filters: ListPageFilter<Row>[] = [
    {
      id: "origin",
      label: t.modules.skillsTab.origin,
      allLabel: t.modules.skillsTab.allOrigins,
      options: distinct(rows?.map((row) => row.origin) ?? []),
    },
    {
      id: "status",
      label: t.modules.accounts.status,
      allLabel: m.allStates,
      options: distinct(rows?.map((row) => row.status) ?? []),
    },
    {
      id: "share",
      label: m.share,
      allLabel: m.allShares,
      options: distinct(rows?.map((row) => row.share) ?? []),
    },
  ];

  const pending = countPendingUpdates(updates);
  const select = (id: string | null) => useModulesPage.setState({ installed: id });
  const nameOf = (id: string) => overview?.find((module) => module.module === id)?.name ?? id;
  const failed = (title: string) => (failure: unknown) =>
    notify({ title, description: errorMessage(failure), tone: "error" });

  /** Actions d’un module, dans « … » : version, publication, organisation, données, puis retirer. */
  const menuActions = (module: ModuleOverview, summary: ModuleSummary | undefined): Action[] => {
    const imported = module.origin.kind === "marketplace";
    const local = !imported;
    return [
      ...(summary
        ? [
            {
              id: "settings",
              label: m.settings,
              onPress: () => setOpened({ kind: "settings", module: summary }),
            },
          ]
        : []),
      { id: "configure", label: m.configure, onPress: () => openOnboarding(module.module, "intro") },
      ...(imported
        ? [
            ...(updates.find((update) => update.module === module.module)?.rollback
              ? [
                  {
                    id: "rollback",
                    label: m.rollback,
                    confirm: {
                      title: m.rollbackTitle(module.name),
                      message: m.rollbackHint,
                      confirmLabel: m.rollbackConfirm,
                    },
                    onPress: () =>
                      moduleActions
                        .rollback(module.module)
                        .then(
                          (result) => notify({ title: m.rolledBack(module.name, result.to), tone: "success" }),
                          failed(t.modules.skillsTab.rollbackFailed),
                        ),
                  } satisfies Action,
                ]
              : []),
            {
              id: "detach",
              label: m.detach,
              confirm: {
                title: m.detachTitle(module.name),
                message: m.detachHint,
                confirmLabel: m.detachConfirm,
              },
              onPress: () => moduleActions.detach(module.module).catch(failed(m.detachFailed)),
            },
            ...(module.origin.edited
              ? []
              : [
                  {
                    id: "edit",
                    label: m.edit,
                    confirm: {
                      title: m.editTitle(module.name),
                      message: m.editHint(module.origin.name),
                      confirmLabel: m.editConfirm,
                    },
                    onPress: () => moduleActions.allowEdits(module.module).catch(failed(m.editFailed)),
                  },
                ]),
          ]
        : []),
      ...(summary && (local || module.origin.edited)
        ? [{ id: "publish", label: m.publish, onPress: () => setOpened({ kind: "publish", module: summary }) }]
        : []),
      ...(summary && local
        ? [
            { id: "merge", label: m.merge, onPress: () => setOpened({ kind: "merge", module: summary }) },
            { id: "split", label: m.split, onPress: () => setOpened({ kind: "split", module: summary }) },
          ]
        : []),
      ...(summary
        ? [
            {
              id: "export",
              label: m.export,
              onPress: () => setOpened({ kind: "export", module: summary }),
            },
          ]
        : []),
      ...(summary
        ? [
            {
              id: "uninstall",
              label: imported ? m.uninstall : m.delete,
              onPress: () => setOpened({ kind: "uninstall", module: summary }),
            },
          ]
        : []),
    ];
  };

  const main = (
    <ListPage<Row>
      title={m.title}
      description={m.description}
      storageId="modules/installes"
      rows={rows}
      columns={columns}
      itemName={m.itemName}
      summary={overview ? installedSummary(overview, t) : undefined}
      filters={filters}
      search={{ label: m.search }}
      selectedId={selected}
      onSelect={(row) => select(row?.id ?? null)}
      rowActions={(row) => {
        const entry = row.available;
        if (entry)
          return [
            {
              id: "install",
              label: m.install,
              icon: <Download {...icon} />,
              disabledReason:
                entry.module.blocked ?? (entry.module.conflict || entry.module.error ? m.cannotInstall : undefined),
              onPress: () => setInstalling(entry),
            },
          ];
        const module = overview?.find((candidate) => candidate.module === row.id);
        return module
          ? menuActions(
              module,
              modules.find((candidate) => candidate.id === row.id),
            )
          : [];
      }}
      actions={[
        {
          id: "add-marketplace",
          label: t.modules.marketplaces.addModules,
          icon: <Plus {...icon} />,
          primary: true,
          onPress: () => setAdding(true),
        },
        {
          id: "check",
          label: checking ? t.modules.skillsTab.checking : m.check,
          isDisabled: checking,
          onPress: () => useModules.getState().check(),
        },
        ...(pending > 0
          ? [
              {
                id: "update-all",
                label: m.updateAll(pending),
                onPress: () => setOpened({ kind: "updateAll" }),
              },
            ]
          : []),
        ...(modules.some((module) => !module.readOnly)
          ? [{ id: "publish-many", label: m.publishMany, onPress: () => setOpened({ kind: "publishMany" }) }]
          : []),
      ]}
      empty={{
        title: t.modules.marketplaces.noModule,
        description: m.emptyHint,
      }}
      isLoading={loading && rows !== undefined}
      hasError={error !== undefined}
      onRetry={() => useModules.getState().reload()}
      updatedAt={updatedAt}
      onActionError={(_action, failure) => failed(t.modules.accounts.actionFailed)(failure)}
    />
  );

  const sections = (module: ModuleOverview, summary: ModuleSummary | undefined): DetailSection[] => {
    const pages = modulePages(snapshot, module.module);
    const needs = accounts?.clients.needs.filter((need) => need.module === module.module) ?? [];
    const functions = snapshot?.functions.filter((fn) => fn.module === module.module) ?? [];
    const schedules = summary?.schedules ?? [];
    const webhooks = summary?.webhooks ?? [];
    const env = python.find((candidate) => candidate.module === module.module);
    const granted = folders[module.module];
    const share = module.share;
    const sectionOfPage = (reference: string) =>
      snapshot?.sections.find((candidate) => candidate.pages.some((item) => item.reference === reference));
    return [
      {
        id: "configuration",
        title: t.modules.catalog.configuration,
        fields: [
          {
            id: "enabled",
            label: m.enabled,
            value: module.hidden ? m.no : m.yes,
            action: {
              type: "switch",
              isSelected: !module.hidden,
              onChange: (on) => void applyLayoutChange((current) => setModuleHidden(current, module.module, !on)),
            },
          },
          {
            id: "setup",
            label: t.modules.catalog.setup,
            value: module.setup.ready ? m.setupDone : m.stepsLeft(module.setup.left, module.setup.total),
            action: {
              type: "link",
              label: module.setup.ready ? m.review : m.resume,
              onPress: () => openOnboarding(module.module, module.setup.ready ? "intro" : "resume"),
            },
          },
          ...(module.origin.kind === "marketplace" ? [modulePolicyField(module), ...rangeField(module)] : []),
          ...updateFields(module),
          ...(module.update?.blocked
            ? [
                {
                  id: "blocked",
                  label: t.modules.skillsTab.update,
                  value: m.blocked(module.update.available ?? "", module.update.blocked),
                },
              ]
            : []),
          ...(module.update?.sourceMissing
            ? [
                {
                  id: "source",
                  label: t.modules.marketplaces.marketplace,
                  value: m.sourceMissing,
                },
              ]
            : []),
          ...(module.update?.locallyModified || module.update?.edited
            ? [{ id: "edited", label: m.changes, value: t.modules.skillsTab.kept }]
            : []),
          ...module.publications.map((publication, index) => ({
            id: `publication-${index}`,
            label: m.published,
            value: m.publication(publication.version, publication.marketplaceName, publication.modified),
          })),
        ],
      },
      {
        id: "pages",
        title: t.modules.contents.pages,
        summary: pages.length ? String(pages.length) : undefined,
        empty: t.modules.catalog.noPage,
        content: shortList(
          t.modules.contents.pages,
          pages.map((page) => {
            const section = sectionOfPage(page.reference);
            return { id: page.reference, title: page.title, meta: section?.label ?? t.modules.lists.settings };
          }),
          (item) => {
            const section = sectionOfPage(item.id);
            return section && !section.hidden
              ? [
                  {
                    icon: <SquareArrowOutUpRight {...icon} />,
                    label: m.open(item.title),
                    onPress: () => {
                      useShell.getState().setActiveTab(section.id, item.id);
                      useShell.getState().setView({ kind: "section", id: section.id });
                    },
                  },
                ]
              : [];
          },
        ),
      },
      {
        id: "accounts",
        title: t.modules.contents.accounts,
        summary: needs.length ? String(needs.length) : undefined,
        empty: accounts ? t.modules.catalog.noAccount : t.modules.contents.accountsLoading,
        actions: needs.length
          ? [
              {
                id: "see",
                label: m.seeAccounts,
                icon: <KeyRound {...icon} />,
                onPress: () => openModules({ tab: "accounts" }),
              },
            ]
          : undefined,
        content: shortList(
          t.modules.contents.accounts,
          needs.map((need) => {
            const client = accounts?.clients.clients.find((candidate) => candidate.id === need.client);
            return {
              id: need.key,
              title: need.label,
              // Le statut d’un élément de `List` se place sur sa deuxième ligne : elle nomme le service relié.
              subtitle: client ? client.label || client.id : m.noService,
              status: client ? ACCOUNT_STATUS[client.status] : { label: m.toLink, tone: "pending" as const },
            };
          }),
        ),
      },
      {
        id: "functions",
        title: t.modules.contents.functions,
        summary: functions.length ? String(functions.length) : undefined,
        empty: t.modules.catalog.noFunction,
        defaultCollapsed: true,
        content: shortList(
          t.modules.contents.functions,
          functions.map((fn) => ({ id: fn.reference, title: fn.id, subtitle: fn.description || undefined })),
        ),
      },
      {
        id: "automations",
        title: t.modules.catalog.automations,
        summary: schedules.length + webhooks.length ? String(schedules.length + webhooks.length) : undefined,
        empty: t.modules.catalog.noAutomation,
        // Le suivi (état, relance, journal) est dans la page Activité, filtrée sur ce module.
        actions:
          schedules.length + webhooks.length
            ? [
                {
                  id: "activity",
                  label: m.followInActivity,
                  icon: <Activity {...icon} />,
                  onPress: () => openActivity({ module: module.module }),
                },
              ]
            : undefined,
        content: shortList(t.modules.catalog.automations, [
          ...schedules.map((schedule) => ({
            id: `schedule:${schedule.id}`,
            title: schedule.description || schedule.id,
            subtitle: cadence(t, schedule),
          })),
          ...webhooks.map((webhook) => ({
            id: `webhook:${webhook.id}`,
            title: webhook.description || webhook.id,
            subtitle: t.modules.access.kinds.webhook,
          })),
        ]),
      },
      {
        id: "share",
        title: t.modules.catalog.share,
        summary: share?.lastError ? { label: m.shareStates.failed, tone: "danger" } : undefined,
        empty: m.noShare,
        actions:
          share && summary
            ? share.linked
              ? [
                  {
                    id: "run",
                    label: m.syncNow,
                    icon: <RefreshCw {...icon} />,
                    onPress: () => moduleActions.shareRun(module.module).catch(failed(m.syncFailed)),
                  },
                  {
                    id: "unlink",
                    label: m.unlink,
                    confirm: {
                      title: m.unlinkTitle(module.name),
                      message: m.unlinkHint,
                      confirmLabel: m.unlinkConfirm,
                    },
                    onPress: () => moduleActions.shareUnlink(module.module).catch(failed(m.unlinkFailed)),
                  },
                ]
              : [
                  {
                    id: "link",
                    label: m.link,
                    icon: <Link2 {...icon} />,
                    onPress: () => setOpened({ kind: "share", module: summary }),
                  },
                ]
            : undefined,
        fields: share
          ? ([
              { id: "url", label: m.repository, value: share.url ?? m.shareStates.unlinked },
              { id: "last", label: t.modules.marketplaces.synced, value: share.lastSync, type: "relative" },
              {
                id: "state",
                label: t.modules.accounts.status,
                value: shareLabel(t, module),
                type: "status",
                statuses: SHARE_STATUSES,
              },
              { id: "error", label: t.modules.marketplaces.error, value: share.lastError, hideEmpty: true },
              ...share.problems.map((problem, index) => ({
                id: `problem-${index}`,
                label: m.toFix,
                value: problem,
              })),
            ] satisfies DetailField[])
          : [],
      },
      ...(module.skill
        ? [
            {
              id: "skill",
              title: t.modules.catalog.skill,
              fields: [
                { id: "name", label: t.modules.catalog.skill, value: module.skill.name },
                ...(module.skill.source ? [{ id: "source", label: m.skillSource, value: module.skill.source }] : []),
                ...module.skill.problems.map((problem, index) => ({
                  id: `skill-problem-${index}`,
                  label: m.toKnow,
                  value: problem,
                })),
              ] satisfies DetailField[],
            },
          ]
        : []),
      {
        id: "dependencies",
        title: t.modules.catalog.dependencies,
        fields: [
          {
            id: "requires",
            label: t.modules.catalog.requires,
            value: summary?.requires.map((item) => nameOf(item.module)).join(", "),
          },
          { id: "usedBy", label: t.modules.accounts.usedBy, value: summary?.requiredBy.map(nameOf).join(", ") },
        ],
      },
      {
        id: "data",
        title: t.modules.catalog.data,
        fields: [
          ...(granted === undefined
            ? [{ id: "folders", label: m.folders, value: t.modules.marketplaces.reading }]
            : granted.length === 0
              ? [{ id: "folders", label: m.folders, value: t.modules.accounts.none }]
              : granted.map((folder) => ({
                  id: `folder:${folder.id}`,
                  label: folder.label,
                  value: folder.path,
                  action: {
                    type: "icon" as const,
                    icon: <FolderX {...icon} />,
                    label: m.revoke(folder.label),
                    onPress: () =>
                      void moduleActions.revokeFolder(module.module, folder.id).catch(failed(m.revokeFailed)),
                  },
                }))),
          {
            id: "python",
            label: "Python",
            value: env ? pythonLabel(t, env) : m.no,
          },
        ],
      },
    ];
  };

  const header = (module: ModuleOverview) => {
    const open = openSectionOf(snapshot, module.module);
    const update = updates.find((candidate) => candidate.module === module.module);
    const primary: Action | null = !module.setup.ready
      ? {
          id: "finish",
          label: m.finish,
          primary: true,
          onPress: () => openOnboarding(module.module),
        }
      : update?.available && !update.blocked
        ? {
            id: "update",
            label: t.modules.dialogs.update,
            icon: <Download {...icon} />,
            primary: true,
            onPress: () => setOpened({ kind: "update", module: module.module }),
          }
        : null;
    return {
      title: module.name,
      subtitle: m.subtitle(originLabel(t, module), module.version),
      status: module.status,
      actions: [
        ...(primary ? [primary] : []),
        ...(open ? [{ id: "open", label: m.openPage, icon: <SquareArrowOutUpRight {...icon} />, onPress: open }] : []),
        ...menuActions(module, summary),
      ],
    };
  };

  const openedUpdate =
    opened?.kind === "update" ? updates.find((update) => update.module === opened.module) : undefined;
  const dialogs = (
    <>
      {openedUpdate ? (
        <UpdateDialog
          update={openedUpdate}
          onClose={() => setOpened(null)}
          onConfirm={async (replaceChanges) => {
            const result = await moduleActions.update(
              openedUpdate.module,
              replaceChanges,
              openedUpdate.available ?? undefined,
            );
            setOpened(null);
            notify({
              title: t.modules.skillsTab.updated(openedUpdate.name),
              description: `v${result.from} → v${result.to}`,
              tone: "success",
            });
          }}
        />
      ) : null}
      {opened?.kind === "uninstall" ? (
        <UninstallDialog
          module={opened.module}
          onClose={() => setOpened(null)}
          onConfirm={async (deleteData) => {
            await moduleActions.uninstall(opened.module.id, deleteData);
            setOpened(null);
            select(null);
            notify({
              title: m.removed(opened.module.name),
              description: deleteData ? m.dataDeleted : m.dataKept,
              tone: "success",
            });
          }}
        />
      ) : null}
      {opened?.kind === "publish" ? (
        <PublishDialog
          module={opened.module}
          marketplaces={marketplaces ?? []}
          onManage={() => {
            setOpened(null);
            openModules({ tab: "catalog" });
          }}
          onClose={() => setOpened(null)}
          onPublished={(version, marketplace) => {
            setOpened(null);
            notify({
              title: m.publishedTitle(opened.module.name, version),
              description: m.publishedOn(marketplace.name),
              tone: "success",
            });
          }}
        />
      ) : null}
      {opened?.kind === "merge" ? (
        <MergeDialog
          module={opened.module}
          modules={modules}
          onClose={() => setOpened(null)}
          onMerged={(target) => {
            setOpened(null);
            select(target.id);
            notify({
              title: m.merged(opened.module.name, target.name),
              description: m.undoable,
              tone: "success",
            });
          }}
        />
      ) : null}
      {opened?.kind === "split" ? (
        <SplitDialog
          module={opened.module}
          pages={modulePages(snapshot, opened.module.id)}
          onClose={() => setOpened(null)}
          onSplit={(_created, name) => {
            setOpened(null);
            notify({
              title: m.splitTitle(name),
              description: m.splitHint(opened.module.name),
              tone: "success",
            });
          }}
        />
      ) : null}
      {opened?.kind === "export" ? (
        <ModuleExportDialog modules={modules} initial={opened.module.id} onClose={() => setOpened(null)} />
      ) : null}
      {opened?.kind === "settings" ? (
        <ModuleSettingsDialog module={opened.module} onClose={() => setOpened(null)} />
      ) : null}
      {opened?.kind === "share" ? <ShareLinkDialog module={opened.module} onClose={() => setOpened(null)} /> : null}
      {opened?.kind === "updateAll" ? (
        <UpdateAllDialog onClose={() => setOpened(null)} onChanged={async () => undefined} />
      ) : null}
      {opened?.kind === "publishMany" ? (
        <PublishManyDialog
          marketplaces={marketplaces ?? []}
          onManage={() => {
            setOpened(null);
            openModules({ tab: "catalog" });
          }}
          onClose={() => setOpened(null)}
          onPublished={async () => undefined}
        />
      ) : null}
    </>
  );

  const offered = chosen ? undefined : rows?.find((row) => row.id === selected)?.available;
  const detail = (
    <>
      {offered ? (
        <Drawer header={catalogHeader(t, offered, setInstalling)} sections={catalogSections(t, offered)} />
      ) : chosen ? (
        <Drawer
          header={header(chosen)}
          sections={sections(chosen, summary)}
          isLoading={loading}
          hasError={error !== undefined}
          onRetry={() => useModules.getState().reload()}
          onActionError={(_action, failure) => failed(t.modules.accounts.actionFailed)(failure)}
        />
      ) : (
        <Drawer
          isNotFound={Boolean(selected) && overview !== undefined}
          isLoading={Boolean(selected) && overview === undefined}
          emptyMessage={m.select}
        />
      )}
      {dialogs}
      {installing ? <InstallFlow entry={installing} onClose={() => setInstalling(null)} /> : null}
      {adding ? <AddMarketplaceDialog onClose={() => setAdding(false)} /> : null}
    </>
  );
  return { main, detail };
}

function pythonLabel(
  t: AlfredMessages,
  env: { status: string; python: string | null; version: string | null; message: string | null },
) {
  const version = env.python ?? env.version;
  const state: Record<string, string> = t.modules.installed.python;
  return [state[env.status] ?? env.status, version ? `Python ${version}` : null].filter(Boolean).join(" · ");
}
