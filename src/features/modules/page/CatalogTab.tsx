/**
 * Onglet Marketplaces de la page Création (et rubrique Extensions > Marketplaces des Réglages) : une vitrine de
 * modules, faite pour installer. Au centre, chaque module proposé par les marketplaces branchés, en tableau d’une ligne : son
 * nom, sa description, sa version, son marketplace, son état, et un bouton toujours visible selon son état (Installer, Mettre à jour,
 * Ouvrir : `Table cellAction`, D-657). Une recherche et un choix du marketplace filtrent les lignes. Dessous, au second
 * plan, les marketplaces branchés (de modules ou de skills) ; un clic sur l’un ouvre sa fiche à droite : synchroniser, copier le lien,
 * politique de mise à jour, retirer. Les skills proposés restent dans l’onglet Skills. Les deux sections sont accolées
 * sous le bandeau (`PageSection joined`, D-658) : tableau et liste touchent les bords, comme une `ListPage`.
 *
 * Chemin de chargement :
 * - premier affichage : la barre de recherche, les titres et les modules déjà connus (catalogue gardé par le store
 *   entre deux visites) ; sinon une attente à la place du tableau seulement ;
 * - arrière-plan : la liste des marketplaces (store des modules, lecture locale), puis le catalogue (une lecture par
 *   marketplace, en parallèle, chacun affiché dès qu’il répond), les marketplaces de skills (cache d’APM) et les
 *   politiques de mise à jour ;
 * - requêtes : `loadCatalog` une fois par session (suivi ensuite par le store), `loadMarketplaces` d’APM une fois ;
 * - panne : un marketplace injoignable garde ses modules connus, et un encart local le dit, avec « Réessayer ».
 */
import { RefreshCw, Trash2 } from "lucide-react";
import { type ReactNode, useDeferredValue, useEffect, useState } from "react";
import {
  type Action,
  Alert,
  Badge,
  type DetailSection,
  Drawer,
  List,
  type ListItemData,
  Page,
  PageSection,
  SearchInput,
  Select,
  type StatusMap,
  Table,
  type TableCellAction,
  type TableColumn,
} from "socle-ui";
import { type AlfredMessages, useT } from "../../../i18n";
import { intlLocale } from "../../../i18n/format";
import { Text } from "../../../kit";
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
import { useModuleMenu } from "./moduleMenu";
import { openModules, useModulesPage } from "./open";

const icon = { size: 16, "aria-hidden": true } as const;

type Kind = "Modules" | "Skills";

/** Un marketplace branché, de modules ou de skills. */
interface Market {
  /** `modules:<id>` ou `skills:<nom>`. */
  id: string;
  name: string;
  type: Kind;
  address: string;
  count: number | null;
  synced: string | null;
  error: string | null;
  /** Skills proposés (marketplace de skills). */
  skills: Array<{ id: string; title: string }>;
}

/** Un module proposé, ligne de la vitrine. */
interface Offer {
  id: string;
  name: string;
  /** L’identifiant, quand un autre module porte le même nom. */
  precision: string | undefined;
  description: string;
  version: string;
  marketplace: string;
  badge: { label: string; tone: "info" | "neutral" | "success" } | null;
  /** Le bouton toujours visible de la ligne : Installer, Mettre à jour ou Ouvrir. */
  action: TableCellAction;
  [key: string]: unknown;
}

const kindOf = (market: Market) => (market.type === "Modules" ? "modules" : "skills");
/** Identifiant du marketplace dans `modules:<id>` ou `skills:<nom>`. */
const marketId = (market: Market) => market.id.slice(market.id.indexOf(":") + 1);

const failed = (title: string) => (failure: unknown) =>
  notify({ title, description: errorMessage(failure), tone: "error" });

/** Relit les deux sortes de marketplaces sur le réseau : mises à jour et catalogue des modules, catalogues d’APM. */
function synchronize() {
  void useModules.getState().check();
  void useModules.getState().loadCatalog();
  if (useApm.getState().status?.installed) void useApm.getState().loadMarketplaces(true);
}

