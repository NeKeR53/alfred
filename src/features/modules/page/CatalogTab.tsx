/**
 * Onglet Marketplaces de la page Plugins (l’ancien Catalogue) : les modules des marketplaces branchés et les skills
 * des marketplaces de skills d’APM, une ligne par élément, avec leur type (Module ou Skill), filtrables par
 * marketplace et par type. Un module a la même fiche qu’un module installé, en lecture seule, avec « Importer » ; un
 * skill a sa fiche, avec « Installer ». Les marketplaces s’ajoutent et se retirent dans les actions de l’onglet.
 *
 * Chemin de chargement : la liste s’affiche dès que le catalogue des modules ou celui des skills arrive, chacun de
 * son côté (le catalogue des skills vient du cache d’APM) ; l’état d’un skill dans l’espace vient de `useSkills`,
 * lecture locale. Une panne de l’un garde les lignes de l’autre.
 */
import { Download, SquareArrowOutUpRight } from "lucide-react";
import { type ReactNode, useEffect, useMemo, useState } from "react";
import { type Action, type DetailSection, Drawer, ListPage, type ListPageColumn, type StatusMap } from "socle-ui";
import { notify } from "../../../shell/notifications";
import { AddSkillsDialog, failedOutcome, installedOutcome } from "../../skills/AddSkillsDialog";
import { type ApmMarketplace, type ApmPlugin, apmApi, startApm, useApm } from "../../skills/apm";
import { openSkill } from "../../skills/model";
import { type Skill, startSkills, useSkills } from "../../skills/store";
import { errorMessage } from "../api";
import { InstallDialog } from "../dialogs";
import { type CatalogEntry, moduleActions, useModules } from "../store";
import { AddMarketplaceDialog } from "./dialogs";
import { shortList } from "./InstalledTab";
import { openModules, useModulesPage } from "./open";
import { catalogSummary } from "./summary";

const icon = { size: 16, "aria-hidden": true } as const;

type Kind = "Module" | "Skill";

interface Row {
  id: string;
  name: string;
  type: Kind;
  source: string;
  version: string;
  inSpace: string | null;
  [key: string]: unknown;
}

/** Un skill d’un marketplace de skills : son marketplace et le paquet APM qui l’apporte. */
interface SkillOffer {
  key: string;
  skill: string;
  market: ApmMarketplace;
  plugin: ApmPlugin;
}

const skillKey = (market: string, plugin: string, skill: string) => `skill:${market}/${plugin}/${skill}`;

function skillOffers(markets: ApmMarketplace[] | undefined): SkillOffer[] {
  return (markets ?? []).flatMap((market) =>
    market.plugins.flatMap((plugin) =>
      plugin.skills.map((skill) => ({ key: skillKey(market.name, plugin.name, skill), skill, market, plugin })),
    ),
  );
}

/** Où en est ce skill du marketplace dans l’espace : posé par APM, ou un autre skill du même nom. */
function skillInSpace(offer: SkillOffer, space: Skill[] | undefined): string | null {
  const present = space?.find((skill) => skill.name === offer.skill);
  if (!present) return null;
  return present.source === "APM" ? "Installé" : "Même nom déjà là";
}

const KINDS = [
  { id: "Module", label: "Module" },
  { id: "Skill", label: "Skill" },
];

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

