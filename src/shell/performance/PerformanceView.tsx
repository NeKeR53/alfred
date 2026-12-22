import socleNames from "virtual:socle-component-names";
import { Download, Eraser, ScanSearch } from "lucide-react";
import { useState, useSyncExternalStore } from "react";
import { Alert, Chart, Modal, Page, PageGrid, PageSection, SegmentedControl, Table } from "socle-ui";
import { type AlfredMessages, messages, useT } from "../../i18n";
import { intlLocale, localDateTime, localNumber } from "../../i18n/format";
import { notify } from "../notifications";
import {
  type ComponentStats,
  clearPerformanceMonitor,
  type MonitorSample,
  type MonitorSnapshot,
  monitorSnapshot,
  readMonitor,
  subscribeMonitor,
} from "./performanceMonitor";
import { buildPerformanceReport, savePerformanceReport } from "./performanceReport";
import { auditRendering, type RenderingAudit } from "./renderingAudit";

// Chaque tableau touche les bords de la modale (`PageSection joined`, D-666) ; toutes ses colonnes se règlent, la
// première comprise : une colonne `grow` prend la place restante (Table, D-530).
type TabId = "direct" | "composants" | "evenements" | "affichage";
const tabs: ReadonlyArray<TabId> = ["direct", "composants", "evenements", "affichage"];

/** Fenêtres de temps des graphiques, et la largeur d’un point pour en garder 60 au plus. */
const windows = [
  { value: "120", label: "2 min", bucket: 2 },
  { value: "600", label: "10 min", bucket: 10 },
  { value: "1800", label: "30 min", bucket: 30 },
] as const;

const integer = localNumber({ maximumFractionDigits: 0 });
const decimal = localNumber({ maximumFractionDigits: 1 });
const clock = localDateTime({ hour: "2-digit", minute: "2-digit", second: "2-digit" });
const ms = (value: number) => `${integer.format(value)} ms`;
const mb = (bytes: number) => messages().performance.megabytes(decimal.format(bytes / 1_048_576));
/** Vue de la coquille, nommée comme dans le menu. */
const viewName = (view?: string) => {
  if (!view) return "—";
  const labels: Record<string, string> = messages().performance.views;
  return labels[view] ?? view.replace(/^section:/, "");
};
/** Heure murale d’un instant `performance.now()`. */
const timeOf = (t: number) => clock.format(new Date(performance.timeOrigin + t));

const socle = new Set(socleNames);
/** Un composant de socle-ui : un nom public du socle, ou l’un de ses sous-composants (`Sidebar.Item`). */
const isSocle = (name: string) => socle.has(name) || socle.has(name.split(".")[0]);

/** Regroupe les relevés de la fenêtre choisie en 60 points au plus. */
function series(samples: readonly MonitorSample[], seconds: number, bucket: number) {
  const recent = samples.slice(-seconds);
  const points: Array<{ label: string; last: MonitorSample; maxRender: number; maxBlocked: number }> = [];
  for (let index = 0; index < recent.length; index += bucket) {
    const slice = recent.slice(index, index + bucket);
    const last = slice[slice.length - 1];
    points.push({
      label: timeOf(last.t),
      last,
      maxRender: Math.max(...slice.map((sample) => sample.renderMs)),
      maxBlocked: Math.max(...slice.map((sample) => sample.blockedMs)),
    });
  }
  return points;
}

/** Écart entre le premier et le dernier relevé des 10 dernières minutes : une fuite monte sans redescendre. */
function drift(samples: readonly MonitorSample[], read: (sample: MonitorSample) => number | undefined) {
  const recent = samples.slice(-600);
  const first = recent.find((sample) => read(sample) !== undefined);
  const last = recent[recent.length - 1];
  const from = first ? read(first) : undefined;
  const to = last ? read(last) : undefined;
  if (from === undefined || to === undefined || recent.length < 30) return undefined;
  const minutes = Math.max(1, Math.round((last.t - (first?.t ?? last.t)) / 60_000));
  return { delta: to - from, minutes };
}

function useMonitor(): MonitorSnapshot {
  return useSyncExternalStore(subscribeMonitor, monitorSnapshot);
}

