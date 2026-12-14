import socleNames from "virtual:socle-component-names";
import { Download, Eraser, ScanSearch } from "lucide-react";
import { useMemo, useState, useSyncExternalStore } from "react";
import { Alert, Card, Chart, Modal, Page, PageGrid, PageSection, SegmentedControl, Table } from "socle-ui";
import { localDateTime, localNumber } from "../../i18n/format";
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

type TabId = "direct" | "composants" | "evenements" | "affichage";
const tabs: ReadonlyArray<{ id: TabId; label: string }> = [
  { id: "direct", label: "En direct" },
  { id: "composants", label: "Composants" },
  { id: "evenements", label: "Événements" },
  { id: "affichage", label: "Affichage" },
];

/** Fenêtres de temps des graphiques, et la largeur d’un point pour en garder 60 au plus. */
const windows = [
  { value: "120", label: "2 min", bucket: 2 },
  { value: "600", label: "10 min", bucket: 10 },
  { value: "1800", label: "30 min", bucket: 30 },
] as const;

/** Vues de la coquille, nommées comme dans le menu. */
const viewLabels: Record<string, string> = {
  agent: "Agent",
  modules: "Modules",
  activity: "Activité",
  settings: "Réglages",
};
const eventLabels = {
  navigation: "Clic du menu → page affichée",
  firstContent: "Page choisie → premier contenu",
  slowForegroundRequest: "Requête lente (premier plan)",
  slowBackgroundRequest: "Requête lente (arrière-plan)",
  startup: "Démarrage de la fenêtre",
} as const;

