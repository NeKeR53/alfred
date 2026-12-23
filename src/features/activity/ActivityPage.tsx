/**
 * Page Activité : ce qui tourne seul dans l’espace (docs/refonte-reglages.md, 2.3). Entrée fixe du pied de la barre
 * latérale. Deux onglets fixes dans la barre du haut :
 * - Suivi : recette « Tableau de suivi » de socle-ui. Une barre d’états proportionnelle, qui filtre ; un bloc par
 *   élément (automatisations de l’espace et des modules, états rafraîchis, tâches de fond, partages en équipe, scripts
 *   à valider) ; sous la grille, les dernières exécutions.
 * - Historique : le Journal en `LogViewer`, filtrable par source et par élément.
 * Les données viennent des stores de chaque domaine : la page n’appelle jamais `invoke` pour lire.
 */
import { Plus } from "lucide-react";
import { type ReactNode, useEffect, useState } from "react";
import {
  Alert,
  Badge,
  Button,
  EmptyState,
  LogViewer,
  Modal,
  Page,
  PageGrid,
  PageSection,
  ProgressBar,
  Select,
  Sparkline,
  StateBar,
  Table,
  type TableColumn,
  Tag,
  TagGroup,
} from "socle-ui";
import { useStore } from "zustand";
import { type AlfredMessages, useT } from "../../i18n";
import { Row, Stack, Text } from "../../kit";
import { errorMessage } from "../../lib/errors";
import { useRetain } from "../../shell/domainStore";
import { notify } from "../../shell/notifications";
import { useShell } from "../../shell/store";
import { AutomationForm } from "../automations/AutomationForm";
import { automationsStore } from "../automations/store";
import { markFailuresSeen, resumeWithAgent } from "../automations/supervision";
import { JOURNAL_KINDS, journalLines } from "../journal/lines";
import { journalStore, runsStore } from "../journal/store";
import { acceptKept, removeKept } from "../scripts/store";
import { ageOptions } from "../states/model";
import { chooseMaxAge, statesStore } from "../states/store";
import { trackActions } from "./actions";
import { useActivityView } from "./open";
import {
  counts,
  filtered,
  formatMs,
  relativeTime,
  statusOf,
  TRACK_STATUSES,
  type Tracked,
  type TrackFilter,
  whenLabel,
} from "./track";
import { refreshAll, useTracked } from "./useTracked";

/** L’heure, rafraîchie régulièrement : « il y a 3 min » avance seul. */
function useNow(every = 30_000) {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const timer = setInterval(() => setNow(Date.now()), every);
    return () => clearInterval(timer);
  }, [every]);
  return now;
}

/** D’où vient une activité : son module, et sa nature si ce n’est pas une automatisation. */
function originOf(item: Tracked): string | undefined {
  if (item.kind !== "automation") return `${item.nature} · ${item.where}`;
  return item.module ? item.where : undefined;
}

function BlockFooter({ item, now }: { item: Tracked; now: number }) {
  const t = useT();
  const status = statusOf(item.status);
  return (
    <Stack gap="sm">
      {item.status === "run" && item.kind !== "automation" && item.kind !== "sync" ? (
        <ProgressBar label={t.activity.running} value={item.progress ?? undefined} showValue={item.progress != null} />
      ) : null}
      <Row justify="between" gap="sm">
        <Badge tone={status.tone}>{item.statusLabel ?? status.label}</Badge>
        <Text as="span" size="meta" tone="muted">
          {`${item.rhythm} · ${whenLabel(item, now)}`}
        </Text>
      </Row>
    </Stack>
  );
}

function BlockContent({ item }: { item: Tracked }) {
  const t = useT().activity;
  if (item.error) return <Text tone="danger">{item.error}</Text>;
  const durations = item.durations ?? [];
  if (durations.length >= 2 && item.status !== "review")
    return (
      <Stack gap="xs">
        <Text size="meta" tone="muted">
          {t.lastDurations(durations.length)}
        </Text>
        <Sparkline
          values={durations}
          formatValue={formatMs}
          fromZero
          label={t.lastDurationsRange(durations.length, formatMs(durations[0] ?? 0), formatMs(durations.at(-1) ?? 0))}
        />
      </Stack>
    );
  const last = durations.at(-1);
  const lines = [item.note, last !== undefined ? t.lastDuration(formatMs(last)) : undefined].filter(Boolean);
  return lines.length > 0 ? <Text>{lines.join(" ")}</Text> : null;
}