/**
 * Moniteur de performance : ce que mesure la fenêtre principale, en direct (mémoire, DOM, écouteurs, rendus par
 * composant, temps de clic, carte graphique), et le rapport JSON. Ouvert depuis la palette (Ctrl+K, « Ouvrir le moniteur
 * de performance »), chargé à la demande et monté seulement ouvert ; les mesures tournent depuis l’ouverture de la
 * fenêtre. Il ne se redessine qu’une fois par seconde, et seulement l’onglet affiché. Sur le modèle de OneApp.
 */
export default function PerformanceMonitor({ onClose }: { onClose: () => void }) {
  const [tab, setTab] = useState<TabId>("direct");
  const [range, setRange] = useState<string>(windows[0].value);
  const [origin, setOrigin] = useState("socle");
  const [audit, setAudit] = useState<RenderingAudit>();
  const [exporting, setExporting] = useState(false);
  const snapshot = useMonitor();
  const t = useT().performance;
  const failureSites: Record<string, string> = t.failureWhere;

  const runAudit = () => {
    try {
      const result = auditRendering();
      setAudit(result);
      return result;
    } catch (cause) {
      notify({
        tone: "error",
        title: t.auditFailed,
        description: cause instanceof Error ? cause.message : t.tryAgain,
      });
      return undefined;
    }
  };

  const exportReport = async () => {
    setExporting(true);
    const attempt = async () => {
      const report = buildPerformanceReport(
        readMonitor(),
        import.meta.env.VITE_ALFRED_VERSION ?? "dev",
        audit ?? runAudit(),
      );
      const stamp = new Date().toISOString().slice(0, 16).replace(/[-:T]/g, "");
      if (await savePerformanceReport(JSON.stringify(report, null, 2), `Alfred-performance-${stamp}.json`))
        notify({ tone: "success", title: t.reportExported });
    };
    await attempt().catch((cause) => {
      notify({
        tone: "error",
        title: t.reportNotExported,
        description: cause instanceof Error ? cause.message : t.tryAgain,
      });
    });
    setExporting(false);
  };

  return (
    <Modal isOpen size="xl" title={t.title} onOpenChange={(open) => !open && onClose()}>
      <Page
        toolbarAppearance="band"
        toolbar={
          <>
            <SegmentedControl
              label={t.tabsLabel}
              options={tabs.map((id) => ({ value: id, label: t.tabs[id] }))}
              value={tab}
              onChange={(value) => setTab(value as TabId)}
            />
            {tab === "direct" ? (
              <SegmentedControl
                label={t.rangeLabel}
                options={windows.map(({ value, label }) => ({ value, label }))}
                value={range}
                onChange={setRange}
              />
            ) : tab === "composants" ? (
              <SegmentedControl
                label={t.originLabel}
                options={[
                  { value: "socle", label: "socle-ui" },
                  { value: "alfred", label: "Alfred" },
                  { value: "all", label: t.originAll },
                ]}
                value={origin}
                onChange={setOrigin}
              />
            ) : null}
          </>
        }
        actions={[
          {
            id: "clear",
            label: t.clear,
            icon: <Eraser size={16} aria-hidden="true" />,
            onPress: () => {
              clearPerformanceMonitor();
              setAudit(undefined);
            },
          },
          {
            id: "export",
            label: t.export,
            icon: <Download size={16} aria-hidden="true" />,
            isDisabled: exporting,
            onPress: () => exportReport(),
          },
        ]}
      >
        {snapshot.failures.length ? (
          <Alert tone="warning" title={t.failures}>
            {[
              ...new Set(
                snapshot.failures.map(({ where, message }) => t.failure(failureSites[where] ?? where, message)),
              ),
            ]
              .slice(-5)
              .join(" · ")}
          </Alert>
        ) : null}
        {tab === "direct" ? (
          <LiveView snapshot={snapshot} range={range} />
        ) : tab === "composants" ? (
          <ComponentsView snapshot={snapshot} origin={origin} />
        ) : tab === "evenements" ? (
          <EventsView snapshot={snapshot} />
        ) : (
          <RenderingView snapshot={snapshot} audit={audit} onAudit={runAudit} />
        )}
      </Page>
    </Modal>
  );
}

