/**
 * Onglets « Mes modules » et « Installés » de la page Création : les modules de l’espace en tableau. Un clic sur un
 * module ouvre sa fiche dans le panneau de détail (`ModuleDetail`), à côté de la liste. « Mes modules » : ceux faits ici, et où
 * ils sont publiés. « Installés » : ceux venus d’un marketplace, leur version et leurs mises à jour. Les modules à
 * installer sont dans l’onglet Marketplaces.
 *
 * Chemin de chargement : la liste vient de `useModules` (lecture locale, gardée entre deux visites) ; les mises à jour
 * s’y ajoutent quand elles arrivent ; rien n’attend le réseau.
 */
import type { ReactNode } from "react";
import { List, type ListItemData, ListPage, type ListPageColumn, type StatusMap, type TableRowAction } from "socle-ui";
import { type AlfredMessages, useT } from "../../../i18n";
import { notify } from "../../../shell/notifications";
import { errorMessage } from "../api";
import { countPendingUpdates, type ModuleOverview, useModules } from "../store";
import { useModuleMenu, withRowIcon } from "./moduleMenu";
import { openModules, useModulesPage } from "./open";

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

/**
 * Courte liste dans une section de fiche : `List` sans traits (D-400). `undefined` sans élément, pour que la section
 * dise son texte vide.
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

/** Les modules d’un onglet : faits ici (« Mes modules »), venus d’un marketplace, ou tous (rubrique des Réglages). */
export type ModulesList = "mine" | "installed" | "all";

export function inList(which: ModulesList, module: ModuleOverview): boolean {
  if (which === "all") return true;
  return (module.origin.kind === "marketplace") === (which === "installed");
}

interface Row {
  id: string;
  name: string;
  version: string;
  /** Mes modules : où il est publié. Installés : son marketplace. */
  where: string;
  update: string;
  status: string;
  [key: string]: unknown;
}

export function useModulesTab(which: ModulesList): { main: ReactNode; detail: ReactNode } {
  const t = useT();
  const c = t.modules.creator;
  const overview = useModules((state) => state.overview);
  const updates = useModules((state) => state.updates);
  const loading = useModules((state) => state.loading);
  const error = useModules((state) => state.error);
  const updatedAt = useModules((state) => state.updatedAt);
  const checking = useModules((state) => state.checking);
  const menu = useModuleMenu();
  const opened = useModulesPage((state) => state.opened);
  const mine = which === "mine";

  const shown = overview?.filter((module) => inList(which, module));
  const updateOf = (module: ModuleOverview) => {
    const update = updates.find((candidate) => candidate.module === module.module);
    return update?.available && !update.blocked ? c.available(update.available) : c.upToDate;
  };
  const rows: Row[] | undefined = shown?.map((module) => ({
    id: module.module,
    name: module.name,
    version: module.version,
    where: mine
      ? module.publications.map((p) => c.publication(p.marketplaceName, p.version)).join(", ") || c.notPublished
      : (module.origin.name ?? ""),
    update: updateOf(module),
    status: module.status.label,
  }));
  const statuses: StatusMap = Object.fromEntries((shown ?? []).map((module) => [module.status.label, module.status]));
  const updateStatuses: StatusMap = Object.fromEntries(
    (rows ?? []).map((row) => [
      row.update,
      { label: row.update, tone: row.update === c.upToDate ? "neutral" : "info" },
    ]),
  );
  const columns: ListPageColumn<Row>[] = [
    { id: "name", label: t.modules.marketplaces.name },
    { id: "where", label: mine ? c.publishedOn : c.marketplace },
    // Une version se lit comme un nombre : alignée à droite (le texte « 2.4.0 » s’affiche tel quel).
    { id: "version", label: t.modules.dialogs.version, type: "number", sortable: false },
    ...(mine ? [] : [{ id: "update", label: c.update, type: "status" as const, statuses: updateStatuses }]),
    { id: "status", label: t.modules.accounts.status, type: "status", statuses },
  ];
  const pending = countPendingUpdates(updates);
  const failed = (failure: unknown) =>
    notify({ title: t.modules.accounts.actionFailed, description: errorMessage(failure), tone: "error" });
  const open = (id: string) => openModules({ module: id });

  const main = (
    <ListPage<Row>
      title={mine ? c.tabs.mine : which === "installed" ? c.tabs.installed : t.modules.installed.title}
      storageId={mine ? "plugins/mes-modules" : `plugins/${which}`}
      rows={rows}
      columns={columns}
      itemName={t.modules.installed.itemName}
      search={{ label: mine ? c.mine.search : c.installed.search }}
      selectedId={which === "all" ? null : opened}
      onSelect={(row) => {
        // Un clic sur la ligne déjà choisie la désélectionne : il rouvre sa fiche, comme un premier clic.
        const id = row?.id ?? (which === "all" ? null : opened);
        if (id) open(id);
      }}
      onOpen={(row) => open(row.id)}
      rowActions={(row) => {
        const module = shown?.find((candidate) => candidate.module === row.id);
        if (!module) return [];
        const main = menu.primary(module);
        return [...(main ? [withRowIcon(main)] : []), ...menu.menu(module)];
      }}
      actions={
        mine
          ? [{ id: "publish-many", label: t.modules.installed.publishMany, onPress: menu.publishMany }]
          : [
              {
                id: "check",
                label: checking ? t.modules.skillsTab.checking : t.modules.installed.check,
                isDisabled: checking,
                onPress: () => useModules.getState().check(),
              },
              ...(pending > 0
                ? [{ id: "update-all", label: t.modules.installed.updateAll(pending), onPress: menu.updateAll }]
                : []),
            ]
      }
      empty={
        mine
          ? { title: c.mine.empty, description: c.mine.emptyHint }
          : { title: c.installed.empty, description: c.installed.emptyHint }
      }
      isLoading={loading && rows !== undefined}
      hasError={error !== undefined}
      onRetry={() => useModules.getState().reload()}
      updatedAt={updatedAt}
      onActionError={(_action, failure) => failed(failure)}
    />
  );
  return { main, detail: menu.dialogs };
}

/** « Installés » : les modules venus d’un marketplace. */
export const useInstalledTab = () => useModulesTab("installed");
/** « Mes modules » : les modules faits dans cet espace. */
export const useMineTab = () => useModulesTab("mine");