const integer = localNumber({ maximumFractionDigits: 0 });
const decimal = localNumber({ maximumFractionDigits: 1 });
const clock = localDateTime({ hour: "2-digit", minute: "2-digit", second: "2-digit" });
const ms = (value: number) => `${integer.format(value)} ms`;
const mb = (bytes: number) => `${decimal.format(bytes / 1_048_576)} Mo`;
const viewName = (view?: string) => (view ? (viewLabels[view] ?? view.replace(/^section:/, "")) : "—");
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

  const runAudit = () => {
    try {
      const result = auditRendering();
      setAudit(result);
      return result;
    } catch (cause) {
      notify({
        tone: "error",
        title: "Analyse de l’affichage impossible",
        description: cause instanceof Error ? cause.message : "Réessayez.",
      });
      return undefined;
    }
  };

  const exportReport = async () => {
    setExporting(true);
    try {
      const report = buildPerformanceReport(
        readMonitor(),
        import.meta.env.VITE_ALFRED_VERSION ?? "dev",
        audit ?? runAudit(),
      );
      const stamp = new Date().toISOString().slice(0, 16).replace(/[-:T]/g, "");
      if (await savePerformanceReport(JSON.stringify(report, null, 2), `Alfred-performance-${stamp}.json`))
        notify({ tone: "success", title: "Rapport de performance exporté" });
    } catch (cause) {
      notify({
        tone: "error",
        title: "Rapport non exporté",
        description: cause instanceof Error ? cause.message : "Réessayez.",
      });
    } finally {
      setExporting(false);
    }
  };

  return (
    <Modal isOpen size="xl" title="Moniteur de performance" onOpenChange={(open) => !open && onClose()}>
      <Page
        toolbarAppearance="band"
        toolbar={
          <>
            <SegmentedControl
              label="Vues de la performance"
              options={tabs.map(({ id, label }) => ({ value: id, label }))}
              value={tab}
              onChange={(value) => setTab(value as TabId)}
            />
            {tab === "direct" ? (
              <SegmentedControl
                label="Période des graphiques"
                options={windows.map(({ value, label }) => ({ value, label }))}
                value={range}
                onChange={setRange}
              />
            ) : tab === "composants" ? (
              <SegmentedControl
                label="Origine des composants"
                options={[
                  { value: "socle", label: "socle-ui" },
                  { value: "alfred", label: "Alfred" },
                  { value: "all", label: "Tous" },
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
            label: "Remettre les mesures à zéro",
            icon: <Eraser size={16} aria-hidden="true" />,
            onPress: () => {
              clearPerformanceMonitor();
              setAudit(undefined);
            },
          },
          {
            id: "export",
            label: "Exporter le rapport JSON",
            icon: <Download size={16} aria-hidden="true" />,
            isDisabled: exporting,
            onPress: () => exportReport(),
          },
        ]}
      >
        {snapshot.failures.length ? (
          <Alert tone="warning" title="Mesures en échec">
            {[...new Set(snapshot.failures.map(({ where, message }) => `${where} : ${message}`))].slice(-5).join(" · ")}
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
  const trend = (read: (sample: MonitorSample) => number | undefined) =>
    samples
      .slice(-60)
      .map(read)
      .filter((value): value is number => value !== undefined);
  const rising = (value: { delta: number; minutes: number } | undefined, format: (n: number) => string) =>
    value && value.delta !== 0
      ? {
          text: `${value.delta > 0 ? "+" : "−"}${format(Math.abs(value.delta))} en ${value.minutes} min`,
          tone: value.delta > 0 ? ("negative" as const) : ("positive" as const),
          trend: value.delta > 0 ? ("up" as const) : ("down" as const),
        }
      : undefined;

  return (
    <>
      {!capabilities.renderTimings && capabilities.renderCounts ? (
        <Alert tone="info" title="Durées de rendu indisponibles">
          La release utilise le React de production, qui ne chronomètre pas les composants : les rendus sont comptés
          sans leur durée. La build de diagnostic (« pnpm tauri:diagnostic ») les donne.
        </Alert>
      ) : null}
      <PageGrid columns={4}>
        <Card
          variant="metric"
          label="Mémoire JS"
          value={current?.heapBytes !== undefined ? mb(current.heapBytes) : capabilities.memory ? "—" : "Indisponible"}
          delta={rising(heapDrift, mb)}
          trend={trend((sample) => sample.heapBytes)}
          trendLabel="Mémoire JS sur la dernière minute"
          isLoading={!current}
        />
        <Card
          variant="metric"
          label="Nœuds DOM"
          value={current ? integer.format(current.domNodes) : "—"}
          delta={rising(domDrift, integer.format)}
          trend={trend((sample) => sample.domNodes)}
          trendLabel="Nœuds DOM sur la dernière minute"
          isLoading={!current}
        />
        <Card
          variant="metric"
          label="Écouteurs d’événements"
          value={capabilities.listeners ? integer.format(snapshot.listenerTotal) : "Indisponible"}
          delta={rising(listenerDrift, integer.format)}
          trend={trend((sample) => sample.listeners)}
          trendLabel="Écouteurs actifs sur la dernière minute"
          isLoading={!current}
        />
        <Card
          variant="metric"
          label="Fil bloqué, dernière minute"
          value={ms(blocked)}
          delta={{ text: `Rendu React : ${ms(rendered)}`, tone: "neutral", trend: "flat" }}
          trend={trend((sample) => sample.blockedMs)}
          trendLabel="Temps bloqué par seconde sur la dernière minute"
          isLoading={!current}
        />
      </PageGrid>
      <PageGrid columns={2}>
        <PageSection title="Mémoire JS (Mo)" framed>
          <Chart
            type="line"
            size="sm"
            label="Mémoire JS utilisée"
            categories={categories}
            series={[
              {
                id: "heap",
                label: "Mémoire JS",
                values: points.map(({ last }) =>
                  last.heapBytes === undefined ? null : Math.round(last.heapBytes / 104_857.6) / 10,
                ),
              },
            ]}
            formatValue={(value) => `${decimal.format(value)} Mo`}
          />
        </PageSection>
        <PageSection title="Nœuds DOM et écouteurs" framed>
          <Chart
            type="line"
            size="sm"
            label="Nœuds DOM et écouteurs d’événements"
            categories={categories}
            series={[
              { id: "dom", label: "Nœuds DOM", values: points.map(({ last }) => last.domNodes) },
              { id: "listeners", label: "Écouteurs", values: points.map(({ last }) => last.listeners) },
            ]}
            formatValue={(value) => integer.format(value)}
          />
        </PageSection>
        <PageSection title="Rendu React (ms par seconde, au plus)" framed>
          <Chart
            type="line"
            size="sm"
            label="Temps de rendu React par seconde"
            categories={categories}
            series={[{ id: "render", label: "Rendu React", values: points.map(({ maxRender }) => maxRender) }]}
            formatValue={(value) => `${decimal.format(value)} ms`}
          />
        </PageSection>
        <PageSection title="Fil bloqué (ms par seconde, au plus)" framed>
          <Chart
            type="line"
            size="sm"
            label="Temps bloqué par les images longues, par seconde"
            categories={categories}
            series={[{ id: "blocked", label: "Fil bloqué", values: points.map(({ maxBlocked }) => maxBlocked) }]}
            formatValue={(value) => `${decimal.format(value)} ms`}
          />
        </PageSection>
      </PageGrid>
      <PageSection
        title="Navigations"
        description="Délai entre le clic dans le menu et la première image de la page choisie."
        empty={
          navigations.length ? undefined : { title: "Aucune navigation", description: "Changez de page dans le menu." }
        }
      >
        <Table
          label="Navigations"
          storageId="performance-navigations"
          density="compact"
          selectionMode="none"
          columns={[
            { id: "page", label: "Page" },
            { id: "time", label: "Heure", width: 120 },
            { id: "duration", label: "Clic → image", align: "end", width: 140 },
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
const componentColumns = [
  { id: "name", label: "Composant", sortable: true },
  { id: "origin", label: "Origine", width: 110 },
  { id: "renders", label: "Rendus", align: "end" as const, width: 100, sortable: true },
  { id: "mounts", label: "Montages", align: "end" as const, width: 110, sortable: true },
  { id: "live", label: "Vivants", align: "end" as const, width: 100, sortable: true },
  { id: "selfMs", label: "Temps propre", align: "end" as const, width: 130, sortable: true },
  { id: "maxSelfMs", label: "Pire rendu", align: "end" as const, width: 120, sortable: true },
];

function ComponentsView({ snapshot, origin }: { snapshot: MonitorSnapshot; origin: string }) {
  const [sort, setSort] = useState<Sort>({ column: "selfMs", direction: "descending" });
  const rows = useMemo(() => {
    const all: ComponentRow[] = snapshot.components.map((stats) => ({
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
            : String(left).localeCompare(String(right), "fr")) * factor
        );
      })
      .slice(0, 300);
  }, [snapshot.components, origin, sort]);
  const commits = [...snapshot.commits].reverse().slice(0, 100);

  return (
    <>
      {snapshot.capabilities.renderCounts ? null : (
        <Alert tone="warning" title="Rendus non suivis">
          Le suivi des rendus s’installe avant React : un outil de développement React déjà présent le remplace.
        </Alert>
      )}
      <PageSection
        title="Rendus lents"
        description="Validations React de plus de 16 ms : une image sautée à 60 im/s. Les composants les plus coûteux de chacune."
        empty={
          commits.length
            ? undefined
            : { title: "Aucun rendu lent", description: "Tous les rendus tiennent dans une image." }
        }
      >
        <Table
          label="Rendus lents"
          storageId="performance-commits"
          density="compact"
          selectionMode="none"
          columns={[
            { id: "top", label: "Composants les plus lents" },
            { id: "page", label: "Page", width: 110 },
            { id: "time", label: "Heure", width: 100 },
            { id: "count", label: "Rendus / montés", align: "end", width: 140 },
            { id: "duration", label: "Durée", align: "end", width: 100 },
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
        title="Par composant"
        description="Depuis l’ouverture ou la remise à zéro. « Vivants » : montages moins démontages ; un nombre qui grimpe à chaque aller-retour est une fuite."
        empty={
          rows.length
            ? undefined
            : {
                title: origin === "socle" ? "Aucun composant de socle-ui suivi" : "Aucun rendu suivi",
                description:
                  origin === "socle" ? "Les noms du socle ne sont connus qu’en build (pnpm tauri build)." : undefined,
              }
        }
      >
        <Table
          label="Rendus par composant"
          storageId="performance-components"
          density="compact"
          selectionMode="none"
          columns={componentColumns}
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
  const frames = [...snapshot.frames].reverse().slice(0, 200);
  const interactions = [...snapshot.interactions].reverse().slice(0, 200);
  const others = snapshot.events
    .filter((event) => event.kind !== "navigation")
    .reverse()
    .slice(0, 200);
  return (
    <>
      <PageSection
        title="Images longues"
        description={
          snapshot.capabilities.longFrames
            ? "Images de plus de 50 ms : scripts, styles et mise en page qui les ont retenues."
            : "Tâches de plus de 50 ms. Le détail par script n’existe que sous WebView2 (Windows)."
        }
        empty={frames.length ? undefined : { title: "Aucune image longue" }}
      >
        <Table
          label="Images longues"
          storageId="performance-frames"
          density="compact"
          selectionMode="none"
          columns={[
            { id: "scripts", label: "Scripts les plus longs" },
            { id: "page", label: "Page", width: 110 },
            { id: "time", label: "Heure", width: 100 },
            { id: "duration", label: "Durée", align: "end", width: 90 },
            { id: "blocking", label: "Bloquant", align: "end", width: 100 },
            { id: "style", label: "Styles et mise en page", align: "end", width: 170 },
            { id: "forced", label: "Mise en page forcée", align: "end", width: 160 },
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
        title="Interactions lentes"
        description="Clics et touches de plus de 100 ms. « Affichage » : styles, mise en page et peinture jusqu’à l’image ; un affichage long montre un CSS coûteux."
        empty={interactions.length ? undefined : { title: "Aucune interaction lente" }}
      >
        <Table
          label="Interactions lentes"
          storageId="performance-interactions"
          density="compact"
          selectionMode="none"
          columns={[
            { id: "target", label: "Cible" },
            { id: "type", label: "Événement", width: 110 },
            { id: "page", label: "Page", width: 110 },
            { id: "time", label: "Heure", width: 100 },
            { id: "duration", label: "Durée", align: "end", width: 90 },
            { id: "delay", label: "Attente", align: "end", width: 90 },
            { id: "processing", label: "Traitement", align: "end", width: 110 },
            { id: "presentation", label: "Affichage", align: "end", width: 100 },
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
      <PageSection
        title="Chargements et requêtes"
        description="Premier contenu de chaque page, démarrage et requêtes lentes."
        empty={others.length ? undefined : { title: "Aucun événement" }}
      >
        <Table
          label="Chargements et requêtes"
          storageId="performance-events"
          density="compact"
          selectionMode="none"
          columns={[
            { id: "kind", label: "Mesure" },
            { id: "subject", label: "Page", width: 120 },
            { id: "time", label: "Heure", width: 100 },
            { id: "duration", label: "Durée", align: "end", width: 110 },
          ]}
          rows={others.map((event, index) => ({
            id: `${event.t}-${index}`,
            kind: eventLabels[event.kind],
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
  const listeners = [...snapshot.listenerTypes].sort((a, b) => b.count - a.count).slice(0, 100);
  return (
    <>
      <PageSection
        title="Analyse de l’affichage"
        description={
          audit
            ? `Analyse de ${timeOf(audit.scannedAt - performance.timeOrigin)}, en ${integer.format(audit.durationMs)} ms : ce qui coûte au moteur de rendu à chaque image.`
            : "Flous, filtres, ombres, animations, polices et échelle de l’écran : ce qui pèse plus sous Windows."
        }
        actions={[
          {
            id: "audit",
            label: audit ? "Relancer l’analyse" : "Analyser l’affichage",
            icon: <ScanSearch size={16} aria-hidden="true" />,
            onPress: onAudit,
          },
        ]}
        empty={
          audit
            ? undefined
            : {
                title: "Pas encore d’analyse",
                description: "Ouvrez la page à analyser, revenez ici, puis lancez l’analyse.",
              }
        }
      >
        <Table
          label="Analyse de l’affichage"
          storageId="performance-rendering"
          selectionMode="none"
          columns={[
            { id: "label", label: "Point vérifié" },
            { id: "value", label: "Valeur", width: 240 },
            { id: "state", label: "État", width: 110 },
          ]}
          rows={(audit?.checks ?? []).map((check) => ({
            id: check.id,
            label: check.label,
            value: check.value,
            state: check.warning ? "À regarder" : "Normal",
          }))}
          cellTone={(row, column) =>
            column === "state" && audit?.checks.find((check) => check.id === row.id)?.warning ? "warning" : undefined
          }
          rowDescription={(row) => {
            const check = audit?.checks.find((item) => item.id === row.id);
            if (!check) return undefined;
            return check.examples.length ? `${check.note} Exemples : ${check.examples.join(", ")}.` : check.note;
          }}
        />
      </PageSection>
      <PageSection
        title="Écouteurs par type"
        description="Écouteurs actifs posés depuis l’ouverture de la fenêtre ; un type qui grimpe à chaque navigation fuit."
        empty={listeners.length ? undefined : { title: "Aucun écouteur suivi" }}
      >
        <Table
          label="Écouteurs par type"
          storageId="performance-listeners"
          density="compact"
          selectionMode="none"
          columns={[
            { id: "type", label: "Événement" },
            { id: "count", label: "Actifs", align: "end", width: 120 },
          ]}
          rows={listeners.map(({ type, count }) => ({ id: type, type, count: integer.format(count) }))}
        />
      </PageSection>
    </>
  );
}
