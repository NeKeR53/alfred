/**
 * Onglet Marketplaces de la page Plugins (l’ancien Catalogue) : les modules des marketplaces branchés, filtrables par
 * marketplace, et la même fiche qu’un module installé, en lecture seule, avec « Importer ». Les marketplaces
 * s’ajoutent et se retirent dans les actions de l’onglet. Les marketplaces de skills d’APM y sont listés aussi : on y
 * ajoute des skills (« Ajouter des skills… ») et on les retire.
 */
import { Download, SquareArrowOutUpRight } from "lucide-react";
import { type ReactNode, useEffect, useMemo, useState } from "react";
import { type Action, type DetailSection, Drawer, ListPage, type ListPageColumn, type StatusMap } from "socle-ui";
import { notify } from "../../../shell/notifications";
import { AddSkillsDialog } from "../../skills/AddSkillsDialog";
import { type ApmMarketplace, apmApi, startApm, useApm } from "../../skills/apm";
import { errorMessage } from "../api";
import { InstallDialog } from "../dialogs";
import { type CatalogEntry, moduleActions, useModules } from "../store";
import { AddMarketplaceDialog } from "./dialogs";
import { shortList } from "./InstalledTab";
import { openModules, useModulesPage } from "./open";
import { catalogSummary } from "./summary";

const icon = { size: 16, "aria-hidden": true } as const;

interface Row {
  id: string;
  name: string;
  source: string;
  version: string;
  inSpace: string | null;
  [key: string]: unknown;
}

const IN_SPACE: StatusMap = {
  Installé: { label: "Installé", tone: "success" },
  "Mise à jour": { label: "Mise à jour", tone: "info" },
  "Développé ici": { label: "Développé ici", tone: "neutral" },
  "Même nom déjà là": { label: "Même nom déjà là", tone: "warning" },
  Illisible: { label: "Illisible", tone: "danger" },
};

/** Où en est ce module du catalogue dans l’espace de travail. */
function inSpace(entry: CatalogEntry): string | null {
  const { module } = entry;
  if (module.error) return "Illisible";
  if (module.own) return "Développé ici";
  if (module.installed) return module.version && module.installed !== module.version ? "Mise à jour" : "Installé";
  if (module.conflict) return "Même nom déjà là";
  return null;
}

/** Cadence d’une planification déclarée, en mots. */
function cadence(schedule: { everyMinutes?: number; everySeconds?: number; at?: string }): string {
  if (schedule.everyMinutes) return `toutes les ${schedule.everyMinutes} min`;
  if (schedule.everySeconds) return `toutes les ${schedule.everySeconds} s`;
  if (schedule.at) return `chaque jour à ${schedule.at}`;
  return "à la demande";
}

/** Les marketplaces de skills d’APM, en une phrase après celle des modules. */
function skillMarketsText(markets: ApmMarketplace[] | undefined): string {
  if (!markets?.length) return "";
  const names = markets.map((market) => {
    const count = market.plugins.reduce((total, plugin) => total + plugin.skills.length, 0);
    return `${market.name} (${count} ${count > 1 ? "skills" : "skill"})`;
  });
  return ` Marketplaces de skills (APM) : ${names.join(", ")}.`;
}

