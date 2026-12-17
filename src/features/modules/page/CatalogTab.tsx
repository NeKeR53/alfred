/**
 * Onglet Marketplaces de la page Création : les marketplaces branchés, une ligne chacun, qu’ils proposent des modules
 * (dépôt git d’Alfred) ou des skills (marketplace de skills d’APM), avec leur lien à partager. Leurs modules
 * s’installent depuis leur fiche. On y ajoute un marketplace (choix du type, parcours guidé existant), on les
 * synchronise, on en retire un.
 *
 * Chemin de chargement : les marketplaces de modules viennent du store des modules (lecture locale), leurs nombres de
 * modules du catalogue (lu à la première ouverture) ; ceux de skills du cache d’APM. Chaque source s’affiche dès
 * qu’elle arrive ; un marketplace injoignable garde sa ligne, avec son erreur.
 */
import { Download, Link2, RefreshCw, Trash2 } from "lucide-react";
import { type ReactNode, useEffect, useState } from "react";
import { type Action, type DetailSection, Drawer, ListPage, type ListPageColumn, type StatusMap } from "socle-ui";
import { type AlfredMessages, useT } from "../../../i18n";
import { intlLocale } from "../../../i18n/format";
import { notify } from "../../../shell/notifications";
import { AddSkillsDialog } from "../../skills/AddSkillsDialog";
import { apmApi, startApm, useApm } from "../../skills/apm";
import { marketplacePolicy, startPolicies, usePolicies } from "../../updates/policy";
import { policyField } from "../../updates/policyField";
import { errorMessage } from "../api";
import { type CatalogEntry, useModules } from "../store";
import { InstallFlow } from "./available";
import { AddMarketplaceDialog } from "./dialogs";
import { shortList } from "./InstalledTab";
import { openModules, useModulesPage } from "./open";

const icon = { size: 16, "aria-hidden": true } as const;

type Kind = "Modules" | "Skills";

interface Row {
  id: string;
  name: string;
  type: Kind;
  address: string;
  count: number | null;
  synced: string | null;
  state: "linked" | "unreachable";
  error: string | null;
  /** Éléments proposés, chacun par son identifiant : deux modules peuvent porter le même nom (Atlassian). */
  items: Array<{ id: string; title: string }>;
  /** Modules du marketplace pas encore dans l’espace : ils s’installent depuis sa fiche. */
  offers: CatalogEntry[];
  [key: string]: unknown;
}

const states = (t: AlfredMessages): StatusMap => ({
  linked: { label: t.modules.marketplaces.linked, tone: "success" },
  unreachable: { label: t.modules.marketplaces.unreachable, tone: "danger" },
});

/** Dernière synchronisation, en date courte ; « Injoignable » en échec ; vide quand le marketplace ne la dit pas (APM). */
function syncText(t: AlfredMessages, row: Row): string {
  if (row.error) return t.modules.marketplaces.unreachable;
  return row.synced
    ? new Date(row.synced).toLocaleString(intlLocale(), { dateStyle: "short", timeStyle: "short" })
    : "";
}

const kindOf = (row: Row) => (row.type === "Modules" ? "modules" : "skills");
/** Identifiant du marketplace dans la ligne `modules:<id>` ou `skills:<nom>`. */
const marketId = (row: Row) => row.id.slice(row.id.indexOf(":") + 1);

const failed = (title: string) => (failure: unknown) =>
  notify({ title, description: errorMessage(failure), tone: "error" });

/** Relit les deux sortes de marketplaces sur le réseau : mises à jour des modules, catalogues d’APM. */
function synchronize() {
  void useModules.getState().check();
  if (useApm.getState().status?.installed) void useApm.getState().loadMarketplaces(true);
}

function removeAction(t: AlfredMessages, row: Row): Action {
  const skills = row.type === "Skills";
  return {
    id: "remove",
    label: t.modules.marketplaces.remove,
    icon: <Trash2 {...icon} />,
    danger: true,
    confirm: {
      title: t.modules.marketplaces.removeTitle(row.name),
      message: skills ? t.modules.marketplaces.removeSkills : t.modules.marketplaces.removeModules,
      confirmLabel: t.modules.dialogs.remove,
    },
    onPress: () =>
      (skills
        ? apmApi.removeMarketplace(row.name)
        : useModules.getState().removeMarketplace(row.id.slice("modules:".length))
      ).catch(failed(t.modules.marketplaces.removeFailed)),
  };
}