function LiveView({ snapshot, range }: { snapshot: MonitorSnapshot; range: string }) {
  const t = useT().performance;
  const { samples, capabilities } = snapshot;
  const current = samples[samples.length - 1];
  const period = windows.find(({ value }) => value === range) ?? windows[0];
  const points = series(samples, Number(period.value), period.bucket);
  const categories = points.map(({ label }) => label);
  const lastMinute = samples.slice(-60);
  const blocked = lastMinute.reduce((sum, sample) => sum + sample.blockedMs, 0);
  const rendered = lastMinute.reduce((sum, sample) => sum + sample.renderMs, 0);
  const heapDrift = drift(samples, (sample) => sample.heapBytes);
  const domDrift = drift(samples, (sample) => sample.domNodes);
  const listenerDrift = drift(samples, (sample) => sample.listeners);
  const navigations = snapshot.events
    .filter((event) => event.kind === "navigation")
    .slice(-50)
    .reverse();
  const rising = (value: { delta: number; minutes: number } | undefined, format: (n: number) => string) =>
    value && value.delta !== 0
      ? {
          text: t.over(`${value.delta > 0 ? "+" : "−"}${format(Math.abs(value.delta))}`, value.minutes),
          tone: value.delta > 0 ? ("negative" as const) : ("positive" as const),
          trend: value.delta > 0 ? ("up" as const) : ("down" as const),
        }
      : undefined;
  const heapTrend = rising(heapDrift, mb);

  return (
    <>
      {!capabilities.renderTimings && capabilities.renderCounts ? (
        <Alert tone="info" title={t.noRenderTimings}>
          {t.noRenderTimingsText}
        </Alert>
      ) : null}
      {/* Pas de tuiles de chiffres (`coquille.json`, « jamais de cartes ») : les mesures du moment, une par ligne. */}
      <PageSection title={t.measuresTitle} joined>
        <Table
          label={t.measuresTitle}
          headers="hidden"
          columns={[
            { id: "measure", label: t.measure },
            { id: "value", label: t.value, align: "end" },
            { id: "change", label: t.change, grow: true },
          ]}
          rows={[
            {
              id: "heap",
              measure: t.heap,
              value:
                current?.heapBytes !== undefined ? mb(current.heapBytes) : capabilities.memory ? "—" : t.unavailable,
              change: heapTrend?.text ?? "",
            },
            {
              id: "dom",
              measure: t.domNodes,
              value: current ? integer.format(current.domNodes) : "—",
              change: rising(domDrift, integer.format)?.text ?? "",
            },
            {
              id: "listeners",
              measure: t.listeners,
              value: capabilities.listeners ? integer.format(snapshot.listenerTotal) : t.unavailable,
              change: rising(listenerDrift, integer.format)?.text ?? "",
            },
            { id: "blocked", measure: t.blocked, value: ms(blocked), change: t.reactRender(ms(rendered)) },
          ]}
          selectionMode="none"
        />
      </PageSection>
      <PageGrid columns={2}>
        <PageSection title={t.heap}>
          <Chart
            type="line"
            figure={{
              value: current?.heapBytes === undefined ? "—" : mb(current.heapBytes),
              delta: heapTrend?.text,
              tone: heapTrend?.tone,
              better: "down",
            }}
            size="sm"
            label={t.heapChart}
            categories={categories}
            series={[
              {
                id: "heap",
                label: t.heap,
                values: points.map(({ last }) =>
                  last.heapBytes === undefined ? null : Math.round(last.heapBytes / 104_857.6) / 10,
                ),
              },
            ]}
            formatValue={(value) => t.megabytes(decimal.format(value))}
          />
        </PageSection>
        <PageSection title={t.domChartTitle}>
          <Chart
            type="line"
            size="sm"
            label={t.domChart}
            categories={categories}
            series={[
              { id: "dom", label: t.domNodes, values: points.map(({ last }) => last.domNodes) },
              { id: "listeners", label: t.listenersSeries, values: points.map(({ last }) => last.listeners) },
            ]}
            formatValue={(value) => integer.format(value)}
          />
        </PageSection>
        <PageSection title={t.renderChartTitle}>
          <Chart
            type="line"
            size="sm"
            label={t.renderChart}
            figure={{ value: ms(Math.max(0, ...points.map(({ maxRender }) => maxRender))), better: "down" }}
            categories={categories}
            series={[{ id: "render", label: t.renderSeries, values: points.map(({ maxRender }) => maxRender) }]}
            formatValue={(value) => `${decimal.format(value)} ms`}
          />
        </PageSection>
        <PageSection title={t.blockedChartTitle}>
          <Chart
            type="line"
            size="sm"
            label={t.blockedChart}
            figure={{ value: ms(Math.max(0, ...points.map(({ maxBlocked }) => maxBlocked))), better: "down" }}
            categories={categories}
            series={[{ id: "blocked", label: t.blockedSeries, values: points.map(({ maxBlocked }) => maxBlocked) }]}
            formatValue={(value) => `${decimal.format(value)} ms`}
          />
        </PageSection>
      </PageGrid>
      <PageSection
        title={t.navigations}
        joined
        hint={t.navigationsHint}
        empty={navigations.length ? undefined : { title: t.noNavigation, description: t.noNavigationDescription }}
      >
        <Table
          label={t.navigations}
          headers="hidden"
          storageId="performance-navigations"
          density="compact"
          selectionMode="none"
          columns={[
            { id: "page", label: t.columns.page, width: 280 },
            { id: "time", label: t.columns.time, width: 120 },
            { id: "duration", label: t.columns.clickToFrame, align: "end", width: 140, grow: true },
          ]}
          rows={navigations.map((event, index) => ({
            id: `${event.t}-${index}`,
            page: viewName(event.subject),
            time: timeOf(event.t),
            duration: ms(event.durationMs),
          }))}
        />
      </PageSection>
    </>
  );
}

