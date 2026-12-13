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
import { availableRowId, catalogHeader, catalogSections, IN_SPACE, InstallFlow, inSpace } from "./available";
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
export function originLabel(module: ModuleOverview): string {
  if (module.origin.kind === "marketplace") return `Marketplace ${module.origin.name ?? ""}`.trim();
  if (module.origin.kind === "detached") return "Détaché de son marketplace";
  return "Créé dans l’espace";
}

/** État du partage en équipe, en un mot ; `null` pour un module qui ne partage rien. */
export function shareLabel(module: ModuleOverview): string | null {
  if (!module.share) return null;
  if (!module.share.linked) return "Non relié";
  return module.share.lastError ? "En échec" : "Partagé";
}

const SHARE_STATUSES: StatusMap = {
  Partagé: { label: "Partagé", tone: "success" },
  "En échec": { label: "En échec", tone: "danger" },
  "Non relié": { label: "Non relié", tone: "neutral" },
};

/** Cadence d’une planification, en mots. */
function cadence(schedule: ModuleSummary["schedules"][number]): string {
  if (schedule.everyMinutes) return `toutes les ${schedule.everyMinutes} min`;
  if (schedule.everySeconds) return `toutes les ${schedule.everySeconds} s`;
  if (schedule.at) return `chaque jour à ${schedule.at}`;
  return "à la demande";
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

function plural(count: number, one: string, many = `${one}s`) {
  return `${count} ${count > 1 ? many : one}`;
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
      label: module.name,
      value: elementPolicyText({ own, inherited, effective: own ?? inherited }),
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
    const line = major === "0" ? `0.${minor}` : major;
    return [
      {
        id: "range",
        label: "Suit",
        value:
          update.policy === "blocked"
            ? `v${update.current} : cette version exacte`
            : `Versions ${line}.x ; une nouvelle version majeure demande votre accord`,
      },
    ];
  };

  /** Une version plus récente que la politique n’applique pas : bloquée, ou en attente d’accord. */
  const updateFields = (module: ModuleOverview) => {
    const update = updates.find((candidate) => candidate.module === module.module);
    if (!update?.available || update.blocked) return [];
    if (update.pinned)
      return [{ id: "held", label: "Mise à jour", value: `v${update.available} existe, non appliquée (bloquée)` }];
    const others = update.approval?.filter((reason) => !reason.startsWith("nouvelle version majeure")) ?? [];
    if (update.major)
      return [
        {
          id: "approval",
          label: "Mise à jour",
          value: `v${update.available}, nouvelle version majeure : attend votre accord${others.length ? ` (${others.join(", ")})` : ""}`,
        },
      ];
    if (update.policy === "auto" && update.approval?.length)
      return [
        {
          id: "approval",
          label: "Mise à jour",
          value: `v${update.available} attend votre accord : ${update.approval.join(", ")}`,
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
          origin: originLabel(module),
          version: module.version,
          status: module.status.label,
          share: shareLabel(module),
        })),
        ...available.map((entry) => ({
          id: availableRowId(entry),
          name: entry.module.name || entry.module.id,
          origin: `Marketplace ${entry.marketplace.name}`,
          version: entry.module.version ?? "",
          status: inSpace(entry) ?? "Disponible",
          share: null,
          available: entry,
        })),
      ],
    [overview, available],
  );
  const statuses: StatusMap = useMemo(
    () => ({
      ...IN_SPACE,
      ...Object.fromEntries((overview ?? []).map((module) => [module.status.label, module.status])),
    }),
    [overview],
  );
  const distinct = (values: Array<string | null | undefined>) =>
    [...new Set(values.filter((value): value is string => Boolean(value)))].map((value) => ({
      id: value,
      label: value,
    }));
  const columns: ListPageColumn<Row>[] = [
    { id: "name", label: "Nom" },
    { id: "origin", label: "Origine" },
    // Une version se lit comme un nombre : alignée à droite (le texte « 2.4.0 » s’affiche tel quel).
    { id: "version", label: "Version", type: "number", sortable: false },
    { id: "status", label: "État", type: "status", statuses },
    { id: "share", label: "Partage", type: "status", statuses: SHARE_STATUSES },
  ];
  const filters: ListPageFilter<Row>[] = [
    {
      id: "origin",
      label: "Origine",
      allLabel: "Toutes les origines",
      options: distinct(rows?.map((row) => row.origin) ?? []),
    },
    {
      id: "status",
      label: "État",
      allLabel: "Tous les états",
      options: distinct(rows?.map((row) => row.status) ?? []),
    },
    {
      id: "share",
      label: "Partage",
      allLabel: "Tous les partages",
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
              label: "Comptes, pages et fonctions…",
              onPress: () => setOpened({ kind: "settings", module: summary }),
            },
          ]
        : []),
      { id: "configure", label: "Configurer…", onPress: () => openOnboarding(module.module, "intro") },
      ...(imported
        ? [
            ...(updates.find((update) => update.module === module.module)?.rollback
              ? [
                  {
                    id: "rollback",
                    label: "Revenir à la version d’avant…",
                    confirm: {
                      title: `Remettre la version d’avant de ${module.name} ?`,
                      message:
                        "La version gardée à la dernière mise à jour revient, d’un seul tenant. En Automatique, le module passe en Manuelle pour ne pas repartir seul.",
                      confirmLabel: "Revenir",
                    },
                    onPress: () =>
                      moduleActions
                        .rollback(module.module)
                        .then(
                          (result) =>
                            notify({ title: `${module.name} revenu à la version ${result.to}`, tone: "success" }),
                          failed("Retour impossible"),
                        ),
                  } satisfies Action,
                ]
              : []),
            {
              id: "detach",
              label: "Détacher…",
              confirm: {
                title: `Détacher ${module.name} ?`,
                message:
                  "Le module devient le vôtre et modifiable. Il garde la trace de son origine, mais ne recevra plus aucune mise à jour de son marketplace.",
                confirmLabel: "Détacher",
              },
              onPress: () => moduleActions.detach(module.module).catch(failed("Détachement impossible")),
            },
            ...(module.origin.edited
              ? []
              : [
                  {
                    id: "edit",
                    label: "Modifier sur place…",
                    confirm: {
                      title: `Modifier ${module.name} sur place ?`,
                      message: `Vous et l’agent pourrez modifier ce module ici. Il reste lié à ${module.origin.name ?? "son marketplace"} et sera marqué « modifié sur place ». À chaque nouvelle version, Alfred vous demandera de remplacer vos changements ou de garder votre version.`,
                      confirmLabel: "Modifier sur place",
                    },
                    onPress: () => moduleActions.allowEdits(module.module).catch(failed("Modification impossible")),
                  },
                ]),
          ]
        : []),
      ...(summary && (local || module.origin.edited)
        ? [{ id: "publish", label: "Publier…", onPress: () => setOpened({ kind: "publish", module: summary }) }]
        : []),
      ...(summary && local
        ? [
            { id: "merge", label: "Fusionner avec…", onPress: () => setOpened({ kind: "merge", module: summary }) },
            { id: "split", label: "Scinder…", onPress: () => setOpened({ kind: "split", module: summary }) },
          ]
        : []),
      ...(summary
        ? [
            {
              id: "export",
              label: "Exporter les données…",
              onPress: () => setOpened({ kind: "export", module: summary }),
            },
          ]
        : []),
      ...(summary
        ? [
            {
              id: "uninstall",
              label: imported ? "Retirer de l’espace de travail…" : "Supprimer le module…",
              onPress: () => setOpened({ kind: "uninstall", module: summary }),
            },
          ]
        : []),
    ];
  };

  const main = (
    <ListPage<Row>
      title="Modules"
      description="Les modules de cet espace de travail."
      storageId="modules/installes"
      rows={rows}
      columns={columns}
      itemName={{ one: "module", other: "modules" }}
      summary={overview ? installedSummary(overview) : undefined}
      filters={filters}
      search={{ label: "les modules" }}
      selectedId={selected}
      onSelect={(row) => select(row?.id ?? null)}
      rowActions={(row) => {
        const entry = row.available;
        if (entry)
          return [
            {
              id: "install",
              label: "Installer…",
              icon: <Download {...icon} />,
              disabledReason:
                entry.module.blocked ??
                (entry.module.conflict || entry.module.error ? "Ne peut pas s’installer : voir sa fiche." : undefined),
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
          label: "Ajouter un marketplace de modules…",
          icon: <Plus {...icon} />,
          primary: true,
          onPress: () => setAdding(true),
        },
        {
          id: "check",
          label: checking ? "Vérification des mises à jour…" : "Vérifier les mises à jour",
          isDisabled: checking,
          onPress: () => useModules.getState().check(),
        },
        ...(pending > 0
          ? [
              {
                id: "update-all",
                label: `Tout mettre à jour (${pending})`,
                onPress: () => setOpened({ kind: "updateAll" }),
              },
            ]
          : []),
        ...(modules.some((module) => !module.readOnly)
          ? [{ id: "publish-many", label: "Publier des modules…", onPress: () => setOpened({ kind: "publishMany" }) }]
          : []),
      ]}
      empty={{
        title: "Aucun module",
        description: "Ajoutez un marketplace de modules pour en installer, ou demandez-en un à l’agent.",
      }}
      isLoading={loading && rows !== undefined}
      hasError={error !== undefined}
      onRetry={() => useModules.getState().reload()}
      updatedAt={updatedAt}
      onActionError={(_action, failure) => failed("L’action n’a pas abouti")(failure)}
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
        title: "Configuration",
        fields: [
          {
            id: "enabled",
            label: "Module actif",
            value: module.hidden ? "Non" : "Oui",
            action: {
              type: "switch",
              isSelected: !module.hidden,
              onChange: (on) => void applyLayoutChange((current) => setModuleHidden(current, module.module, !on)),
            },
          },
          {
            id: "setup",
            label: "Parcours",
            value: module.setup.ready
              ? "Terminé"
              : `${plural(module.setup.left, "étape")} sur ${module.setup.total} à faire`,
            action: {
              type: "link",
              label: module.setup.ready ? "Revoir" : "Reprendre",
              onPress: () => openOnboarding(module.module, module.setup.ready ? "intro" : "resume"),
            },
          },
          ...(module.origin.kind === "marketplace" ? [modulePolicyField(module), ...rangeField(module)] : []),
          ...updateFields(module),
          ...(module.update?.blocked
            ? [
                {
                  id: "blocked",
                  label: "Mise à jour",
                  value: `v${module.update.available} bloquée : ${module.update.blocked}`,
                },
              ]
            : []),
          ...(module.update?.sourceMissing
            ? [
                {
                  id: "source",
                  label: "Marketplace",
                  value: "Son marketplace n’est plus branché : le rebrancher dans Marketplaces, ou détacher le module.",
                },
              ]
            : []),
          ...(module.update?.locallyModified || module.update?.edited
            ? [{ id: "edited", label: "Changements", value: "Modifié sur place" }]
            : []),
          ...module.publications.map((publication, index) => ({
            id: `publication-${index}`,
            label: "Publié",
            value: `v${publication.version} sur ${publication.marketplaceName}${publication.modified ? ", modifié depuis" : ""}`,
          })),
        ],
      },
      {
        id: "pages",
        title: "Pages",
        summary: pages.length ? String(pages.length) : undefined,
        empty: "Aucune page",
        content: shortList(
          "Pages",
          pages.map((page) => {
            const section = sectionOfPage(page.reference);
            return { id: page.reference, title: page.title, meta: section?.label ?? "Réglages" };
          }),
          (item) => {
            const section = sectionOfPage(item.id);
            return section && !section.hidden
              ? [
                  {
                    icon: <SquareArrowOutUpRight {...icon} />,
                    label: `Ouvrir ${item.title}`,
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
        title: "Comptes",
        summary: needs.length ? String(needs.length) : undefined,
        empty: accounts ? "Aucun compte" : "Chargement des comptes…",
        actions: needs.length
          ? [
              {
                id: "see",
                label: "Voir dans Comptes et clés",
                icon: <KeyRound {...icon} />,
                onPress: () => openModules({ tab: "accounts" }),
              },
            ]
          : undefined,
        content: shortList(
          "Comptes",
          needs.map((need) => {
            const client = accounts?.clients.clients.find((candidate) => candidate.id === need.client);
            return {
              id: need.key,
              title: need.label,
              // Le statut d’un élément de `List` se place sur sa deuxième ligne : elle nomme le service relié.
              subtitle: client ? client.label || client.id : "Aucun service relié",
              status: client ? ACCOUNT_STATUS[client.status] : { label: "À relier", tone: "pending" as const },
            };
          }),
        ),
      },
      {
        id: "functions",
        title: "Fonctions",
        summary: functions.length ? String(functions.length) : undefined,
        empty: "Aucune fonction",
        defaultCollapsed: true,
        content: shortList(
          "Fonctions",
          functions.map((fn) => ({ id: fn.reference, title: fn.id, subtitle: fn.description || undefined })),
        ),
      },
      {
        id: "automations",
        title: "Automatisations",
        summary: schedules.length + webhooks.length ? String(schedules.length + webhooks.length) : undefined,
        empty: "Aucune automatisation",
        // Le suivi (état, relance, journal) est dans la page Activité, filtrée sur ce module.
        actions:
          schedules.length + webhooks.length
            ? [
                {
                  id: "activity",
                  label: "Suivre dans Activité",
                  icon: <Activity {...icon} />,
                  onPress: () => openActivity({ module: module.module }),
                },
              ]
            : undefined,
        content: shortList("Automatisations", [
          ...schedules.map((schedule) => ({
            id: `schedule:${schedule.id}`,
            title: schedule.description || schedule.id,
            subtitle: cadence(schedule),
          })),
          ...webhooks.map((webhook) => ({
            id: `webhook:${webhook.id}`,
            title: webhook.description || webhook.id,
            subtitle: "Webhook",
          })),
        ]),
      },
      {
        id: "share",
        title: "Partage en équipe",
        summary: share?.lastError ? { label: "En échec", tone: "danger" } : undefined,
        empty: "Aucun partage",
        actions:
          share && summary
            ? share.linked
              ? [
                  {
                    id: "run",
                    label: "Synchroniser maintenant",
                    icon: <RefreshCw {...icon} />,
                    onPress: () => moduleActions.shareRun(module.module).catch(failed("Synchronisation impossible")),
                  },
                  {
                    id: "unlink",
                    label: "Ne plus partager…",
                    confirm: {
                      title: `Ne plus partager ${module.name} ?`,
                      message: "Les données restent sur ce poste. Le dépôt de l’équipe n’est pas modifié.",
                      confirmLabel: "Ne plus partager",
                    },
                    onPress: () => moduleActions.shareUnlink(module.module).catch(failed("Changement impossible")),
                  },
                ]
              : [
                  {
                    id: "link",
                    label: "Relier à un dépôt…",
                    icon: <Link2 {...icon} />,
                    onPress: () => setOpened({ kind: "share", module: summary }),
                  },
                ]
            : undefined,
        fields: share
          ? ([
              { id: "url", label: "Dépôt", value: share.url ?? "Non relié" },
              { id: "last", label: "Dernière synchro", value: share.lastSync, type: "relative" },
              {
                id: "state",
                label: "État",
                value: shareLabel(module),
                type: "status",
                statuses: SHARE_STATUSES,
              },
              { id: "error", label: "Erreur", value: share.lastError, hideEmpty: true },
              ...share.problems.map((problem, index) => ({
                id: `problem-${index}`,
                label: "À corriger",
                value: problem,
              })),
            ] satisfies DetailField[])
          : [],
      },
      ...(module.skill
        ? [
            {
              id: "skill",
              title: "Skill",
              fields: [
                { id: "name", label: "Skill", value: module.skill.name },
                ...(module.skill.source ? [{ id: "source", label: "Livré depuis", value: module.skill.source }] : []),
                ...module.skill.problems.map((problem, index) => ({
                  id: `skill-problem-${index}`,
                  label: "À savoir",
                  value: problem,
                })),
              ] satisfies DetailField[],
            },
          ]
        : []),
      {
        id: "dependencies",
        title: "Dépendances",
        fields: [
          { id: "requires", label: "Requiert", value: summary?.requires.map((item) => nameOf(item.module)).join(", ") },
          { id: "usedBy", label: "Utilisé par", value: summary?.requiredBy.map(nameOf).join(", ") },
        ],
      },
      {
        id: "data",
        title: "Données",
        fields: [
          ...(granted === undefined
            ? [{ id: "folders", label: "Dossiers", value: "Lecture…" }]
            : granted.length === 0
              ? [{ id: "folders", label: "Dossiers", value: "Aucun" }]
              : granted.map((folder) => ({
                  id: `folder:${folder.id}`,
                  label: folder.label,
                  value: folder.path,
                  action: {
                    type: "icon" as const,
                    icon: <FolderX {...icon} />,
                    label: `Retirer l’accès à ${folder.label}`,
                    onPress: () =>
                      void moduleActions.revokeFolder(module.module, folder.id).catch(failed("Accès non retiré")),
                  },
                }))),
          {
            id: "python",
            label: "Python",
            value: env ? pythonLabel(env) : "Non",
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
          label: "Terminer la configuration",
          primary: true,
          onPress: () => openOnboarding(module.module),
        }
      : update?.available && !update.blocked
        ? {
            id: "update",
            label: "Mettre à jour",
            icon: <Download {...icon} />,
            primary: true,
            onPress: () => setOpened({ kind: "update", module: module.module }),
          }
        : null;
    return {
      title: module.name,
      subtitle: `${originLabel(module)} · version ${module.version}`,
      status: module.status,
      actions: [
        ...(primary ? [primary] : []),
        ...(open
          ? [{ id: "open", label: "Ouvrir la page", icon: <SquareArrowOutUpRight {...icon} />, onPress: open }]
          : []),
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
              title: `${openedUpdate.name} mis à jour`,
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
              title: `${opened.module.name} retiré de l’espace de travail`,
              description: deleteData ? "Ses données sont supprimées." : "Ses données sont conservées.",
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
              title: `${opened.module.name} v${version} publié`,
              description: `Sur ${marketplace.name}.`,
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
              title: `${opened.module.name} fusionné dans ${target.name}`,
              description: "Annulable depuis l’historique de l’espace de travail.",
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
              title: `Module ${name} créé`,
              description: `Pages reprises de ${opened.module.name}. Annulable depuis l’historique de l’espace de travail.`,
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
        <Drawer header={catalogHeader(offered, setInstalling)} sections={catalogSections(offered)} />
      ) : chosen ? (
        <Drawer
          header={header(chosen)}
          sections={sections(chosen, summary)}
          isLoading={loading}
          hasError={error !== undefined}
          onRetry={() => useModules.getState().reload()}
          onActionError={(_action, failure) => failed("L’action n’a pas abouti")(failure)}
        />
      ) : (
        <Drawer
          isNotFound={Boolean(selected) && overview !== undefined}
          isLoading={Boolean(selected) && overview === undefined}
          emptyMessage="Sélectionnez un module pour voir sa fiche."
        />
      )}
      {dialogs}
      {installing ? <InstallFlow entry={installing} onClose={() => setInstalling(null)} /> : null}
      {adding ? <AddMarketplaceDialog onClose={() => setAdding(false)} /> : null}
    </>
  );
  return { main, detail };
}

function pythonLabel(env: { status: string; python: string | null; version: string | null; message: string | null }) {
  const version = env.python ?? env.version;
  const state: Record<string, string> = {
    ready: "Prêt",
    pending: "À installer",
    installing: "Installation en cours",
    failed: "Installation en échec",
    "uv-missing": "uv absent du poste",
    invalid: "Mal décrit",
  };
  return [state[env.status] ?? env.status, version ? `Python ${version}` : null].filter(Boolean).join(" · ");
}
