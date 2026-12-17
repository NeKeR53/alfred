/**
 * Réglages > Extensions > Modules : les modules installés depuis un marketplace et ceux que les marketplaces proposent,
 * dans un seul tableau, une ligne chacun. Colonnes : nom, version, état (à jour, mise à jour disponible), marketplace,
 * et la case d’actions (boutons icônes, `ListPageColumn.iconActions`, D-667) : « Installer » sur un module proposé (un
 * clic installe, puis l’onboarding s’ouvre) ; « Lancer la configuration » et « Désinstaller » sur un module installé.
 * Pas de bouton à texte dans une case. Un clic sur un module installé ouvre sa page des Réglages ; sur un module
 * proposé, sa fenêtre, qui garde le détail. Les modules faits ici sont sur la page Création.
 *
 * Chemin de chargement :
 * - premier affichage : les modules de l’espace (`modules.overview`, lecture locale gardée entre deux visites) ;
 * - arrière-plan : le catalogue des marketplaces (lu une fois par session, une lecture par marketplace en parallèle,
 *   suivi ensuite par le store) ajoute les modules proposés à son arrivée ; les mises à jour remplissent leur état ;
 * - requêtes : aucune par ligne ; tout vient de `overview`, `updates` et `catalog`, déjà groupés par le store ;
 * - panne : un catalogue qui ne répond pas n’empêche rien ; les modules installés restent.
 */
import { type ReactNode, useEffect } from "react";
import { ListPage, type ListPageColumn, type StatusMap } from "socle-ui";
import { type AlfredMessages, useT } from "../../../i18n";
import { intlLocale } from "../../../i18n/format";
import { errorMessage } from "../../../lib/errors";
import { notify } from "../../../shell/notifications";
import { openModuleSettings } from "../../settings/open";
import { installModule } from "../../setup/install";
import type { ModuleUpdate } from "../api";
import { type CatalogEntry, countPendingUpdates, type ModuleOverview, useModules } from "../store";
import { useInstallActions } from "./installActions";
import { ModuleWindow } from "./ModuleWindow";
import { useModuleMenu } from "./moduleMenu";
import { useModulesPage } from "./open";

/** Une ligne : un module installé ou proposé. */
interface Row {
  id: string;
  module: string;
  name: string;
  version: string;
  state: string;
  marketplace: string;
  installed: boolean;
  overview?: ModuleOverview;
  entry?: CatalogEntry;
  [key: string]: unknown;
}

/** État d’un module en une étiquette : à jour, mise à jour disponible, ou ce qui ne va pas. Rien pour un proposé. */
function stateOf(
  t: AlfredMessages,
  overview: ModuleOverview | undefined,
  entry: CatalogEntry | undefined,
  update: ModuleUpdate | undefined,
): StatusMap[string] | undefined {
  const s = t.modules.creator.list.states;
  if (!overview) {
    if (entry?.module.error) return { label: s.unreadable, tone: "danger" };
    if (entry?.module.blocked) return { label: s.unavailable, tone: "warning" };
    return undefined;
  }
  if (update?.available && !update.blocked) return { label: s.update(update.available), tone: "info" };
  return overview.status.tone === "success" ? { label: s.upToDate, tone: "success" } : overview.status;
}