/** Tri du tableau des composants (forme du `SortDescriptor` de socle-ui). */
type Sort = { column: string | number; direction: "ascending" | "descending" };
type ComponentRow = ComponentStats & { id: string; live: number; socle: boolean };
function componentColumns(t: AlfredMessages["performance"]) {
  return [
    { id: "name", label: t.columns.component, sortable: true, width: 300 },
    { id: "origin", label: t.columns.origin, width: 110 },
    { id: "renders", label: t.columns.renders, align: "end" as const, width: 100, sortable: true },
    { id: "mounts", label: t.columns.mounts, align: "end" as const, width: 110, sortable: true },
    { id: "live", label: t.columns.live, align: "end" as const, width: 100, sortable: true },
    { id: "selfMs", label: t.columns.selfMs, align: "end" as const, width: 130, sortable: true },
    { id: "maxSelfMs", label: t.columns.maxSelfMs, align: "end" as const, width: 120, sortable: true, grow: true },
  ];
}

/** Lignes du tableau des composants : filtrées par origine, triées, les 300 premières. */
function componentRows(components: MonitorSnapshot["components"], origin: string, sort: Sort): ComponentRow[] {
  const all: ComponentRow[] = components.map((stats) => ({
    ...stats,
    id: stats.name,
    live: stats.mounts - stats.unmounts,
    socle: isSocle(stats.name),
  }));
  const shown =
    origin === "socle" ? all.filter((row) => row.socle) : origin === "alfred" ? all.filter((row) => !row.socle) : all;
  const column = String(sort.column) as keyof ComponentRow;
  const factor = sort.direction === "ascending" ? 1 : -1;
  return shown
    .sort((a, b) => {
      const left = a[column];
      const right = b[column];
      return (
        (typeof left === "number" && typeof right === "number"
          ? left - right
          : String(left).localeCompare(String(right), intlLocale())) * factor
      );
    })
    .slice(0, 300);
}

