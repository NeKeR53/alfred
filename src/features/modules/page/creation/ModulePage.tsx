/**
 * Page de création d’un module, ouverte depuis le tableau de la page Création (`DetailPage`, vue complète à la place
 * du tableau, retour « Modules ») : ce que le créateur a fait pour ce module. En tête, son nom, son état de
 * publication, sa version et où il est publié, et ses actions : Publier, Tester ses fonctions, Ouvrir sa page, puis le
 * menu du module. Dessous, une section par chose créée : ses pages, ses fonctions, ses automatisations, les
 * fonctionnalités d’Alfred (utilisées, avec leur réglage, dont l’agent imposé ; ou à ajouter), sa version et ses
 * publications. Le rangement de ses pages dans le menu, son
 * activité en cours et ses réglages d’usage n’y sont pas : ils sont dans Alfred et dans les Réglages.
 *
 * Chemin de chargement :
 * - premier affichage : l’espace déjà connu (`snapshot` : pages, fonctions, planifications, services) ; la page ne
 *   lance aucune attente avant de se dessiner ;
 * - arrière-plan : la fiche des modules si personne ne l’a lue (publications, skills), l’état de publication et les
 *   tests de toutes les fonctions (`readCreatorStatus`, une commande groupée chacun, partagée avec les autres écrans),
 *   les fonctionnalités du module (`modules.features`, une commande) ; chaque section se complète à l’arrivée de sa
 *   lecture ;
 * - panne : une lecture qui ne répond pas laisse sa section avec ce qu’elle sait (« Lecture… ») ; une lecture en échec
 *   le dit dans sa section, jamais comme une liste vide.
 */
import { ShieldCheck, SquareArrowOutUpRight } from "lucide-react";
import { useEffect, useState } from "react";
import { type Action, Alert, Badge, DetailPage, List, Table } from "socle-ui";
import { useT } from "../../../../i18n";
import { errorMessage } from "../../../../lib/errors";
import { onNativeEvent } from "../../../../lib/native";
import type { ModuleSummary, ResolvedFunction } from "../../../../lib/types";
import { notify } from "../../../../shell/notifications";
import { useShell } from "../../../../shell/store";
import { TryDialog } from "../../../functions/FunctionParts";
import { VerifyDialog } from "../../../functions/ModuleFunctions";
import { type ModuleOverview, moduleActions, useModules } from "../../store";
import { launchCheck, readCreatorStatus, useCreatorStatus } from "../creatorStatus";
import { useModuleMenu } from "../moduleMenu";
import { useModulesPage } from "../open";
import { FeaturesSection } from "./FeaturesSection";
import { automationsOf, type FunctionFact, functionsOf, PUBLICATION_TONES, pagesOf, publicationState } from "./facts";

const icon = { size: 16, "aria-hidden": true } as const;

/** Revient au tableau des modules. */
const back = () => useModulesPage.setState({ opened: null });

/** Ouvre la première section d’un module dans le menu d’Alfred, s’il en a une. */
function useOpenPage(moduleId: string): (() => void) | undefined {
  const section = useShell((state) => {
    const own = state.snapshot?.sections.filter((candidate) => candidate.module === moduleId) ?? [];
    return (own.find((candidate) => !candidate.hidden) ?? own[0])?.id;
  });
  if (!section) return undefined;
  return () => useShell.getState().setView({ kind: "section", id: section });
}

/** Fonctions : nom, à quoi elle sert, lecture ou écriture, vérification ; une ligne choisie ouvre son test. */
function FunctionsSection({ module, onTest }: { module: ModuleSummary; onTest: (fns: ResolvedFunction[]) => void }) {
  const t = useT().creation;
  const f = t.functions;
  const functions = useShell((state) => state.snapshot?.functions);
  const tests = useCreatorStatus((state) => state.tests);
  const testsError = useCreatorStatus((state) => state.testsError);
  const skill = useModules((state) => state.overview?.find((candidate) => candidate.module === module.id)?.skill);
  const rows = functionsOf(t, functions, module.id, tests);
  const tested = rows.filter((row) => row.hasTests).map((row) => row.fn);
  const refused = (skill?.functions ?? []).filter((entry) => entry.state === "refused");
  const open = (id: string) => {
    const row = rows.find((candidate) => candidate.id === id);
    if (row) onTest([row.fn]);
  };
  return (
    <>
      {rows.length && testsError && !tests ? (
        <Alert tone="warning" action={{ label: t.features.retry, onPress: () => void readCreatorStatus() }}>
          {testsError}
        </Alert>
      ) : null}
      <DetailPage.Section
        title={f.title}
        joined
        actions={
          tested.length
            ? [{ id: "test-all", label: f.testAll, icon: <ShieldCheck {...icon} />, onPress: () => onTest(tested) }]
            : undefined
        }
        empty={rows.length ? undefined : { title: f.empty }}
      >
        <Table<FunctionFact>
          label={f.label}
          headers="hidden"
          rows={rows}
          columns={[
            { id: "name", label: f.columns.name, width: 220 },
            { id: "purpose", label: f.columns.purpose, grow: true },
            { id: "access", label: f.columns.access, width: 110, priority: 1 },
            { id: "check", label: f.columns.check, width: 190 },
          ]}
          renderCell={(row, column) =>
            column === "check" ? <Badge tone={row.tone}>{row.check}</Badge> : String(row[column] ?? "")
          }
          selectionMode="single"
          selectedKeys={[]}
          onSelectionChange={(keys) => {
            const [id] = [...keys];
            if (typeof id === "string") open(id);
          }}
          onAction={open}
        />
      </DetailPage.Section>
      {refused.length > 0 && skill ? (
        <DetailPage.Section title={f.leftovers(skill.name)} joined>
          <List
            label={f.leftovers(skill.name)}
            selectionMode="none"
            items={refused.map((entry) => ({
              id: entry.id,
              title: entry.id,
              ...(entry.reason ? { subtitle: entry.reason } : {}),
            }))}
          />
        </DetailPage.Section>
      ) : null}
    </>
  );
}

