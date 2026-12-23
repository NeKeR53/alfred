/**
 * Réglages › Modules. Onglet Installés : les modules installés depuis un marketplace, chacun avec sa tuile, son état et
 * le geste qu’il attend. Onglet Découvrir : ceux que les marketplaces proposent, à installer d’un clic. Les modules
 * faits ici sont sur la page Création ; ce qu’ils attendent se lit en tête d’Installés.
 *
 * Chemin de chargement :
 * - premier affichage : les modules de l’espace (`modules.overview`, lecture locale gardée entre deux visites) ;
 * - arrière-plan : le catalogue des marketplaces (lu une fois par session, suivi ensuite par le store) remplit
 *   « À découvrir » à son arrivée ; les mises à jour remplissent l’état ;
 * - requêtes : aucune par ligne ; tout vient de `overview`, `updates` et `catalog`, déjà groupés par le store ;
 * - panne : un catalogue qui ne répond pas n’empêche rien ; les modules installés restent ; une lecture en échec se
 *   dit dans sa section, elle n’est jamais prise pour une liste vide.
 */
import { Download, Info, ListChecks, Package, RefreshCw, Settings2, Trash2 } from "lucide-react";
import { useEffect, useLayoutEffect } from "react";
import { type Action, Alert, type Setting, type SettingsSection, type SettingTag } from "socle-ui";
import { type AlfredMessages, useT } from "../../../i18n";
import { intlLocale } from "../../../i18n/format";
import { useShell } from "../../../shell/store";
import { openModuleSettings } from "../../settings/open";
import { todoRows } from "../../settings/TodoSettings";
import { installModule } from "../../setup/install";
import { openOnboarding } from "../../setup/Onboarding";
import type { ModuleUpdate } from "../api";
import { moduleHue, moduleTile } from "../moduleTile";
import { type CatalogEntry, countPendingUpdates, type ModuleOverview, useModules } from "../store";
import { cannotInstall, useInstallActions } from "./installActions";
import { ModuleWindow } from "./ModuleWindow";
import { useModuleMenu } from "./moduleMenu";
import { useModulesPage } from "./open";

const iconProps = { size: 16, "aria-hidden": true } as const;

function stateTag(t: AlfredMessages, module: ModuleOverview, update: ModuleUpdate | undefined): SettingTag {
  if (!module.setup.ready) return { label: t.rubrics.modules.stepsLeft(module.setup.left), tone: "warning" };
  if (update?.available && !update.blocked)
    return { label: t.modules.creator.list.states.update(update.available), tone: "info" };
  return module.status.tone === "success"
    ? { label: t.modules.creator.list.states.upToDate, tone: "success" }
    : { label: module.status.label, tone: module.status.tone };
}

