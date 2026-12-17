/**
 * Rubrique Réglages > Extensions > Marketplaces : deux sections l’une sous l’autre, les marketplaces de modules puis
 * ceux de skills, un tableau chacune, avec peu de colonnes : son nom, ce qu’il propose, son état. Un clic ouvre la
 * fenêtre du marketplace, le temps de choisir quoi installer : en tête, son nom, son nombre de modules et ses actions
 * visibles (Synchroniser, Copier le lien, Politique de mise à jour, puis Retirer dans « … ») ; dessous, la liste de ses
 * modules, chacun avec son interrupteur (allumé = installé : l’allumer ouvre l’installation, l’éteindre la
 * désinstallation) ; un module fait ici garde son interrupteur inactif, avec la raison. Un marketplace de skills liste
 * ses skills, qui s’installent depuis la rubrique Skills.
 *
 * Chemin de chargement :
 * - premier affichage : les deux titres de section tout de suite ; les marketplaces de modules (store des modules,
 *   lecture locale) ;
 * - arrière-plan : le catalogue (une lecture par marketplace, en parallèle, chacun affiché dès qu’il répond) remplit
 *   les nombres et les fenêtres ; les marketplaces de skills (cache d’APM) et les politiques s’ajoutent à leur arrivée,
 *   chaque section attend seule ;
 * - requêtes : `loadCatalog` une fois par session (suivi ensuite par le store), `loadMarketplaces` d’APM une fois ;
 *   jamais une requête par ligne ;
 * - panne : une liste illisible le dit dans sa section, avec « Réessayer » ; un marketplace injoignable garde sa ligne
 *   et ses modules connus ; sa fenêtre le dit dans un encart local, avec « Réessayer ».
 */
import { Link2, RefreshCw, SlidersHorizontal, Trash2 } from "lucide-react";
import { useEffect, useLayoutEffect, useState } from "react";
import {
  type Action,
  Alert,
  Badge,
  List,
  type ListItemData,
  Modal,
  Select,
  type SettingsSection,
  Stack,
  Table,
  Text,
} from "socle-ui";
import { type AlfredMessages, useT } from "../../../i18n";
import { intlLocale } from "../../../i18n/format";
import { notify } from "../../../shell/notifications";
import { AddSkillsDialog } from "../../skills/AddSkillsDialog";
import { type ApmMarketplace, apmApi, startApm, useApm } from "../../skills/apm";
import { marketplacePolicy, POLICIES, startPolicies, type UpdatePolicy, usePolicies } from "../../updates/policy";
import { errorMessage, type Marketplace as MarketplaceSource } from "../api";
import { type CatalogEntry, useModules } from "../store";
import { AddMarketplaceDialog } from "./dialogs";
import { cannotInstall, useInstallToggle } from "./installToggle";
import { useModulesPage } from "./open";

const icon = { size: 16, "aria-hidden": true } as const;

type Kind = "Modules" | "Skills";

/** Un marketplace branché, de modules ou de skills. */
interface Market {
  /** `modules:<id>` ou `skills:<nom>`. */
  id: string;
  name: string;
  type: Kind;
  address: string;
  /** Modules ou skills proposés ; `null` tant que le catalogue n’a pas répondu. */
  count: number | null;
  offers: string;
  state: string;
  synced: string | null;
  error: string | null;
  skills: Array<{ id: string; title: string }>;
  [key: string]: unknown;
}

const kindOf = (market: Market) => (market.type === "Modules" ? "modules" : "skills");
/** Identifiant du marketplace dans `modules:<id>` ou `skills:<nom>`. */
const marketId = (market: Market) => market.id.slice(market.id.indexOf(":") + 1);

const failed = (title: string) => (failure: unknown) =>
  notify({ title, description: errorMessage(failure), tone: "error" });

/** Relit une sorte de marketplaces sur le réseau : mises à jour et catalogue des modules, ou catalogues d’APM. */
function synchronize(kind: Kind) {
  if (kind === "Modules") {
    void useModules.getState().check();
    void useModules.getState().loadCatalog();
  } else if (useApm.getState().status?.installed) void useApm.getState().loadMarketplaces(true);
}

/** Dernière synchronisation, en date courte ; vide quand le marketplace ne la dit pas (APM). */
function syncText(synced: string | null): string {
  return synced ? new Date(synced).toLocaleString(intlLocale(), { dateStyle: "short", timeStyle: "short" }) : "";
}