function runColumns(t: AlfredMessages): TableColumn[] {
  return [
    // Toutes les colonnes se règlent, la première comprise : la dernière prend la place restante (Table, D-530).
    { id: "name", label: t.activity.runColumns.name, width: 320 },
    { id: "status", label: t.activity.runColumns.status, width: 120 },
    { id: "start", label: t.activity.runColumns.start, width: 170 },
    { id: "duration", label: t.activity.runColumns.duration, align: "end", width: 90, grow: true },
  ];
}

interface RunRow {
  id: string;
  name: string;
  ok: boolean;
  start: string;
  duration: string;
}

/** Les dernières exécutions, tous éléments confondus (sous la grille, 8 lignes au plus). */
function LastRuns({ items, onHistory, now }: { items: Tracked[]; onHistory: () => void; now: number }) {
  const t = useT();
  // Les mêmes exécutions que les courbes, déjà lues : pas une relecture de 500 lignes du journal pour en montrer 8.
  useRetain(runsStore);
  const runs = runsStore.useStore((state) => state.data);
  const error = runsStore.useStore((state) => state.error);
  const names = new Map(
    items.flatMap((item) => (item.journal ? [[`${item.journal.kind}:${item.journal.subject}`, item.title]] : [])),
  );
  const rows: RunRow[] = Object.entries(runs ?? {})
    .flatMap(([key, list]) => list.map((run, index) => ({ key, run, id: `${key}#${index}` })))
    .filter(({ run }) => !Number.isNaN(new Date(run.at).getTime()))
    .sort((left, right) => new Date(right.run.at).getTime() - new Date(left.run.at).getTime())
    .slice(0, 8)
    .map(({ key, run, id }) => {
      const at = key.indexOf(":");
      const subject = key.slice(at + 1);
      return {
        id,
        // Une automatisation supprimée garde ses exécutions : on le dit, plutôt que de montrer un identifiant nu.
        name: names.get(key) ?? (key.slice(0, at) === "automation" ? t.activity.deletedAutomation(subject) : subject),
        ok: run.ok,
        start: relativeTime(new Date(run.at).getTime(), now),
        duration: run.durationMs === null ? "—" : formatMs(run.durationMs),
      };
    });
  return (
    <PageSection
      title={t.activity.lastRuns}
      joined
      state={runs !== undefined ? "ready" : error ? "error" : "loading"}
      onRetry={() => void runsStore.refresh()}
      actions={[{ id: "history", label: t.activity.seeHistory, primary: true, onPress: onHistory }]}
      empty={runs && rows.length === 0 ? { title: t.activity.noRunYet } : undefined}
    >
      <Table<RunRow>
        label={t.activity.lastRuns}
        density="compact"
        selectionMode="none"
        headers="hidden"
        columns={runColumns(t)}
        rows={rows}
        renderCell={(row, column) =>
          column === "status" ? (
            <Badge tone={row.ok ? "success" : "danger"}>
              {row.ok ? t.activity.runSucceeded : t.activity.runFailed}
            </Badge>
          ) : (
            row[column as keyof RunRow]
          )
        }
      />
    </PageSection>
  );
}

