/**
 * Réglages › Modules. Installés : une tuile par module de l’espace, ceux qui attendent un geste d’abord ; la tuile
 * ouvre sa page, son bouton fait la seule chose qu’il attend. Découvrir : un morceau par source, avec ce qu’elle
 * propose et la façon dont ses modules se mettent à jour.
 *
 * Chemin de chargement :
 * - premier affichage : les modules de l’espace et les sources déjà connus (`modules.overview`, `marketplace.list`,
 *   lectures locales gardées par le store) ;
 * - arrière-plan : la vérification des mises à jour, partagée, ajoute les boutons « Mettre à jour » ; chaque source
 *   remplit son morceau dès sa réponse ;
 * - requêtes : aucune par module ; une par source, en parallèle ;
 * - panne : une source muette garde son morceau en attente ou le dit, avec « Réessayer » ; les autres et les modules
 *   installés restent. Une lecture en échec n’est jamais prise pour une liste vide.
 */
import { Download, Package, Plus, RefreshCw, Settings2, Trash2, TriangleAlert } from "lucide-react";
import { type ReactNode, useEffect, useLayoutEffect, useState } from "react";
import {
  type Action,
  Alert,
  Button,
  EmptyState,
  type GridTile,
  type SettingSelectPart,
  type SettingsSection,
  Stack,
  Text,
  TileGrid,
} from "socle-ui";
import { useT } from "../../../i18n";
import { intlLocale } from "../../../i18n/format";
import { errorMessage } from "../../../lib/errors";
import { listIcon } from "../../../shell/icons";
import { moduleHue, moduleTile } from "../../../shell/moduleTile";
import { notify } from "../../../shell/notifications";
import { openModules, useModulesPage } from "../../../shell/openModules";
import { openModuleSettings } from "../../../shell/openSettings";
import { useShell } from "../../../shell/store";
import type { RubricView } from "../../../shell/types";
import { marketplacePolicy, startPolicies, type UpdatePolicy, usePolicies } from "../../../shell/updatePolicy";
import {
  type CatalogEntry,
  countPendingUpdates,
  type Marketplace,
  type ModuleOverview,
  useModules,
} from "../../moduleStore/api";
import { installModule, openOnboarding } from "../../setup/api";
import { AddMarketplaceDialog } from "./dialogs";
import { cannotInstall, ModuleWindow } from "./ModuleWindow";
import { useModuleMenu } from "./moduleMenu";

const byLabel = (a: GridTile, b: GridTile) => a.label.localeCompare(b.label, intlLocale());

/** La liste ouverte, avant le premier dessin : elle ferme les fenêtres des autres. */
export function useOpenedList(tab: "modules" | "catalog" | "skills" | "accounts") {
  useLayoutEffect(() => {
    if (useModulesPage.getState().tab !== tab) useModulesPage.setState({ tab });
  }, [tab]);
}

/** Les fenêtres ont leur propre section, à la fin : les ouvrir ne change rien aux listes. */
export const windowsSection = (windows: ReactNode): SettingsSection[] =>
  windows ? [{ id: "windows", content: windows }] : [];

/** Deux modules du même nom (atlassian et atls) : l’identifiant les distingue, entre parenthèses. */
function namer(names: string[]): (name: string, id: string) => string {
  return (name, id) => (names.filter((one) => one === name).length > 1 ? `${name} (${id})` : name);
}

