/**
 * Onglet « Tableau de bord » de la page Création : une ligne par module développé dans l’espace (`ListPage`, jamais
 * de cartes : Alfred n’en montre pas, `coquille.json`). Chaque ligne dit sa version et où il est publié, puis quatre
 * colonnes d’état : version (publiée, à publier), git (à enregistrer, à pousser), tests des fonctions, `check`. Un
 * clic ouvre sa fiche dans le panneau de détail ; « … » porte son action principale (publier), `check`, la vérification des
 * fonctions et le menu du module. L’onglet remplace la liste « Mes modules » : pas deux listes.
 *
 * Chemin de chargement : la grille s’affiche avec `modules.overview` (local, gardé entre deux visites) et l’espace déjà
 * connu ; l’état git et les tests (`creatorStatus.ts`) remplissent leurs pastilles à leur arrivée. Une relecture garde
 * tout à l’écran ; une lecture qui ne répond pas laisse ses pastilles « Lecture » et rien d’autre n’attend.
 */
import { useEffect, useState } from "react";
import { ListPage, type ListPageColumn, type StatusMap, type StatusTile } from "socle-ui";
import { type AlfredMessages, useT } from "../../../i18n";
import { onNativeEvent } from "../../../lib/native";
import type { ModuleSummary, ResolvedFunction } from "../../../lib/types";
import { useShell } from "../../../shell/store";
import { VerifyDialog } from "../../functions/ModuleFunctions";
import type { FunctionTests } from "../../functions/tests";
import { type ModuleOverview, useModules } from "../store";
import {
  type CheckState,
  type CreatorModuleStatus,
  type CreatorStatus,
  launchCheck,
  readCreatorStatus,
  useCreatorStatus,
} from "./creatorStatus";
import { inList } from "./InstalledTab";
import { useModuleMenu, withRowIcon } from "./moduleMenu";
import { openModules } from "./open";

/** Une ligne du tableau de bord : un module, ses faits et ses quatre états. */
interface Row {
  id: string;
  name: string;
  meta: string;
  content: string;
  version: string;
  git: string;
  tests: string;
  check: string;
  states: string[];
  [key: string]: unknown;
}
type Tone = StatusTile["tone"];

/** Comparaison de deux versions `x.y.z` : positif si `a` est plus récente. */
export function compareVersions(a: string, b: string): number {
  const parts = (version: string) => version.split(/[.-]/).map((part) => Number.parseInt(part, 10) || 0);
  const [left, right] = [parts(a), parts(b)];
  for (let index = 0; index < Math.max(left.length, right.length); index++) {
    const difference = (left[index] ?? 0) - (right[index] ?? 0);
    if (difference !== 0) return difference;
  }
  return 0;
}

interface ModuleState {
  overview: ModuleOverview;
  tiles: StatusTile[];
  /** Écarts comptés, en badges sur la ligne de faits. */
  gaps: Array<{ id: string; label: string; tone: "warning" | "danger" }>;
  publish: boolean;
  push: boolean;
  failing: boolean;
}

function publicationTile(t: AlfredMessages, module: ModuleOverview, status: CreatorModuleStatus | undefined) {
  const d = t.modules.creator.dashboard;
  const c = t.modules.creator;
  const where = module.publications.map((p) => c.publication(p.marketplaceName, p.version)).join(", ");
  if (module.publications.length === 0)
    return {
      tile: { id: "version", label: d.tiles.publication, tone: "neutral" as Tone, detail: d.publication.noneDetail },
      publish: false,
    };
  const changed = module.publications.filter((publication) => publication.modified);
  const newer = module.publications.filter((publication) => compareVersions(module.version, publication.version) > 0);
  if (changed.length === 0 && newer.length === 0)
    return {
      tile: {
        id: "version",
        label: d.tiles.publication,
        tone: "success" as Tone,
        detail: d.publication.publishedDetail(where),
      },
      publish: false,
    };
  const files = (status?.publications ?? []).reduce(
    (count, publication) => Math.max(count, publication.changedFiles?.length ?? 0),
    0,
  );
  const target = (changed.length > 0 ? changed : newer).map((p) => p.marketplaceName).join(", ");
  const detail = [
    d.publication.changedDetail(target),
    files > 0 ? d.publication.files(files) : null,
    newer[0] ? d.publication.newer(module.version, newer[0].version) : null,
  ]
    .filter(Boolean)
    .join(" ");
  return { tile: { id: "version", label: d.tiles.publication, tone: "warning" as Tone, detail }, publish: true };
}