/** Dernière synchronisation, en date courte ; vide quand le marketplace ne la dit pas (APM). */
function syncText(synced: string | null): string {
  return synced ? new Date(synced).toLocaleString(intlLocale(), { dateStyle: "short", timeStyle: "short" }) : "";
}

function removeAction(t: AlfredMessages, market: Market): Action {
  const skills = market.type === "Skills";
  return {
    id: "remove",
    label: t.modules.marketplaces.remove,
    icon: <Trash2 {...icon} />,
    danger: true,
    confirm: {
      title: t.modules.marketplaces.removeTitle(market.name),
      message: skills ? t.modules.marketplaces.removeSkills : t.modules.marketplaces.removeModules,
      confirmLabel: t.modules.dialogs.remove,
    },
    onPress: () =>
      (skills
        ? apmApi.removeMarketplace(market.name)
        : useModules.getState().removeMarketplace(marketId(market))
      ).catch(failed(t.modules.marketplaces.removeFailed)),
  };
}

/** Texte cherché dans une ligne : nom, identifiant, description, marketplace. */
const haystack = (entry: CatalogEntry) =>
  [entry.module.name, entry.module.id, entry.module.description, entry.marketplace.name]
    .filter(Boolean)
    .join(" ")
    .toLocaleLowerCase();