export function useInstalledView(): RubricView {
  const t = useT();
  const r = t.rubrics.modules;
  const overview = useModules((state) => state.overview);
  const updates = useModules((state) => state.updates);
  const failure = useModules((state) => state.failures.overview);
  const checking = useModules((state) => state.checking);
  const sections = useShell((state) => state.snapshot?.sections);
  const menu = useModuleMenu();
  useOpenedList("modules");
  // La fiche des modules se lit si personne ne l’a lue.
  useEffect(() => {
    if (!useModules.getState().overview) void useModules.getState().reload();
  }, []);

  /** La seule chose qu’un module attend ; un module coupé n’attend rien. */
  const awaited = (module: ModuleOverview): GridTile["action"] => {
    if (module.hidden) return undefined;
    if (!module.setup.ready)
      return { label: r.finish, icon: listIcon(Settings2), onPress: () => openOnboarding(module.module, "resume") };
    const update = updates.find((candidate) => candidate.module === module.module);
    if (update && countPendingUpdates([update]))
      return { label: t.modules.dialogs.update, icon: listIcon(RefreshCw), onPress: () => menu.update(update) };
    if (module.share?.lastError)
      return {
        label: t.settings.todo.see,
        icon: listIcon(TriangleAlert),
        onPress: () => openModuleSettings(module.module),
      };
    return undefined;
  };
  const shown = namer((overview ?? []).map((module) => module.name || module.module));
  const tiles = (overview ?? [])
    .map((module): GridTile => {
      const action = awaited(module);
      return {
        id: module.module,
        label: shown(module.name || module.module, module.module),
        ...moduleTile(module.module, sections),
        onPress: () => openModuleSettings(module.module),
        ...(action ? { action } : {}),
      };
    })
    .sort((a, b) => Number(Boolean(b.action)) - Number(Boolean(a.action)) || byLabel(a, b));

  const isEmpty = overview?.length === 0;
  const actions: Action[] = [
    ...(isEmpty
      ? []
      : [
          {
            id: "check",
            kind: "refresh" as const,
            label: t.modules.installed.check,
            isRefreshing: checking,
            onPress: () => useModules.getState().check(),
          },
        ]),
    ...(countPendingUpdates(updates) > 1
      ? [
          {
            id: "update-all",
            label: t.modules.dialogs.updateAll,
            icon: listIcon(RefreshCw),
            primary: true,
            onPress: menu.updateAll,
          },
        ]
      : []),
  ];
  return {
    actions,
    sections: [
      {
        id: "installed",
        content:
          !overview && failure ? (
            <Alert
              announce
              tone="danger"
              title={t.settings.todo.readFailed}
              action={{ label: t.common.retry, onPress: () => void useModules.getState().reload() }}
            >
              {failure}
            </Alert>
          ) : isEmpty ? (
            <EmptyState
              icon={<Package aria-hidden="true" />}
              title={r.none}
              action={
                <Button variant="primary" icon={listIcon(Plus)} onPress={() => openModules({ tab: "catalog" })}>
                  {r.choose}
                </Button>
              }
            />
          ) : (
            <TileGrid label={r.installed} tiles={tiles} filterLabel={r.find} {...(overview ? {} : { loading: 6 })} />
          ),
      },
      ...windowsSection(menu.dialogs),
    ],
  };
}

const POLICY_ORDER: UpdatePolicy[] = ["auto", "manual", "blocked"];

/** Comment les modules, ou les skills, d’une source se mettent à jour : un menu, à côté de son nom. */
export function sourcePolicy(
  kind: "modules" | "skills",
  id: string,
  policy: UpdatePolicy,
  t: ReturnType<typeof useT>,
): SettingsSection["settings"] {
  const part: SettingSelectPart = {
    id: "policy",
    label: t.updates.policy,
    value: policy,
    options: POLICY_ORDER.map((one) => ({ id: one, label: t.rubrics.sources.policies[kind][one] })),
    onChange: (next) =>
      usePolicies.getState().set({ scope: "marketplace", kind, id }, next === "manual" ? null : (next as UpdatePolicy)),
  };
  return [{ id: `policy-${kind}-${id}`, type: "selects", label: t.updates.policy, hideLabel: true, selects: [part] }];
}

/** Ce qu’on fait d’une source : copier son adresse, ou la retirer. */
export function sourceActions(
  { url, name }: { url: string; name: string },
  message: string,
  remove: () => Promise<unknown>,
  t: ReturnType<typeof useT>,
): Action[] {
  const m = t.modules.marketplaces;
  return [
    ...(url ? [{ id: "copy", kind: "copy" as const, label: t.modules.creator.copyLink, copyValue: url }] : []),
    {
      id: "remove",
      label: t.rubrics.sources.remove,
      icon: listIcon(Trash2),
      danger: true,
      confirm: { title: t.rubrics.sources.removeTitle(name), message, confirmLabel: t.modules.dialogs.remove },
      onPress: () =>
        remove().catch((failure) =>
          notify({ title: m.removeFailed, description: errorMessage(failure), tone: "error" }),
        ),
    },
  ];
}