export function useCatalogTab(): { main: ReactNode; detail: ReactNode } {
  const catalog = useModules((state) => state.catalog);
  const marketplaces = useModules((state) => state.marketplaces);
  const checking = useModules((state) => state.checking);
  const error = useModules((state) => state.failures.catalog ?? state.failures.marketplaces);
  const updatedAt = useModules((state) => state.updatedAt);
  const selected = useModulesPage((state) => state.catalog);
  const active = useModulesPage((state) => state.tab === "catalog");
  const [installing, setInstalling] = useState<CatalogEntry | null>(null);
  const [adding, setAdding] = useState(false);
  const [addingSkills, setAddingSkills] = useState(false);
  const apmInstalled = useApm((state) => state.status?.installed);
  const skillMarkets = useApm((state) => state.marketplaces);

  useEffect(() => startApm(), []);
  // Les marketplaces de skills se lisent dans le cache d’APM, à la première ouverture de l’onglet.
  useEffect(() => {
    if (active && apmInstalled && skillMarkets === undefined) void useApm.getState().loadMarketplaces();
  }, [active, apmInstalled, skillMarkets]);

  // Le catalogue se lit à la première ouverture de l’onglet ; il suit ensuite les relectures du store.
  useEffect(() => {
    if (active && catalog === undefined) void useModules.getState().loadCatalog();
  }, [active, catalog]);

  const rows: Row[] | undefined = useMemo(
    () =>
      catalog?.map((entry) => ({
        id: entry.key,
        name: entry.module.name || entry.module.id,
        source: entry.marketplace.name,
        version: entry.module.version ?? "",
        inSpace: inSpace(entry),
      })),
    [catalog],
  );
  const columns: ListPageColumn<Row>[] = [
    { id: "name", label: "Nom" },
    { id: "source", label: "Marketplace" },
    { id: "version", label: "Version", type: "number", sortable: false },
    { id: "inSpace", label: "Dans l’espace", type: "status", statuses: IN_SPACE },
  ];
  const sources = (marketplaces ?? []).map((marketplace) => ({ id: marketplace.name, label: marketplace.name }));
  const unreachable = (marketplaces ?? []).filter((marketplace) => marketplace.error);
  const failed = (title: string) => (failure: unknown) =>
    notify({ title, description: errorMessage(failure), tone: "error" });

  const main = (
    <ListPage<Row>
      title="Marketplaces"
      description={`${
        marketplaces?.length
          ? `Les modules des marketplaces branchés : ${marketplaces.map((marketplace) => marketplace.name).join(", ")}.${
              unreachable.length
                ? ` Injoignable : ${unreachable.map((marketplace) => marketplace.name).join(", ")}.`
                : ""
            }`
          : "Branchez un marketplace pour voir ses modules."
      }${skillMarketsText(skillMarkets)}`}
      storageId="modules/catalogue"
      rows={rows}
      columns={columns}
      itemName={{ one: "module", other: "modules" }}
      summary={rows ? catalogSummary(rows.map((row) => row.inSpace)) : undefined}
      filters={[{ id: "source", label: "Marketplace", allLabel: "Tous les marketplaces", options: sources }]}
      search={{ label: "les modules des marketplaces" }}
      selectedId={selected}
      onSelect={(row) => useModulesPage.setState({ catalog: row?.id ?? null })}
      actions={[
        { id: "add", label: "Ajouter un marketplace…", primary: !marketplaces?.length, onPress: () => setAdding(true) },
        {
          id: "check",
          label: checking ? "Vérification des mises à jour…" : "Vérifier les mises à jour",
          isDisabled: checking,
          onPress: () => useModules.getState().check(),
        },
        {
          id: "skills",
          label: "Ajouter des skills…",
          onPress: () => setAddingSkills(true),
        },
        ...(skillMarkets ?? []).map(
          (market): Action => ({
            id: `remove-skills:${market.name}`,
            label: `Retirer le marketplace de skills ${market.name}…`,
            danger: true,
            confirm: {
              title: `Retirer le marketplace de skills ${market.name} ?`,
              message: "Ses skills déjà installés restent dans l’espace de travail.",
              confirmLabel: "Retirer",
            },
            onPress: () => apmApi.removeMarketplace(market.name).catch(failed("Retrait impossible")),
          }),
        ),
        ...(marketplaces ?? []).map(
          (marketplace): Action => ({
            id: `remove:${marketplace.id}`,
            label: `Retirer le marketplace ${marketplace.name}…`,
            danger: true,
            confirm: {
              title: `Retirer le marketplace ${marketplace.name} ?`,
              message:
                "Ses modules déjà importés restent dans l’espace de travail, mais ne reçoivent plus ses mises à jour.",
              confirmLabel: "Retirer",
            },
            onPress: () => useModules.getState().removeMarketplace(marketplace.id).catch(failed("Retrait impossible")),
          }),
        ),
      ]}
      empty={{
        title: "Aucun module dans le catalogue",
        description: "Branchez un marketplace pour voir ses modules.",
      }}
      hasError={error !== undefined}
      onRetry={() => useModules.getState().loadCatalog()}
      updatedAt={updatedAt}
    />
  );

  const entry = catalog?.find((candidate) => candidate.key === selected);
  const sections = ({ module }: CatalogEntry): DetailSection[] => [
    {
      id: "configuration",
      title: "Configuration",
      fields: [
        { id: "description", label: "Description", value: module.description },
        {
          id: "setup",
          label: "Parcours",
          value: module.clients?.length
            ? `${module.clients.length} ${module.clients.length > 1 ? "comptes demandés" : "compte demandé"} après l’import`
            : "Rien à configurer",
        },
        ...(module.blocked ? [{ id: "blocked", label: "Import", value: module.blocked }] : []),
        ...(module.error ? [{ id: "error", label: "Manifeste", value: module.error }] : []),
      ],
    },
    {
      id: "pages",
      title: "Pages",
      summary: module.pages?.length ? String(module.pages.length) : undefined,
      empty: "Aucune page",
      content: shortList(
        "Pages",
        (module.pages ?? []).map((page) => ({
          id: page.id,
          title: page.title,
          subtitle: page.description || undefined,
        })),
      ),
    },
    {
      id: "accounts",
      title: "Comptes",
      empty: "Aucun compte",
      content: shortList(
        "Comptes",
        (module.clients ?? []).map((client) => ({
          id: client.id,
          title: client.label || client.id,
          subtitle: client.optional ? "Facultatif, demandé après l’import" : "Demandé après l’import",
        })),
      ),
    },
    {
      id: "functions",
      title: "Fonctions",
      summary: module.functions?.length ? String(module.functions.length) : undefined,
      empty: "Aucune fonction",
      defaultCollapsed: true,
      content: shortList(
        "Fonctions",
        (module.functions ?? []).map((fn) => ({ id: fn.id, title: fn.id, subtitle: fn.description || undefined })),
      ),
    },
    {
      id: "automations",
      title: "Automatisations",
      empty: "Aucune automatisation",
      content: shortList("Automatisations", [
        ...(module.schedules ?? []).map((schedule) => ({
          id: `schedule:${schedule.id}`,
          title: schedule.description || schedule.id,
          subtitle: cadence(schedule),
        })),
        ...(module.webhooks ?? []).map((webhook) => ({
          id: `webhook:${webhook.id}`,
          title: webhook.description || webhook.id,
          subtitle: "Webhook",
        })),
      ]),
    },
    { id: "share", title: "Partage en équipe", empty: "Se règle après l’import" },
    {
      id: "dependencies",
      title: "Dépendances",
      fields: [
        {
          id: "requires",
          label: "Requiert",
          value: [
            ...(module.requires ?? []).map(
              (requirement) => `${requirement.module}${requirement.minVersion ? ` v${requirement.minVersion}+` : ""}`,
            ),
            ...(module.extends ? [`données de ${module.extends}`] : []),
          ].join(", "),
        },
        {
          id: "installs",
          label: "Importe aussi",
          value: (module.dependencies ?? []).map((step) => `${step.name} v${step.version}`).join(", "),
          hideEmpty: true,
        },
      ],
    },
    { id: "data", title: "Données", empty: "Se crée à l’import" },
  ];

  const header = (entry: CatalogEntry) => {
    const state = inSpace(entry);
    const installed = Boolean(entry.module.installed);
    const reason = entry.module.error
      ? "Son manifeste est illisible."
      : entry.module.own
        ? "Ce module est développé dans cet espace de travail."
        : installed
          ? "Déjà installé."
          : entry.module.conflict
            ? "Un module du même nom est déjà dans l’espace de travail."
            : (entry.module.blocked ?? undefined);
    return {
      title: entry.module.name || entry.module.id,
      subtitle: `Marketplace ${entry.marketplace.name}${entry.module.version ? ` · version ${entry.module.version}` : ""}`,
      status: state ? IN_SPACE[state] : { label: "Disponible", tone: "neutral" as const },
      actions: [
        {
          id: "import",
          label: "Importer",
          icon: <Download {...icon} />,
          primary: true,
          disabledReason: reason,
          onPress: () => setInstalling(entry),
        },
        ...(installed
          ? [
              {
                id: "open",
                label: "Ouvrir sa fiche dans Modules",
                icon: <SquareArrowOutUpRight {...icon} />,
                onPress: () => openModules({ module: entry.module.id }),
              },
            ]
          : []),
        {
          id: "copy",
          label: "Copier l’adresse du marketplace",
          kind: "copy" as const,
          copyValue: entry.marketplace.url,
        },
      ],
    };
  };

  const detail = (
    <>
      {entry ? (
        <Drawer header={header(entry)} sections={sections(entry)} />
      ) : (
        <Drawer
          isNotFound={Boolean(selected) && catalog !== undefined}
          isLoading={Boolean(selected) && catalog === undefined}
          emptyMessage="Sélectionnez un module pour voir sa fiche."
        />
      )}
      {installing ? (
        <InstallDialog
          module={installing.module}
          marketplace={installing.marketplace}
          onClose={() => setInstalling(null)}
          onConfirm={async () => {
            await moduleActions.install(installing.marketplace.id, installing.module.id, installing.module.version);
            setInstalling(null);
            notify({
              title: `${installing.module.name} importé`,
              description: "Sa fiche est dans Modules.",
              tone: "success",
              action: { label: "Ouvrir la fiche", run: () => openModules({ module: installing.module.id }) },
            });
          }}
        />
      ) : null}
      {adding ? <AddMarketplaceDialog onClose={() => setAdding(false)} /> : null}
      {addingSkills ? <AddSkillsDialog onClose={() => setAddingSkills(false)} /> : null}
    </>
  );
  return { main, detail };
}