function gitTile(
  t: AlfredMessages,
  status: CreatorModuleStatus | undefined,
  whole: CreatorStatus | undefined,
  error: string | undefined,
) {
  const d = t.modules.creator.dashboard;
  const tile = (tone: Tone, detail: string, running?: string): StatusTile => ({
    id: "git",
    label: d.tiles.git,
    tone,
    detail,
    ...(running ? { running } : {}),
  });
  if (!status) {
    if (error) return { tile: tile("neutral", d.gitUnread(error)), gaps: [], push: false };
    return { tile: tile("neutral", d.git.readingDetail, d.git.readingDetail), gaps: [], push: false };
  }
  if (!status.git) return { tile: tile("neutral", whole?.git?.error ?? d.git.noneDetail), gaps: [], push: false };
  const remote = whole?.git?.upstream ?? "";
  const { uncommitted, unpushed } = status.git;
  const gaps = [
    ...(uncommitted > 0
      ? [{ id: "uncommitted", label: d.git.uncommitted(uncommitted), tone: "warning" as const }]
      : []),
    ...(unpushed ? [{ id: "unpushed", label: d.git.unpushed(unpushed), tone: "warning" as const }] : []),
  ];
  const details = [
    uncommitted > 0 ? d.git.uncommittedDetail(uncommitted) : null,
    unpushed ? d.git.unpushedDetail(unpushed, remote) : null,
  ].filter(Boolean);
  if (details.length > 0) return { tile: tile("warning", details.join(" ")), gaps, push: true };
  if (unpushed === null) return { tile: tile("neutral", d.git.noRemoteDetail), gaps, push: false };
  return { tile: tile("success", d.git.cleanDetail(remote)), gaps, push: false };
}

function testsTile(t: AlfredMessages, module: string, tests: FunctionTests[] | undefined, error: string | undefined) {
  const d = t.modules.creator.dashboard;
  const tile = (tone: Tone, detail: string, running?: string): StatusTile => ({
    id: "tests",
    label: d.tiles.tests,
    tone,
    detail,
    ...(running ? { running } : {}),
  });
  if (!tests) {
    if (error) return { tile: tile("neutral", `${d.tests.unread} : ${error}`), failed: 0 };
    return { tile: tile("neutral", d.tests.readingDetail, d.tests.readingDetail), failed: 0 };
  }
  const mine = tests.filter((item) => item.function.startsWith(`${module}/`) && item.state !== "none");
  const failed = mine.filter((item) => item.state === "failed").length;
  const toVerify = mine.filter((item) => item.state === "toVerify" || item.state === "partial").length;
  if (mine.length === 0) return { tile: tile("neutral", d.tests.noneDetail), failed };
  if (failed > 0) return { tile: tile("danger", d.tests.failedDetail(failed)), failed };
  if (toVerify > 0) return { tile: tile("warning", d.tests.toVerifyDetail(toVerify)), failed };
  return { tile: tile("success", d.tests.passedDetail), failed };
}

function checkTile(t: AlfredMessages, check: CheckState | undefined) {
  const d = t.modules.creator.dashboard;
  const tile = (tone: Tone, detail: string, running?: string): StatusTile => ({
    id: "check",
    label: d.tiles.check,
    tone,
    detail,
    mono: true,
    ...(running ? { running } : {}),
  });
  if (!check) return { tile: tile("neutral", d.check.notRunDetail), failing: false };
  if (check.running) return { tile: tile("neutral", d.check.runningDetail, d.check.runningDetail), failing: false };
  if ("error" in check) return { tile: tile("danger", d.check.failedDetail(check.error)), failing: true };
  if (check.ok) return { tile: tile("success", d.check.okDetail), failing: false };
  return { tile: tile("danger", d.check.problemsDetail(check.problems, check.failedTests)), failing: true };
}