/** Relire un script gardé par l’agent : l’accepter ou le retirer. */
function ScriptReview({ item, onClose }: { item: Tracked; onClose: () => void }) {
  const t = useT().activity;
  const script = item.script;
  const [busy, setBusy] = useState<"accept" | "remove">();
  if (!script) return null;
  const act = async (kind: "accept" | "remove") => {
    setBusy(kind);
    const attempt = async () => {
      await (kind === "accept" ? acceptKept(script) : removeKept(script));
      notify({ title: kind === "accept" ? t.scriptAccepted : t.scriptRemoved, tone: "success" });
      onClose();
    };
    await attempt().catch((failure) => {
      notify({
        title: kind === "accept" ? t.scriptNotAccepted : t.scriptNotRemoved,
        description: errorMessage(failure),
        tone: "error",
      });
    });
    setBusy(undefined);
  };
  return (
    <Modal
      isOpen
      title={t.reviewTitle(script.reference)}
      description={t.keptBy(script.moduleName)}
      isBusy={busy !== undefined}
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
      footer={
        <>
          <Button
            variant="danger"
            isPending={busy === "remove"}
            isDisabled={busy === "accept"}
            onPress={() => void act("remove")}
          >
            {t.remove}
          </Button>
          <Button
            variant="primary"
            isPending={busy === "accept"}
            isDisabled={busy === "remove"}
            onPress={() => void act("accept")}
          >
            {t.accept}
          </Button>
        </>
      }
    >
      <Stack gap="sm">
        <Text>{script.description || t.noDescription}</Text>
        <Text size="meta" tone="muted">
          {script.effect === "write" ? t.scriptWrites : t.scriptReads}
        </Text>
        <Text size="meta" tone="muted">
          {t.scriptAfterwards}
        </Text>
      </Stack>
    </Modal>
  );
}

/** Âge maximal d’un état rafraîchi : s’applique tout de suite. */
function FreshnessChoice({ item, onClose }: { item: Tracked; onClose: () => void }) {
  const t = useT().activity;
  const freshness = statesStore.useStore((state) => state.data?.freshness);
  const declared = freshness?.find((row) => row.state === item.refresher?.state);
  return (
    <Modal
      isOpen
      title={t.freshnessTitle(item.title)}
      description={t.freshnessDescription}
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
      footer={<Button onPress={onClose}>{t.close}</Button>}
    >
      {declared ? (
        <Select
          label={t.maxAge}
          options={ageOptions(declared)}
          value={declared.maxAge ? String(declared.maxAge) : "default"}
          onChange={(id) =>
            void chooseMaxAge(declared.state, !id || id === "default" ? null : Number(id)).catch((failure) =>
              notify({ title: t.freshnessNotChanged, description: errorMessage(failure), tone: "error" }),
            )
          }
        />
      ) : (
        <Text tone="muted">{t.stateUndeclared}</Text>
      )}
    </Modal>
  );
}

