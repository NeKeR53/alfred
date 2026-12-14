/**
 * Onglet Marketplaces de la page Plugins, le dernier : les marketplaces eux-mêmes, une ligne chacun, qu’ils proposent
 * des modules (dépôt git d’Alfred) ou des skills (marketplace de skills d’APM). Rien d’autre : les modules
 * disponibles sont dans Modules, les skills disponibles dans Skills. On y ajoute un marketplace (choix du type,
 * parcours guidé existant), on les synchronise, on en retire un.
 *
 * Chemin de chargement : les marketplaces de modules viennent du store des modules (lecture locale), leurs nombres de
 * modules du catalogue (lu à la première ouverture) ; ceux de skills du cache d’APM. Chaque source s’affiche dès
 * qu’elle arrive ; un marketplace injoignable garde sa ligne, avec son erreur.
 */
import { RefreshCw, Trash2 } from "lucide-react";
import { type ReactNode, useEffect, useState } from "react";
import { type Action, type DetailSection, Drawer, ListPage, type ListPageColumn, type StatusMap } from "socle-ui";
import { intlLocale } from "../../../i18n/format";
import { notify } from "../../../shell/notifications";
import { AddSkillsDialog } from "../../skills/AddSkillsDialog";
import { apmApi, startApm, useApm } from "../../skills/apm";
import { marketplacePolicy, POLICY_HINTS, POLICY_LABELS, startPolicies, usePolicies } from "../../updates/policy";
import { policyField } from "../../updates/policyField";
import { errorMessage } from "../api";
import { useModules } from "../store";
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
  state: string;
  error: string | null;
  items: string[];
  [key: string]: unknown;
}

const STATES: StatusMap = {
  Branché: { label: "Branché", tone: "success" },
  Injoignable: { label: "Injoignable", tone: "danger" },
};