/** Installe un skill d’un marketplace de skills par APM ; le résultat (scan compris) se dit en notification. */
async function installSkill(offer: SkillOffer) {
  try {
    const result = await apmApi.install(offer.plugin.install, [offer.skill]);
    const outcome = installedOutcome(offer.plugin.install, result);
    const installed = outcome.skill;
    notify({
      title: outcome.title,
      description: outcome.text,
      tone: outcome.tone === "danger" ? "error" : outcome.tone,
      ...(installed ? { action: { label: "Ouvrir la fiche", run: () => openSkill(installed) } } : {}),
    });
  } catch (error) {
    const outcome = failedOutcome(error);
    notify({ title: outcome.title, description: outcome.text, tone: "error" });
  }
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
  const spaceSkills = useSkills((state) => state.list?.space);

  useEffect(() => startApm(), []);
  useEffect(() => startSkills(), []);
  // Les marketplaces de skills se lisent dans le cache d’APM, à la première ouverture de l’onglet.
  useEffect(() => {
    if (active && apmInstalled && skillMarkets === undefined) void useApm.getState().loadMarketplaces();
  }, [active, apmInstalled, skillMarkets]);

  // Le catalogue se lit à la première ouverture de l’onglet ; il suit ensuite les relectures du store.
  useEffect(() => {
    if (active && catalog === undefined) void useModules.getState().loadCatalog();
  }, [active, catalog]);

  const offers = useMemo(() => skillOffers(skillMarkets), [skillMarkets]);
  // Sans APM, aucun marketplace de skills : le catalogue des skills est connu, et vide.
  const skillsKnown = skillMarkets !== undefined || apmInstalled === false;
  // Les lignes s’affichent dès qu’un des deux catalogues est là ; l’autre les rejoint à son arrivée.
  const rows: Row[] | undefined = useMemo(
    () =>
      catalog === undefined && !skillsKnown
        ? undefined
        : [
            ...(catalog ?? []).map(
              (entry): Row => ({
                id: entry.key,
                name: entry.module.name || entry.module.id,
                type: "Module",
                source: entry.marketplace.name,
                version: entry.module.version ?? "",
                inSpace: inSpace(entry),
              }),
            ),
            ...offers.map(
              (offer): Row => ({
                id: offer.key,
                name: offer.skill,
                type: "Skill",
                source: offer.market.name,
                version: "",
                inSpace: skillInSpace(offer, spaceSkills),
              }),
            ),
          ],
    [catalog, skillsKnown, offers, spaceSkills],
  );
  const columns: ListPageColumn<Row>[] = [
    { id: "name", label: "Nom" },
    { id: "type", label: "Type" },
    { id: "source", label: "Marketplace" },
    { id: "version", label: "Version", type: "number", sortable: false },
    { id: "inSpace", label: "Dans l’espace", type: "status", statuses: IN_SPACE },
  ];
  const sources = [...(marketplaces ?? []), ...(skillMarkets ?? [])].map((market) => ({
    id: market.name,
    label: market.name,
  }));
  const unreachable = [...(marketplaces ?? []), ...(skillMarkets ?? [])].filter((market) => market.error);
  const branched = [...(marketplaces ?? []), ...(skillMarkets ?? [])].map((market) => market.name);
  const failed = (title: string) => (failure: unknown) =>
    notify({ title, description: errorMessage(failure), tone: "error" });

  const main = (
    <ListPage<Row>
      title="Marketplaces"
      description={
        branched.length
          ? `Les modules et les skills des marketplaces branchés : ${branched.join(", ")}.${
              unreachable.length ? ` Injoignable : ${unreachable.map((market) => market.name).join(", ")}.` : ""
            }`
          : "Branchez un marketplace pour voir ses modules et ses skills."
      }
      storageId="modules/catalogue"
      rows={rows}
      columns={columns}
      itemName={{ one: "élément", other: "éléments" }}
      summary={rows ? catalogSummary(rows.map((row) => row.inSpace)) : undefined}
      filters={[
        { id: "source", label: "Marketplace", allLabel: "Tous les marketplaces", options: sources },
        { id: "type", label: "Type", allLabel: "Modules et skills", options: KINDS },
      ]}
      search={{ label: "les modules et les skills des marketplaces" }}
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
        title: "Rien dans les marketplaces",
        description: "Branchez un marketplace pour voir ses modules et ses skills.",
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
        ...(module.skill ? [{ id: "skill", label: "Skill", value: `Livre le skill ${module.skill}` }] : []),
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

  const offer = entry ? undefined : offers.find((candidate) => candidate.key === selected);
  const skillHeader = (offer: SkillOffer) => {
    const state = skillInSpace(offer, spaceSkills);
    return {
      title: offer.skill,
      subtitle: `Marketplace de skills ${offer.market.name} · paquet ${offer.plugin.name}`,
      status: state ? IN_SPACE[state] : { label: "Disponible", tone: "neutral" as const },
      actions: [
        {
          id: "install",
          label: "Installer",
          icon: <Download {...icon} />,
          primary: true,
          disabledReason:
            state === "Installé"
              ? "Déjà installé."
              : state
                ? "Un skill du même nom est déjà dans l’espace de travail."
                : undefined,
          onPress: () => installSkill(offer),
        },
        ...(state
          ? [
              {
                id: "open",
                label: "Ouvrir sa fiche dans Skills",
                icon: <SquareArrowOutUpRight {...icon} />,
                onPress: () => openSkill(offer.skill),
              },
            ]
          : []),
        ...(offer.market.url
          ? [
              {
                id: "copy",
                label: "Copier l’adresse du marketplace",
                kind: "copy" as const,
                copyValue: offer.market.url,
              },
            ]
          : []),
      ],
    };
  };
  const skillSections = (offer: SkillOffer): DetailSection[] => [
    {
      id: "configuration",
      title: "Configuration",
      fields: [
        { id: "description", label: "Description", value: offer.plugin.description ?? "" },
        {
          id: "arrival",
          label: "À l’installation",
          value: "Scan de sécurité d’APM, puis inactif jusqu’à son activation",
        },
      ],
    },
    {
      id: "package",
      title: "Paquet",
      summary: String(offer.plugin.skills.length),
      content: shortList(
        "Skills du paquet",
        offer.plugin.skills.map((skill) => ({ id: skill, title: skill })),
      ),
    },
  ];

  const detail = (
    <>
      {entry ? (
        <Drawer header={header(entry)} sections={sections(entry)} />
      ) : offer ? (
        <Drawer header={skillHeader(offer)} sections={skillSections(offer)} />
      ) : (
        <Drawer
          isNotFound={Boolean(selected) && catalog !== undefined && skillsKnown}
          isLoading={Boolean(selected) && (catalog === undefined || !skillsKnown)}
          emptyMessage="Sélectionnez un module ou un skill pour voir sa fiche."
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