function Track() {
  const t = useT().activity;
  const { items, complete, errors, updatedAt } = useTracked();
  const view = useActivityView();
  const modules = useShell((state) => state.snapshot?.modules);
  const automations = automationsStore.useStore((state) => state.data);
  const refreshing = automationsStore.useStore((state) => state.refreshing);
  const now = useNow();
  const [starting, setStarting] = useState<Set<string>>(new Set());
  const [reviewing, setReviewing] = useState<Tracked>();
  const [fresh, setFresh] = useState<Tracked>();

  // Un passage lancé à la main : la barre du bloc défile jusqu’au nouvel état (« En cours »).
  useEffect(() => {
    if (!items || starting.size === 0) return;
    const running = items.filter((item) => item.status === "run" && starting.has(item.key));
    if (running.length > 0)
      setStarting((current) => new Set([...current].filter((key) => !running.some((item) => item.key === key))));
  }, [items, starting]);

  const scoped = items ? filtered(items, "all", view.module) : undefined;
  const n = counts(scoped ?? []);
  const visible = scoped ? filtered(scoped, view.filter) : undefined;
  const moduleName = modules?.find((module) => module.id === view.module)?.name ?? view.module;
  const editing =
    view.editing === "new" ? "new" : automations?.automations.find((item) => `automation:${item.id}` === view.editing);

  const handlers = {
    openJournal: (item: Tracked) =>
      useActivityView.getState().set({ tab: "history", history: item.journal ? { ...item.journal } : {} }),
    edit: (item: Tracked) => useActivityView.getState().set({ editing: item.key }),
    review: setReviewing,
    freshness: setFresh,
    starting: (item: Tracked, busy: boolean) =>
      setStarting((current) => {
        const next = new Set(current);
        if (busy) next.add(item.key);
        else next.delete(item.key);
        return next;
      }),
  };

  const states = TRACK_STATUSES.map((id) => ({ id, label: t.states[id], tone: statusOf(id).tone, value: n[id] }));

  let grid: ReactNode;
  if (!visible || !scoped || (scoped.length === 0 && !complete)) {
    grid =
      errors.length > 0 && complete ? (
        <PageSection title={t.title} state="error" onRetry={() => void refreshAll()} />
      ) : (
        <PageSection title={t.title} state="loading" />
      );
  } else if (scoped.length === 0) {
    grid = (
      <PageSection
        title={t.title}
        empty={{
          title: view.module ? t.emptyInModule(moduleName ?? "") : t.empty,
          description: t.emptyDescription,
          action: {
            id: "new",
            label: t.createAutomation,
            onPress: () => useActivityView.getState().set({ editing: "new" }),
          },
        }}
      />
    );
  } else if (visible.length === 0) {
    grid = (
      <PageSection
        title={t.title}
        empty={{
          title: t.noneInState,
          action: { id: "all", label: t.seeAll, onPress: () => useActivityView.getState().set({ filter: "all" }) },
        }}
      />
    );
  } else {
    grid = (
      <>
        {/* Un trait entre les activités, sans cadre : Alfred n’a plus de cartes (D-656). */}
        <PageGrid columns={3} dividers>
          {visible.map((item) => (
            <PageSection
              key={item.key}
              title={item.title}
              // Une automatisation de l’espace ne dit ni l’un ni l’autre : c’est le cas de presque toutes.
              meta={originOf(item)}
              isRefreshing={starting.has(item.key)}
              actions={trackActions(item, handlers)}
              footer={<BlockFooter item={item} now={now} />}
            >
              <BlockContent item={item} />
            </PageSection>
          ))}
        </PageGrid>
        {scoped.length <= 6 && view.filter === "all" ? (
          <LastRuns items={scoped} now={now} onHistory={() => useActivityView.getState().set({ tab: "history" })} />
        ) : null}
      </>
    );
  }

  // Les comptes se lisent sur la barre d’états : le pied dit seulement l’âge des données.
  const footer = scoped && updatedAt ? t.updated(relativeTime(updatedAt, now)) : undefined;

  return (
    <Page
      // Filtres de la vue dans le bandeau de la page (D-532, même aspect que le bandeau d’AppShell, D-533).
      toolbarAppearance="band"
      toolbar={
        view.module ? (
          <TagGroup label={t.filter} hideLabel onRemove={() => useActivityView.getState().set({ module: undefined })}>
            <Tag id="module">{t.moduleTag(moduleName ?? "")}</Tag>
          </TagGroup>
        ) : undefined
      }
      actions={[
        {
          id: "new",
          label: t.newAutomation,
          icon: <Plus size={16} aria-hidden="true" />,
          primary: true,
          onPress: () => useActivityView.getState().set({ editing: "new" }),
        },
        {
          id: "refresh",
          label: t.refresh,
          kind: "refresh",
          onPress: () => refreshAll(),
        },
      ]}
      actionsLabel={t.title}
      isRefreshing={refreshing}
      footer={footer}
    >
      {errors.length > 0 && visible ? (
        <Alert tone="danger" action={{ label: t.retry, onPress: () => void refreshAll() }}>
          {t.readFailed(errors.join(", "))}
        </Alert>
      ) : null}
      {scoped && scoped.length > 1 ? (
        <StateBar
          label={t.stateFilter}
          items={states}
          value={view.filter === "all" ? null : view.filter}
          onChange={(id) => useActivityView.getState().set({ filter: (id as TrackFilter | null) ?? "all" })}
        />
      ) : null}
      {grid}
      {editing && automations ? (
        <AutomationForm
          initial={editing === "new" ? undefined : editing}
          functions={automations.functions}
          maxMinutes={automations.maxAgentMinutes ?? 1440}
          onClose={() => useActivityView.getState().set({ editing: undefined })}
        />
      ) : null}
      {reviewing ? <ScriptReview item={reviewing} onClose={() => setReviewing(undefined)} /> : null}
      {fresh ? <FreshnessChoice item={fresh} onClose={() => setFresh(undefined)} /> : null}
    </Page>
  );
}