function ComponentsView({ snapshot, origin }: { snapshot: MonitorSnapshot; origin: string }) {
  const t = useT().performance;
  const [sort, setSort] = useState<Sort>({ column: "selfMs", direction: "descending" });
  const rows = componentRows(snapshot.components, origin, sort);
  const commits = [...snapshot.commits].reverse().slice(0, 100);

  return (
    <>
      {snapshot.capabilities.renderCounts ? null : (
        <Alert tone="warning" title={t.rendersNotTracked}>
          {t.rendersNotTrackedText}
        </Alert>
      )}
      <PageSection
        title={t.slowRenders}
        joined
        hint={t.slowRendersHint}
        empty={commits.length ? undefined : { title: t.noSlowRender, description: t.noSlowRenderDescription }}
      >
        <Table
          label={t.slowRenders}
          storageId="performance-commits"
          density="compact"
          selectionMode="none"
          columns={[
            { id: "top", label: t.columns.slowest, width: 320 },
            { id: "page", label: t.columns.page, width: 110 },
            { id: "time", label: t.columns.time, width: 100 },
            { id: "count", label: t.columns.renderedMounted, align: "end", width: 140 },
            { id: "duration", label: t.columns.duration, align: "end", width: 100, grow: true },
          ]}
          rows={commits.map((commit, index) => ({
            id: `${commit.t}-${index}`,
            top: commit.top.map(({ name, selfMs }) => `${name} ${decimal.format(selfMs)}`).join(" · ") || "—",
            page: viewName(commit.view),
            time: timeOf(commit.t),
            count: `${integer.format(commit.rendered)} / ${integer.format(commit.mounted)}`,
            duration: ms(commit.durationMs),
          }))}
        />
      </PageSection>
      <PageSection
        title={t.byComponent}
        joined
        hint={t.byComponentHint}
        empty={
          rows.length
            ? undefined
            : {
                title: origin === "socle" ? t.noSocleComponent : t.noRender,
                description: origin === "socle" ? t.socleNamesAtBuild : undefined,
              }
        }
      >
        <Table
          label={t.rendersByComponent}
          storageId="performance-components"
          density="compact"
          selectionMode="none"
          columns={componentColumns(t)}
          sortDescriptor={sort}
          onSortChange={setSort}
          rows={rows.map((row) => ({
            id: row.id,
            name: row.name,
            origin: row.socle ? "socle-ui" : "OneApp",
            renders: integer.format(row.renders),
            mounts: integer.format(row.mounts),
            live: integer.format(row.live),
            selfMs: snapshot.capabilities.renderTimings ? ms(row.selfMs) : "—",
            maxSelfMs: snapshot.capabilities.renderTimings ? `${decimal.format(row.maxSelfMs)} ms` : "—",
          }))}
        />
      </PageSection>
    </>
  );
}

function EventsView({ snapshot }: { snapshot: MonitorSnapshot }) {
  const t = useT().performance;
  const frames = [...snapshot.frames].reverse().slice(0, 200);
  const interactions = [...snapshot.interactions].reverse().slice(0, 200);
  const others = snapshot.events
    .filter((event) => event.kind !== "navigation")
    .reverse()
    .slice(0, 200);
  return (
    <>
      <PageSection
        title={t.longFrames}
        joined
        hint={snapshot.capabilities.longFrames ? t.longFramesHint : t.longTasksHint}
        empty={frames.length ? undefined : { title: t.noLongFrame }}
      >
        <Table
          label={t.longFrames}
          storageId="performance-frames"
          density="compact"
          selectionMode="none"
          columns={[
            { id: "scripts", label: t.columns.scripts, width: 300 },
            { id: "page", label: t.columns.page, width: 110 },
            { id: "time", label: t.columns.time, width: 100 },
            { id: "duration", label: t.columns.duration, align: "end", width: 90 },
            { id: "blocking", label: t.columns.blocking, align: "end", width: 100 },
            { id: "style", label: t.columns.style, align: "end", width: 170 },
            { id: "forced", label: t.columns.forced, align: "end", width: 160, grow: true },
          ]}
          rows={frames.map((frame, index) => ({
            id: `${frame.t}-${index}`,
            scripts:
              frame.scripts.map(({ name, durationMs }) => `${name} ${integer.format(durationMs)} ms`).join(" · ") ||
              "—",
            page: viewName(frame.view),
            time: timeOf(frame.t),
            duration: ms(frame.durationMs),
            blocking: ms(frame.blockingMs),
            style: snapshot.capabilities.longFrames ? ms(frame.styleLayoutMs) : "—",
            forced: snapshot.capabilities.longFrames ? ms(frame.forcedLayoutMs) : "—",
          }))}
        />
      </PageSection>
      <PageSection
        title={t.slowInteractions}
        joined
        hint={t.slowInteractionsHint}
        empty={interactions.length ? undefined : { title: t.noSlowInteraction }}
      >
        <Table
          label={t.slowInteractions}
          storageId="performance-interactions"
          density="compact"
          selectionMode="none"
          columns={[
            { id: "target", label: t.columns.target, width: 280 },
            { id: "type", label: t.columns.event, width: 110 },
            { id: "page", label: t.columns.page, width: 110 },
            { id: "time", label: t.columns.time, width: 100 },
            { id: "duration", label: t.columns.duration, align: "end", width: 90 },
            { id: "delay", label: t.columns.delay, align: "end", width: 90 },
            { id: "processing", label: t.columns.processing, align: "end", width: 110 },
            { id: "presentation", label: t.columns.presentation, align: "end", width: 100, grow: true },
          ]}
          rows={interactions.map((interaction, index) => ({
            id: `${interaction.t}-${index}`,
            target: interaction.target,
            type: interaction.type,
            page: viewName(interaction.view),
            time: timeOf(interaction.t),
            duration: ms(interaction.durationMs),
            delay: ms(interaction.inputDelayMs),
            processing: ms(interaction.processingMs),
            presentation: ms(interaction.presentationMs),
          }))}
        />
      </PageSection>
      <PageSection title={t.loads} joined empty={others.length ? undefined : { title: t.noEvent }}>
        <Table
          label={t.loads}
          headers="hidden"
          storageId="performance-events"
          density="compact"
          selectionMode="none"
          columns={[
            { id: "kind", label: t.columns.measure, width: 280 },
            { id: "subject", label: t.columns.page, width: 120 },
            { id: "time", label: t.columns.time, width: 100 },
            { id: "duration", label: t.columns.duration, align: "end", width: 110, grow: true },
          ]}
          rows={others.map((event, index) => ({
            id: `${event.t}-${index}`,
            kind: t.events[event.kind],
            subject: viewName(event.subject),
            time: timeOf(event.t),
            duration: ms(event.durationMs),
          }))}
        />
      </PageSection>
    </>
  );
}