export function useCatalogTab(): { main: ReactNode; detail: ReactNode } {
  const t = useT();
  const m = t.modules.marketplaces;
  const v = m.showcase;
  const catalog = useModules((state) => state.catalog);
  const marketplaces = useModules((state) => state.marketplaces);
  const overview = useModules((state) => state.overview);
  const updates = useModules((state) => state.updates);
  const checking = useModules((state) => state.checking);
  const catalogFailure = useModules((state) => state.failures.catalog);
  const listFailure = useModules((state) => state.failures.marketplaces);
  const selected = useModulesPage((state) => state.catalog);
  const apmInstalled = useApm((state) => state.status?.installed);
  const skillMarkets = useApm((state) => state.marketplaces);
  const skillFailure = useApm((state) => state.marketplacesFailure);
  const policies = usePolicies((state) => state.policies);
  const menu = useModuleMenu();
  const [adding, setAdding] = useState<Kind | null>(null);
  const [installing, setInstalling] = useState<CatalogEntry | null>(null);
  const [search, setSearch] = useState("");
  const [market, setMarket] = useState<string | null>(null);
  const query = useDeferredValue(search.trim().toLocaleLowerCase());

  useEffect(() => startApm(), []);
  useEffect(() => startPolicies(), []);
  useEffect(() => {
    if (apmInstalled && skillMarkets === undefined) void useApm.getState().loadMarketplaces();
  }, [apmInstalled, skillMarkets]);
  // Le catalogue se lit une fois, puis le store le suit.
  useEffect(() => {
    if (catalog === undefined) void useModules.getState().loadCatalog();
  }, [catalog]);

  const markets: Market[] | undefined =
    marketplaces === undefined && skillMarkets === undefined
      ? undefined
      : [
          ...(marketplaces ?? []).map((source): Market => {
            const count = catalog?.filter((entry) => entry.marketplace.id === source.id).length;
            return {
              id: `modules:${source.id}`,
              name: source.name,
              type: "Modules",
              address: source.url,
              count: count ?? null,
              synced: source.lastChecked,
              error: source.error ?? null,
              skills: [],
            };
          }),
          ...(skillMarkets ?? []).map((source): Market => {
            const skills = source.plugins.flatMap((plugin) =>
              plugin.skills.map((skill) => ({ id: `${plugin.name}/${skill}`, title: skill })),
            );
            return {
              id: `skills:${source.name}`,
              name: source.name,
              type: "Skills",
              address: source.url ?? "",
              count: skills.length,
              synced: null,
              error: source.error ?? null,
              skills,
            };
          }),
        ];

  // Un marketplace retiré quitte le filtre et la fiche : le panneau se ferme, la vitrine montre tout.
  const marketGone = market !== null && marketplaces !== undefined && !marketplaces.some((x) => x.id === market);
  const selectedGone = selected !== null && markets !== undefined && !markets.some((x) => x.id === selected);
  useEffect(() => {
    if (marketGone) setMarket(null);
  }, [marketGone]);
  useEffect(() => {
    if (selectedGone) useModulesPage.setState({ catalog: null });
  }, [selectedGone]);

  // Les modules, par nom puis par identifiant : une installation ne les déplace pas.
  const sorted = [...(catalog ?? [])].sort(
    (a, b) =>
      (a.module.name || a.module.id).localeCompare(b.module.name || b.module.id, intlLocale()) ||
      a.module.id.localeCompare(b.module.id),
  );
  const matching = sorted.filter(
    (entry) => (market === null || entry.marketplace.id === market) && (!query || haystack(entry).includes(query)),
  );
  // Deux modules du même nom (atlassian et atls) : l’identifiant les distingue, en précision du nom.
  const names = new Map<string, number>();
  for (const entry of sorted) {
    const name = entry.module.name || entry.module.id;
    names.set(name, (names.get(name) ?? 0) + 1);
  }

  /** Une ligne de la vitrine : le module, son état, et l’action que montre son bouton. */
  const offerRow = (entry: CatalogEntry): Offer => {
    const module = entry.module;
    const name = module.name || module.id;
    const installed = module.installed != null || overview?.some((item) => item.module === module.id) === true;
    const update = updates.find(
      (candidate) =>
        candidate.module === module.id &&
        candidate.marketplace === entry.marketplace.id &&
        candidate.available &&
        !candidate.blocked,
    );
    const known = overview?.find((item) => item.module === module.id);
    const updateAction = update && known ? menu.primary(known) : null;
    const action: TableCellAction =
      updateAction?.id === "update" && updateAction.onPress
        ? { label: v.update, onPress: updateAction.onPress }
        : module.own || installed
          ? { label: v.open, onPress: () => void openModules({ module: module.id }) }
          : {
              label: v.install,
              onPress: () => setInstalling(entry),
              ...((module.blocked ?? (module.conflict || module.error))
                ? { disabledReason: module.blocked ?? t.modules.installed.cannotInstall }
                : {}),
            };
    const badge = update?.available
      ? { label: v.newVersion(update.available), tone: "info" as const }
      : module.own
        ? { label: v.own, tone: "neutral" as const }
        : installed
          ? { label: v.installed, tone: "success" as const }
          : null;
    return {
      id: entry.key,
      name,
      precision: (names.get(name) ?? 0) > 1 ? module.id : undefined,
      description: module.error ?? module.description ?? "",
      version: module.version ?? "",
      marketplace: entry.marketplace.name,
      badge,
      action,
    };
  };
  const offers = matching.map(offerRow);
  const columns: TableColumn[] = [
    // Place qui manque (D-660) : Description, puis État, puis Marketplace se masquent ; l'action reste collée à droite.
    { id: "name", label: m.name, width: 200 },
    { id: "description", label: t.modules.catalog.description, grow: true, priority: 3 },
    { id: "version", label: t.modules.dialogs.version, align: "end", width: 90 },
    { id: "marketplace", label: v.market, width: 140, priority: 1 },
    { id: "state", label: t.modules.accounts.status, width: 150, priority: 2 },
    { id: "action", label: v.action, width: 150, required: true, pinned: "end" },
  ];
  const cell = (row: Offer, column: string): ReactNode => {
    if (column === "state") return row.badge ? <Badge tone={row.badge.tone}>{row.badge.label}</Badge> : null;
    if (column === "action") return null;
    return row[column as "name" | "description" | "version" | "marketplace"];
  };
  // Le bouton toujours visible de la ligne (D-657) : il agit sans sélectionner la ligne.
  const cellAction = (row: Offer, column: string) => (column === "action" ? row.action : undefined);

  const moduleMarkets = marketplaces ?? [];
  const noMarket = marketplaces !== undefined && moduleMarkets.length === 0;
  const addModules: Action = {
    id: "add-modules",
    label: m.addModules,
    primary: true,
    onPress: () => setAdding("Modules"),
  };
  const catalogState =
    listFailure !== undefined && marketplaces === undefined
      ? ("error" as const)
      : catalog === undefined && !noMarket
        ? ("loading" as const)
        : ("ready" as const);
  const empty = noMarket
    ? { title: m.empty, description: v.emptyHint, action: addModules }
    : catalog !== undefined && matching.length === 0
      ? query || market
        ? { title: v.noMatch, description: v.noMatchHint }
        : { title: m.noModule, description: v.noModule }
      : undefined;
  const unreachable = [
    catalogFailure,
    ...moduleMarkets.filter((source) => source.error && !catalogFailure).map((source) => source.name),
    skillFailure,
  ].filter(Boolean);

  const marketItems: ListItemData[] = (markets ?? []).map((source) => ({
    id: source.id,
    title: source.name,
    subtitle: source.error
      ? source.error
      : source.count === null
        ? m.kinds[source.type]
        : source.type === "Modules"
          ? v.modulesCount(source.count)
          : v.skillsCount(source.count),
    ...(source.error ? { status: { label: m.unreachable, tone: "danger" as const } } : {}),
  }));

  const main = (
    <Page
      toolbarAppearance="band"
      // Rien à chercher sans module (le catalogue en lecture garde sa recherche) ; le choix du marketplace à partir de deux (montés seulement s’ils servent).
      toolbar={
        noMarket || catalog?.length === 0 ? undefined : (
          <>
            <SearchInput
              label={v.search}
              width="fit"
              value={search}
              onChange={(criteria) => {
                setSearch(criteria.text);
              }}
            />
            {moduleMarkets.length > 1 ? (
              <Select
                label={v.market}
                hideLabel
                width="md"
                options={[
                  { id: "", label: v.allMarkets },
                  ...moduleMarkets.map((source) => ({ id: source.id, label: source.name })),
                ]}
                value={market ?? ""}
                onChange={(id) => {
                  setMarket(id || null);
                }}
              />
            ) : null}
          </>
        )
      }
    >
      {unreachable.length > 0 ? (
        <Alert tone="danger" action={{ label: v.retry, onPress: synchronize }}>
          {v.unreachable(unreachable.join(" · "))}
        </Alert>
      ) : null}
      <PageSection
        title={v.title}
        joined
        description={noMarket ? undefined : v.hint}
        state={catalogState}
        onRetry={() => useModules.getState().reload()}
        {...(empty ? { empty } : {})}
      >
        {offers.length > 0 ? (
          <Table<Offer>
            label={v.title}
            columns={columns}
            rows={offers}
            selectionMode="none"
            renderCell={cell}
            cellAction={cellAction}
            rowDescription={(row) => row.precision}
            searchTerms={query ? [query] : []}
          />
        ) : null}
      </PageSection>
      <PageSection
        title={v.markets}
        joined
        description={v.marketsHint}
        state={markets === undefined ? "loading" : "ready"}
        actions={[
          { ...addModules, primary: !noMarket },
          // Rien à synchroniser sans marketplace.
          ...(marketItems.length > 0
            ? [
                {
                  id: "sync",
                  label: checking ? m.syncing : m.sync,
                  icon: <RefreshCw {...icon} />,
                  isDisabled: checking,
                  onPress: synchronize,
                },
              ]
            : []),
          { id: "add-skills", label: m.addSkills, onPress: () => setAdding("Skills") },
        ]}
      >
        {marketItems.length > 0 ? (
          <List
            label={v.markets}
            items={marketItems}
            selectionMode="single"
            selectedKeys={selected ? [selected] : []}
            onSelectionChange={(keys) => {
              const [key] = [...keys];
              useModulesPage.setState({ catalog: typeof key === "string" ? key : null });
            }}
          />
        ) : null}
      </PageSection>
    </Page>
  );

  const chosen = markets?.find((candidate) => candidate.id === selected);
  const policyOf = (source: Market) => marketplacePolicy(policies, kindOf(source), marketId(source));
  const sections = (source: Market): DetailSection[] => [
    ...(source.error ? [{ id: "error", title: m.error, content: <Text tone="danger">{source.error}</Text> }] : []),
    {
      id: "updates",
      title: m.updates,
      fields: [
        policyField({
          t,
          label: source.name,
          value: m.policyFor(t.updates.policies[policyOf(source)], source.type === "Modules"),
          selected: policyOf(source),
          onChange: (policy) =>
            void usePolicies
              .getState()
              .set(
                { scope: "marketplace", kind: kindOf(source), id: marketId(source) },
                policy === "manual" ? null : policy,
              ),
        }),
      ],
      content: m.policyHint(t.updates.hints[policyOf(source)], source.type === "Modules"),
    },
    ...(source.type === "Skills"
      ? [
          {
            id: "skills",
            title: v.skills,
            summary: String(source.skills.length),
            empty: m.noSkill,
            content: shortList(v.skills, source.skills),
          },
        ]
      : []),
    {
      id: "connection",
      title: v.connection,
      defaultCollapsed: true,
      fields: [
        { id: "address", label: m.address, value: source.address },
        { id: "synced", label: m.synced, value: syncText(source.synced), hideEmpty: true },
      ],
    },
  ];
  const unreachableStatus: StatusMap[string] = { label: m.unreachable, tone: "danger" };

  // Rien de choisi : pas de panneau (D-651). Un marketplace choisi pas encore lu : sa fiche attend à sa place.
  const detail = chosen ? (
    <Drawer
      header={{
        title: chosen.name,
        subtitle:
          chosen.count === null
            ? chosen.type === "Modules"
              ? m.ofModules
              : m.ofSkills
            : `${chosen.type === "Modules" ? m.ofModules : m.ofSkills} · ${
                chosen.type === "Modules" ? v.modulesCount(chosen.count) : v.skillsCount(chosen.count)
              }`,
        ...(chosen.error ? { status: unreachableStatus } : {}),
        actions: [
          {
            id: "open",
            label: chosen.type === "Modules" ? m.seeModules : m.seeSkills,
            primary: true,
            onPress: () => {
              if (chosen.type === "Modules") {
                setMarket(marketId(chosen));
              } else openModules({ tab: "skills" });
            },
          },
          { id: "sync", label: m.sync, icon: <RefreshCw {...icon} />, onPress: synchronize },
          ...(chosen.address
            ? [{ id: "copy", label: t.modules.creator.copyLink, kind: "copy" as const, copyValue: chosen.address }]
            : []),
          removeAction(t, chosen),
        ],
      }}
      sections={sections(chosen)}
    />
  ) : selected && markets === undefined ? (
    <Drawer isLoading />
  ) : null;

  // Les fenêtres vont avec la vitrine, au centre : le panneau de droite n’est monté qu’avec un marketplace choisi.
  return {
    main: (
      <>
        {main}
        {menu.dialogs}
        {adding === "Modules" ? <AddMarketplaceDialog onClose={() => setAdding(null)} /> : null}
        {adding === "Skills" ? <AddSkillsDialog onClose={() => setAdding(null)} /> : null}
        {installing ? <InstallFlow entry={installing} onClose={() => setInstalling(null)} /> : null}
      </>
    ),
    detail,
  };
}