function removeAction(t: AlfredMessages, market: Market, onRemoved: () => void): Action {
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
      (skills ? apmApi.removeMarketplace(market.name) : useModules.getState().removeMarketplace(marketId(market))).then(
        onRemoved,
        failed(t.modules.marketplaces.removeFailed),
      ),
  };
}

/** La fenêtre d’un marketplace : ses modules à cocher, puis, au second plan, sa politique et son adresse. */
function MarketplaceWindow({ market, onClose }: { market: Market; onClose: () => void }) {
  const t = useT();
  const m = t.modules.marketplaces;
  const v = m.showcase;
  const w = m.window;
  const catalog = useModules((state) => state.catalog);
  const catalogFailure = useModules((state) => state.failures.catalog);
  const checking = useModules((state) => state.checking);
  const overview = useModules((state) => state.overview);
  const policies = usePolicies((state) => state.policies);
  const toggle = useInstallToggle();
  const [policyOpen, setPolicyOpen] = useState(false);

  const modules = market.type === "Modules";
  const entries = modules
    ? [...(catalog ?? [])]
        .filter((entry) => entry.marketplace.id === marketId(market))
        .sort(
          (a, b) =>
            (a.module.name || a.module.id).localeCompare(b.module.name || b.module.id, intlLocale()) ||
            a.module.id.localeCompare(b.module.id),
        )
    : [];
  // Deux modules du même nom (atlassian et atls) : l’identifiant les distingue, dans le sous-titre.
  const names = new Map<string, number>();
  for (const entry of entries) {
    const name = entry.module.name || entry.module.id;
    names.set(name, (names.get(name) ?? 0) + 1);
  }
  const installedOf = (entry: CatalogEntry) =>
    entry.module.installed != null || overview?.some((item) => item.module === entry.module.id) === true;
  const items: ListItemData[] = entries.map((entry) => {
    const module = entry.module;
    const name = module.name || module.id;
    const twin = (names.get(name) ?? 0) > 1;
    const subtitle = [
      twin ? module.id : null,
      module.own ? w.own : (module.error ?? module.blocked ?? module.description ?? null),
    ]
      .filter(Boolean)
      .join(" · ");
    return {
      id: entry.key,
      title: name,
      ...(subtitle ? { subtitle } : {}),
      ...(module.version ? { meta: `v${module.version}` } : {}),
    };
  });
  const policy = marketplacePolicy(policies, kindOf(market), marketId(market));
  const unreachable = market.error ?? (modules ? catalogFailure : undefined);

  return (
    <>
      <Modal
        isOpen
        onOpenChange={(open) => {
          if (!open) onClose();
        }}
        size="lg"
        bodyPadding="none"
        title={market.name}
        status={unreachable ? { label: m.unreachable, tone: "danger" } : undefined}
        description={[modules ? m.ofModules : m.ofSkills, market.count === null ? null : market.offers]
          .filter(Boolean)
          .join(" · ")}
        actions={[
          {
            id: "sync",
            label: checking ? m.syncing : m.sync,
            icon: <RefreshCw {...icon} />,
            isDisabled: checking,
            onPress: () => synchronize(market.type),
          },
          ...(market.address
            ? [
                {
                  id: "copy",
                  label: t.modules.creator.copyLink,
                  icon: <Link2 {...icon} />,
                  kind: "copy" as const,
                  copyValue: market.address,
                },
              ]
            : []),
          {
            id: "policy",
            label: w.policy(t.updates.policies[policy]),
            icon: <SlidersHorizontal {...icon} />,
            onPress: () => setPolicyOpen((open) => !open),
          },
          removeAction(t, market, onClose),
        ]}
        onActionError={(_action, failure) => failed(m.actionFailed)(failure)}
      >
        <Stack gap={0}>
          {unreachable ? (
            <Stack padding={{ x: 16, top: 12 }}>
              <Alert tone="danger" action={{ label: v.retry, onPress: () => synchronize(market.type) }}>
                {v.unreachable(unreachable)}
              </Alert>
            </Stack>
          ) : null}
          {policyOpen ? (
            <Stack padding={{ x: 16, top: 12 }} gap={8}>
              <Select
                label={t.updates.policy}
                description={m.policyHint(t.updates.hints[policy], modules)}
                width="lg"
                options={POLICIES.map((id) => ({ id, label: t.updates.policies[id] }))}
                value={policy}
                onChange={(next) => {
                  if (typeof next !== "string") return;
                  void usePolicies
                    .getState()
                    .set(
                      { scope: "marketplace", kind: kindOf(market), id: marketId(market) },
                      next === "manual" ? null : (next as UpdatePolicy),
                    );
                }}
              />
            </Stack>
          ) : null}
          {modules ? (
            items.length > 0 ? (
              <List
                label={w.modules(market.name)}
                items={items}
                selectionMode="none"
                itemToggle={(item) => {
                  const entry = entries.find((candidate) => candidate.key === item.id);
                  if (!entry) return undefined;
                  const installed = installedOf(entry);
                  const cannot = !installed && cannotInstall(entry, "") !== undefined;
                  return {
                    label: installed ? w.uninstall(item.title) : w.install(item.title),
                    isSelected: installed || Boolean(entry.module.own),
                    isDisabled: Boolean(entry.module.own) || cannot,
                    onChange: (next) => {
                      if (next) toggle.install(entry);
                      else toggle.uninstall(entry.module.id);
                    },
                  };
                }}
              />
            ) : (
              <Stack padding={16}>
                <Text tone="muted">{catalog === undefined ? m.reading : m.noModule}</Text>
              </Stack>
            )
          ) : market.skills.length > 0 ? (
            <List label={v.skills} items={market.skills} selectionMode="none" />
          ) : (
            <Stack padding={16}>
              <Text tone="muted">{m.noSkill}</Text>
            </Stack>
          )}
          <Stack padding={16} gap={4}>
            <Text size="meta" tone="muted">
              {[market.address, market.synced ? w.synced(syncText(market.synced)) : null, modules ? null : w.skillsHint]
                .filter(Boolean)
                .join(" · ")}
            </Text>
          </Stack>
        </Stack>
      </Modal>
      {toggle.dialogs}
    </>
  );
}