export function useDiscoverView(): RubricView {
  const t = useT();
  const r = t.rubrics.modules;
  const s = t.rubrics.sources;
  const overview = useModules((state) => state.overview);
  const catalog = useModules((state) => state.catalog);
  const sources = useModules((state) => state.sources);
  const marketplaces = useModules((state) => state.marketplaces);
  const failure = useModules((state) => state.failures.marketplaces);
  const checking = useModules((state) => state.checking);
  const offer = useModulesPage((state) => state.offer);
  const policies = usePolicies((state) => state.policies);
  const [adding, setAdding] = useState(false);
  useOpenedList("catalog");
  useEffect(() => startPolicies(), []);
  // Le catalogue se lit une fois, puis le store le suit.
  useEffect(() => {
    if (useModules.getState().catalog === undefined) void useModules.getState().loadCatalog();
  }, []);

  const read = () => {
    void useModules.getState().check();
    return useModules.getState().loadCatalog();
  };

  // Un module proposé par deux sources n’a qu’une tuile : celle de la première.
  const taken = new Set((overview ?? []).map((module) => module.module));
  const entriesOf = (source: Marketplace) =>
    catalog?.filter((entry) => entry.marketplace.id === source.id) ?? sources[source.id]?.entries;
  const proposals = new Map(
    (marketplaces ?? []).map((source) => [
      source.id,
      entriesOf(source)?.filter(({ module }) => {
        if (taken.has(module.id) || module.own || module.installed != null) return false;
        taken.add(module.id);
        return true;
      }),
    ]),
  );
  const all = [...proposals.values()].flatMap((entries) => entries ?? []);
  const shown = namer(all.map(({ module }) => module.name || module.id));

  // Un module installé, ou retiré par sa source, quitte sa fenêtre : elle se ferme.
  const opened = all.find((entry) => entry.key === offer);
  const gone = offer !== null && catalog !== undefined && overview !== undefined && !opened;
  useEffect(() => {
    if (gone) useModulesPage.setState({ offer: null });
  }, [gone]);

  const tileOf = (entry: CatalogEntry): GridTile => ({
    id: entry.key,
    label: shown(entry.module.name || entry.module.id, entry.module.id),
    icon: listIcon(Package),
    hue: moduleHue(entry.module.id),
    onPress: () => useModulesPage.setState({ offer: entry.key }),
    // Ce qui l’empêche se lit dans sa fenêtre.
    ...(cannotInstall(entry, t.modules.installed.cannotInstall)
      ? {}
      : {
          action: {
            label: t.modules.creator.list.installButton,
            icon: listIcon(Download),
            onPress: () => installModule(entry),
          },
        }),
  });

  const sourceSection = (source: Marketplace): SettingsSection => {
    const error = source.error ?? sources[source.id]?.error;
    const entries = proposals.get(source.id);
    const tiles = (entries ?? []).map(tileOf).sort(byLabel);
    return {
      id: `source-${source.id}`,
      title: source.name,
      actions: sourceActions(
        source,
        t.modules.marketplaces.removeModules,
        () => useModules.getState().removeMarketplace(source.id),
        t,
      ),
      settings: sourcePolicy("modules", source.id, marketplacePolicy(policies, "modules", source.id), t),
      content: (
        <Stack gap={12}>
          {error ? (
            <Alert tone="warning" title={s.silent} action={{ label: t.common.retry, onPress: () => void read() }}>
              {error}
            </Alert>
          ) : null}
          {tiles.length || (!entries && !error) ? (
            <TileGrid
              label={s.offers(source.name)}
              tiles={tiles}
              filterLabel={r.find}
              {...(entries ? {} : { loading: 6 })}
            />
          ) : error ? null : (
            <Text tone="muted">{s.nothing}</Text>
          )}
        </Stack>
      ),
    };
  };

  const add: Action = {
    id: "add",
    label: s.add,
    icon: listIcon(Plus),
    primary: true,
    onPress: () => setAdding(true),
  };
  const list = marketplaces?.length
    ? marketplaces.map(sourceSection)
    : [
        {
          id: "sources",
          content:
            !marketplaces && failure ? (
              <Alert tone="danger" title={s.unread} action={{ label: t.common.retry, onPress: () => void read() }}>
                {failure}
              </Alert>
            ) : marketplaces ? (
              <EmptyState
                icon={<Package aria-hidden="true" />}
                title={s.none}
                action={
                  <Button variant="primary" icon={listIcon(Plus)} onPress={() => setAdding(true)}>
                    {s.add}
                  </Button>
                }
              />
            ) : (
              <TileGrid label={t.rubrics.tabs.discover} tiles={[]} loading={6} />
            ),
        },
      ];
  const windows =
    adding || opened ? (
      <>
        {adding ? <AddMarketplaceDialog onClose={() => setAdding(false)} /> : null}
        {opened ? (
          <ModuleWindow
            key={opened.key}
            entry={opened}
            onInstall={() => {
              // La fenêtre laisse la place à l’installation, puis à la mise en route.
              useModulesPage.setState({ offer: null });
              void installModule(opened);
            }}
            onClose={() => useModulesPage.setState({ offer: null })}
          />
        ) : null}
      </>
    ) : null;
  return {
    actions: [
      ...(marketplaces?.length
        ? [
            {
              id: "check",
              kind: "refresh" as const,
              label: s.refresh,
              isRefreshing: checking,
              onPress: read,
            },
          ]
        : []),
      // Sans source, l’invitation au milieu de la page porte déjà ce bouton.
      ...(marketplaces?.length === 0 ? [] : [add]),
    ],
    sections: [...list, ...windowsSection(windows)],
  };
}