const ALL = "__tout__";

function History() {
  const { activity: t, journal, automations } = useT();
  const view = useActivityView();
  const filter = view.history;
  const store = journalStore(filter);
  useRetain(store);
  const entries = useStore(store.useStore, (state) => state.data);
  const error = useStore(store.useStore, (state) => state.error);
  const refreshing = useStore(store.useStore, (state) => state.refreshing);
  const { items } = useTracked();
  const modules = useShell((state) => state.snapshot?.modules);

  const elementOptions = [
    { id: ALL, label: t.allElements },
    ...(modules ?? []).map((module) => ({ id: `module\u0000${module.id}`, label: t.moduleOption(module.name) })),
    ...(items ?? []).flatMap((item) =>
      item.journal ? [{ id: `${item.journal.kind}\u0000${item.journal.subject}`, label: item.title }] : [],
    ),
  ].filter((option, index, all) => all.findIndex((other) => other.id === option.id) === index);
  const element = filter.subject
    ? `${filter.kind ?? ""}\u0000${filter.subject}`
    : filter.module
      ? `module\u0000${filter.module}`
      : ALL;

  const setHistory = (next: typeof filter) => useActivityView.getState().set({ history: next });

  return (
    <Page fill>
      {error ? (
        <Alert tone="danger" action={{ label: t.retry, onPress: () => void store.refresh() }}>
          {entries ? t.journalNotReread(error) : t.journalNotRead(error)}
        </Alert>
      ) : null}
      <LogViewer
        label={t.journalLabel}
        levels
        wrap
        live
        fill
        loading={entries === undefined && !error}
        lines={entries ? journalLines(entries) : []}
        empty={<EmptyState size="compact" title={t.noRun} description={t.noRunDescription} />}
        tools={
          <Row gap="sm">
            <Select
              label={t.source}
              hideLabel
              width="sm"
              value={filter.kind ?? "all"}
              options={JOURNAL_KINDS.map((kind) => ({ id: kind, label: journal.kinds[kind] }))}
              onChange={(id) =>
                setHistory({
                  ...(id && id !== "all" ? { kind: id } : {}),
                  ...(filter.module ? { module: filter.module } : {}),
                })
              }
            />
            <Select
              label={t.element}
              hideLabel
              width="sm"
              value={element}
              options={elementOptions}
              onChange={(id) => {
                if (!id || id === ALL) return setHistory({});
                const [kind = "", subject = ""] = id.split("\u0000");
                setHistory(kind === "module" ? { module: subject } : { kind, subject });
              }}
            />
          </Row>
        }
        actions={() => [
          {
            id: "refresh",
            label: t.refresh,
            kind: "refresh",
            isRefreshing: refreshing,
            onPress: () => store.refresh(),
          },
          // A-31 : filtré sur une automatisation de l’espace, l’Historique reprend son dernier passage avec son
          // responsable. Une action par ligne du journal est hors design (LogViewer n’en a pas).
          {
            id: "resume",
            label: automations.supervision.resumeWithAgent,
            isHidden: filter.kind !== "automation" || !filter.subject,
            onPress: () => (filter.subject ? void resumeWithAgent(filter.subject) : undefined),
          },
        ]}
      />
    </Page>
  );
}

/** Contenu de la page Activité, selon l’onglet choisi dans la barre du haut. */
export function ActivityPage() {
  const tab = useActivityView((state) => state.tab);
  // A-32 : ouvrir la page Activité vaut avoir vu les échecs ; le compteur de l’entrée des agents s’efface.
  useEffect(() => markFailuresSeen(), []);
  return tab === "history" ? <History /> : <Track />;
}