/** La ligne d’un marketplace de modules : son nom, le nombre de ses modules (dès que le catalogue répond), son état. */
function moduleMarket(t: AlfredMessages, source: MarketplaceSource, catalog: CatalogEntry[] | undefined): Market {
  const m = t.modules.marketplaces;
  const count = catalog ? catalog.filter((entry) => entry.marketplace.id === source.id).length : null;
  return {
    id: `modules:${source.id}`,
    name: source.name,
    type: "Modules",
    address: source.url,
    count,
    offers: count === null ? m.reading : m.showcase.modulesCount(count),
    state: source.error ? m.unreachable : m.linked,
    synced: source.lastChecked,
    error: source.error ?? null,
    skills: [],
  };
}

/** La ligne d’un marketplace de skills (APM) : son nom, ses skills, son état. */
function skillMarket(t: AlfredMessages, source: ApmMarketplace): Market {
  const m = t.modules.marketplaces;
  const skills = source.plugins.flatMap((plugin) =>
    plugin.skills.map((skill) => ({ id: `${plugin.name}/${skill}`, title: skill })),
  );
  return {
    id: `skills:${source.name}`,
    name: source.name,
    type: "Skills",
    address: source.url ?? "",
    count: skills.length,
    offers: m.showcase.skillsCount(skills.length),
    state: source.error ? m.unreachable : m.linked,
    synced: null,
    error: source.error ?? null,
    skills,
  };
}

/** Le tableau d’une sorte de marketplaces : un clic ouvre la fenêtre du marketplace. */
function MarketTable({ label, rows }: { label: string; rows: Market[] }) {
  const t = useT();
  const m = t.modules.marketplaces;
  const open = (id: string) => useModulesPage.setState({ catalog: id });
  return (
    <Table<Market>
      label={label}
      rows={rows}
      columns={[
        { id: "name", label: m.name },
        { id: "offers", label: m.count, grow: true },
        { id: "state", label: t.modules.accounts.status, width: 140 },
      ]}
      renderCell={(row, column) =>
        column === "state" ? (
          <Badge tone={row.error ? "danger" : "success"}>{row.state}</Badge>
        ) : (
          String(row[column] ?? "")
        )
      }
      selectionMode="single"
      selectedKeys={[]}
      onSelectionChange={(keys) => {
        const [id] = [...keys];
        if (typeof id === "string") open(id);
      }}
      onAction={open}
    />
  );
}

/**
 * Rubrique Réglages > Extensions > Marketplaces : deux sections l’une sous l’autre, les marketplaces de modules puis
 * ceux de skills, chacune avec son tableau et ses actions (Ajouter, Synchroniser). Il y en a peu : ni recherche ni tri.
 */