export function useModulesListTab(): { main: ReactNode; detail: ReactNode } {
  const t = useT();
  const l = t.modules.creator.list;
  const overview = useModules((state) => state.overview);
  const updates = useModules((state) => state.updates);
  const catalog = useModules((state) => state.catalog);
  const loading = useModules((state) => state.loading);
  const error = useModules((state) => state.error);
  const updatedAt = useModules((state) => state.updatedAt);
  const checking = useModules((state) => state.checking);
  const offer = useModulesPage((state) => state.offer);
  const menu = useModuleMenu();
  const buttons = useInstallActions();

  // La fiche des modules se lit si personne ne l’a lue ; le catalogue une fois par session, puis le store le suit.
  useEffect(() => {
    if (!useModules.getState().overview) void useModules.getState().reload();
  }, []);
  useEffect(() => {
    if (catalog === undefined) void useModules.getState().loadCatalog();
  }, [catalog]);

  const known = new Set((overview ?? []).map((module) => module.module));
  // Un module que le catalogue dit installé, pas encore dans la fiche des modules (elle se relit), garde sa ligne, cochée.
  const offered = (catalog ?? []).filter((entry) => !known.has(entry.module.id) && !entry.module.own);
  // Un module proposé par deux marketplaces n’a qu’une ligne : celle du premier.
  const seen = new Set<string>();
  const offers = offered.filter((entry) => {
    if (seen.has(entry.module.id)) return false;
    seen.add(entry.module.id);
    return true;
  });

  const updateOf = (module: string) => updates.find((candidate) => candidate.module === module);
  const all: Row[] | undefined = overview && [
    ...overview
      .filter((module) => module.origin.kind === "marketplace")
      .map(
        (module): Row => ({
          id: module.module,
          module: module.module,
          name: module.name || module.module,
          version: module.version,
          state: "",
          marketplace: module.origin.name ?? "",
          installed: true,
          overview: module,
        }),
      ),
    ...offers.map(
      (entry): Row => ({
        id: `offer:${entry.key}`,
        module: entry.module.id,
        name: entry.module.name || entry.module.id,
        version: entry.module.version ?? "",
        state: "",
        marketplace: entry.marketplace.name,
        installed: entry.module.installed != null,
        entry,
      }),
    ),
  ];
  // Deux modules du même nom (atlassian et atls) : l’identifiant les distingue, entre parenthèses.
  const names = new Map<string, number>();
  for (const row of all ?? []) names.set(row.name, (names.get(row.name) ?? 0) + 1);
  const statuses: Record<string, StatusMap[string]> = {};
  const rows = all
    ?.map((row) => {
      const state = stateOf(t, row.overview, row.entry, updateOf(row.module));
      if (state) statuses[state.label] = state;
      return {
        ...row,
        name: (names.get(row.name) ?? 0) > 1 ? `${row.name} (${row.module})` : row.name,
        state: state?.label ?? "",
      };
    })
    .sort((a, b) => a.name.localeCompare(b.name, intlLocale()) || a.module.localeCompare(b.module));

  const columns: ListPageColumn<Row>[] = [
    { id: "name", label: l.name },
    // Une version se lit comme un nombre : étroite, alignée à droite, comme dans Skills.
    { id: "version", label: l.version, type: "number", sortable: false, priority: 2 },
    { id: "state", label: l.state, type: "status", statuses },
    { id: "marketplace", label: l.marketplace, priority: 1 },
    {
      id: "actions",
      label: l.actions,
      iconActions: (row) =>
        buttons.cell({
          module: row.module,
          name: row.name,
          installed: row.installed,
          ...(row.entry ? { entry: row.entry } : {}),
        }),
    },
  ];
  const pending = countPendingUpdates(updates);
  const open = (row: Row) => {
    if (row.installed) openModuleSettings(row.module);
    else if (row.entry) useModulesPage.setState({ offer: row.entry.key });
  };

  const openedEntry = offer ? catalog?.find((entry) => entry.key === offer) : undefined;
  // Un module proposé installé ou retiré du catalogue quitte sa fenêtre : elle se ferme.
  const gone = offer !== null && catalog !== undefined && (!openedEntry || openedEntry.module.installed != null);
  useEffect(() => {
    if (gone) useModulesPage.setState({ offer: null });
  }, [gone]);

  const main = (
    <ListPage<Row>
      title={l.title}
      storageId="extensions/modules"
      rows={rows}
      columns={columns}
      itemName={t.modules.installed.itemName}
      // Pas de pied qui compte : le nombre se voit dans le tableau (D-665).
      count={false}
      search={{ label: l.search, text: (row) => `${row.name} ${row.module} ${row.marketplace}` }}
      selectedId={null}
      onSelect={(row) => {
        if (row) open(row);
      }}
      onOpen={open}
      actions={[
        {
          id: "check",
          label: checking ? t.modules.skillsTab.checking : t.modules.installed.check,
          isDisabled: checking,
          onPress: () => useModules.getState().check(),
        },
        ...(pending > 0
          ? [{ id: "update-all", label: t.modules.installed.updateAll(pending), onPress: menu.updateAll }]
          : []),
        {
          id: "refresh",
          kind: "refresh",
          label: t.modules.creator.dashboard.refresh,
          isRefreshing: loading,
          onPress: () => useModules.getState().reload(),
        },
      ]}
      empty={{ title: l.empty, description: l.emptyHint }}
      isLoading={loading && rows !== undefined}
      hasError={error !== undefined}
      onRetry={() => useModules.getState().reload()}
      updatedAt={updatedAt}
      onActionError={(_action, failure) =>
        notify({ title: t.modules.accounts.actionFailed, description: errorMessage(failure), tone: "error" })
      }
    />
  );

  return {
    main: (
      <>
        {main}
        {menu.dialogs}
        {buttons.dialogs}
        {openedEntry ? (
          <ModuleWindow
            key={openedEntry.key}
            entry={openedEntry}
            onInstall={() => {
              // La fenêtre laisse la place au panneau de l’installation, puis à l’onboarding.
              useModulesPage.setState({ offer: null });
              void installModule(openedEntry);
            }}
            onClose={() => useModulesPage.setState({ offer: null })}
          />
        ) : null}
      </>
    ),
    detail: null,
  };
}