/** Dernière synchronisation, en date courte ; « Injoignable » en échec ; vide quand le marketplace ne la dit pas (APM). */
function syncText(row: Row): string {
  if (row.error) return "Injoignable";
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

function removeAction(row: Row): Action {
  const skills = row.type === "Skills";
  return {
    id: "remove",
    label: "Retirer…",
    icon: <Trash2 {...icon} />,
    danger: true,
    confirm: {
      title: `Retirer le marketplace ${row.name} ?`,
      message: skills
        ? "Ses skills déjà installés restent dans l’espace de travail."
        : "Ses modules déjà importés restent dans l’espace de travail, mais ne reçoivent plus ses mises à jour.",
      confirmLabel: "Retirer",
    },
    onPress: () =>
      (skills
        ? apmApi.removeMarketplace(row.name)
        : useModules.getState().removeMarketplace(row.id.slice("modules:".length))
      ).catch(failed("Retrait impossible")),
  };
}

export function useCatalogTab(): { main: ReactNode; detail: ReactNode } {
  const catalog = useModules((state) => state.catalog);
  const marketplaces = useModules((state) => state.marketplaces);
  const checking = useModules((state) => state.checking);
  const error = useModules((state) => state.failures.marketplaces);
  const updatedAt = useModules((state) => state.updatedAt);
  const selected = useModulesPage((state) => state.catalog);
  const apmInstalled = useApm((state) => state.status?.installed);
  const skillMarkets = useApm((state) => state.marketplaces);
  const [adding, setAdding] = useState<Kind | null>(null);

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
              state: market.error ? "Injoignable" : "Branché",
              error: market.error ?? null,
              items: (modules ?? []).map((entry) => entry.module.name || entry.module.id),
            };
          }),
          ...(skillMarkets ?? []).map((market): Row => {
            const skills = market.plugins.flatMap((plugin) => plugin.skills);
            return {
              id: `skills:${market.name}`,
              name: market.name,
              type: "Skills",
              address: market.url ?? "",
              count: skills.length,
              synced: null,
              state: market.error ? "Injoignable" : "Branché",
              error: market.error ?? null,
              items: skills,
            };
          }),
        ];

  const columns: ListPageColumn<Row>[] = [
    { id: "name", label: "Nom" },
    { id: "type", label: "Type" },
    { id: "address", label: "Adresse" },
    { id: "count", label: "Éléments", type: "number" },
    {
      id: "synced",
      label: "Dernière synchro",
      value: syncText,
    },
  ];

  const main = (
    <ListPage<Row>
      title="Marketplaces"
      description="Les sources de modules et de skills. Leurs modules sont dans Modules, leurs skills dans Skills."
      storageId="plugins/marketplaces"
      rows={rows}
      columns={columns}
      itemName={{ one: "marketplace", other: "marketplaces" }}
      search={{ label: "les marketplaces" }}
      selectedId={selected}
      onSelect={(row) => useModulesPage.setState({ catalog: row?.id ?? null })}
      rowActions={(row) => [removeAction(row)]}
      actions={[
        {
          id: "add-modules",
          label: "Ajouter un marketplace de modules…",
          primary: !rows?.length,
          onPress: () => setAdding("Modules"),
        },
        { id: "add-skills", label: "Ajouter un marketplace de skills…", onPress: () => setAdding("Skills") },
        {
          id: "sync",
          label: checking ? "Synchronisation…" : "Synchroniser",
          isDisabled: checking,
          onPress: synchronize,
        },
      ]}
      empty={{
        title: "Aucun marketplace",
        description: "Ajoutez un marketplace de modules (un dépôt git) ou de skills (APM).",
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
      title: "Marketplace",
      fields: [
        { id: "type", label: "Type", value: row.type === "Modules" ? "Modules (dépôt git d’Alfred)" : "Skills (APM)" },
        { id: "address", label: "Adresse", value: row.address },
        { id: "synced", label: "Dernière synchro", value: syncText(row), hideEmpty: true },
        ...(row.error ? [{ id: "error", label: "Erreur", value: row.error }] : []),
      ],
    },
    {
      id: "updates",
      title: "Mises à jour",
      fields: [
        policyField({
          label: row.name,
          value: `${POLICY_LABELS[policyOf(row)]}, pour ses ${row.type === "Modules" ? "modules" : "skills"}`,
          selected: policyOf(row),
          onChange: (policy) =>
            void usePolicies
              .getState()
              .set({ scope: "marketplace", kind: kindOf(row), id: marketId(row) }, policy === "manual" ? null : policy),
        }),
      ],
      content: `${POLICY_HINTS[policyOf(row)]} Un ${row.type === "Modules" ? "module" : "skill"} peut avoir sa propre politique, dans sa fiche. Un élément modifié sur place n’est jamais écrasé.`,
    },
    {
      id: "items",
      title: row.type,
      summary: row.count === null ? undefined : String(row.count),
      empty: row.count === null ? "Lecture…" : row.type === "Modules" ? "Aucun module" : "Aucun skill",
      defaultCollapsed: true,
      content: shortList(
        row.type,
        row.items.map((item) => ({ id: item, title: item })),
      ),
    },
  ];

  const detail = (
    <>
      {row ? (
        <Drawer
          header={{
            title: row.name,
            subtitle: row.type === "Modules" ? "Marketplace de modules" : "Marketplace de skills",
            status: STATES[row.state],
            actions: [
              {
                id: "open",
                label: row.type === "Modules" ? "Voir ses modules" : "Voir ses skills",
                primary: true,
                onPress: () => openModules({ tab: row.type === "Modules" ? "installed" : "skills" }),
              },
              { id: "sync", label: "Synchroniser", icon: <RefreshCw {...icon} />, onPress: synchronize },
              ...(row.address
                ? [{ id: "copy", label: "Copier l’adresse", kind: "copy" as const, copyValue: row.address }]
                : []),
              removeAction(row),
            ],
          }}
          sections={sections(row)}
        />
      ) : (
        <Drawer
          isNotFound={Boolean(selected) && rows !== undefined}
          isLoading={Boolean(selected) && rows === undefined}
          emptyMessage="Sélectionnez un marketplace pour voir sa fiche."
        />
      )}
      {adding === "Modules" ? <AddMarketplaceDialog onClose={() => setAdding(null)} /> : null}
      {adding === "Skills" ? <AddSkillsDialog onClose={() => setAdding(null)} /> : null}
    </>
  );
  return { main, detail };
}