export function useCatalogTab(): { main: ReactNode; detail: ReactNode } {
  const t = useT();
  const catalog = useModules((state) => state.catalog);
  const marketplaces = useModules((state) => state.marketplaces);
  const checking = useModules((state) => state.checking);
  const error = useModules((state) => state.failures.marketplaces);
  const updatedAt = useModules((state) => state.updatedAt);
  const selected = useModulesPage((state) => state.catalog);
  const apmInstalled = useApm((state) => state.status?.installed);
  const skillMarkets = useApm((state) => state.marketplaces);
  const [adding, setAdding] = useState<Kind | null>(null);
  const [installing, setInstalling] = useState<CatalogEntry | null>(null);

  const policies = usePolicies((state) => state.policies);
  useEffect(() => startApm(), []);
  useEffect(() => startPolicies(), []);
  useEffect(() => {
    if (apmInstalled && skillMarkets === undefined) void useApm.getState().loadMarketplaces();
  }, [apmInstalled, skillMarkets]);
  // Le nombre de modules de chaque marketplace vient du catalogue, lu une fois puis suivi par le store.
  useEffect(() => {
    if (catalog === undefined) void useModules.getState().loadCatalog();
  }, [catalog]);

  const rows: Row[] | undefined =
    marketplaces === undefined && skillMarkets === undefined
      ? undefined
      : [
          ...(marketplaces ?? []).map((market): Row => {
            const modules = catalog?.filter((entry) => entry.marketplace.id === market.id);
            return {
              id: `modules:${market.id}`,
              name: market.name,
              type: "Modules",
              address: market.url,
              count: modules ? modules.length : null,
              synced: market.lastChecked,
              state: market.error ? "unreachable" : "linked",
              error: market.error ?? null,
              items: (modules ?? []).map((entry) => ({
                id: entry.module.id,
                title: entry.module.name || entry.module.id,
              })),
              offers: (modules ?? []).filter((entry) => !entry.module.installed && !entry.module.own),
            };
          }),
          ...(skillMarkets ?? []).map((market): Row => {
            const skills = market.plugins.flatMap((plugin) =>
              plugin.skills.map((skill) => ({ id: `${plugin.name}/${skill}`, title: skill })),
            );
            return {
              id: `skills:${market.name}`,
              name: market.name,
              type: "Skills",
              address: market.url ?? "",
              count: skills.length,
              synced: null,
              state: market.error ? "unreachable" : "linked",
              error: market.error ?? null,
              items: skills,
              offers: [],
            };
          }),
        ];

  const columns: ListPageColumn<Row>[] = [
    { id: "name", label: t.modules.marketplaces.name },
    // L’adresse d’abord : première colonne de texte après le nom, elle prend la place restante (D-639 de socle).
    { id: "address", label: t.modules.marketplaces.address },
    { id: "type", label: t.modules.marketplaces.type, value: (row) => t.modules.marketplaces.kinds[row.type] },
    { id: "count", label: t.modules.marketplaces.count, type: "number" },
    {
      id: "synced",
      label: t.modules.marketplaces.synced,
      value: (row) => syncText(t, row),
    },
  ];

  const main = (
    <ListPage<Row>
      title={t.modules.tabs.marketplaces}
      description={t.modules.marketplaces.description}
      storageId="plugins/marketplaces"
      rows={rows}
      columns={columns}
      itemName={t.modules.marketplaces.itemName}
      search={{ label: t.modules.marketplaces.search }}
      selectedId={selected}
      onSelect={(row) => useModulesPage.setState({ catalog: row?.id ?? null })}
      rowActions={(row) => [
        // Le menu d’une ligne de tableau ne connaît pas `kind: "copy"` : la copie se fait ici, et un toast la dit.
        ...(row.address
          ? [
              {
                id: "copy",
                label: t.modules.creator.copyLink,
                icon: <Link2 {...icon} />,
                onPress: () =>
                  navigator.clipboard
                    .writeText(row.address)
                    .then(() => notify({ title: t.modules.creator.linkCopied, tone: "success" })),
              },
            ]
          : []),
        removeAction(t, row),
      ]}
      actions={[
        {
          id: "add-modules",
          label: t.modules.marketplaces.addModules,
          primary: !rows?.length,
          onPress: () => setAdding("Modules"),
        },
        { id: "add-skills", label: t.modules.marketplaces.addSkills, onPress: () => setAdding("Skills") },
        {
          id: "sync",
          label: checking ? t.modules.marketplaces.syncing : t.modules.marketplaces.sync,
          isDisabled: checking,
          onPress: synchronize,
        },
      ]}
      empty={{
        title: t.modules.marketplaces.empty,
        description: t.modules.marketplaces.emptyHint,
      }}
      hasError={error !== undefined}
      onRetry={() => useModules.getState().reload()}
      updatedAt={updatedAt}
    />
  );

  const row = rows?.find((candidate) => candidate.id === selected);
  const policyOf = (row: Row) => marketplacePolicy(policies, kindOf(row), marketId(row));
  const sections = (row: Row): DetailSection[] => [
    {
      id: "about",
      title: t.modules.marketplaces.marketplace,
      fields: [
        {
          id: "type",
          label: t.modules.marketplaces.type,
          value: row.type === "Modules" ? t.modules.marketplaces.modulesType : t.modules.marketplaces.skillsType,
        },
        { id: "address", label: t.modules.marketplaces.address, value: row.address },
        { id: "synced", label: t.modules.marketplaces.synced, value: syncText(t, row), hideEmpty: true },
        ...(row.error ? [{ id: "error", label: t.modules.marketplaces.error, value: row.error }] : []),
      ],
    },
    {
      id: "updates",
      title: t.modules.marketplaces.updates,
      fields: [
        policyField({
          t,
          label: row.name,
          value: t.modules.marketplaces.policyFor(t.updates.policies[policyOf(row)], row.type === "Modules"),
          selected: policyOf(row),
          onChange: (policy) =>
            void usePolicies
              .getState()
              .set({ scope: "marketplace", kind: kindOf(row), id: marketId(row) }, policy === "manual" ? null : policy),
        }),
      ],
      content: t.modules.marketplaces.policyHint(t.updates.hints[policyOf(row)], row.type === "Modules"),
    },
    {
      id: "items",
      title: t.modules.marketplaces.kinds[row.type],
      summary: row.count === null ? undefined : String(row.count),
      empty:
        row.count === null
          ? t.modules.marketplaces.reading
          : row.type === "Modules"
            ? t.modules.marketplaces.noModule
            : t.modules.marketplaces.noSkill,
      defaultCollapsed: row.offers.length === 0,
      content: shortList(
        t.modules.marketplaces.kinds[row.type],
        row.items,
        row.offers.length
          ? (item) => {
              const entry = row.offers.find((offer) => offer.module.id === item.id);
              return entry
                ? [
                    {
                      id: "install",
                      label: t.modules.creator.install(item.title),
                      icon: <Download {...icon} />,
                      disabledReason:
                        entry.module.blocked ??
                        (entry.module.conflict || entry.module.error ? t.modules.installed.cannotInstall : undefined),
                      onPress: () => setInstalling(entry),
                    },
                  ]
                : [];
            }
          : undefined,
      ),
    },
  ];

  const detail = row ? (
    <Drawer
      header={{
        title: row.name,
        subtitle: row.type === "Modules" ? t.modules.marketplaces.ofModules : t.modules.marketplaces.ofSkills,
        status: states(t)[row.state],
        actions: [
          {
            id: "open",
            label: row.type === "Modules" ? t.modules.marketplaces.seeModules : t.modules.marketplaces.seeSkills,
            primary: true,
            onPress: () => openModules({ tab: row.type === "Modules" ? "installed" : "skills" }),
          },
          { id: "sync", label: t.modules.marketplaces.sync, icon: <RefreshCw {...icon} />, onPress: synchronize },
          ...(row.address
            ? [{ id: "copy", label: t.modules.creator.copyLink, kind: "copy" as const, copyValue: row.address }]
            : []),
          removeAction(t, row),
        ],
      }}
      sections={sections(row)}
    />
  ) : (
    <Drawer
      isNotFound={Boolean(selected) && rows !== undefined}
      isLoading={Boolean(selected) && rows === undefined}
      emptyMessage={t.modules.marketplaces.select}
    />
  );
  // Les fenêtres vont avec la liste, au centre : le panneau de droite fermé n’est pas monté, et une fenêtre posée
  // dedans ne s’ouvrirait pas.
  return {
    main: (
      <>
        {main}
        {adding === "Modules" ? <AddMarketplaceDialog onClose={() => setAdding(null)} /> : null}
        {adding === "Skills" ? <AddSkillsDialog onClose={() => setAdding(null)} /> : null}
        {installing ? <InstallFlow entry={installing} onClose={() => setInstalling(null)} /> : null}
      </>
    ),
    detail,
  };
}