interface PublicationRow {
  id: string;
  marketplace: string;
  version: string;
  state: string;
  tone: "warning" | "success";
  [key: string]: unknown;
}

/**
 * Version et publication : où il est publié, en quelle version ; puis ce qui a changé depuis, et le dépôt de l’équipe,
 * chacun dans sa section : chaque tableau et chaque liste touche les bords de la page (`joined`, D-666).
 */
function VersionSection({ module, overview }: { module: ModuleSummary; overview: ModuleOverview | undefined }) {
  const t = useT().creation;
  const v = t.version;
  const states = t.list.states;
  const overviewError = useModules((state) => state.error);
  const status = useCreatorStatus((state) => state.status?.modules.find((candidate) => candidate.module === module.id));
  const rows: PublicationRow[] = (overview?.publications ?? []).map((publication, index) => {
    const changed = publication.modified;
    return {
      id: `publication-${index}`,
      marketplace: publication.marketplaceName,
      version: publication.version,
      state: changed ? states.changed : states.upToDate,
      tone: changed ? "warning" : "success",
    };
  });
  const files = [...new Set((status?.publications ?? []).flatMap((publication) => publication.changedFiles ?? []))];
  const share = overview?.share;
  const failed = (error: unknown) => notify({ title: v.sync, description: errorMessage(error), tone: "error" });
  return (
    <>
      <DetailPage.Section
        title={v.title}
        joined
        state={overview ? "ready" : overviewError ? "error" : "loading"}
        onRetry={() => void useModules.getState().reload()}
        empty={overview && rows.length === 0 ? { title: v.empty } : undefined}
      >
        <Table<PublicationRow>
          label={v.label}
          headers="hidden"
          rows={rows}
          selectionMode="none"
          columns={[
            // Toutes les colonnes se règlent, la première comprise : la dernière prend la place restante (D-530).
            { id: "marketplace", label: v.columns.marketplace, width: 280 },
            { id: "version", label: v.columns.version, width: 150 },
            { id: "state", label: v.columns.state, width: 240, grow: true },
          ]}
          renderCell={(row, column) =>
            column === "state" ? <Badge tone={row.tone}>{row.state}</Badge> : String(row[column] ?? "")
          }
        />
      </DetailPage.Section>
      {files.length > 0 ? (
        <DetailPage.Section title={v.changes} joined>
          <List label={v.changesLabel} selectionMode="none" items={files.map((file) => ({ id: file, title: file }))} />
        </DetailPage.Section>
      ) : null}
      {share ? (
        <DetailPage.Section
          title={v.team}
          joined
          actions={
            share.linked
              ? [{ id: "sync", label: v.sync, onPress: () => moduleActions.shareRun(module.id).catch(failed) }]
              : undefined
          }
        >
          <List
            label={v.team}
            selectionMode="none"
            items={[
              {
                id: "repository",
                title: share.url ?? v.teamStates.unlinked,
                ...(share.lastError ? { subtitle: share.lastError } : {}),
                status: !share.linked
                  ? { label: v.teamStates.unlinked, tone: "neutral" }
                  : share.lastError
                    ? { label: v.teamStates.failed, tone: "danger" }
                    : { label: v.teamStates.shared, tone: "success" },
              },
            ]}
          />
        </DetailPage.Section>
      ) : null}
    </>
  );
}