export function useCatalogSections(): SettingsSection[] {
  const t = useT();
  const m = t.modules.marketplaces;
  const catalog = useModules((state) => state.catalog);
  const marketplaces = useModules((state) => state.marketplaces);
  const checking = useModules((state) => state.checking);
  const listFailure = useModules((state) => state.failures.marketplaces);
  const selected = useModulesPage((state) => state.catalog);
  const apmStatus = useApm((state) => state.status);
  const skillMarkets = useApm((state) => state.marketplaces);
  const skillsFailure = useApm((state) => state.marketplacesFailure);
  const [adding, setAdding] = useState<Kind | null>(null);

  // La rubrique ouverte, avant le premier dessin : elle ferme les fenêtres des autres rubriques d’Extensions.
  useLayoutEffect(() => {
    if (useModulesPage.getState().tab !== "catalog") useModulesPage.setState({ tab: "catalog" });
  }, []);
  useEffect(() => startApm(), []);
  useEffect(() => startPolicies(), []);
  useEffect(() => {
    if (apmStatus?.installed && skillMarkets === undefined) void useApm.getState().loadMarketplaces();
  }, [apmStatus?.installed, skillMarkets]);
  // Le catalogue se lit une fois, puis le store le suit.
  useEffect(() => {
    if (catalog === undefined) void useModules.getState().loadCatalog();
  }, [catalog]);

  const moduleRows = marketplaces?.map((source) => moduleMarket(t, source, catalog));
  const skillRows = skillMarkets?.map((source) => skillMarket(t, source));
  // Sans APM sur le poste, aucun marketplace de skills : la section le dit, sans attente.
  const skillsKnown = skillRows !== undefined || skillsFailure !== undefined || apmStatus?.installed === false;

  // Un marketplace retiré quitte le choix : sa fenêtre se ferme.
  const chosen = [...(moduleRows ?? []), ...(skillRows ?? [])].find((candidate) => candidate.id === selected);
  const gone = selected !== null && moduleRows !== undefined && skillsKnown && !chosen;
  useEffect(() => {
    if (gone) useModulesPage.setState({ catalog: null });
  }, [gone]);

  const syncAction = (kind: Kind): Action => ({
    id: "sync",
    label: checking && kind === "Modules" ? m.syncing : m.sync,
    icon: <RefreshCw {...icon} />,
    isDisabled: kind === "Modules" && checking,
    onPress: () => synchronize(kind),
  });

  // Les fenêtres vont avec la rubrique ; rien n’est monté tant qu’aucun marketplace n’est ouvert.
  const windows = (
    <>
      {chosen ? (
        <MarketplaceWindow key={chosen.id} market={chosen} onClose={() => useModulesPage.setState({ catalog: null })} />
      ) : null}
      {adding === "Modules" ? <AddMarketplaceDialog onClose={() => setAdding(null)} /> : null}
      {adding === "Skills" ? <AddSkillsDialog onClose={() => setAdding(null)} /> : null}
    </>
  );

  const failure = (detail: string, retry: () => void) => (
    <Alert tone="danger" action={{ label: m.showcase.retry, onPress: retry }}>
      {detail}
    </Alert>
  );

  return [
    {
      id: "modules",
      title: m.modulesTitle,
      description: m.modulesHint,
      actions: [
        { id: "add", label: m.add, primary: true, onPress: () => setAdding("Modules") },
        ...(moduleRows?.length ? [syncAction("Modules")] : []),
      ],
      isLoading: moduleRows === undefined && listFailure === undefined,
      emptyMessage: m.noModuleMarket,
      // Les tableaux touchent les bords de la rubrique ; l’alerte garde la marge (D-668).
      joined: true,
      content: (
        <>
          {moduleRows === undefined && listFailure !== undefined
            ? failure(listFailure, () => void useModules.getState().reload())
            : null}
          {moduleRows?.length ? <MarketTable label={m.modulesTitle} rows={moduleRows} /> : null}
          {windows}
        </>
      ),
    },
    {
      id: "skills",
      title: m.skillsTitle,
      description: m.skillsHint,
      actions: [
        { id: "add", label: m.add, primary: true, onPress: () => setAdding("Skills") },
        ...(skillRows?.length ? [syncAction("Skills")] : []),
      ],
      isLoading: !skillsKnown,
      emptyMessage: m.noSkillMarket,
      joined: true,
      content:
        skillRows === undefined && skillsFailure !== undefined ? (
          failure(skillsFailure, () => void useApm.getState().loadMarketplaces(true))
        ) : skillRows?.length ? (
          <MarketTable label={m.skillsTitle} rows={skillRows} />
        ) : undefined,
    },
  ];
}