function RenderingView({
  snapshot,
  audit,
  onAudit,
}: {
  snapshot: MonitorSnapshot;
  audit?: RenderingAudit;
  onAudit: () => void;
}) {
  const t = useT().performance;
  const listeners = [...snapshot.listenerTypes].sort((a, b) => b.count - a.count).slice(0, 100);
  return (
    <>
      <PageSection
        title={t.audit}
        joined
        hint={t.auditHint}
        meta={audit ? t.auditDone(timeOf(audit.scannedAt - performance.timeOrigin)) : undefined}
        actions={[
          {
            id: "audit",
            label: audit ? t.rerunAudit : t.runAudit,
            icon: <ScanSearch size={16} aria-hidden="true" />,
            onPress: onAudit,
          },
        ]}
        empty={
          audit
            ? undefined
            : {
                title: t.noAudit,
                description: t.noAuditDescription,
              }
        }
      >
        <Table
          label={t.audit}
          headers="hidden"
          storageId="performance-rendering"
          selectionMode="none"
          columns={[
            { id: "label", label: t.columns.checked, width: 360 },
            { id: "value", label: t.columns.value, width: 240, grow: true },
            { id: "state", label: t.columns.state, width: 110 },
          ]}
          rows={(audit?.checks ?? []).map((check) => ({
            id: check.id,
            label: check.label,
            value: check.value,
            state: check.warning ? t.toCheck : t.normal,
          }))}
          cellTone={(row, column) =>
            column === "state" && audit?.checks.find((check) => check.id === row.id)?.warning ? "warning" : undefined
          }
          rowDescription={(row) => {
            const check = audit?.checks.find((item) => item.id === row.id);
            if (!check) return undefined;
            return check.examples.length ? t.examples(check.note, check.examples.join(", ")) : check.note;
          }}
        />
      </PageSection>
      <PageSection
        title={t.listenersByType}
        joined
        hint={t.listenersByTypeHint}
        empty={listeners.length ? undefined : { title: t.noListener }}
      >
        <Table
          label={t.listenersByType}
          storageId="performance-listeners"
          density="compact"
          selectionMode="none"
          columns={[
            { id: "type", label: t.columns.event, width: 280 },
            { id: "count", label: t.columns.active, align: "end", width: 120, grow: true },
          ]}
          rows={listeners.map(({ type, count }) => ({ id: type, type, count: integer.format(count) }))}
        />
      </PageSection>
    </>
  );
}