function Page({ module }: { module: ModuleSummary }) {
  const t = useT();
  const c = t.creation;
  const overview = useModules((state) => state.overview?.find((candidate) => candidate.module === module.id));
  const snapshot = useShell((state) => state.snapshot);
  const checking = useCreatorStatus((state) => state.checks[module.id]?.running === true);
  const menu = useModuleMenu();
  const openPage = useOpenPage(module.id);
  const [testing, setTesting] = useState<ResolvedFunction[]>();

  const pages = pagesOf(snapshot, module.id);
  const automations = automationsOf(c, module);
  const tested = (snapshot?.functions ?? []).filter((fn) => fn.module === module.id && (fn.tests ?? []).length > 0);

  const state = overview ? publicationState(overview) : undefined;
  const where = (overview?.publications ?? []).map((publication) => publication.marketplaceName);
  const main = overview ? menu.primary(overview) : null;
  const actions: Action[] = [
    ...(main ? [{ ...main, label: main.id === "publish" ? c.page.publish : main.label }] : []),
    ...(tested.length
      ? [{ id: "test", label: c.page.test, icon: <ShieldCheck {...icon} />, onPress: () => setTesting(tested) }]
      : []),
    ...(openPage
      ? [{ id: "open", label: c.page.openPage, icon: <SquareArrowOutUpRight {...icon} />, onPress: openPage }]
      : []),
    ...(overview
      ? [
          {
            id: "check",
            label: checking ? c.page.checkRunning : c.page.check,
            isDisabled: checking,
            onPress: () => launchCheck(overview),
          },
          ...menu.menu(overview).filter((action) => action.id !== "publish"),
        ]
      : []),
  ];

  // Un test : une fonction sans cas de test s’essaie ; sinon, ses cas se lancent dans la fenêtre de vérification.
  const single = testing?.length === 1 ? testing[0] : undefined;
  return (
    <>
      <DetailPage
        title={module.name}
        back={{ label: c.page.back, onPress: back }}
        width="full"
        {...(state ? { status: { label: c.list.states[state], tone: PUBLICATION_TONES[state] } } : {})}
        meta={[
          c.page.version(overview?.version ?? module.version),
          where.length ? c.page.publishedOn(where.join(", ")) : overview ? c.page.notPublished : null,
        ].filter((part): part is string => Boolean(part))}
        actions={actions}
      >
        <DetailPage.Section title={c.pages.title} joined empty={pages.length ? undefined : { title: c.pages.empty }}>
          <List label={c.pages.label} selectionMode="none" items={pages.map((page) => ({ ...page }))} />
        </DetailPage.Section>
        <FunctionsSection module={module} onTest={setTesting} />
        <DetailPage.Section
          title={c.automations.title}
          joined
          empty={automations.length ? undefined : { title: c.automations.empty }}
        >
          <Table
            label={c.automations.label}
            headers="hidden"
            rows={automations}
            selectionMode="none"
            columns={[
              // La première colonne a sa largeur et se règle : « Quand » prend la place restante (Table, D-530).
              { id: "what", label: c.automations.columns.what, width: 320 },
              { id: "when", label: c.automations.columns.when, width: 240, grow: true },
              { id: "fn", label: c.automations.columns.fn, width: 220, priority: 1 },
            ]}
          />
        </DetailPage.Section>
        <FeaturesSection
          module={module}
          skills={[...(overview?.skill ? [overview.skill.name] : []), ...(overview?.skills ?? [])]}
        />
        <VersionSection module={module} overview={overview} />
      </DetailPage>
      {menu.dialogs}
      {testing && single && !(single.tests ?? []).length ? (
        <TryDialog key={single.reference} fn={single} onClose={() => setTesting(undefined)} />
      ) : testing ? (
        <VerifyDialog module={module} functions={testing} onClose={() => setTesting(undefined)} />
      ) : null}
    </>
  );
}

/** La page du module `moduleId` : chargement tant que l’espace n’est pas connu, introuvable s’il en a disparu. */
export default function ModulePage({ moduleId }: { moduleId: string }) {
  const t = useT().creation.page;
  const known = useShell((state) => state.snapshot !== null && state.snapshot !== undefined);
  const module = useShell((state) => state.snapshot?.modules.find((candidate) => candidate.id === moduleId));

  // Lectures de fond, groupées et partagées : la fiche des modules si personne ne l’a lue, l’état de publication et
  // les tests (relus après chaque test lancé). Les fonctionnalités du module se lisent dans leur section.
  useEffect(() => {
    if (!useModules.getState().overview) void useModules.getState().reload();
    void readCreatorStatus();
    return onNativeEvent("functions:tested", () => void readCreatorStatus());
  }, []);

  if (!module)
    return (
      <DetailPage
        back={{ label: t.back, onPress: back }}
        state={known ? "not-found" : "loading"}
        notFound={{ title: t.notFound, description: t.notFoundHint }}
      />
    );
  return <Page module={module} />;
}