/** Le contenu d’un module, en court : « 3 pages · 2 fonctions · 1 automatisation · 2 skills · agent imposé ». */
export function contentLine(t: AlfredMessages, summary: ModuleSummary | undefined, module: ModuleOverview): string {
  const d = t.modules.creator.dashboard.content;
  const automations = summary ? summary.schedules.length + summary.webhooks.length : 0;
  const skills = new Set([...(module.skill ? [module.skill.name] : []), ...(module.skills ?? [])]).size;
  const parts = [
    summary?.pages ? d.pages(summary.pages) : null,
    summary?.functions ? d.functions(summary.functions) : null,
    automations ? d.automations(automations) : null,
    skills ? d.skills(skills) : null,
    summary?.agent ? d.agent : null,
  ].filter(Boolean);
  return parts.length > 0 ? parts.join(" · ") : d.empty;
}

export default function DashboardTab() {
  const t = useT();
  const d = t.modules.creator.dashboard;
  const c = t.modules.creator;
  const overview = useModules((state) => state.overview);
  const overviewError = useModules((state) => state.error);
  const summaries = useShell((state) => state.snapshot?.modules);
  const functions = useShell((state) => state.snapshot?.functions);
  const status = useCreatorStatus((state) => state.status);
  const statusError = useCreatorStatus((state) => state.statusError);
  const tests = useCreatorStatus((state) => state.tests);
  const testsError = useCreatorStatus((state) => state.testsError);
  const reading = useCreatorStatus((state) => state.reading);
  const checks = useCreatorStatus((state) => state.checks);
  const [verifying, setVerifying] = useState<string>();
  const menu = useModuleMenu();

  // La fiche des modules se lit si personne ne l’a lue ; l’état git et les tests, lus à l’ouverture de la page
  // (ModulesView), suivent chacune de ses relectures (déjà groupées par le store des modules) et chaque test lancé.
  useEffect(() => {
    if (!useModules.getState().overview) void useModules.getState().reload();
    return useModules.subscribe((state, previous) => {
      if (state.updatedAt !== previous.updatedAt) void readCreatorStatus();
    });
  }, []);
  useEffect(() => onNativeEvent("functions:tested", () => void readCreatorStatus()), []);

  const mine = overview?.filter((module) => inList("mine", module));
  const states: ModuleState[] = (mine ?? []).map((module) => {
    const own = status?.modules.find((candidate) => candidate.module === module.module);
    const publication = publicationTile(t, module, own);
    const git = gitTile(t, own, status, statusError);
    const testState = testsTile(t, module.module, tests, testsError);
    const check = checkTile(t, checks[module.module]);
    return {
      overview: module,
      tiles: [publication.tile, git.tile, testState.tile, check.tile],
      gaps: [
        ...git.gaps,
        ...(testState.failed > 0
          ? [{ id: "failed", label: d.tests.failed(testState.failed), tone: "danger" as const }]
          : []),
      ],
      publish: publication.publish,
      push: git.push,
      failing: testState.failed > 0 || check.failing,
    };
  });

  const verified = verifying ? summaries?.find((summary) => summary.id === verifying) : undefined;
  const verifiedFunctions: ResolvedFunction[] = verifying
    ? (functions ?? []).filter((fn) => fn.module === verifying)
    : [];

  // Une ligne par module, jamais une carte : les quatre états sont des colonnes, comparables d’un module à l’autre.
  const tileColumns = ["version", "git", "tests", "check"] as const;
  const rows: Row[] | undefined =
    mine === undefined
      ? undefined
      : states.map((state) => {
          const module = state.overview;
          const summary = summaries?.find((candidate) => candidate.id === module.module);
          const where =
            module.publications.map((p) => c.publication(p.marketplaceName, p.version)).join(", ") || c.notPublished;
          const cells = Object.fromEntries(
            tileColumns.map((id) => {
              const tile = state.tiles.find((candidate) => candidate.id === id);
              return [id, tile ? (tile.running ?? tile.detail ?? "") : ""];
            }),
          );
          return {
            id: module.module,
            name: module.name,
            meta: d.meta(module.version, where),
            content: contentLine(t, summary, module),
            ...cells,
            states: [
              ...(state.publish ? ["publish"] : []),
              ...(state.push ? ["push"] : []),
              ...(state.failing ? ["failing"] : []),
            ],
          } as Row;
        });
  const statuses: StatusMap = Object.fromEntries(
    states.flatMap((state) =>
      state.tiles.map((tile) => {
        const text = tile.running ?? tile.detail ?? "";
        return [text, { label: text, tone: tile.running ? "neutral" : toneOf(tile.tone) }];
      }),
    ),
  );
  const columns: ListPageColumn<Row>[] = [
    { id: "name", label: d.columns.module },
    { id: "meta", label: d.columns.published },
    ...tileColumns.map((id) => ({
      id,
      label: d.tiles[id === "version" ? "publication" : id],
      type: "status" as const,
      statuses,
    })),
  ];
  const moduleOf = (row: Row) => states.find((state) => state.overview.module === row.id);

  return (
    <>
      <ListPage<Row>
        title={d.title}
        storageId="creation/tableau-de-bord"
        rows={rows}
        columns={columns}
        itemName={d.itemName}
        search={{ label: d.search, text: (row) => `${row.name} ${row.content}` }}
        filters={[
          {
            id: "states",
            label: d.filter,
            allLabel: d.filters.all,
            options: [
              { id: "publish", label: d.filters.publish },
              { id: "push", label: d.filters.push },
              { id: "failing", label: d.filters.failing },
            ],
            value: (row) => row.states,
          },
        ]}
        selectedId={null}
        onSelect={(row) => {
          if (row) openModules({ tab: "dashboard", module: row.id });
        }}
        onOpen={(row) => openModules({ tab: "dashboard", module: row.id })}
        rowActions={(row) => {
          const state = moduleOf(row);
          if (!state) return [];
          const module = state.overview;
          const main = menu.primary(module);
          const hasTests = (functions ?? []).some((fn) => fn.module === module.module && (fn.tests ?? []).length > 0);
          const summary = summaries?.find((candidate) => candidate.id === module.module);
          return [
            ...(main ? [withRowIcon(main)] : []),
            {
              id: "check",
              label: d.actions.check,
              isDisabled: checks[module.module]?.running === true,
              onPress: () => launchCheck(module),
            },
            ...(hasTests && summary
              ? [{ id: "verify", label: d.actions.verify, onPress: () => setVerifying(module.module) }]
              : []),
            ...menu.menu(module),
          ];
        }}
        actions={[
          { id: "publish-many", label: t.modules.installed.publishMany, onPress: menu.publishMany },
          {
            id: "refresh",
            kind: "refresh",
            label: d.refresh,
            isRefreshing: reading,
            onPress: () => Promise.all([useModules.getState().reload(), readCreatorStatus(true)]).then(() => undefined),
          },
        ]}
        empty={{ title: d.empty, description: d.emptyHint }}
        isLoading={reading && rows !== undefined}
        hasError={overviewError !== undefined && rows === undefined}
        onRetry={() => void useModules.getState().reload()}
      />
      {menu.dialogs}
      {verified ? (
        <VerifyDialog module={verified} functions={verifiedFunctions} onClose={() => setVerifying(undefined)} />
      ) : null}
    </>
  );
}

/** Ton d’une pastille d’état, dans les tons d’un statut de colonne. */
function toneOf(tone: Tone): StatusMap[string]["tone"] {
  return tone === "success" ? "success" : tone === "warning" ? "warning" : tone === "danger" ? "danger" : "neutral";
}