/** Une partie de la rubrique : les modules installés, ou ceux que les marketplaces proposent. */
export function useModulesSections(part: "installed" | "discover"): SettingsSection[] {
  const t = useT();
  const r = t.rubrics.modules;
  const overview = useModules((state) => state.overview);
  const updates = useModules((state) => state.updates);
  const catalog = useModules((state) => state.catalog);
  const loading = useModules((state) => state.loading);
  const failure = useModules((state) => state.failures.overview);
  const checking = useModules((state) => state.checking);
  const offer = useModulesPage((state) => state.offer);
  const sections = useShell((state) => state.snapshot?.sections);
  const menu = useModuleMenu();
  const buttons = useInstallActions();

  // La rubrique ouverte, avant le premier dessin : elle ferme les fenêtres des autres. Découvrir le dit par ses
  // marketplaces (`useCatalogSections`).
  useLayoutEffect(() => {
    if (part === "installed" && useModulesPage.getState().tab !== "modules")
      useModulesPage.setState({ tab: "modules" });
  }, [part]);
  // La fiche des modules se lit si personne ne l’a lue ; le catalogue une fois par session, puis le store le suit.
  useEffect(() => {
    if (!useModules.getState().overview) void useModules.getState().reload();
  }, []);
  useEffect(() => {
    if (catalog === undefined) void useModules.getState().loadCatalog();
  }, [catalog]);

  const openedEntry = offer ? catalog?.find((entry) => entry.key === offer) : undefined;
  // Un module proposé installé ou retiré du catalogue quitte sa fenêtre : elle se ferme.
  const gone = offer !== null && catalog !== undefined && (!openedEntry || openedEntry.module.installed != null);
  useEffect(() => {
    if (gone) useModulesPage.setState({ offer: null });
  }, [gone]);

  const byName = (a: { name: string }, b: { name: string }) => a.name.localeCompare(b.name, intlLocale());

  const installed = (overview ?? []).filter((module) => module.origin.kind === "marketplace" && !module.hidden);
  // Un module proposé par deux marketplaces n’a qu’une ligne : celle du premier.
  const known = new Set((overview ?? []).map((module) => module.module));
  const seen = new Set<string>();
  const unique = (catalog ?? []).filter((entry) => {
    if (known.has(entry.module.id) || entry.module.own || seen.has(entry.module.id)) return false;
    seen.add(entry.module.id);
    return true;
  });
  const offers: CatalogEntry[] = unique.filter((entry) => entry.module.installed == null);
  // Un module que le catalogue dit installé, pas encore dans la fiche des modules (elle se relit), garde sa ligne.
  const arriving: CatalogEntry[] = unique.filter((entry) => entry.module.installed != null);
  // Deux modules du même nom (atlassian et atls) : l’identifiant les distingue, entre parenthèses.
  const counts = new Map<string, number>();
  for (const name of [...installed.map((m) => m.name || m.module), ...unique.map((e) => e.module.name || e.module.id)])
    counts.set(name, (counts.get(name) ?? 0) + 1);
  const shown = (name: string, id: string) => ((counts.get(name) ?? 0) > 1 ? `${name} (${id})` : name);

  const installedRows: Setting[] = installed
    .map((module) => ({ module, name: shown(module.name || module.module, module.module) }))
    .sort(byName)
    .map(({ module, name }): Setting => {
      const update = updates.find((candidate) => candidate.module === module.module);
      const primary: Action | null = module.setup.ready
        ? menu.primary(module)
        : {
            id: "resume",
            label: r.resume,
            primary: true,
            onPress: () => openOnboarding(module.module, "resume"),
          };
      const uninstall = buttons.cell({ module: module.module, name, installed: true }).at(-1);
      return {
        id: `module:${module.module}`,
        type: "item",
        label: name,
        ...moduleTile(module.module, sections),
        description:
          [module.description, r.describe(module.version, module.origin.name ?? "")].filter(Boolean).join(" · ") ||
          undefined,
        tags: [stateTag(t, module, update)],
        actions: [
          ...(primary ? [primary] : []),
          ...(module.setup.ready
            ? [
                {
                  id: "onboarding",
                  label: t.modules.creator.list.onboarding(name),
                  icon: <ListChecks {...iconProps} />,
                  onPress: () => openOnboarding(module.module, "resume"),
                },
              ]
            : []),
          {
            id: "settings",
            label: r.settings,
            icon: <Settings2 {...iconProps} />,
            onPress: () => openModuleSettings(module.module),
          },
          ...(uninstall
            ? [
                {
                  id: "uninstall",
                  label: uninstall.label,
                  icon: <Trash2 {...iconProps} />,
                  onPress: () => void uninstall.onPress(),
                },
              ]
            : []),
        ],
      };
    });

  const arrivingRows: Setting[] = arriving.map((entry): Setting => {
    const name = shown(entry.module.name || entry.module.id, entry.module.id);
    return {
      id: `module:${entry.module.id}`,
      type: "item",
      label: name,
      ...moduleTile(entry.module.id, sections),
      description: r.describe(entry.module.installed ?? "", entry.marketplace.name) || undefined,
      actions: buttons.cell({ module: entry.module.id, name, installed: true }).map((action, index) => ({
        id: `cell-${index}`,
        label: action.label,
        icon: action.icon,
        onPress: action.onPress,
      })),
    };
  });

  const offerRows: Setting[] = offers
    .map((entry) => ({ entry, name: shown(entry.module.name || entry.module.id, entry.module.id) }))
    .sort(byName)
    .map(({ entry, name }): Setting => {
      const blocked = cannotInstall(entry, t.modules.installed.cannotInstall);
      return {
        id: `offer:${entry.key}`,
        type: "item",
        label: name,
        icon: <Package {...iconProps} />,
        hue: moduleHue(entry.module.id),
        description: entry.module.description || undefined,
        actions: [
          {
            id: "install",
            label: t.modules.creator.list.install(name),
            icon: <Download {...iconProps} />,
            ...(blocked ? { disabledReason: blocked } : {}),
            onPress: () => installModule(entry),
          },
          {
            id: "details",
            label: r.details(name),
            icon: <Info {...iconProps} />,
            onPress: () => useModulesPage.setState({ offer: entry.key }),
          },
        ],
      };
    });

  const pending = countPendingUpdates(updates);
  const unread = failure !== undefined && !overview;
  const installedSection: SettingsSection = {
    id: "installed",
    title: r.installed,
    statusColumn: true,
    isLoading: overview === undefined && failure === undefined,
    actions: [
      {
        id: "check",
        label: checking ? t.modules.skillsTab.checking : t.modules.installed.check,
        icon: <RefreshCw {...iconProps} />,
        isDisabled: checking || loading,
        onPress: () => useModules.getState().check(),
      },
      ...(pending > 0
        ? [{ id: "update-all", label: t.modules.installed.updateAll(pending), onPress: menu.updateAll }]
        : []),
    ],
    settings: [...installedRows, ...arrivingRows],
    emptyMessage: unread ? undefined : r.installedEmpty,
    content: unread ? (
      <Alert announce tone="danger" title={t.settings.todo.readFailed}>
        {failure}
      </Alert>
    ) : undefined,
  };
  // Les fenêtres vont dans leur propre section, à la fin : les ouvrir ne change rien à la liste, ni à son état vide.
  const windowsSection: SettingsSection = {
    id: "windows",
    content: (
      <>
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
  };
  const discoverSection: SettingsSection = {
    id: "discover",
    title: r.discover,
    isLoading: catalog === undefined,
    settings: offerRows,
    emptyMessage: r.discoverEmpty,
  };

  const windows = menu.dialogs || buttons.dialogs || openedEntry ? [windowsSection] : [];
  if (part === "discover") return [discoverSection, ...windows];

  // Un module fait ici n’a pas de ligne : ce qu’il attend se dit au-dessus. Un partage en échec se dit pour tous.
  const listed = new Set(installed.map((module) => module.module));
  const waiting = todoRows(
    (overview ?? []).filter((module) => !listed.has(module.module) || module.share?.lastError),
    t.settings.todo,
  );
  return [
    ...(waiting.length ? [{ id: "waiting", title: r.waiting, settings: waiting }] : []),
    installedSection,
    ...windows,
  ];
}
